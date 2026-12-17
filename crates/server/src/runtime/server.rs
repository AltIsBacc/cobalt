use std::net::SocketAddr;
use std::thread;
use std::time::Duration;

use cobalt_format::World;
use tokio::runtime;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::task::{JoinError, JoinHandle};
use tokio::time::{self, Instant, Interval, MissedTickBehavior};
use tracing::debug;

use super::handle::{Control, ServerHandle};
use super::watchdog::{Heartbeat, Work};
use crate::config::ServerConfig;
use crate::engine::{Admission, Engine, Flow, Module, Outbox};
use crate::error::{ServerError, ServerResult};
use crate::model::{Event, Status};
use crate::transport::{Hub, Listener, PushResult, Queue, Traffic};

const CONTROL_CAPACITY: usize = 8;
const TRAFFIC_CAPACITY: usize = 1024;
const TRAFFIC_BATCH: usize = 64;
const INTERNAL_ERROR: &str = "internal server error";
const ENGINE_THREAD: &str = "cobalt-engine";
const ENGINE_PANICKED: &str = "engine thread panicked";

pub struct Server {
    engine: Engine,
    outbox: Outbox,
    queues: Box<[Option<Queue>]>,
    control: mpsc::Receiver<Control>,
    traffic: mpsc::Receiver<Traffic>,
    events: broadcast::Sender<Event>,
    shutdown: watch::Sender<bool>,
    hub: Hub,
    started: Instant,
    engine_core: Option<usize>,
    heartbeat: Heartbeat,
}

impl Server {
    pub fn try_new(world: World, config: ServerConfig) -> ServerResult<(Self, ServerHandle)> {
        Self::try_with(world, config, Vec::new())
    }

    pub fn try_with(
        world: World,
        config: ServerConfig,
        modules: Vec<Box<dyn Module>>,
    ) -> ServerResult<(Self, ServerHandle)> {
        config.validate()?;

        let (control_tx, control) = mpsc::channel(CONTROL_CAPACITY);
        let (traffic_tx, traffic) = mpsc::channel(TRAFFIC_CAPACITY);
        let (events, _) = broadcast::channel(config.event_capacity);
        let (shutdown, shutdown_signal) = watch::channel(false);

        let server = Self {
            engine: Engine::with_modules(world, &config, modules),
            outbox: Outbox::new(config.max_players),
            queues: (0..config.max_players).map(|_| None).collect(),
            control,
            traffic,
            events: events.clone(),
            shutdown,
            hub: Hub {
                traffic: traffic_tx,
                shutdown: shutdown_signal,
                handshake_timeout: config.handshake_timeout,
                outbound_capacity: config.outbound_capacity,
                outbound_limit_bytes: config.outbound_limit_bytes,
            },
            started: Instant::now(),
            engine_core: config.engine_core,
            heartbeat: Heartbeat::start(config.tick_rate),
        };

        Ok((server, ServerHandle::new(control_tx, events)))
    }

    pub fn spawn(world: World, config: ServerConfig) -> ServerResult<RunningServer> {
        Self::spawn_with(world, config, Vec::new())
    }

    pub fn spawn_with(
        world: World,
        config: ServerConfig,
        modules: Vec<Box<dyn Module>>,
    ) -> ServerResult<RunningServer> {
        let (server, handle) = Self::try_with(world, config, modules)?;
        let listener = config
            .listen
            .map(|addr| Listener::bind(addr, server.hub.clone()))
            .transpose()?;
        let task = server.spawn_thread()?;

        Ok(RunningServer { handle, task, listener })
    }

    fn spawn_thread(self) -> ServerResult<JoinHandle<()>> {
        let runtime = runtime::Builder::new_current_thread().enable_time().build()?;
        let (finished, done) = oneshot::channel();

        thread::Builder::new().name(ENGINE_THREAD.into()).spawn(move || {
            if let Some(core) = self.engine_core {
                pin_to_core(core);
            }
            runtime.block_on(self.run());
            let _ = finished.send(());
        })?;

        Ok(tokio::spawn(async move { done.await.expect(ENGINE_PANICKED) }))
    }

    pub async fn run(mut self) {
        let mut rate = self.engine.tick_rate();
        let mut ticker = interval(rate);
        let mut controlled = true;
        let heartbeat = self.heartbeat.clone();
        let mut batch = Vec::with_capacity(TRAFFIC_BATCH);

        self.engine.start(&mut self.outbox);
        self.flush();

        loop {
            tokio::select! {
                biased;
                _ = ticker.tick() => {
                    heartbeat.tick(rate);
                    let current = heartbeat.measure(Work::Tick, budget(rate), || {
                        let current = self.engine.tick(&mut self.outbox);
                        self.flush();
                        current
                    });
                    if current != rate {
                        rate = current;
                        ticker = interval(rate);
                    }
                }
                control = self.control.recv(), if controlled => match control {
                    Some(control) => self.on_control(control),
                    None => {
                        controlled = false;
                        self.close();
                    }
                },
                count = self.traffic.recv_many(&mut batch, TRAFFIC_BATCH) => {
                    if count > 0 {
                        heartbeat.measure(Work::Traffic, budget(rate), || self.on_traffic(&mut batch));
                    }
                }
            }

            if !self.engine.is_open() && self.engine.is_empty() {
                break;
            }
        }

        self.engine.stop(&mut self.outbox);
        self.flush();

        debug!(event = ?Event::Stopped, "event");
        let _ = self.events.send(Event::Stopped);
    }

    fn on_control(&mut self, control: Control) {
        match control {
            Control::Status(reply) => {
                let _ = reply.send(self.status());
            }
            Control::Command { line, reply } => {
                let _ = reply.send(self.command(&line));
            }
            Control::Shutdown(reply) => {
                let closed = self.close();
                let _ = reply.send(if closed { Ok(()) } else { Err(ServerError::Stopped) });
            }
        }
    }

    fn on_traffic(&mut self, batch: &mut Vec<Traffic>) {
        for traffic in batch.drain(..) {
            match traffic {
                Traffic::Join { queue, reply } => {
                    let _ = reply.send(self.join(queue));
                }
                Traffic::Input { id, frames } => {
                    let flow = match self.engine.receive(id, &frames, &mut self.outbox) {
                        Ok(flow) => flow,
                        Err(error) => {
                            debug!(%id, %error, "dropped");
                            Flow::Close
                        }
                    };
                    if flow == Flow::Close {
                        self.flush();
                        self.queues[id.index()] = None;
                    }
                }
                Traffic::Leave { id } => {
                    self.queues[id.index()] = None;
                    self.engine.release(id, &mut self.outbox);
                }
            }
        }
        self.flush();
    }

    fn join(&mut self, queue: Queue) -> Admission {
        match self.engine.join(&mut self.outbox) {
            Ok(Admission::Admitted(id)) => {
                self.queues[id.index()] = Some(queue);
                Admission::Admitted(id)
            }
            Ok(refused) => refused,
            Err(error) => {
                debug!(%error, "join failed");
                Admission::Refused(INTERNAL_ERROR)
            }
        }
    }

    fn flush(&mut self) {
        let Self { outbox, queues, events, .. } = self;

        outbox.drain(
            |to, bytes| {
                let slot = &mut queues[to.index()];
                let Some(queue) = slot.as_ref() else { return };
                match queue.push(bytes) {
                    PushResult::Accepted => {}
                    PushResult::Closed => {
                        debug!(%to, "dropped: outbound queue is closed");
                        *slot = None;
                    }
                    PushResult::Full => {
                        debug!(%to, "dropped: outbound byte limit exceeded");
                        *slot = None;
                    }
                }
            },
            |event| {
                debug!(?event, "event");
                let _ = events.send(event);
            },
        );
    }

    fn close(&mut self) -> bool {
        let was_open = self.engine.close();
        if was_open {
            self.queues.fill_with(|| None);
            self.shutdown.send_replace(true);
        }
        was_open
    }

    fn status(&self) -> ServerResult<Status> {
        if !self.engine.is_open() {
            return Err(ServerError::Stopped);
        }
        Ok(self.engine.status(self.started.elapsed()))
    }

    fn command(&mut self, line: &str) -> ServerResult<Vec<String>> {
        if !self.engine.is_open() {
            return Err(ServerError::Stopped);
        }
        let output = self.engine.command(line, &mut self.outbox);
        self.flush();
        Ok(output)
    }
}

fn pin_to_core(core: usize) {
    if !core_affinity::set_for_current(core_affinity::CoreId { id: core }) {
        debug!(core_id = core, "could not pin the engine thread");
    }
}

fn budget(rate: u32) -> Duration {
    Duration::from_secs(1) / rate
}

fn interval(rate: u32) -> Interval {
    let mut ticker = time::interval(budget(rate));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    ticker
}

pub struct RunningServer {
    handle: ServerHandle,
    task: JoinHandle<()>,
    listener: Option<Listener>,
}

impl RunningServer {
    #[must_use]
    pub const fn handle(&self) -> &ServerHandle {
        &self.handle
    }

    #[must_use]
    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.listener.as_ref().map(Listener::local_addr)
    }

    pub async fn join(self) -> Result<(), JoinError> {
        let Self { handle, task, listener } = self;
        drop(handle);
        let result = task.await;
        if let Some(listener) = listener {
            listener.stop().await;
        }
        result
    }

    pub async fn shutdown(self) -> Result<(), JoinError> {
        let Self { handle, task, listener } = self;
        let _ = handle.shutdown().await;
        if let Some(listener) = listener {
            listener.stop().await;
        }
        task.await
    }
}

#[cfg(test)]
mod tests {
    use cobalt_format::world::header::{Difficulty, Size};

    use super::*;
    use crate::error::ServerError;

    fn world() -> World {
        World::try_new("test", Size::try_new(4, 4).unwrap(), Difficulty::Normal).unwrap()
    }

    fn config(max_players: u8) -> ServerConfig {
        ServerConfig { max_players, ..ServerConfig::default() }
    }

    #[tokio::test]
    async fn ticks_follow_the_configured_rate() {
        let config = ServerConfig { tick_rate: 20, ..ServerConfig::default() };
        let running = Server::spawn(world(), config).unwrap();

        time::sleep(Duration::from_secs(1)).await;
        let status = running.handle().status().await.unwrap();

        assert!((19..=22).contains(&status.ticks), "ticks: {}", status.ticks);
        assert!(status.uptime >= Duration::from_secs(1));
        running.shutdown().await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn tick_rate_can_change_while_running() {
        let running = Server::spawn(world(), config(1)).unwrap();
        let handle = running.handle().clone();

        let invalid = ["invalid configuration: tick_rate must be between 1 and 1000"];
        assert_eq!(handle.command("tick 0").await.unwrap(), invalid);
        assert_eq!(
            handle.command(format!("tick {}", ServerConfig::MAX_TICK_RATE + 1)).await.unwrap(),
            invalid
        );
        assert_eq!(handle.status().await.unwrap().tick_rate, 60);

        handle.command("tick 10").await.unwrap();
        assert_eq!(handle.status().await.unwrap().tick_rate, 10);
        running.shutdown().await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn handles_fail_after_shutdown() {
        let running = Server::spawn(world(), config(1)).unwrap();
        let handle = running.handle().clone();
        running.shutdown().await.unwrap();

        assert!(matches!(handle.command("tick 30").await, Err(ServerError::Stopped)));
        assert!(matches!(handle.status().await, Err(ServerError::Stopped)));
    }

    #[tokio::test(start_paused = true)]
    async fn stops_when_every_handle_is_dropped() {
        let running = Server::spawn(world(), config(1)).unwrap();
        running.join().await.unwrap();
    }

    #[test]
    fn rejects_invalid_configs() {
        for config in [
            ServerConfig { tick_rate: 0, ..ServerConfig::default() },
            ServerConfig { max_players: 0, ..ServerConfig::default() },
            ServerConfig { outbound_capacity: 0, ..ServerConfig::default() },
            ServerConfig { event_capacity: 0, ..ServerConfig::default() },
            ServerConfig { handshake_timeout: Duration::ZERO, ..ServerConfig::default() },
        ] {
            assert!(matches!(Server::try_new(world(), config), Err(ServerError::InvalidConfig(_))));
        }
    }
}
