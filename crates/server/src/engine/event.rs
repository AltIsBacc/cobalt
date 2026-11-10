use cobalt_module::GameEvent;

#[derive(Debug, Default)]
pub(crate) struct Bus {
    queue: Vec<GameEvent>,
}

impl Bus {
    pub(crate) fn emit(&mut self, event: GameEvent) {
        self.queue.push(event);
    }

    pub(crate) fn take(&mut self) -> Vec<GameEvent> {
        std::mem::take(&mut self.queue)
    }

    pub(crate) fn clear(&mut self) {
        self.queue.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}
