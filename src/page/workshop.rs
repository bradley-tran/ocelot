//! A thread for the document of a page without scripts.
//!
//! A very long page takes seconds to lay out, and the user can go on reading in the meantime. The
//! thread also has a large stack, because elements can be nested thousands of times.

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use tokio::runtime::Handle;
use tokio::sync::oneshot;

use super::{CRASHED, guarded};
use crate::script::STACK;

type Job<T> = Box<dyn FnOnce(&mut T) + Send>;

/// Something that stays on a thread of its own, which does one job after the other with it. The thread
/// ends once nobody can give it jobs any more.
pub struct Workshop<T> {
    jobs: Sender<Job<T>>,
}

impl<T: 'static> Workshop<T> {
    /// Waits until the thing is made.
    pub async fn open(make: impl FnOnce() -> T + Send + 'static) -> Result<Self, String> {
        let (jobs, inbox) = mpsc::channel::<Job<T>>();
        let (sender, made) = oneshot::channel();
        // Pages ask for their pictures and stylesheets while they are laid out.
        let runtime = Handle::try_current().ok();
        let work = move || {
            let _runtime = runtime.as_ref().map(Handle::enter);
            let Ok(mut thing) = guarded(make) else { return };
            let _ = sender.send(());
            for job in inbox {
                job(&mut thing);
            }
        };
        thread::Builder::new()
            .stack_size(STACK)
            .spawn(work)
            .map_err(|error| format!("There is no room for this page: {error}"))?;
        Answer(made).await?;
        Ok(Self { jobs })
    }

    /// Has something done without waiting for it.
    pub fn tell(&self, job: impl FnOnce(&mut T) + Send + 'static) {
        let job = |thing: &mut T| {
            let _ = guarded(|| job(thing));
        };
        let _ = self.jobs.send(Box::new(job));
    }

    /// Asks for something. It is left out if nobody waits for the answer any more when its turn comes.
    pub fn ask<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut T) -> R + Send + 'static,
    ) -> Answer<R> {
        let (sender, answer) = oneshot::channel();
        self.tell(move |thing| {
            if !sender.is_closed() {
                let _ = sender.send(job(thing));
            }
        });
        Answer(answer)
    }
}

/// What comes of a job, unless that crashes.
pub struct Answer<R>(oneshot::Receiver<R>);

impl<R> Answer<R> {
    /// Does nothing else until it is there.
    pub fn wait(self) -> Result<R, String> {
        wait_for(self, None).unwrap_or_else(|| Err(CRASHED.into()))
    }
}

impl<R> Future for Answer<R> {
    type Output = Result<R, String>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context) -> Poll<Self::Output> {
        let answer = Pin::new(&mut self.0).poll(cx);
        answer.map_err(|_| CRASHED.to_owned())
    }
}

/// Wakes a thread that has nothing else to do.
struct Bell(Thread);

impl Wake for Bell {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// Does nothing else until something is there. Gives nothing if that takes longer than the limit.
pub fn wait_for<T>(work: impl Future<Output = T>, limit: Option<Duration>) -> Option<T> {
    let end = limit.map(|limit| Instant::now() + limit);
    let bell = Waker::from(Arc::new(Bell(thread::current())));
    let mut cx = Context::from_waker(&bell);
    // Tokio makes tasks that have done a lot wait for their next turn, which would never come here.
    let mut work = pin!(tokio::task::unconstrained(work));
    loop {
        if let Poll::Ready(result) = work.as_mut().poll(&mut cx) {
            return Some(result);
        }
        match end.map(|end| end.saturating_duration_since(Instant::now())) {
            None => thread::park(),
            Some(Duration::ZERO) => return None,
            Some(left) => thread::park_timeout(left),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open<T: 'static>(make: impl FnOnce() -> T + Send + 'static) -> Result<Workshop<T>, String> {
        wait_for(Workshop::open(make), None).unwrap()
    }

    #[test]
    fn jobs_are_done_one_after_the_other() {
        // It does not have to be something that other threads could use.
        let workshop = open(|| std::rc::Rc::new(vec![1])).ok().unwrap();
        let (guard, end) = mpsc::channel::<()>();
        workshop.tell(move |_| {
            let _ = end.recv();
        });
        let add = |number| {
            move |list: &mut std::rc::Rc<Vec<i32>>| std::rc::Rc::make_mut(list).push(number)
        };
        workshop.tell(add(2));
        // Nobody waits for this one.
        drop(workshop.ask(add(3)));
        let mut answer = workshop.ask(|list| list.to_vec());
        assert!(wait_for(&mut answer, Some(Duration::from_millis(5))).is_none());
        drop(guard);
        assert_eq!(answer.wait(), Ok(vec![1, 2]));
    }

    #[test]
    fn crashes_become_errors() {
        assert!(open(|| -> i32 { panic!("expected by this test") }).is_err());
        let workshop = open(|| 1).ok().unwrap();
        let answer = workshop.ask(|_| -> i32 { panic!("expected by this test") });
        assert!(answer.wait().is_err());
        workshop.tell(|_| panic!("expected by this test"));
        assert_eq!(workshop.ask(|number| *number).wait(), Ok(1));
    }
}
