use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::{Notify, mpsc, oneshot, watch};

use crate::engine::Admission;
use crate::model::ClientId;

pub(crate) struct Queue {
    mailbox: Arc<Mailbox>,
}

pub(crate) struct Inbox {
    mailbox: Arc<Mailbox>,
    capacity: usize,
}

pub(crate) enum PushResult {
    Accepted,
    Full,
    Closed,
}

struct Mailbox {
    state: Mutex<State>,
    ready: Notify,
    limit_bytes: usize,
}

#[derive(Default)]
struct State {
    chunks: VecDeque<Vec<u8>>,
    bytes: usize,
    closed: bool,
}

impl Queue {
    pub(crate) fn new(limit_bytes: usize, capacity: usize) -> (Self, Inbox) {
        let mailbox = Arc::new(Mailbox {
            state: Mutex::new(State::default()),
            ready: Notify::new(),
            limit_bytes,
        });
        (
            Self { mailbox: Arc::clone(&mailbox) },
            Inbox { mailbox, capacity: capacity.max(1) },
        )
    }

    pub(crate) fn push(&self, bytes: Vec<u8>) -> PushResult {
        if bytes.is_empty() {
            return PushResult::Accepted;
        }

        let mut state = self.mailbox.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.closed {
            return PushResult::Closed;
        }
        let Some(total) = state.bytes.checked_add(bytes.len()) else {
            return PushResult::Full;
        };
        if total > self.mailbox.limit_bytes {
            return PushResult::Full;
        }

        state.bytes = total;
        state.chunks.push_back(bytes);
        drop(state);
        self.mailbox.ready.notify_one();
        PushResult::Accepted
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        let mut state = self.mailbox.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.closed {
            return;
        }
        state.closed = true;
        drop(state);
        self.mailbox.ready.notify_one();
    }
}

impl Inbox {
    pub(crate) async fn recv(&self, chunks: &mut Vec<Vec<u8>>) -> bool {
        loop {
            let notified = self.mailbox.ready.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();

            {
                let mut state =
                    self.mailbox.state.lock().unwrap_or_else(PoisonError::into_inner);
                if !state.chunks.is_empty() {
                    let count = state.chunks.len().min(self.capacity);
                    chunks.extend(state.chunks.drain(..count));
                    return true;
                }
                if state.closed {
                    return false;
                }
            }

            notified.await;
        }
    }

    pub(crate) fn finish(&self, bytes: usize) {
        let mut state = self.mailbox.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.bytes = state.bytes.saturating_sub(bytes);
    }
}

pub(crate) enum Traffic {
    Join { queue: Queue, reply: oneshot::Sender<Admission> },
    Input { id: ClientId, frames: Vec<u8> },
    Leave { id: ClientId },
}

#[derive(Clone)]
pub(crate) struct Hub {
    pub(crate) traffic: mpsc::Sender<Traffic>,
    pub(crate) shutdown: watch::Receiver<bool>,
    pub(crate) handshake_timeout: Duration,
    pub(crate) outbound_capacity: usize,
    pub(crate) outbound_limit_bytes: usize,
}

pub(crate) async fn stopped(signal: &mut watch::Receiver<bool>) {
    let _ = signal.wait_for(|&stopped| stopped).await;
}
