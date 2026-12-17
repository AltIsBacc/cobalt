use std::mem;
use std::sync::Arc;

use cobalt_protocol::{Frame, ProtocolResult, S2c};
use tracing::debug;

use crate::model::{ClientId, Event};
use crate::transport::Chunk;

#[derive(Debug)]
pub(crate) struct Outbox {
    buffers: Box<[Buffer]>,
    scratch: Vec<u8>,
    events: Vec<Event>,
}

#[derive(Debug, Default)]
struct Buffer {
    chunks: Vec<Chunk>,
    tail: Vec<u8>,
}

impl Buffer {
    fn seal(&mut self) {
        if !self.tail.is_empty() {
            self.chunks.push(Chunk::Owned(mem::take(&mut self.tail)));
        }
    }
}

impl Outbox {
    pub(crate) fn new(clients: u8) -> Self {
        Self {
            buffers: (0..clients).map(|_| Buffer::default()).collect(),
            scratch: Vec::new(),
            events: Vec::new(),
        }
    }

    pub(crate) fn send(&mut self, to: ClientId, packet: S2c<'_>) -> ProtocolResult {
        packet.write(&mut self.buffers[to.index()].tail)
    }

    pub(crate) fn relay(&mut self, to: ClientId, frames: &[u8]) {
        self.buffers[to.index()].tail.extend_from_slice(frames);
    }

    pub(crate) fn relay_shared(&mut self, to: ClientId, frames: Arc<[u8]>) {
        let buffer = &mut self.buffers[to.index()];
        buffer.seal();
        if !frames.is_empty() {
            buffer.chunks.push(Chunk::Shared(frames));
        }
    }

    pub(crate) fn relay_all(
        &mut self,
        audience: impl IntoIterator<Item = ClientId>,
        frames: &[u8],
    ) {
        for to in audience {
            self.relay(to, frames);
        }
    }

    pub(crate) fn broadcast(
        &mut self,
        audience: impl IntoIterator<Item = ClientId>,
        packet: S2c<'_>,
    ) {
        self.scratch.clear();
        match packet.write(&mut self.scratch) {
            Ok(()) => self.fan_out(audience),
            Err(error) => debug!(%error, "broadcast failed"),
        }
    }

    pub(crate) fn forward(
        &mut self,
        audience: impl IntoIterator<Item = ClientId>,
        frame: Frame<'_>,
    ) -> ProtocolResult {
        self.scratch.clear();
        frame.write(&mut self.scratch)?;
        self.fan_out(audience);
        Ok(())
    }

    pub(crate) fn emit(&mut self, event: Event) {
        self.events.push(event);
    }

    pub(crate) fn drain(
        &mut self,
        mut deliver: impl FnMut(ClientId, Vec<Chunk>),
        mut publish: impl FnMut(Event),
    ) {
        for (raw, buffer) in (0u8..).zip(self.buffers.iter_mut()) {
            buffer.seal();
            if !buffer.chunks.is_empty() {
                deliver(ClientId::new(raw), mem::take(&mut buffer.chunks));
            }
        }
        for event in self.events.drain(..) {
            publish(event);
        }
    }

    fn fan_out(&mut self, audience: impl IntoIterator<Item = ClientId>) {
        for to in audience {
            self.buffers[to.index()].tail.extend_from_slice(&self.scratch);
        }
    }
}
