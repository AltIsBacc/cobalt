use crate::client::ClientId;
use crate::topic::Topic;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GameEvent {
    PlayerEntering { id: ClientId },
    PlayerEntered { id: ClientId },
    PlayerLeft { id: ClientId },
    TileChanged { x: i32, y: i32 },
    TileBroken { by: ClientId, block: u16, x: i16, y: i16 },
}

impl GameEvent {
    #[must_use]
    pub const fn topic(&self) -> Topic {
        match self {
            Self::PlayerEntering { .. } => Topic::PlayerEntering,
            Self::PlayerEntered { .. } => Topic::PlayerEntered,
            Self::PlayerLeft { .. } => Topic::PlayerLeft,
            Self::TileChanged { .. } => Topic::TileChanged,
            Self::TileBroken { .. } => Topic::TileBroken,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    ClientJoined { id: ClientId },
    ClientLoggedIn { id: ClientId },
    ClientLeft { id: ClientId },
    Stopped,
}
