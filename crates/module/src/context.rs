use std::sync::Arc;

use cobalt_format::World;
use cobalt_protocol::{Frame, S2c};

use crate::audience::Audience;
use crate::client::ClientId;
use crate::error::ClientError;
use crate::event::{Event, GameEvent};
use crate::hook::Hook;
use crate::host::Host;
use crate::player::Player;
use crate::routing::StageKind;

pub struct Context<'a> {
    host: &'a mut dyn Host,
}

impl<'a> Context<'a> {
    pub fn new(host: &'a mut dyn Host) -> Self {
        Self { host }
    }

    #[must_use]
    pub fn tick(&self) -> u64 {
        self.host.tick()
    }

    #[must_use]
    pub fn tick_rate(&self) -> u32 {
        self.host.tick_rate()
    }

    pub fn set_tick_rate(&mut self, rate: u32) -> Result<(), String> {
        self.host.set_tick_rate(rate)
    }

    #[must_use]
    pub fn world(&self) -> &World {
        self.host.world()
    }

    pub fn world_mut(&mut self) -> &mut World {
        self.host.world_mut()
    }

    #[must_use]
    pub fn stage(&self, id: ClientId) -> Option<StageKind> {
        self.host.stage(id)
    }

    #[must_use]
    pub fn player(&self, id: ClientId) -> Option<&Player> {
        self.host.player(id)
    }

    pub fn player_mut(&mut self, id: ClientId) -> Option<&mut Player> {
        self.host.player_mut(id)
    }

    pub fn players(&self) -> impl Iterator<Item = (ClientId, &Player)> {
        let host: &dyn Host = &*self.host;
        let mut cursor = None;
        std::iter::from_fn(move || {
            let (id, player) = host.next_playing(cursor)?;
            cursor = Some(id);
            Some((id, player))
        })
    }

    pub fn send(&mut self, to: ClientId, packet: S2c<'_>) -> Result<(), ClientError> {
        self.host.send(to, packet)
    }

    pub fn send_with_world(
        &mut self,
        to: ClientId,
        build: impl for<'w> FnOnce(&'w World) -> S2c<'w>,
    ) -> Result<(), ClientError> {
        let mut build = Some(build);
        self.host.send_with_world(to, &mut |world| {
            (build.take().expect("the builder is invoked at most once"))(world)
        })
    }

    pub fn broadcast_where(
        &mut self,
        packet: S2c<'_>,
        mut filter: impl FnMut(ClientId, &Player) -> bool,
    ) {
        self.host.broadcast_where(packet, &mut filter);
    }

    pub fn relay(&mut self, to: ClientId, frames: &[u8]) {
        self.host.relay(to, frames);
    }

    pub fn relay_shared(&mut self, to: ClientId, frames: Arc<[u8]>) {
        self.host.relay_shared(to, frames);
    }

    pub fn broadcast(&mut self, audience: Audience, packet: S2c<'_>) {
        self.host.broadcast(audience, packet);
    }

    pub fn forward(&mut self, audience: Audience, frame: Frame<'_>) -> Result<(), ClientError> {
        self.host.forward(audience, frame)
    }

    pub fn relay_to(&mut self, audience: Audience, frames: &[u8]) {
        self.host.relay_to(audience, frames);
    }

    pub fn emit(&mut self, event: GameEvent) {
        self.host.emit(event);
    }

    pub fn advance(&mut self, id: ClientId) {
        self.host.advance(id);
    }

    pub fn publish(&mut self, event: Event) {
        self.host.publish(event);
    }

    pub fn fire(&mut self, hook: impl Into<Hook>) {
        self.host.fire(hook.into());
    }

    pub fn disconnect(&mut self, id: ClientId, reason: &str) -> Result<(), ClientError> {
        self.host.disconnect(id, reason)
    }
}
