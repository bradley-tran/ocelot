//! Runs a script in the background for a page or for another worker.

use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use encoding_rs::UTF_8;
use rquickjs::{Ctx, Function, Object, Result};
use url::Url;

use super::crew::{Job, Parcel, Word};
use super::document::Text;
use super::engine::{Blank, Engine, Inbox, Limits, Outbox, Shared, host_steps, nothing};

/// The part of the web's interfaces that does not need a page.
const WEB: &str = concat!(
    "(host) => { 'use strict';\n",
    include_str!("web/base.js"),
    include_str!("web/events.js"),
    include_str!("web/canvas.js"),
    include_str!("web/network.js"),
    include_str!("web/tools.js"),
    include_str!("web/crypto.js"),
    include_str!("web/programs.js"),
    include_str!("web/workers.js"),
    include_str!("web/database.js"),
    include_str!("web/looks.js"),
    include_str!("web/dates.js"),
    include_str!("web/numbers.js"),
    include_str!("web/language.js"),
    include_str!("web/worker.js"),
    "\n}"
);

pub const STACK: usize = 16 << 20;
const LIMITS: Limits = Limits {
    memory: 512 << 20,
    stack: STACK / 2,
};
/// Whatever happens after this time does not count as part of what a worker is doing now.
const SOON: Duration = Duration::from_millis(50);

/// Does the job until someone ends the worker.
pub fn run(outbox: Outbox, inbox: Inbox, job: &Job) {
    // The job itself is the first thing that the worker has been told.
    inbox.count();
    let (crew, me) = (outbox.crew.clone(), outbox.me);
    let fail = |problem| crew.say_to_boss(me, Word::Failed(me, problem));
    let base = match Url::parse(&job.base) {
        Ok(base) => base,
        Err(error) => return fail(error.to_string()),
    };
    // Scripts can take as long as they want, because nobody has to wait for them.
    let shared = Rc::new(Shared::new(base, UTF_8, None, outbox, inbox));
    let engine = Blank::new(WEB, &LIMITS).and_then(|blank| {
        Engine::new(blank, shared.clone(), |ctx, host| {
            define(ctx, host, &shared, job)
        })
    });
    match engine {
        Ok(engine) => work(&engine, &shared),
        Err(error) => fail(error),
    }
    shared.cancel_all();
}

fn work(engine: &Engine, shared: &Shared) {
    engine.call::<_, ()>("start", nothing);
    let is_finishing = || shared.outbox.is_finishing.load(Ordering::Relaxed);
    while !shared.outbox.is_over() && !is_finishing() {
        shared.outbox.rest_if_hidden();
        let patience = engine.next_timer().unwrap_or(Duration::MAX);
        shared.rest(shared.is_waiting() || patience < SOON);
        match shared.inbox.next(patience) {
            Ok(news) => {
                engine.hear(news);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if engine.next_timer().is_some_and(|wait| wait.is_zero()) {
            engine.call::<_, ()>("run_timer", nothing);
        }
        shared.tell_taken();
    }
    if is_finishing() {
        let me = shared.outbox.me;
        shared.outbox.crew.say_to_boss(me, Word::Over(me));
    }
}

/// What the web's interfaces need only in workers.
fn define<'js>(ctx: &Ctx<'js>, host: &Object<'js>, shared: &Rc<Shared>, job: &Job) -> Result<()> {
    host.set("url", &job.url)?;
    host.set("base", &job.base)?;
    host.set("name", &job.name)?;
    host.set("is_module", job.is_module)?;
    host.set("code", job.code.as_deref())?;
    host_steps! { ctx, host, shared;
        tell_boss = |it, parcel: Parcel| {
            let me = it.outbox.me;
            it.outbox.crew.say_to_boss(me, Word::Worker(me, parcel));
        };
        tell_problem = |it, problem: Text| {
            let me = it.outbox.me;
            it.outbox.crew.say_to_boss(me, Word::Problem(me, problem.0));
        };
        tell_failure = |it, problem: Text| {
            let me = it.outbox.me;
            it.outbox.crew.say_to_boss(me, Word::Failed(me, problem.0));
        };
        finish = |it| it.outbox.is_finishing.store(true, Ordering::Relaxed);
    }
    Ok(())
}
