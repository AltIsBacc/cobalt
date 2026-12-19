use std::sync::Arc;
use std::time::Instant;

use cobalt_format::World;
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use tracing::{info, warn};

use super::{Atlas, Section, encode};
use crate::engine::ClientError;

const ENCODES_PER_TICK: usize = 4;

pub(super) struct Cache {
    packets: Atlas<Option<Arc<[Arc<[u8]>]>>>,
    failed: Atlas<bool>,
    tick: u64,
    encoded: usize,
}

impl Cache {
    pub(super) fn warmed(world: &World) -> Self {
        let started = Instant::now();
        let mut cache = Self {
            packets: Atlas::new(world.header.size, None),
            failed: Atlas::new(world.header.size, false),
            tick: 0,
            encoded: 0,
        };
        let sections: Vec<Section> = cache.packets.sections().collect();
        if let Err(error) = cache.encode(world, &sections, false) {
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

    pub(super) fn invalidate(&mut self, section: Section) {
        self.packets[section] = None;
        self.failed[section] = false;
    }

    pub(super) fn ensure(
        &mut self,
        world: &World,
        sections: &[Section],
        tick: u64,
    ) -> Result<(), ClientError> {
        if self.tick != tick {
            self.tick = tick;
            self.encoded = 0;
        }
        let remaining = ENCODES_PER_TICK.saturating_sub(self.encoded);
        if remaining == 0 {
            return Ok(());
        }
        let missing: Vec<Section> = sections
            .iter()
            .copied()
            .filter(|&section| self.packets[section].is_none() && !self.failed[section])
            .take(remaining)
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        self.encoded += missing.len();
        self.encode(world, &missing, true)
    }

    fn encode(
        &mut self,
        world: &World,
        missing: &[Section],
        fast: bool,
    ) -> Result<(), ClientError> {
        if missing.is_empty() {
            return Ok(());
        }
        let size = world.header.size;
        let encoded: Vec<_> = missing
            .par_iter()
            .map_init(Vec::new, |scratch, &section| {
                (section, encode::packets(world, &section.region(size), scratch, fast))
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
