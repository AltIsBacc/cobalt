use cobalt_module::{
    ClientError, ClientId, CommandEvent, Context, GameEvent, Group, Hook, Incoming, Module,
    ModuleInfo, StageKind, Verdict,
};
use cobalt_protocol::registry::FinishedConnectingToServer;
use cobalt_protocol::{C2s, Frame};
use tracing::{debug, warn};

use super::backend::Backend;
use super::event::Posted;
use super::outbox::Outbox;
use super::state::State;

const MAX_EVENT_ROUNDS: usize = 16;

pub(super) struct Modules {
    root: Group,
}

impl Modules {
    pub(super) fn new(list: Vec<Box<dyn Module>>) -> Self {
        let root = Group::new(ModuleInfo::new("cobalt"), list);
        debug!(info = %root.info(), "modules");
        Self { root }
    }

    pub(super) fn dispatch(
        &mut self,
        state: &mut State,
        out: &mut Outbox,
        id: ClientId,
        frame: Frame<'_>,
    ) -> Result<(), ClientError> {
        let Some(stage) = state.stage_kind(id) else { return Ok(()) };
        let known = C2s::is_known(frame.kind);
        if self.root.handles(stage, frame.kind) {
            let incoming = Incoming { frame, packet: C2s::decode(frame)? };
            let mut host = Backend::new(state, out);
            let cx = &mut Context::new(&mut host);
            if self.root.route(cx, id, stage, &incoming)? == Verdict::Stop {
                return Ok(());
            }
        }
        if !known {
            debug!(%id, kind = %frame.kind, "unrecognized packet");
        }
        Ok(())
    }

    pub(super) fn start(&mut self, state: &mut State, out: &mut Outbox) {
        self.root.start(&mut Context::new(&mut Backend::new(state, out)));
    }

    pub(super) fn stop(&mut self, state: &mut State, out: &mut Outbox) {
        self.root.stop(&mut Context::new(&mut Backend::new(state, out)));
    }

    pub(super) fn update(&mut self, state: &mut State, out: &mut Outbox) {
        self.root.update(&mut Context::new(&mut Backend::new(state, out)));
    }

    pub(super) fn sync(&mut self, state: &mut State, out: &mut Outbox) {
        self.root.sync(&mut Context::new(&mut Backend::new(state, out)));
    }

    pub(super) fn command(
        &mut self,
        state: &mut State,
        out: &mut Outbox,
        event: &mut CommandEvent,
    ) {
        let _ = self.root.command(&mut Context::new(&mut Backend::new(state, out)), event);
    }

    fn deliver(&mut self, state: &mut State, out: &mut Outbox, event: &GameEvent) {
        if self.root.subscribes(event.topic()) {
            let _ = self.root.event(&mut Context::new(&mut Backend::new(state, out)), event);
        }
        if let GameEvent::PlayerEntering { id } = *event {
            finish_entry(state, out, id);
        }
    }

    fn run(&mut self, state: &mut State, out: &mut Outbox, hook: Hook) {
        if !self.root.subscribes(hook.topic()) {
            return;
        }
        let mut host = Backend::new(state, out);
        let cx = &mut Context::new(&mut host);
        match hook {
            Hook::Login(mut event) => {
                let _ = self.root.login(cx, &mut event);
                if let Some(reason) = event.denial() {
                    let id = event.id();
                    if let Err(error) = cx.disconnect(id, reason) {
                        warn!(%id, %error, "could not be refused");
                    }
                }
            }
            Hook::Chat(mut event) => {
                let _ = self.root.chat(cx, &mut event);
            }
            Hook::Command(mut event) => {
                let _ = self.root.command(cx, &mut event);
            }
            _ => {}
        }
    }

    pub(super) fn settle(&mut self, state: &mut State, out: &mut Outbox) {
        for _ in 0..MAX_EVENT_ROUNDS {
            if state.bus.is_empty() {
                return;
            }
            let mut batch = state.bus.begin();
            for posted in batch.drain(..) {
                match posted {
                    Posted::Event(event) => self.deliver(state, out, &event),
                    Posted::Hook(hook) => self.run(state, out, hook),
                }
            }
            state.bus.recycle(batch);
        }
        warn!("game events kept producing events; dropping the remainder");
        state.bus.clear();
    }
}

fn finish_entry(state: &mut State, out: &mut Outbox, id: ClientId) {
    if state.stage_kind(id) != Some(StageKind::Playing) {
        return;
    }
    match out.send(id, FinishedConnectingToServer {}.into()) {
        Ok(()) => state.bus.emit(GameEvent::PlayerEntered { id }),
        Err(error) => {
            warn!(%id, %error, "could not be admitted");
            state.close(id);
        }
    }
}
