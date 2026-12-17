use std::mem;

use cobalt_module::{GameEvent, Hook};

#[derive(Debug)]
pub(crate) enum Posted {
    Event(GameEvent),
    Hook(Hook),
}

#[derive(Debug, Default)]
pub(crate) struct Bus {
    queue: Vec<Posted>,
    spare: Vec<Posted>,
}

impl Bus {
    pub(crate) fn emit(&mut self, event: GameEvent) {
        self.queue.push(Posted::Event(event));
    }

    pub(crate) fn fire(&mut self, hook: Hook) {
        self.queue.push(Posted::Hook(hook));
    }

    pub(crate) fn begin(&mut self) -> Vec<Posted> {
        mem::replace(&mut self.queue, mem::take(&mut self.spare))
    }

    pub(crate) fn recycle(&mut self, mut batch: Vec<Posted>) {
        batch.clear();
        self.spare = batch;
    }

    pub(crate) fn clear(&mut self) {
        self.queue.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}
