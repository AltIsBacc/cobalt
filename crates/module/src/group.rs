use tracing::debug;

use crate::client::ClientId;
use crate::context::Context;
use crate::error::ClientError;
use crate::event::GameEvent;
use crate::hook::{ChatEvent, CommandEvent, LoginEvent};
use crate::info::ModuleInfo;
use crate::module::Module;
use crate::router::{Router, TopicRouter};
use crate::routing::{Handled, Incoming, StageKind, Subscription, Verdict};
use crate::topic::{Topic, Topics};

pub struct Group {
    info: ModuleInfo,
    priority: i32,
    modules: Vec<Box<dyn Module>>,
    router: Router,
    topic_router: TopicRouter,
}

impl Group {
    #[must_use]
    pub fn new(info: ModuleInfo, mut modules: Vec<Box<dyn Module>>) -> Self {
        modules.sort_by_key(|module| module.priority());
        let router = Router::build(&modules);
        let topic_router = TopicRouter::build(&modules);
        Self { info, priority: 0, modules, router, topic_router }
    }

    #[must_use]
    pub fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    #[must_use]
    pub fn handles(&self, stage: StageKind, kind: u8) -> bool {
        !self.router.route(stage, kind).is_empty()
    }

    #[must_use]
    pub fn subscribes(&self, topic: Topic) -> bool {
        !self.topic_router.route(topic).is_empty()
    }

    pub fn route(
        &mut self,
        cx: &mut Context<'_>,
        from: ClientId,
        stage: StageKind,
        incoming: &Incoming<'_>,
    ) -> Handled {
        for &index in self.router.route(stage, incoming.frame.kind) {
            if self.modules[index].packet(cx, from, incoming)? == Verdict::Stop {
                return Ok(Verdict::Stop);
            }
        }
        Ok(Verdict::Pass)
    }
}

impl Module for Group {
    fn name(&self) -> &str {
        &self.info.name
    }

    fn info(&self) -> ModuleInfo {
        self.info.clone()
    }

    fn priority(&self) -> i32 {
        self.priority
    }

    fn subscriptions(&self) -> Vec<Subscription> {
        self.modules.iter().flat_map(|module| module.subscriptions()).collect()
    }

    fn topics(&self) -> Topics {
        self.topic_router.topics()
    }

    fn packet(&mut self, cx: &mut Context<'_>, from: ClientId, incoming: &Incoming<'_>) -> Handled {
        let Some(stage) = cx.stage(from) else { return Ok(Verdict::Pass) };
        self.route(cx, from, stage, incoming)
    }

    fn event(&mut self, cx: &mut Context<'_>, event: &GameEvent) -> Result<(), ClientError> {
        for &index in self.topic_router.route(event.topic()) {
            let module = &mut self.modules[index];
            if let Err(error) = module.event(cx, event) {
                debug!(module = %module.name(), ?event, %error, "module failed");
            }
        }
        Ok(())
    }

    fn login(&mut self, cx: &mut Context<'_>, event: &mut LoginEvent) -> Result<(), ClientError> {
        for &index in self.topic_router.route(Topic::Login) {
            let module = &mut self.modules[index];
            if let Err(error) = module.login(cx, event) {
                debug!(module = %module.name(), %error, "login hook failed");
            }
            if event.is_denied() {
                break;
            }
        }
        Ok(())
    }

    fn chat(&mut self, cx: &mut Context<'_>, event: &mut ChatEvent) -> Result<(), ClientError> {
        for &index in self.topic_router.route(Topic::Chat) {
            let module = &mut self.modules[index];
            if let Err(error) = module.chat(cx, event) {
                debug!(module = %module.name(), %error, "chat hook failed");
            }
            if event.is_cancelled() {
                break;
            }
        }
        Ok(())
    }

    fn command(
        &mut self,
        cx: &mut Context<'_>,
        event: &mut CommandEvent,
    ) -> Result<(), ClientError> {
        for &index in self.topic_router.route(Topic::Command) {
            let module = &mut self.modules[index];
            if let Err(error) = module.command(cx, event) {
                debug!(module = %module.name(), %error, "command hook failed");
            }
        }
        Ok(())
    }

    fn start(&mut self, cx: &mut Context<'_>) {
        for module in &mut self.modules {
            module.start(cx);
        }
    }

    fn stop(&mut self, cx: &mut Context<'_>) {
        for module in self.modules.iter_mut().rev() {
            module.stop(cx);
        }
    }

    fn update(&mut self, cx: &mut Context<'_>) {
        for module in &mut self.modules {
            module.update(cx);
        }
    }

    fn sync(&mut self, cx: &mut Context<'_>) {
        for module in &mut self.modules {
            module.sync(cx);
        }
    }
}
