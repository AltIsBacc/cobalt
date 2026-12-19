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
}

pub(crate) enum PushResult {
    Accepted,
    Full,
    Closed,
}

#[derive(Debug)]
pub(crate) enum Chunk {
    Owned(Vec<u8>),
    Shared(Arc<[u8]>),
}

impl Chunk {
    pub(crate) fn len(&self) -> usize {
        self.as_ref().len()
    }
}

impl AsRef<[u8]> for Chunk {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Owned(bytes) => bytes,
            Self::Shared(bytes) => bytes,
        }
    }
}

struct Mailbox {
    state: Mutex<State>,
    ready: Notify,
    limit_bytes: usize,
}

#[derive(Default)]
struct State {
    chunks: VecDeque<Chunk>,
    bytes: usize,
    closed: bool,
}

impl Queue {
    pub(crate) fn new(limit_bytes: usize) -> (Self, Inbox) {
        let mailbox = Arc::new(Mailbox {
            state: Mutex::new(State::default()),
            ready: Notify::new(),
            limit_bytes,
        });
        (Self { mailbox: Arc::clone(&mailbox) }, Inbox { mailbox })
    }

    pub(crate) fn push(&self, chunks: Vec<Chunk>) -> PushResult {
        let Some(added) = chunks
            .iter()
            .try_fold(0usize, |sum, chunk| sum.checked_add(chunk.len()))
        else {
            return PushResult::Full;
        };
        if added == 0 {
            return PushResult::Accepted;
        }

        let mut state = self.mailbox.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.closed {
            return PushResult::Closed;
        }
        let Some(total) = state.bytes.checked_add(added) else {
            return PushResult::Full;
        };
        if total > self.mailbox.limit_bytes {
            return PushResult::Full;
        }

        state.bytes = total;
        state.chunks.extend(chunks);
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
    pub(crate) async fn recv(&self, chunks: &mut Vec<Chunk>) -> Option<usize> {
        loop {
            let notified = self.mailbox.ready.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();

            {
                let mut state =
                    self.mailbox.state.lock().unwrap_or_else(PoisonError::into_inner);
                if !state.chunks.is_empty() {
                    let mut taken = 0usize;
                    for chunk in state.chunks.drain(..) {
                        taken = taken.saturating_add(chunk.len());
                        chunks.push(chunk);
                    }
                    return Some(taken);
                }
                if state.closed {
                    return None;
                }
            }

            notified.await;
        }
    }

    pub(crate) fn release(&self, bytes: usize) {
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
    pub(crate) outbound_limit_bytes: usize,
}

pub(crate) async fn stopped(signal: &mut watch::Receiver<bool>) {
    let _ = signal.wait_for(|&stopped| stopped).await;
}
