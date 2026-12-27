//! Shares the connection to the internet between the parts of a page. What the page cannot do without
//! comes first, and its pictures come a few at a time. On a slow connection, all of them would otherwise
//! arrive at the very end, or never.

use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};
use tokio::time::{sleep, timeout};

use super::lock;

/// How long to wait at most for a server that still sends other things.
pub const MOST_PATIENCE: Duration = Duration::from_secs(100);

/// When something has last happened.
pub struct Moment(Mutex<Instant>);

impl Default for Moment {
    fn default() -> Self {
        Self(Mutex::new(Instant::now()))
    }
}

impl Moment {
    fn renew(&self) {
        *lock(&self.0) = Instant::now();
    }

    fn elapsed(&self) -> Duration {
        lock(&self.0).elapsed()
    }
}

/// What all requests know of each other.
#[derive(Default)]
pub struct Line {
    /// How many requests for urgent things have no complete answer yet.
    urgent: Mutex<usize>,
    /// When one of them has started or got something.
    news: Moment,
    /// Tells when one of them is over.
    changed: Notify,
}

impl Line {
    /// Makes pictures wait until the guard is gone.
    pub fn hurry(self: &Arc<Self>) -> Urgent {
        *lock(&self.urgent) += 1;
        self.news.renew();
        Urgent(self.clone())
    }

    /// Waits until nothing urgent is on its way.
    pub async fn is_free(&self) {
        /// A page asks for all its parts at about the same time, but one after the other.
        const START: Duration = Duration::from_millis(30);
        /// If nothing has arrived for this long, the server is slow, and not the connection.
        const PAUSE: Duration = Duration::from_secs(1);
        /// Some pages never stop loading scripts.
        const LIMIT: Duration = Duration::from_secs(10);
        sleep(START).await;
        let wait = async {
            loop {
                let changed = self.changed.notified();
                if *lock(&self.urgent) == 0 {
                    break;
                }
                let Some(left) = PAUSE.checked_sub(self.news.elapsed()) else {
                    break;
                };
                let _ = timeout(left, changed).await;
            }
        };
        let _ = timeout(LIMIT, wait).await;
    }
}

/// Something urgent that is on its way.
pub struct Urgent(Arc<Line>);

impl Drop for Urgent {
    fn drop(&mut self) {
        *lock(&self.0.urgent) -= 1;
        self.0.changed.notify_waiters();
    }
}

/// The pictures that a server is sending. The more there are at the same time, the later the first one is
/// complete, and the longer a script has to wait that is found while they arrive.
pub struct Pictures {
    places: Arc<Semaphore>,
    /// How many places there are.
    count: Mutex<usize>,
}

impl Pictures {
    const FEWEST: usize = 6;
    const MOST: usize = 32;

    /// Waits until there is a place for another one.
    pub async fn place(self: Arc<Self>) -> Option<Place> {
        let permit = self.places.clone().acquire_owned().await.ok()?;
        Some(Place {
            permit: Some(permit),
            pictures: self,
            start: Instant::now(),
        })
    }
}

impl Default for Pictures {
    fn default() -> Self {
        Self {
            places: Arc::new(Semaphore::new(Self::FEWEST)),
            count: Mutex::new(Self::FEWEST),
        }
    }
}

/// A place for one picture. It is free again when this is gone.
pub struct Place {
    permit: Option<OwnedSemaphorePermit>,
    pictures: Arc<Pictures>,
    start: Instant,
}

impl Place {
    /// Starts to load the picture.
    pub fn take(mut self) -> Self {
        self.start = Instant::now();
        self
    }
}

impl Drop for Place {
    /// Makes room for more pictures if they arrive quickly, and for fewer if they do not.
    fn drop(&mut self) {
        const QUICK: Duration = Duration::from_millis(300);
        const SLOW: Duration = Duration::from_secs(1);
        let time = self.start.elapsed();
        let mut count = lock(&self.pictures.count);
        if time < QUICK && *count < Pictures::MOST {
            *count += 1;
            self.pictures.places.add_permits(1);
        } else if time > SLOW && *count > Pictures::FEWEST {
            *count -= 1;
            if let Some(permit) = self.permit.take() {
                permit.forget();
            }
        }
    }
}

/// A request that may be sent now, until its answer is complete.
pub struct Turn {
    /// When its server has last sent anything, for this request or another one.
    pub server: Arc<Moment>,
    pub urgent: Option<Urgent>,
    /// Only for pictures.
    pub _place: Option<Place>,
}

impl Turn {
    /// Waits for something from the server. Gives nothing if the server sends nothing at all for some
    /// time. If it does send other things, this one only has to wait until they are through.
    pub async fn hear<T>(&self, patience: Duration, work: impl Future<Output = T>) -> Option<T> {
        let start = Instant::now();
        let most = patience.max(MOST_PATIENCE);
        let mut work = pin!(work);
        loop {
            let waited = start.elapsed();
            let quiet = patience.checked_sub(self.server.elapsed().min(waited))?;
            let left = quiet.min(most.checked_sub(waited)?);
            if left.is_zero() {
                return None;
            }
            if let Ok(result) = timeout(left, &mut work).await {
                self.server.renew();
                if let Some(Urgent(line)) = &self.urgent {
                    line.news.renew();
                }
                return Some(result);
            }
        }
    }
}

#[cfg(test)]
mod tests;
