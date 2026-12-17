use cobalt_format::World;
use cobalt_format::world::header::flags::WorldFlag;
use cobalt_protocol::registry::Time;

use crate::engine::{Audience, ClientError, Context, GameEvent, Module, Topic, Topics};

const DAY_LENGTH: f64 = 54_000.0;
const NIGHT_LENGTH: f64 = 32_400.0;
const TICKS_PER_SECOND: f64 = 60.0;

pub(super) struct ClockModule {
    day: bool,
    time: f64,
    unsynced_ticks: u32,
    due: bool,
}

impl ClockModule {
    pub(super) fn new(world: &World) -> Self {
        let header = &world.header;
        Self {
            day: header.flags.contains(&WorldFlag::DayTime),
            time: header.clock.time,
            unsynced_ticks: 0,
            due: false,
        }
    }

    fn advance(&mut self, tick_rate: u32) {
        self.time += TICKS_PER_SECOND / f64::from(tick_rate);
        self.unsynced_ticks += 1;

        let length = if self.day { DAY_LENGTH } else { NIGHT_LENGTH };
        let flipped = self.time >= length;
        if flipped {
            self.time -= length;
            self.day = !self.day;
        }

        if flipped || self.unsynced_ticks >= tick_rate {
            self.unsynced_ticks = 0;
            self.due = true;
        }
    }

    fn time(&self) -> Time {
        Time { day_time: self.day, time: self.time as i32, sun_mod_y: 0, moon_mod_y: 0 }
    }
}

impl Module for ClockModule {
    fn name(&self) -> &'static str {
        "clock"
    }

    fn topics(&self) -> Topics {
        Topics::from([Topic::PlayerEntering])
    }

    fn event(&mut self, cx: &mut Context<'_>, event: &GameEvent) -> Result<(), ClientError> {
        if let GameEvent::PlayerEntering { id } = event {
            cx.send(*id, self.time().into())?;
        }
        Ok(())
    }

    fn update(&mut self, cx: &mut Context<'_>) {
        self.advance(cx.tick_rate());
    }

    fn sync(&mut self, cx: &mut Context<'_>) {
        if std::mem::take(&mut self.due) {
            cx.broadcast(Audience::Everyone, self.time().into());
        }
    }
}
