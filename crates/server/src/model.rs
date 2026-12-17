//! Shared public types: client ids, events, players and status.

mod event;
mod status;

pub use cobalt_module::{ClientId, Event, Item, Player};
pub use event::Events;
pub use status::Status;
