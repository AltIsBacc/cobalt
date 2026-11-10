use cobalt_module::Event;
use tokio::sync::broadcast;

pub type Events = broadcast::Receiver<Event>;
