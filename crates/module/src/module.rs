use crate::client::ClientId;
use crate::context::Context;
use crate::error::ClientError;
use crate::event::GameEvent;
use crate::hook::{ChatEvent, CommandEvent, LoginEvent};
use crate::info::ModuleInfo;
use crate::routing::{Handled, Incoming, Subscription, Verdict};
use crate::topic::Topics;

pub trait Module: Send {
    fn name(&self) -> &str;

    fn info(&self) -> ModuleInfo {
        ModuleInfo::new(self.name())
    }

    fn priority(&self) -> i32 {
        0
    }

    fn subscriptions(&self) -> Vec<Subscription> {
        Vec::new()
    }

    fn topics(&self) -> Topics {
        Topics::ALL
    }

    fn packet(
        &mut self,
        _cx: &mut Context<'_>,
        _from: ClientId,
        _incoming: &Incoming<'_>,
    ) -> Handled {
        Ok(Verdict::Pass)
    }

    fn event(&mut self, _cx: &mut Context<'_>, _event: &GameEvent) -> Result<(), ClientError> {
        Ok(())
    }

    fn login(&mut self, _cx: &mut Context<'_>, _event: &mut LoginEvent) -> Result<(), ClientError> {
        Ok(())
    }

    fn chat(&mut self, _cx: &mut Context<'_>, _event: &mut ChatEvent) -> Result<(), ClientError> {
        Ok(())
    }

    fn command(
        &mut self,
        _cx: &mut Context<'_>,
        _event: &mut CommandEvent,
    ) -> Result<(), ClientError> {
        Ok(())
    }

    fn start(&mut self, _cx: &mut Context<'_>) {}

    fn stop(&mut self, _cx: &mut Context<'_>) {}

    fn update(&mut self, _cx: &mut Context<'_>) {}

    fn sync(&mut self, _cx: &mut Context<'_>) {}
}
