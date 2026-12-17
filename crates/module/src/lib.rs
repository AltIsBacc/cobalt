//! Module API: hooks, commands, routing and shared player types.

mod audience;
mod client;
mod command;
mod context;
mod error;
mod event;
mod group;
mod hook;
mod host;
mod info;
mod module;
mod player;
mod router;
mod routing;
mod topic;

pub use audience::Audience;
pub use brigadier_rs as brigadier;
pub use client::ClientId;
pub use command::{Action, Commands, action};
pub use context::Context;
pub use error::ClientError;
pub use event::{Event, GameEvent};
pub use group::Group;
pub use hook::{ChatEvent, CommandEvent, Hook, LoginEvent, Sender};
pub use host::Host;
pub use info::ModuleInfo;
pub use module::Module;
pub use player::{Item, Player};
pub use routing::{Handled, Incoming, StageKind, Subscription, Verdict};
pub use topic::{Topic, Topics};
