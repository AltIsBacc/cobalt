use crate::client::ClientId;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GameEvent {
    PlayerEntering { id: ClientId },
    PlayerEntered { id: ClientId },
    PlayerLeft { id: ClientId },
    TileChanged { x: i32, y: i32 },
    TileBroken { by: ClientId, block: u16, x: i16, y: i16 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    ClientJoined { id: ClientId },
    ClientLoggedIn { id: ClientId },
    ClientLeft { id: ClientId },
    Stopped,
}
