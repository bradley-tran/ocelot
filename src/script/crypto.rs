//! Keeps the keys of `web/crypto.js`, and has things calculated for it. What takes long happens on another
//! thread, so that the page can go on in the meantime.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use rquickjs::class::{JsClass, Readable, Trace, Tracer};
use rquickjs::function::Constructor;
use rquickjs::{
    Array, Class, Ctx, Function, IntoJs, JsLifetime, Object, Result, TypedArray, Value,
};
use serde::{Deserialize, Serialize};

use super::crew::{Crew, Word};
use super::document::Text;
use super::engine::{Outbox, Shared, bytes_of, throw};
use crate::crypto::{self, Answer, Problem, Secret, Task};

/// A key. Scripts can change nearly everything that the code in `web` works with, even what lists do. So
/// what a key is made of only leaves this if they are allowed to have it.
#[derive(Serialize, Deserialize)]
struct Key {
    /// What kind of key it is, in the words of `web/crypto.js`.
    about: Vec<String>,
    is_open: bool,
    /// What it can be used for. Each bit stands for something.
    may: u32,
    parts: Vec<Vec<u8>>,
}

// SAFETY: There is nothing in it that belongs to the engine.
unsafe impl JsLifetime<'_> for Key {
    type Changed<'to> = Key;
}

impl<'js> Trace<'js> for Key {
    fn trace<'a>(&self, _: Tracer<'a, 'js>) {}
}

impl<'js> JsClass<'js> for Key {
    const NAME: &'static str = "Key";
    type Mutable = Readable;

    fn constructor(_: &Ctx<'js>) -> Result<Option<Constructor<'js>>> {
        Ok(None)
    }
}

impl Key {
    /// A text for others to keep or to pass on. It says nothing to those who do not have the secret.
    fn seal(&self, secret: &Secret) -> Option<String> {
        let content = postcard::to_stdvec(self).ok()?;
        Some(BASE64.encode(crypto::seal(secret, &content)?))
    }

    fn unseal(secret: &Secret, text: &str) -> Option<Self> {
        let content = crypto::unseal(secret, &BASE64.decode(text).ok()?)?;
        postcard::from_bytes(&content).ok()
    }
}

/// Adds what `web/crypto.js` works with.
pub fn define<'js>(ctx: &Ctx<'js>, host: &Object<'js>, shared: &Rc<Shared>) -> Result<()> {
    let it = shared.clone();
    let calculate = move |ctx: Ctx<'js>, name: Text, kind: Text, numbers, parts: Array<'js>| {
        let task = Task {
            name: name.0,
            kind: kind.0,
            numbers,
            parts: parts_of(&parts)?,
        };
        match it.calculator.ask(&it.outbox, task) {
            Ok(id) => id.into_js(&ctx),
            Err(result) => values(&ctx, result),
        }
    };
    host.set("crypto", Function::new(ctx.clone(), calculate)?)?;

    let make = |ctx: Ctx<'js>, about, is_open, may, parts: Array<'js>| {
        let parts = parts_of(&parts)?;
        let key = Key {
            about,
            is_open,
            may,
            parts,
        };
        Class::instance(ctx, key)
    };
    host.set("new_key", Function::new(ctx.clone(), make)?)?;
    let about = |key: Class<'js, Key>| key.borrow().about.clone();
    host.set("key_about", Function::new(ctx.clone(), about)?)?;
    let is_open = |key: Class<'js, Key>| key.borrow().is_open;
    host.set("is_key_open", Function::new(ctx.clone(), is_open)?)?;
    let may = |key: Class<'js, Key>| key.borrow().may;
    host.set("key_may", Function::new(ctx.clone(), may)?)?;
    let parts = |ctx: Ctx<'js>, key: Class<'js, Key>| {
        let key = key.borrow();
        if !key.is_open {
            return Err(throw(&ctx, "Scripts are not allowed to get this key"));
        }
        values(&ctx, Ok(key.parts.clone()))
    };
    host.set("key_parts", Function::new(ctx.clone(), parts)?)?;

    let it = shared.clone();
    let seal = move |ctx: Ctx<'js>, key: Class<'js, Key>| {
        let sealed = key.borrow().seal(&it.outbox.crew.facts.secret);
        sealed.ok_or_else(|| throw(&ctx, "The key cannot be written"))
    };
    host.set("seal_key", Function::new(ctx.clone(), seal)?)?;
    let it = shared.clone();
    // Gives nothing if it is not from here.
    let unseal = move |ctx: Ctx<'js>, text: Text| {
        let key = Key::unseal(&it.outbox.crew.facts.secret, &text.0);
        key.map(|key| Class::instance(ctx, key)).transpose()
    };
    host.set("unseal_key", Function::new(ctx.clone(), unseal)?)?;
    Ok(())
}

/// The bytes of buffers. A key in the list stands for its parts.
fn parts_of<'js>(list: &Array<'js>) -> Result<Vec<Vec<u8>>> {
    let mut parts = Vec::new();
    for item in list.iter::<Value<'js>>() {
        let item = item?;
        if let Ok(key) = Class::<Key>::from_value(&item) {
            parts.extend(key.borrow().parts.iter().cloned());
        } else {
            parts.push(bytes_of(&TypedArray::<u8>::from_value(item)?));
        }
    }
    Ok(parts)
}

/// The slow calculations of a thread. They come one after another.
#[derive(Default)]
pub struct Calculator {
    /// Tells the other thread what to do, if there is one.
    to: OnceCell<Option<Sender<(u32, Task)>>>,
    last: Cell<u32>,
    open: Cell<usize>,
}

impl Calculator {
    /// Whether scripts wait for a result.
    pub fn is_busy(&self) -> bool {
        self.open.get() > 0
    }

    /// Notes down that a result is here.
    pub fn count(&self) {
        self.open.set(self.open.get().saturating_sub(1));
    }

    /// Gives a number if the result comes later.
    fn ask(&self, outbox: &Outbox, task: Task) -> std::result::Result<u32, Answer> {
        if !task.is_slow() {
            return Err(task.run());
        }
        let start = || start(outbox.crew.clone(), outbox.me);
        let Some(to) = self.to.get_or_init(start) else {
            return Err(task.run());
        };
        let id = self.last.get().wrapping_add(1);
        self.last.set(id);
        to.send((id, task)).map_err(|unsent| unsent.0.1.run())?;
        self.open.set(self.open.get() + 1);
        Ok(id)
    }
}

/// Starts a thread that ends when nobody can ask it any more.
fn start(crew: Arc<Crew>, me: u32) -> Option<Sender<(u32, Task)>> {
    let (to, tasks) = channel::<(u32, Task)>();
    let work = move || {
        for (id, task) in tasks {
            crew.say(me, Word::Calculated(id, task.run()));
        }
    };
    let thread = thread::Builder::new().spawn(work);
    thread.ok().map(|_| to)
}

/// A list of results, or the name of an error and what it says on two lines.
pub fn values<'js>(ctx: &Ctx<'js>, answer: Answer) -> Result<Value<'js>> {
    let (name, text) = match answer {
        Ok(results) => {
            let list = Array::new(ctx.clone())?;
            for (index, result) in results.into_iter().enumerate() {
                // A copy counts as memory of the script, so one that keeps too much gets an error.
                list.set(index, TypedArray::<u8>::new_copy(ctx.clone(), result)?)?;
            }
            return list.into_js(ctx);
        }
        Err(Problem::Data(text)) => ("DataError", text),
        Err(Problem::Operation(text)) => ("OperationError", text),
        Err(Problem::NotSupported(text)) => ("NotSupportedError", text),
    };
    format!("{name}\n{text}").into_js(ctx)
}
