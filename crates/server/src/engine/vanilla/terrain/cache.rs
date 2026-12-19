use std::sync::Arc;
use std::time::Instant;

use cobalt_format::World;
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};
use tracing::{info, warn};

use super::{Atlas, Section, encode};
use crate::engine::ClientError;

pub(super) struct Cache {
    packets: Atlas<Option<Arc<[Arc<[u8]>]>>>,
}

impl Cache {
    pub(super) fn warmed(world: &World) -> Self {
        let started = Instant::now();
        let mut cache = Self { packets: Atlas::new(world.header.size, None) };
        let sections: Vec<Section> = cache.packets.sections().collect();
        if let Err(error) = cache.ensure(world, &sections) {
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

    pub(super) fn invalidate(&mut self, section: Section) {
        self.packets[section] = None;
    }

    pub(super) fn ensure(
        &mut self,
        world: &World,
        sections: &[Section],
    ) -> Result<(), ClientError> {
        let missing: Vec<Section> =
            sections.iter().copied().filter(|&section| self.packets[section].is_none()).collect();
        if missing.is_empty() {
            return Ok(());
        }

        let size = world.header.size;
        let encoded: Vec<_> = missing
            .par_iter()
            .map_init(Vec::new, |scratch, &section| {
                (section, encode::packets(world, &section.region(size), scratch, false))
            })
            .collect();

        let mut outcome = Ok(());
        for (section, packets) in encoded {
            match packets {
                Ok(packets) => {
                    let packets: Vec<Arc<[u8]>> = packets.into_iter().map(Arc::from).collect();
                    self.packets[section] = Some(Arc::from(packets));
                }
                Err(error) => outcome = outcome.and(Err(error)),
            }
        }
        outcome
    }
}
