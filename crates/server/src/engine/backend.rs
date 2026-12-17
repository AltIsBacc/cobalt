use std::sync::Arc;

use cobalt_format::World;
use cobalt_module::{
    Audience, ClientError, ClientId, Event, GameEvent, Hook, Host, Player, StageKind,
};
use cobalt_protocol::registry::Disconnect;
use cobalt_protocol::{Frame, NetworkText, S2c};

use super::outbox::Outbox;
use super::state::State;
use crate::config;

pub(super) struct Backend<'a> {
    state: &'a mut State,
    out: &'a mut Outbox,
}

impl<'a> Backend<'a> {
    pub(super) fn new(state: &'a mut State, out: &'a mut Outbox) -> Self {
        Self { state, out }
    }
}

impl Host for Backend<'_> {
    fn tick(&self) -> u64 {
        self.state.ticks
    }

    fn tick_rate(&self) -> u32 {
        self.state.tick_rate
    }

    fn set_tick_rate(&mut self, rate: u32) -> Result<(), String> {
        config::validate_tick_rate(rate).map_err(|error| error.to_string())?;
        self.state.tick_rate = rate;
        Ok(())
    }

    fn world(&self) -> &World {
        &self.state.world
    }

    fn world_mut(&mut self) -> &mut World {
        &mut self.state.world
    }

    fn stage(&self, id: ClientId) -> Option<StageKind> {
        self.state.stage_kind(id)
    }

    fn player(&self, id: ClientId) -> Option<&Player> {
        self.state.player(id)
    }

    fn player_mut(&mut self, id: ClientId) -> Option<&mut Player> {
        self.state.player_mut(id)
    }

    fn next_playing(&self, after: Option<ClientId>) -> Option<(ClientId, &Player)> {
        self.state.next_playing(after)
    }

    fn send(&mut self, to: ClientId, packet: S2c<'_>) -> Result<(), ClientError> {
        Ok(self.out.send(to, packet)?)
    }

    fn send_with_world(
        &mut self,
        to: ClientId,
        build: &mut dyn for<'w> FnMut(&'w World) -> S2c<'w>,
    ) -> Result<(), ClientError> {
        Ok(self.out.send(to, build(&self.state.world))?)
    }

    fn broadcast(&mut self, audience: Audience, packet: S2c<'_>) {
        self.out.broadcast(recipients(self.state, audience), packet);
    }

    fn broadcast_where(
        &mut self,
        packet: S2c<'_>,
        filter: &mut dyn FnMut(ClientId, &Player) -> bool,
    ) {
        let recipients =
            self.state.playing().filter(|&(id, player)| filter(id, player)).map(|(id, _)| id);
        self.out.broadcast(recipients, packet);
    }

    fn forward(&mut self, audience: Audience, frame: Frame<'_>) -> Result<(), ClientError> {
        Ok(self.out.forward(recipients(self.state, audience), frame)?)
    }

    fn relay(&mut self, to: ClientId, frames: &[u8]) {
        self.out.relay(to, frames);
    }

    fn relay_shared(&mut self, to: ClientId, frames: Arc<[u8]>) {
        self.out.relay_shared(to, frames);
    }

    fn relay_to(&mut self, audience: Audience, frames: &[u8]) {
        self.out.relay_all(recipients(self.state, audience), frames);
    }

    fn emit(&mut self, event: GameEvent) {
        self.state.bus.emit(event);
    }

    fn publish(&mut self, event: Event) {
        self.out.emit(event);
    }

    fn fire(&mut self, hook: Hook) {
        self.state.bus.fire(hook);
    }

    fn advance(&mut self, id: ClientId) {
        self.state.advance(id);
    }

    fn disconnect(&mut self, id: ClientId, reason: &str) -> Result<(), ClientError> {
        self.out.send(id, Disconnect { reason: NetworkText::Literal(reason) }.into())?;
        self.state.close(id);
        Ok(())
    }
}

fn recipients(state: &State, audience: Audience) -> impl Iterator<Item = ClientId> {
    state.playing().map(|(id, _)| id).filter(move |&id| audience.includes(id))
}
