//! The body of a request on its way from the connection to the handler.

use std::collections::VecDeque;
use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

use rattle_httpcore::Bytes;
use rattle_httpcore::body::{Body, Frame, SizeHint};

/// Why a body ends early. The words are hyper's.
#[derive(Clone, Copy, Debug)]
pub(super) enum BodyError {
    Read,
    Incomplete,
}

impl fmt::Display for BodyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BodyError::Read => "error reading a body from connection",
            BodyError::Incomplete => "connection closed before message completed",
        })
    }
}

impl std::error::Error for BodyError {}

type Item = Result<Frame<Bytes>, BodyError>;

#[derive(Default)]
struct Shared {
    /// The handler asked for data, or it doesn't have to. Until then nothing is read.
    is_wanted: bool,
    /// The handler dropped the body.
    is_dropped: bool,
    /// Nothing comes after `items`.
    is_ended: bool,
    /// At most one frame, and an error after it.
    items: VecDeque<Item>,
    reader: Option<Waker>,
    connection: Option<Waker>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    match shared.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn wake(waker: Option<Waker>) {
    if let Some(waker) = waker {
        waker.wake();
    }
}

/// The connection's end. Dropping it without `finish` is an error for the reader.
pub(super) struct BodySender {
    shared: Arc<Mutex<Shared>>,
}

/// The handler's end.
pub(super) struct Incoming {
    shared: Arc<Mutex<Shared>>,
    /// What is left of the announced length.
    left: Option<u64>,
}

/// If `waits` is set, the client sends the body only once the handler asks for it.
pub(super) fn channel(length: Option<u64>, waits: bool) -> (BodySender, Incoming) {
    let shared: Shared = Shared {
        is_wanted: !waits,
        ..Shared::default()
    };
    let shared: Arc<Mutex<Shared>> = Arc::new(Mutex::new(shared));
    (
        BodySender {
            shared: Arc::clone(&shared),
        },
        Incoming {
            shared,
            left: length,
        },
    )
}

impl BodySender {
    /// Waits until the handler wants another frame. Gives false if it dropped the body.
    pub(super) fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<bool> {
        let mut shared = lock(&self.shared);
        if shared.is_dropped {
            return Poll::Ready(false);
        }
        // Needed even if it is ready, to notice when the body is dropped.
        shared.connection = Some(cx.waker().clone());
        if shared.is_wanted && shared.items.is_empty() {
            return Poll::Ready(true);
        }
        Poll::Pending
    }

    /// Gives false if the handler dropped the body.
    pub(super) fn send(&mut self, frame: Frame<Bytes>) -> bool {
        let mut shared = lock(&self.shared);
        if shared.is_dropped {
            return false;
        }
        shared.items.push_back(Ok(frame));
        let reader = shared.reader.take();
        drop(shared);
        wake(reader);
        true
    }

    fn end(&self, error: Option<BodyError>) {
        let mut shared = lock(&self.shared);
        if shared.is_ended {
            return;
        }
        if let Some(error) = error {
            shared.items.push_back(Err(error));
        }
        shared.is_ended = true;
        let reader = shared.reader.take();
        drop(shared);
        wake(reader);
    }

    pub(super) fn finish(self) {
        self.end(None);
    }

    pub(super) fn fail(self) {
        self.end(Some(BodyError::Read));
    }
}

impl Drop for BodySender {
    fn drop(&mut self) {
        self.end(Some(BodyError::Incomplete));
    }
}

impl Body for Incoming {
    type Data = Bytes;
    type Error = BodyError;

    fn poll_frame(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Item>> {
        let this = self.get_mut();
        let mut shared = lock(&this.shared);
        let item = shared.items.pop_front();
        let was_wanted = std::mem::replace(&mut shared.is_wanted, true);
        let connection = if !was_wanted || item.is_some() {
            shared.connection.take()
        } else {
            None
        };
        let is_ended = shared.is_ended;
        if item.is_none() && !is_ended {
            shared.reader = Some(cx.waker().clone());
        }
        drop(shared);
        wake(connection);
        if let (Some(Ok(frame)), Some(left)) = (&item, &mut this.left)
            && let Some(data) = frame.data_ref()
        {
            *left = left.saturating_sub(data.len() as u64);
        }
        match item {
            Some(item) => Poll::Ready(Some(item)),
            None if is_ended => Poll::Ready(None),
            None => Poll::Pending,
        }
    }

    fn is_end_stream(&self) -> bool {
        self.left == Some(0)
    }

    fn size_hint(&self) -> SizeHint {
        match self.left {
            Some(left) => SizeHint::with_exact(left),
            None => SizeHint::new(),
        }
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        let mut shared = lock(&self.shared);
        shared.is_dropped = true;
        shared.items.clear();
        let connection = shared.connection.take();
        drop(shared);
        wake(connection);
    }
}
