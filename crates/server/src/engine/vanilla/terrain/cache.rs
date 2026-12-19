use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use cobalt_format::World;
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use tracing::{info, warn};

use super::encode::{self, Job};
use super::{Atlas, Section};
use crate::engine::ClientError;

const ENCODES_PER_TICK: usize = 4;

struct Encoded {
    section: Section,
    version: u64,
    result: Result<Vec<Box<[u8]>>, ClientError>,
}

pub(super) struct Cache {
    packets: Atlas<Option<Arc<[Arc<[u8]>]>>>,
    versions: Atlas<u64>,
    inflight: Atlas<Option<u64>>,
    failed: Atlas<bool>,
    dirty: Atlas<Option<u64>>,
    tick: u64,
    encoded: usize,
    sender: Sender<Encoded>,
    receiver: Receiver<Encoded>,
}

impl Cache {
    pub(super) fn warmed(world: &World) -> Self {
        let started = Instant::now();
        let size = world.header.size;
        let (sender, receiver) = mpsc::channel();
        let mut cache = Self {
            packets: Atlas::new(size, None),
            versions: Atlas::new(size, 0),
            inflight: Atlas::new(size, None),
            failed: Atlas::new(size, false),
            dirty: Atlas::new(size, None),
            tick: 0,
            encoded: 0,
            sender,
            receiver,
        };
        let sections: Vec<Section> = cache.packets.sections().collect();
        if let Err(error) = cache.encode_sync(world, &sections) {
            warn!(%error, "could not pre-encode every tile section");
        }
        let warmup_ms = started.elapsed().as_secs_f64() * 1000.0;
        let mut sizes: Vec<usize> = cache
            .packets
            .cells
            .iter()
            .filter_map(|packets| {
                packets
                    .as_ref()
                    .map(|packets| packets.iter().map(|packet| packet.len()).sum::<usize>())
            })
            .collect();
        if !sizes.is_empty() {
            sizes.sort_unstable();
            let count = sizes.len();
            let total: usize = sizes.iter().sum();
            let average = total / count;
            let p99 = sizes[(count * 99 / 100).min(count - 1)];
            let max = sizes[count - 1];
            info!(
                sections = count,
                total_bytes = total,
                average_bytes = average,
                p99_bytes = p99,
                max_bytes = max,
                warmup_ms,
                "pre-encoded tile sections"
            );
        }
        cache
    }

    pub(super) fn packet(&self, section: Section) -> Option<Arc<[Arc<[u8]>]>> {
        self.packets[section].clone()
    }

    pub(super) fn failed(&self, section: Section) -> bool {
        self.failed[section]
    }

    pub(super) fn pump(&mut self) {
        while let Ok(done) = self.receiver.try_recv() {
            let Encoded { section, version, result } = done;
            if self.inflight[section] == Some(version) {
                self.inflight[section] = None;
            }
            if version != self.versions[section] {
                continue;
            }
            match result {
                Ok(packets) => {
                    let packets: Vec<Arc<[u8]>> = packets.into_iter().map(Arc::from).collect();
                    self.packets[section] = Some(Arc::from(packets));
                    self.failed[section] = false;
                }
                Err(error) => {
                    self.packets[section] = None;
                    self.failed[section] = true;
                    warn!(
                        %error,
                        column = section.column,
                        row = section.row,
                        "could not encode tile section"
                    );
                }
            }
        }
    }

    pub(super) fn invalidate(&mut self, section: Section, tick: u64) {
        self.packets[section] = None;
        self.failed[section] = false;
        self.dirty[section] = Some(tick);
        self.versions[section] = self.versions[section].wrapping_add(1);
    }

    pub(super) fn rewarm(&mut self, world: &World, tick: u64, tick_rate: u32) {
        if self.tick != tick {
            self.tick = tick;
            self.encoded = 0;
        }
        let remaining = ENCODES_PER_TICK.saturating_sub(self.encoded);
        if remaining == 0 {
            return;
        }
        let quiet = u64::from(tick_rate.max(1));
        let mut due = Vec::new();
        for section in self.dirty.sections() {
            if due.len() >= remaining {
                break;
            }
            if let Some(since) = self.dirty[section] {
                if tick.saturating_sub(since) >= quiet
                    && self.packets[section].is_none()
                    && !self.failed[section]
                    && self.inflight[section].is_none()
                {
                    due.push(section);
                }
            }
        }
        if due.is_empty() {
            return;
        }
        self.encoded += due.len();
        for section in due {
            self.dirty[section] = None;
            self.spawn(world, section);
        }
    }

    pub(super) fn ensure(&mut self, world: &World, sections: &[Section], tick: u64) {
        if self.tick != tick {
            self.tick = tick;
            self.encoded = 0;
        }
        let remaining = ENCODES_PER_TICK.saturating_sub(self.encoded);
        if remaining == 0 {
            return;
        }
        let mut missing = 0;
        for &section in sections {
            if missing >= remaining {
                break;
            }
            if self.packets[section].is_none()
                && !self.failed[section]
                && self.inflight[section].is_none()
            {
                missing += 1;
                self.spawn(world, section);
            }
        }
        self.encoded += missing;
    }

    fn spawn(&mut self, world: &World, section: Section) {
        let version = self.versions[section];
        self.inflight[section] = Some(version);
        let job = Job::new(world, section.region(world.header.size));
        let sender = self.sender.clone();
        rayon::spawn(move || {
            let mut scratch = Vec::new();
            let result = encode::packets(job, &mut scratch, true);
            let _ = sender.send(Encoded { section, version, result });
        });
    }

    fn encode_sync(&mut self, world: &World, missing: &[Section]) -> Result<(), ClientError> {
        if missing.is_empty() {
            return Ok(());
        }
        let size = world.header.size;
        let encoded: Vec<_> = missing
            .par_iter()
            .map_init(Vec::new, |scratch, &section| {
                let job = Job::new(world, section.region(size));
                (section, encode::packets(job, scratch, false))
            })
            .collect();

        let mut outcome = Ok(());
        for (section, packets) in encoded {
            match packets {
                Ok(packets) => {
                    let packets: Vec<Arc<[u8]>> = packets.into_iter().map(Arc::from).collect();
                    self.packets[section] = Some(Arc::from(packets));
                    self.failed[section] = false;
                }
                Err(error) => {
                    self.failed[section] = true;
                    outcome = outcome.and(Err(error));
                }
            }
        }
        outcome
    }
}
