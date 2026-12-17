use std::sync::Arc;

use cobalt_format::World;
use cobalt_protocol::{Frame, S2c};

use crate::audience::Audience;
use crate::client::ClientId;
use crate::error::ClientError;
use crate::event::{Event, GameEvent};
use crate::hook::Hook;
use crate::player::Player;
use crate::routing::StageKind;

pub trait Host {
    fn tick(&self) -> u64;

    fn tick_rate(&self) -> u32;

    fn set_tick_rate(&mut self, rate: u32) -> Result<(), String>;

    fn world(&self) -> &World;

    fn world_mut(&mut self) -> &mut World;

    fn stage(&self, id: ClientId) -> Option<StageKind>;

    fn player(&self, id: ClientId) -> Option<&Player>;

    fn player_mut(&mut self, id: ClientId) -> Option<&mut Player>;

    fn next_playing(&self, after: Option<ClientId>) -> Option<(ClientId, &Player)>;

    fn send(&mut self, to: ClientId, packet: S2c<'_>) -> Result<(), ClientError>;

    fn send_with_world(
        &mut self,
        to: ClientId,
        build: &mut dyn for<'w> FnMut(&'w World) -> S2c<'w>,
    ) -> Result<(), ClientError>;

    fn broadcast(&mut self, audience: Audience, packet: S2c<'_>);

    fn broadcast_where(
        &mut self,
        packet: S2c<'_>,
        filter: &mut dyn FnMut(ClientId, &Player) -> bool,
    );

    fn forward(&mut self, audience: Audience, frame: Frame<'_>) -> Result<(), ClientError>;

    fn relay(&mut self, to: ClientId, frames: &[u8]);

    fn relay_shared(&mut self, to: ClientId, frames: Arc<[u8]>) {
        self.relay(to, &frames);
    }

    fn relay_to(&mut self, audience: Audience, frames: &[u8]);

    fn emit(&mut self, event: GameEvent);

    fn publish(&mut self, event: Event);

    fn fire(&mut self, hook: Hook);

    fn advance(&mut self, id: ClientId);

    fn disconnect(&mut self, id: ClientId, reason: &str) -> Result<(), ClientError>;
}
