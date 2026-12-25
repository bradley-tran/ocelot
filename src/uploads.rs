//! Counts how much of large requests has been sent, so that the user can see that they get there.

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use blitz_traits::net::Bytes;
use http_body::{Frame, SizeHint};
use tokio::sync::Notify;

use crate::net::lock;

/// Smaller requests are gone before anyone could look.
const WORTH_SHOWING: usize = 256 << 10;

/// How many bytes of a request have been sent.
pub type Sent = Arc<AtomicU64>;

/// The large requests that have no answer yet, and the ones that were sent beside them.
#[derive(Default)]
pub struct Uploads {
    all: Mutex<Vec<Arc<Request>>>,
    started: Notify,
}

struct Request {
    size: u64,
    sent: Sent,
    is_answered: AtomicBool,
}

impl Request {
    fn sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }
}

impl Uploads {
    /// Makes the body of a request. A large one counts for as long as the second value is kept,
    /// which should be until there is an answer. Only large ones are counted in `sent`.
    pub fn body(self: &Arc<Self>, content: Bytes, sent: Sent) -> (reqwest::Body, Option<Sending>) {
        // This can be the same request on its way to another server.
        sent.store(0, Ordering::Relaxed);
        if content.len() < WORTH_SHOWING {
            return (content.into(), None);
        }
        let upload = Arc::new(Request {
            size: content.len() as u64,
            sent,
            is_answered: AtomicBool::new(false),
        });
        lock(&self.all).push(upload.clone());
        self.started.notify_one();
        let body = Counted {
            rest: content,
            upload: upload.clone(),
        };
        let sending = Sending {
            uploads: self.clone(),
            upload,
        };
        (reqwest::Body::wrap(body), Some(sending))
    }

    /// How many bytes have been sent, and how many there are. Nothing if no large request waits
    /// for an answer.
    pub fn progress(&self) -> Option<(u64, u64)> {
        let all = lock(&self.all);
        let sent = all.iter().map(|upload| upload.sent()).sum();
        let size = all.iter().map(|upload| upload.size).sum();
        (!all.is_empty()).then_some((sent, size))
    }

    /// Waits for the next large request.
    pub async fn started(&self) {
        self.started.notified().await;
    }
}

/// A large request that waits for its answer.
pub struct Sending {
    uploads: Arc<Uploads>,
    upload: Arc<Request>,
}

impl Drop for Sending {
    fn drop(&mut self) {
        self.upload.is_answered.store(true, Ordering::Relaxed);
        let is_answered = |upload: &Arc<Request>| upload.is_answered.load(Ordering::Relaxed);
        let mut all = lock(&self.uploads.all);
        if all.iter().all(is_answered) {
            all.clear();
        } else {
            // Pages often send files one after the other. What has arrived still counts then, or
            // the progress would go back each time.
            all.retain(|upload| !is_answered(upload) || upload.sent() == upload.size);
        }
    }
}

/// The body of a request, in parts that are counted when the connection takes them.
struct Counted {
    rest: Bytes,
    upload: Arc<Request>,
}

impl http_body::Body for Counted {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        const PART: usize = 16 << 10;
        if self.rest.is_empty() {
            return Poll::Ready(None);
        }
        let length = self.rest.len().min(PART);
        let part = self.rest.split_to(length);
        self.upload.sent.fetch_add(length as u64, Ordering::Relaxed);
        Poll::Ready(Some(Ok(Frame::data(part))))
    }

    fn is_end_stream(&self) -> bool {
        self.rest.is_empty()
    }

    /// Without this, servers would not learn in advance how much there is.
    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.rest.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use http_body::Body;

    use super::*;

    fn start(uploads: &Arc<Uploads>, size: usize) -> (Counted, Sending) {
        let (_, sending) = uploads.body(vec![0; size].into(), Sent::default());
        let sending = sending.unwrap();
        let body = Counted {
            rest: vec![0; size].into(),
            upload: sending.upload.clone(),
        };
        (body, sending)
    }

    /// Sends some parts, or as many as there are.
    fn send(body: &mut Counted, parts: usize) {
        let mut context = Context::from_waker(std::task::Waker::noop());
        for _ in 0..parts {
            let Poll::Ready(part) = Pin::new(&mut *body).poll_frame(&mut context) else {
                panic!("the body is not ready")
            };
            if part.is_none() {
                break;
            }
        }
    }

    #[test]
    fn only_large_requests_are_counted() {
        let uploads = Arc::new(Uploads::default());
        let (body, sending) = uploads.body(vec![1; 1000].into(), Sent::default());
        assert!(sending.is_none() && body.as_bytes().is_some());
        assert_eq!(uploads.progress(), None);
        let size = WORTH_SHOWING + 5;
        let (mut body, sending) = start(&uploads, size);
        assert_eq!(body.size_hint().exact(), Some(size as u64));
        assert_eq!(uploads.progress(), Some((0, size as u64)));
        send(&mut body, 2);
        assert_eq!(uploads.progress(), Some((32 << 10, size as u64)));
        send(&mut body, usize::MAX);
        assert!(body.is_end_stream());
        // Only an answer says that it has arrived.
        assert_eq!(uploads.progress(), Some((size as u64, size as u64)));
        drop(sending);
        assert_eq!(uploads.progress(), None);
    }

    #[test]
    fn progress_never_goes_back() {
        let uploads = Arc::new(Uploads::default());
        let size = 1 << 20;
        let (mut first, one) = start(&uploads, size);
        let (mut second, two) = start(&uploads, size);
        let (mut third, three) = start(&uploads, size);
        send(&mut first, usize::MAX);
        drop(one);
        let total = size as u64;
        assert_eq!(uploads.progress(), Some((total, 3 * total)));
        // This one was given up, so nobody waits for it.
        send(&mut second, 1);
        drop(two);
        assert_eq!(uploads.progress(), Some((total, 2 * total)));
        // The connection may go on for a moment.
        send(&mut second, 1);
        assert_eq!(uploads.progress(), Some((total, 2 * total)));
        send(&mut third, usize::MAX);
        drop(three);
        assert_eq!(uploads.progress(), None);
    }
}
