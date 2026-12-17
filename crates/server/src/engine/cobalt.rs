use cobalt_format::World;
use cobalt_module::{Group, Module, ModuleInfo};

use crate::ServerConfig;

mod command;

const NAME: &str = "cobalt";
const DESCRIPTION: &str = "Add-on for the Vanilla Terraria module";

pub(super) fn module(world: &World, config: &ServerConfig) -> Group {
    let info = ModuleInfo::new(NAME)
        .version(env!("CARGO_PKG_VERSION"))
        .authors(env!("CARGO_PKG_AUTHORS").split(':').filter(|author| !author.is_empty()))
        .description(DESCRIPTION);
    Group::new(info, submodules(world, config)).with_priority(LATE)
}

pub(super) fn submodules(world: &World, config: &ServerConfig) -> Vec<Box<dyn Module>> {

}
