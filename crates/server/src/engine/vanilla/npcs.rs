use cobalt_format::World;

use crate::engine::{Module, Topics};

pub(super) struct NpcModule;

impl NpcModule {
    pub(super) fn new(_world: &World) -> Self {
        Self
    }
}

impl Module for NpcModule {
    fn name(&self) -> &'static str {
        "npcs"
    }

    fn topics(&self) -> Topics {
        Topics::NONE
    }
}
