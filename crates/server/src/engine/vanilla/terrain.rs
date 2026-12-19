mod cache;
mod encode;

use std::borrow::Cow;
use std::collections::VecDeque;
use std::mem;
use std::ops::{Index, IndexMut, Range};
use std::sync::Arc;

use cobalt_format::World;
use cobalt_format::world::header::Size;
use cobalt_protocol::registry::{
    CompleteConnectionAndSpawn, PlayerControls, RequestEssentialTiles, SectionTileFrame, Status,
};
use cobalt_protocol::{C2s, NetworkText, Packet};
use tracing::warn;

use self::cache::Cache;
use super::world_info::narrow;
use crate::config::ServerConfig;
use crate::engine::{
    ClientError, Context, GameEvent, Handled, Incoming, Module, StageKind, Subscription, Topic,
    Topics, Verdict,
};
use crate::model::ClientId;

pub(super) const TILE_PIXELS: f32 = 16.0;
const SECTION_WIDTH: usize = 200;
const SECTION_HEIGHT: usize = 150;
const RADIUS_X: usize = 2;
const RADIUS_Y: usize = 1;
const STATUS_TEXT: &str = "LegacyInterface.44";
const STREAM_BUDGET_BYTES_PER_SECOND: usize = 64 * 1024 * 60;
const GLOBAL_BUDGET_BYTES_PER_SECOND: usize = 8 * STREAM_BUDGET_BYTES_PER_SECOND;
const VELOCITY_FLAG: u8 = 4;
const MAX_VELOCITY: f32 = 50.0;
const CLIENT_TICK_RATE: u64 = 60;
const PREDICTION_HORIZON_TICKS: u64 = 10 * CLIENT_TICK_RATE;
const UNSTAMPED: u64 = u64::MAX;
const LAG_WARN_TICKS: u64 = 12;
const CONTROLS_GAP_TICKS: u64 = 6;
const EDGE_TILES: i32 = 40;
const TERRAIN_FAILURE: &str = "could not send tile data";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Section {
    column: usize,
    row: usize,
}

impl Section {
    fn containing(size: Size, x: i32, y: i32) -> Option<Self> {
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        (x < size.width && y < size.height)
            .then_some(Self { column: x / SECTION_WIDTH, row: y / SECTION_HEIGHT })
    }

    fn region(self, size: Size) -> Region {
        let (x, y) = (self.column * SECTION_WIDTH, self.row * SECTION_HEIGHT);
        Region {
            columns: x..size.width.min(x + SECTION_WIDTH),
            rows: y..size.height.min(y + SECTION_HEIGHT),
        }
    }
}

struct Region {
    columns: Range<usize>,
    rows: Range<usize>,
}

impl Region {
    fn contains(&self, x: i32, y: i32) -> bool {
        within(&self.columns, x) && within(&self.rows, y)
    }
}

struct Atlas<T> {
    columns: usize,
    cells: Box<[T]>,
}

impl<T: Clone> Atlas<T> {
    fn new(size: Size, fill: T) -> Self {
        let columns = size.width.div_ceil(SECTION_WIDTH);
        let rows = size.height.div_ceil(SECTION_HEIGHT);
        Self { columns, cells: vec![fill; columns * rows].into_boxed_slice() }
    }
}

impl<T> Atlas<T> {
    fn sections(&self) -> impl Iterator<Item = Section> {
        let columns = self.columns;
        (0..self.cells.len())
            .map(move |index| Section { column: index % columns, row: index / columns })
    }
}

impl<T> Index<Section> for Atlas<T> {
    type Output = T;

    fn index(&self, section: Section) -> &T {
        &self.cells[section.row * self.columns + section.column]
    }
}

impl<T> IndexMut<Section> for Atlas<T> {
    fn index_mut(&mut self, section: Section) -> &mut T {
        &mut self.cells[section.row * self.columns + section.column]
    }
}

type Streamed = Atlas<bool>;

impl Streamed {
    fn unsent(size: Size) -> Self {
        Self::new(size, false)
    }

    fn reset(&mut self) {
        self.cells.fill(false);
    }

    fn is_sent(&self, section: Section) -> bool {
        self[section]
    }

    fn claim(&mut self, section: Section) -> bool {
        !mem::replace(&mut self[section], true)
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Window {
    columns: Range<usize>,
    rows: Range<usize>,
}

impl Window {
    fn around(size: Size, x: i32, y: i32) -> Self {
        Self {
            columns: window(
                narrow::<i32, usize>(x) / SECTION_WIDTH,
                RADIUS_X,
                size.width.div_ceil(SECTION_WIDTH),
            ),
            rows: window(
                narrow::<i32, usize>(y) / SECTION_HEIGHT,
                RADIUS_Y,
                size.height.div_ceil(SECTION_HEIGHT),
            ),
        }
    }

    fn len(&self) -> usize {
        self.columns.len() * self.rows.len()
    }

    fn contains(&self, section: Section) -> bool {
        self.columns.contains(&section.column) && self.rows.contains(&section.row)
    }

    fn sections(&self) -> impl Iterator<Item = Section> {
        self.columns
            .clone()
            .flat_map(|column| self.rows.clone().map(move |row| Section { column, row }))
    }
}

#[derive(Debug, Clone, Copy)]
struct Velocity {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    tick: u64,
}

impl Velocity {
    fn from_controls(controls: &PlayerControls<'_>, tick: u64) -> Option<Self> {
        if !controls.x.is_finite() || !controls.y.is_finite() {
            return None;
        }
        let (mut vx, mut vy) = (0.0, 0.0);
        if controls.pulley & VELOCITY_FLAG != 0 {
            if let Some(bytes) = controls.rest.0.get(..8) {
                vx = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                vy = f32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
            }
        }
        if !vx.is_finite() || !vy.is_finite() || vx.abs() > MAX_VELOCITY || vy.abs() > MAX_VELOCITY {
            vx = 0.0;
            vy = 0.0;
        }
        Some(Self { x: controls.x, y: controls.y, vx, vy, tick })
    }
}

struct Stream {
    sent: Streamed,
    enqueued: Atlas<u64>,
    pending: VecDeque<Section>,
    joining: bool,
    tick: u64,
    spent: usize,
    motion: Option<Velocity>,
    position: (i32, i32),
    travel: (i32, i32),
    last_controls: Option<(u64, i32, i32)>,
    last_lag_warn: Option<u64>,
    last_diag_warn: Option<u64>,
    window: Option<Window>,
}

impl Stream {
    fn new(size: Size) -> Self {
        Self {
            sent: Streamed::unsent(size),
            enqueued: Atlas::new(size, UNSTAMPED),
            pending: VecDeque::new(),
            joining: false,
            tick: 0,
            spent: 0,
            motion: None,
            position: (0, 0),
            travel: (0, 0),
            last_controls: None,
            last_lag_warn: None,
            last_diag_warn: None,
            window: None,
        }
    }

    fn predicted(&self, tick: u64, tick_rate: u32) -> Option<(f32, f32, f32, f32)> {
        let sample = self.motion?;
        if sample.vx == 0.0 && sample.vy == 0.0 {
            return None;
        }
        let elapsed = tick
            .saturating_sub(sample.tick)
            .saturating_mul(CLIENT_TICK_RATE)
            .saturating_div(u64::from(tick_rate.max(1)))
            .min(PREDICTION_HORIZON_TICKS);
        let elapsed = elapsed as f32;
        let x = sample.x + sample.vx * elapsed;
        let y = sample.y + sample.vy * elapsed;
        (x.is_finite() && y.is_finite()).then_some((x, y, sample.vx, sample.vy))
    }

    fn restart(&mut self, window: &Window, tick: u64) {
        self.sent.reset();
        self.enqueued.cells.fill(UNSTAMPED);
        self.pending.clear();
        self.joining = true;
        self.tick = tick;
        self.spent = 0;
        self.last_controls = None;
        self.last_lag_warn = None;
        self.last_diag_warn = None;
        self.enqueue(window, tick);
    }

    fn enqueue(&mut self, window: &Window, tick: u64) {
        let mut index = 0;
        while index < self.pending.len() {
            let section = self.pending[index];
            if window.contains(section) {
                index += 1;
            } else {
                self.pending.remove(index);
                self.enqueued[section] = UNSTAMPED;
            }
        }
        for section in window.sections() {
            if !self.sent.is_sent(section) && !self.pending.contains(&section) {
                self.pending.push_back(section);
                self.enqueued[section] = tick;
            }
        }
        self.sort_pending();
        self.window = Some(window.clone());
    }

    fn pending_near(&self, size: Size, tick: u64) -> Option<(Section, u64)> {
        let current = Section::containing(size, self.position.0, self.position.1)?;
        self.pending.iter().copied().find_map(|section| {
            let near = (section.column as i64 - current.column as i64).abs() <= 1
                && (section.row as i64 - current.row as i64).abs() <= 1;
            if !near {
                return None;
            }
            let stamp = self.enqueued[section];
            let waited = if stamp == UNSTAMPED { 0 } else { tick.saturating_sub(stamp) };
            (waited > 0).then_some((section, waited))
        })
    }

    fn sort_pending(&mut self) {
        let (x, y) = self.position;
        let (travel_x, travel_y) = self.travel;
        self.pending.make_contiguous().sort_by_key(|section| {
            let center_x = (section.column * SECTION_WIDTH + SECTION_WIDTH / 2) as i64;
            let center_y = (section.row * SECTION_HEIGHT + SECTION_HEIGHT / 2) as i64;
            let dx = center_x - i64::from(x);
            let dy = center_y - i64::from(y);
            let distance = dx * dx + dy * dy;
            let ahead = -(dx * i64::from(travel_x) + dy * i64::from(travel_y));
            (distance, ahead)
        });
    }

    fn is_urgent(&self, section: Section, size: Size) -> bool {
        let Some(current) = Section::containing(size, self.position.0, self.position.1) else {
            return false;
        };
        if section == current {
            return true;
        }
        let (dx, dy) = self.travel;
        [(dx, 0), (0, dy), (dx, dy)].into_iter().any(|(dc, dr)| {
            (dc != 0 || dr != 0)
                && section.column as i64 == current.column as i64 + i64::from(dc)
                && section.row as i64 == current.row as i64 + i64::from(dr)
        })
    }

    fn reset_budget(&mut self, tick: u64) {
        if self.tick != tick {
            self.tick = tick;
            self.spent = 0;
        }
    }

    fn abandon(&mut self) {
        self.pending.clear();
        self.joining = false;
        self.spent = 0;
    }
}

pub(super) struct TerrainModule {
    streams: Box<[Stream]>,
    sections: Cache,
    scratch: Vec<Section>,
    cursor: usize,
    global_tick: u64,
    global_spent: usize,
}

impl TerrainModule {
    pub(super) fn new(world: &World, config: &ServerConfig) -> Self {
        let size = world.header.size;
        Self {
            streams: (0..config.max_players).map(|_| Stream::new(size)).collect(),
            sections: Cache::warmed(world),
            scratch: Vec::new(),
            cursor: 0,
            global_tick: 0,
            global_spent: 0,
        }
    }

    fn follow(
        &mut self,
        cx: &mut Context<'_>,
        id: ClientId,
        controls: &PlayerControls<'_>,
    ) -> Result<(), ClientError> {
        let tick = cx.tick();
        let velocity = Velocity::from_controls(controls, tick);
        let (vx, vy) = velocity.map_or((0.0, 0.0), |velocity| (velocity.vx, velocity.vy));
        let (x, y) = (tile(controls.x), tile(controls.y));
        let size = cx.world().header.size;
        let stream = &mut self.streams[id.index()];
        let (previous_x, previous_y) = stream.position;
        if let Some((last_tick, last_x, last_y)) = stream.last_controls {
            let gap = tick.saturating_sub(last_tick);
            let moved_x = (i64::from(x) - i64::from(last_x)).unsigned_abs();
            let moved_y = (i64::from(y) - i64::from(last_y)).unsigned_abs();
            let far = moved_x > (SECTION_WIDTH / 2) as u64
                || moved_y > (SECTION_HEIGHT / 2) as u64;
            if (gap > CONTROLS_GAP_TICKS || far)
                && allow(&mut stream.last_diag_warn, tick, cx.tick_rate())
            {
                warn!(
                    %id,
                    gap_ticks = gap,
                    moved_x,
                    moved_y,
                    "player position update gap"
                );
            }
        }
        stream.last_controls = Some((tick, x, y));
        if let Some(velocity) = velocity {
            stream.motion = Some(velocity);
        }
        stream.position = (x, y);
        stream.travel = if vx != 0.0 || vy != 0.0 {
            (float_sign(vx), float_sign(vy))
        } else {
            ((x - previous_x).signum(), (y - previous_y).signum())
        };
        let window = window_around(size, x, y, vx, vy);
        let unchanged =
            stream.pending.is_empty() && stream.window.as_ref() == Some(&window);
        if unchanged {
            return self.complete(cx, id);
        }
        stream.enqueue(&window, tick);
        self.flush(cx, id)?;
        self.check_edges(cx, id, x, y);
        self.complete(cx, id)
    }

    fn check_edges(&mut self, cx: &mut Context<'_>, id: ClientId, x: i32, y: i32) {
        let size = cx.world().header.size;
        let stream = &mut self.streams[id.index()];
        let points = [
            (x, y.saturating_add(EDGE_TILES)),
            (x, y.saturating_sub(EDGE_TILES)),
            (x.saturating_add(EDGE_TILES), y),
            (x.saturating_sub(EDGE_TILES), y),
        ];
        let mut missing = None;
        for (px, py) in points {
            if let Some(section) = Section::containing(size, px, py) {
                if !stream.sent.is_sent(section) && !stream.pending.contains(&section) {
                    missing = Some(section);
                    break;
                }
            }
        }
        if let Some(section) = missing {
            if allow(&mut stream.last_diag_warn, cx.tick(), cx.tick_rate()) {
                warn!(
                    %id,
                    x,
                    y,
                    column = section.column,
                    row = section.row,
                    pending = stream.pending.len(),
                    spent = stream.spent,
                    "visible terrain edge not loaded"
                );
            }
        }
    }

    fn spawn(
        &mut self,
        cx: &mut Context<'_>,
        id: ClientId,
        request: &RequestEssentialTiles,
    ) -> Result<(), ClientError> {
        let header = &cx.world().header;
        let size = header.size;
        let spawn = header.locations.spawn;
        let requested = request.x >= 0
            && request.y >= 0
            && usize::try_from(request.x).is_ok_and(|x| x < size.width)
            && usize::try_from(request.y).is_ok_and(|y| y < size.height);
        let (x, y) = if requested { (request.x, request.y) } else { (spawn.x, spawn.y) };
        let window = Window::around(size, x, y);

        let status = Status {
            status_max: narrow(window.len()),
            text: NetworkText::Localized { key: STATUS_TEXT, args: Cow::Borrowed(&[]) },
            flags: 0,
        };
        cx.send(id, status.into())?;
        let stream = &mut self.streams[id.index()];
        stream.position = (x, y);
        stream.travel = (0, 0);
        stream.restart(&window, cx.tick());
        self.flush(cx, id)?;
        self.complete(cx, id)
    }

    fn flush(&mut self, cx: &mut Context<'_>, id: ClientId) -> Result<(), ClientError> {
        let tick = cx.tick();
        self.scratch.clear();
        self.scratch.extend(self.streams[id.index()].pending.iter().copied());
        if let Err(error) = self.sections.ensure(cx.world(), &self.scratch, tick) {
            warn!(%id, %error, "could not encode tile sections");
        }

        let size = cx.world().header.size;
        let rate = cx.tick_rate();
        let budget = stream_budget(rate);
        let global_limit = global_budget(rate);
        if self.global_tick != tick {
            self.global_tick = tick;
            self.global_spent = 0;
        }
        let stream = &mut self.streams[id.index()];
        stream.reset_budget(tick);
        let mut sent = Vec::new();
        let mut failed = false;
        let mut index = 0;

        while index < stream.pending.len() {
            let section = stream.pending[index];
            let Some(packets) = self.sections.packet(section) else {
                if self.sections.failed(section) {
                    stream.pending.remove(index);
                    stream.enqueued[section] = UNSTAMPED;
                    failed = true;
                    warn!(%id, column = section.column, row = section.row, "could not produce tile section");
                } else {
                    index += 1;
                }
                continue;
            };
            let bytes: usize = packets.iter().map(|packet| packet.len()).sum();
            let urgent = stream.is_urgent(section, size);
            let over_stream = stream.spent > 0 && stream.spent.saturating_add(bytes) > budget;
            let over_global =
                self.global_spent > 0 && self.global_spent.saturating_add(bytes) > global_limit;
            if !urgent && (over_stream || over_global) {
                break;
            }

            stream.pending.remove(index);
            let queued_at = mem::replace(&mut stream.enqueued[section], UNSTAMPED);
            for packet in packets.iter() {
                cx.relay_shared(id, Arc::clone(packet));
            }
            stream.sent.claim(section);
            stream.spent = stream.spent.saturating_add(bytes);
            self.global_spent = self.global_spent.saturating_add(bytes);
            sent.push(section);
            if queued_at != UNSTAMPED {
                let waited = tick.saturating_sub(queued_at);
                if waited > LAG_WARN_TICKS
                    && allow(&mut stream.last_lag_warn, tick, cx.tick_rate())
                {
                    warn!(
                        %id,
                        column = section.column,
                        row = section.row,
                        waited_ticks = waited,
                        bytes,
                        pending = stream.pending.len(),
                        "terrain section waited in the send queue"
                    );
                }
            }
        }

        if let Some((section, waited)) = stream.pending_near(size, tick) {
            if allow(&mut stream.last_lag_warn, tick, cx.tick_rate()) {
                warn!(
                    %id,
                    column = section.column,
                    row = section.row,
                    waited_ticks = waited,
                    pending = stream.pending.len(),
                    spent = stream.spent,
                    budget,
                    "terrain section near player still pending"
                );
            }
        }

        if let Some(frame) = frame(&sent) {
            cx.send(id, frame.into())?;
        }
        if failed {
            self.streams[id.index()].abandon();
            cx.disconnect(id, TERRAIN_FAILURE)?;
        }
        Ok(())
    }

    fn complete(&mut self, cx: &mut Context<'_>, id: ClientId) -> Result<(), ClientError> {
        let stream = &mut self.streams[id.index()];
        if !stream.joining || !stream.pending.is_empty() {
            return Ok(());
        }
        stream.joining = false;
        cx.send(id, CompleteConnectionAndSpawn {}.into())
    }
}

impl Module for TerrainModule {
    fn name(&self) -> &'static str {
        "terrain"
    }

    fn topics(&self) -> Topics {
        Topics::from([Topic::TileChanged])
    }

    fn subscriptions(&self) -> Vec<Subscription> {
        vec![
            Subscription::packets_in([StageKind::Loading], [RequestEssentialTiles::ID]),
            Subscription::playing([PlayerControls::ID]),
        ]
    }

    fn packet(&mut self, cx: &mut Context<'_>, from: ClientId, incoming: &Incoming<'_>) -> Handled {
        let result = match &incoming.packet {
            Some(C2s::PlayerControls(controls)) => self.follow(cx, from, controls),
            Some(C2s::RequestEssentialTiles(request)) => self.spawn(cx, from, request),
            _ => return Ok(Verdict::Pass),
        };
        if let Err(error) = result {
            warn!(%from, %error, "terrain stream failed");
            self.streams[from.index()].abandon();
            if let Err(error) = cx.disconnect(from, TERRAIN_FAILURE) {
                warn!(%from, %error, "could not disconnect the client");
            }
        }
        Ok(Verdict::Pass)
    }

    fn event(&mut self, cx: &mut Context<'_>, event: &GameEvent) -> Result<(), ClientError> {
        if let GameEvent::TileChanged { x, y } = event {
            if let Some(section) = Section::containing(cx.world().header.size, *x, *y) {
                let tick = cx.tick();
                self.sections.invalidate(section, tick);
                for index in 0..self.streams.len() {
                    let id = ClientId::new(index as u8);
                    let joining = matches!(
                        cx.stage(id),
                        Some(StageKind::Loading | StageKind::Spawning)
                    );
                    if !joining {
                        continue;
                    }
                    let stream = &mut self.streams[index];
                    if !stream.sent.is_sent(section) {
                        continue;
                    }
                    stream.sent[section] = false;
                    if !stream.pending.contains(&section) {
                        stream.pending.push_back(section);
                        stream.enqueued[section] = tick;
                    }
                    stream.sort_pending();
                }
            }
        }
        Ok(())
    }

    fn update(&mut self, cx: &mut Context<'_>) {
        let count = self.streams.len();
        if count == 0 {
            return;
        }
        let start = self.cursor % count;
        self.cursor = (start + 1) % count;
        for offset in 0..count {
            let index = (start + offset) % count;
            let id = ClientId::new(index as u8);
            let stage = cx.stage(id);
            if !matches!(stage, Some(StageKind::Spawning | StageKind::Playing)) {
                self.streams[index].abandon();
                continue;
            }

            let moving = stage == Some(StageKind::Playing)
                && self.streams[index]
                    .motion
                    .is_some_and(|motion| motion.vx != 0.0 || motion.vy != 0.0);
            let active =
                !self.streams[index].pending.is_empty() || self.streams[index].joining || moving;
            if !active {
                continue;
            }

            if let Some((x, y, vx, vy)) =
                self.streams[index].predicted(cx.tick(), cx.tick_rate())
            {
                let size = cx.world().header.size;
                let (px, py) = (tile(x), tile(y));
                let stream = &mut self.streams[index];
                stream.position = (px, py);
                stream.travel = (float_sign(vx), float_sign(vy));
                let window = window_around(size, px, py, vx, vy);
                stream.enqueue(&window, cx.tick());
            }

            let result = self.flush(cx, id).and_then(|()| self.complete(cx, id));
            if let Err(error) = result {
                warn!(%id, %error, "terrain stream failed");
                self.streams[index].abandon();
                if let Err(error) = cx.disconnect(id, TERRAIN_FAILURE) {
                    warn!(%id, %error, "could not disconnect the client");
                }
            }
        }
        if let Err(error) = self.sections.rewarm(cx.world(), cx.tick(), cx.tick_rate()) {
            warn!(%error, "could not re-encode edited tile sections");
        }
    }
}

fn frame(sections: &[Section]) -> Option<SectionTileFrame> {
    let columns = sections.iter().map(|section| section.column);
    let rows = sections.iter().map(|section| section.row);
    Some(SectionTileFrame {
        start_x: narrow(columns.clone().min()?),
        start_y: narrow(rows.clone().min()?),
        end_x: narrow(columns.max()?),
        end_y: narrow(rows.max()?),
    })
}

fn window_around(size: Size, x: i32, y: i32, vx: f32, vy: f32) -> Window {
    let mut window = Window::around(size, x, y);
    if vy > 0.0 {
        window.rows.end = (window.rows.end + 1).min(size.height.div_ceil(SECTION_HEIGHT));
    } else if vy < 0.0 {
        window.rows.start = window.rows.start.saturating_sub(1);
    }
    if vx > 0.0 {
        window.columns.end = (window.columns.end + 1).min(size.width.div_ceil(SECTION_WIDTH));
    } else if vx < 0.0 {
        window.columns.start = window.columns.start.saturating_sub(1);
    }
    window
}

fn tile(pixels: f32) -> i32 {
    (pixels / TILE_PIXELS) as i32
}

fn stream_budget(tick_rate: u32) -> usize {
    let rate = usize::try_from(tick_rate.max(1)).unwrap_or(usize::MAX);
    (STREAM_BUDGET_BYTES_PER_SECOND / rate).max(1)
}

fn global_budget(tick_rate: u32) -> usize {
    let rate = usize::try_from(tick_rate.max(1)).unwrap_or(usize::MAX);
    (GLOBAL_BUDGET_BYTES_PER_SECOND / rate).max(1)
}

fn allow(stamp: &mut Option<u64>, tick: u64, tick_rate: u32) -> bool {
    let interval = u64::from(tick_rate.max(1));
    if stamp.is_some_and(|last| tick.saturating_sub(last) < interval) {
        return false;
    }
    *stamp = Some(tick);
    true
}

fn float_sign(value: f32) -> i32 {
    if value > 0.0 {
        1
    } else if value < 0.0 {
        -1
    } else {
        0
    }
}

fn window(center: usize, radius: usize, count: usize) -> Range<usize> {
    let center = center.min(count.saturating_sub(1));
    center.saturating_sub(radius)..count.min(center + radius + 1)
}

fn within(range: &Range<usize>, value: i32) -> bool {
    usize::try_from(value).is_ok_and(|value| range.contains(&value))
}
