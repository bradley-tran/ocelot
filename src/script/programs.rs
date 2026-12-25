//! Runs WebAssembly for scripts. `web/programs.js` turns this into what the web offers.
//!
//! WebAssembly modules are called programs here. An instance of one lives in a [`Machine`], together
//! with everything that it shares with others: memories, tables, variables and functions. All of
//! these are things with a number. Scripts and programs run in the same thread and can call each other
//! to any depth.
//!
//! Each machine has a room, which is an object of `web/programs.js` with everything in it that belongs
//! to scripts. The machine only knows its room as long as scripts can reach it, because JavaScript
//! could not tell that nobody needs either of them any more if they held on to each other.

use std::cell::{Cell, OnceCell, RefCell, UnsafeCell};
use std::collections::HashMap;
use std::fmt;
use std::ptr::{self, NonNull};
use std::rc::Rc;

use rquickjs::class::{JsClass, Readable, Trace, Tracer};
use rquickjs::convert::Coerced;
use rquickjs::function::{Constructor, Rest, This};
use rquickjs::{
    Array, ArrayBuffer, BigInt, CaughtError, Class, Ctx, Error, Exception, Function, IntoJs,
    JsLifetime, Object, Persistent, Result, TypedArray, Value, qjs,
};
use wasmi::errors::{ErrorKind, HostError, InstantiationError, LimiterError, MemoryError};
use wasmi::{
    AsContextMut, Caller, Config, Engine, Extern, ExternRef, ExternType, F32, F64, Func, FuncType,
    Global, ImportType, Instance, Memory, MemoryType, Module, Mutability, Nullable, Ref, RefType,
    ResourceLimiter, ResumableCall, StoreContextMut, Table, TableType, TrapCode, Val, ValType,
};
use wasmparser::{ExternalKind, Parser, Payload, TypeRef};

use super::document::Text;
use super::engine::{Shared, throw};

/// How much memory the programs of a thread can use together.
const MOST_MEMORY: usize = 1 << 30;
/// How many steps programs make before they look whether they have to stop. This takes a few
/// hundredths of a second.
const STEPS: u64 = 20_000_000;
/// How many steps a program can take to get started, because it cannot be stopped then.
const FIRST_STEPS: u64 = 10_000_000_000;
/// How many entries a table can have.
const MOST_ENTRIES: usize = 10_000_000;
/// How many values of scripts a machine keeps before it looks which ones it still needs.
const MANY_VALUES: usize = 5_000;

/// What the programs of a thread share.
#[derive(Default)]
pub struct Programs {
    engine: OnceCell<Engine>,
    /// How much memory they use.
    used: Rc<Cell<usize>>,
    /// The buffers that show the memory of a program, by where the engine has them.
    lent: RefCell<HashMap<usize, u64>>,
    count: Cell<u64>,
}

impl Programs {
    fn engine(&self) -> &Engine {
        self.engine.get_or_init(|| {
            let mut config = Config::default();
            config
                .consume_fuel(true)
                // About as deep as in other browsers.
                .set_max_recursion_depth(20_000)
                .set_max_stack_height(8 << 20);
            Engine::new(&config)
        })
    }
}

/// A program that is ready to be started.
struct Program {
    module: Module,
    outline: Outline,
}

/// How the parts of a program are arranged in its code. wasmi has an order of its own.
#[derive(Default)]
struct Outline {
    /// Where the imports are in wasmi's order.
    imports: Vec<usize>,
    /// The names of the exports, and their numbers among the things of the same kind.
    exports: Vec<(String, u32)>,
    /// Whether the program can keep values of scripts where nobody else can find them.
    hides_values: bool,
}

// SAFETY: There is nothing in it that belongs to the engine.
unsafe impl JsLifetime<'_> for Program {
    type Changed<'to> = Program;
}

impl<'js> Trace<'js> for Program {
    fn trace<'a>(&self, _: Tracer<'a, 'js>) {}
}

impl<'js> JsClass<'js> for Program {
    const NAME: &'static str = "Program";
    type Mutable = Readable;

    fn constructor(_: &Ctx<'js>) -> Result<Option<Constructor<'js>>> {
        Ok(None)
    }
}

/// What scripts have of a machine. Its room holds on to it.
struct Handle<'js> {
    machine: Rc<Machine>,
    /// A `WeakRef` with the room. The machine only borrows it: values that belong to something that
    /// the engine cannot look into would stay around for ever.
    room: Object<'js>,
}

impl Drop for Handle<'_> {
    fn drop(&mut self) {
        self.machine.room.set(None);
    }
}

// SAFETY: It only has values of the engine, and all of them have this lifetime.
unsafe impl<'js> JsLifetime<'js> for Handle<'js> {
    type Changed<'to> = Handle<'to>;
}

impl<'js> Trace<'js> for Handle<'js> {
    fn trace<'a>(&self, tracer: Tracer<'a, 'js>) {
        self.room.trace(tracer);
    }
}

impl<'js> JsClass<'js> for Handle<'js> {
    const NAME: &'static str = "Machine";
    type Mutable = Readable;

    fn constructor(_: &Ctx<'js>) -> Result<Option<Constructor<'js>>> {
        Ok(None)
    }
}

struct Machine {
    store: UnsafeCell<wasmi::Store<Inside>>,
    /// The innermost call from a program to a script, if there is one. Until it is over, this is the
    /// only way to the store.
    caller: Cell<*mut Caller<'static, Inside>>,
    ctx: NonNull<qjs::JSContext>,
    shared: Rc<Shared>,
    things: RefCell<Vec<Extern>>,
    numbers: RefCell<HashMap<(u8, u64), u32>>,
    /// The buffers that show memories to scripts, by the number of the memory.
    views: RefCell<HashMap<u32, View>>,
    /// What the [`Handle`] has, as long as there is one.
    room: Cell<Option<qjs::JSValue>>,
    /// The room itself, as long as scripts have called something here that is not over yet.
    open_room: RefCell<Option<Persistent<Object<'static>>>>,
    depth: Cell<usize>,
    /// What a script threw while a program was waiting for it.
    thrown: RefCell<Option<Persistent<Value<'static>>>>,
    values: RefCell<Values>,
}

/// Values of scripts that programs hold. The values themselves are in the room.
#[derive(Default)]
struct Values {
    refs: Vec<ExternRef>,
    /// Places that can be used again.
    free: Vec<u32>,
    /// Where objects are, by where the engine has them.
    known: HashMap<usize, u32>,
    /// How many there have to be before it is worth looking for those that nobody needs.
    many: usize,
    are_hidden: bool,
}

/// What the store carries along for the functions that it calls.
struct Inside {
    machine: *const Machine,
    quota: Quota,
}

/// Counts how much memory the programs of a thread use.
struct Quota {
    used: Rc<Cell<usize>>,
    mine: usize,
    last: usize,
}

impl Drop for Quota {
    fn drop(&mut self) {
        self.used.set(self.used.get() - self.mine);
    }
}

impl ResourceLimiter for Quota {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        _: Option<usize>,
    ) -> std::result::Result<bool, LimiterError> {
        let more = desired.saturating_sub(current);
        if more > MOST_MEMORY - self.used.get().min(MOST_MEMORY) {
            return Ok(false);
        }
        self.used.set(self.used.get() + more);
        self.mine += more;
        self.last = more;
        Ok(true)
    }

    fn memory_grow_failed(&mut self, _: &MemoryError) -> std::result::Result<(), LimiterError> {
        // This is also told if it was not allowed in the first place.
        let last = std::mem::take(&mut self.last);
        self.used.set(self.used.get() - last);
        self.mine -= last;
        Ok(())
    }

    fn table_growing(
        &mut self,
        _: usize,
        desired: usize,
        _: Option<usize>,
    ) -> std::result::Result<bool, LimiterError> {
        Ok(desired <= MOST_ENTRIES)
    }

    fn instances(&self) -> usize {
        10_000
    }

    fn tables(&self) -> usize {
        10_000
    }

    fn memories(&self) -> usize {
        10_000
    }
}

/// A buffer that shows the memory of a program.
struct View {
    id: u64,
    /// Does not count as a use of the buffer. It goes away together with it.
    buffer: qjs::JSValue,
    start: *mut u8,
    size: usize,
}

/// What a buffer has to keep, so that the memory stays where it is.
struct Lent {
    machine: Rc<Machine>,
    number: u32,
    id: u64,
    start: *mut u8,
    size: usize,
}

// SAFETY: The memory belongs to the machine, which cannot go away before this. If it moves, `settle`
// takes it away from the buffer before any script can look at it.
unsafe impl rquickjs::ArrayBufferSource for Lent {
    fn as_ptr(&self) -> *mut u8 {
        self.start
    }

    fn len(&self) -> usize {
        self.size
    }
}

impl Drop for Lent {
    fn drop(&mut self) {
        let programs = &self.machine.shared.programs;
        programs.lent.borrow_mut().retain(|_, id| *id != self.id);
        let mut views = self.machine.views.borrow_mut();
        if views
            .get(&self.number)
            .is_some_and(|view| view.id == self.id)
        {
            views.remove(&self.number);
        }
    }
}

/// Goes through a program to the script that called it. The machine keeps what was thrown.
#[derive(Debug)]
struct Thrown;

impl fmt::Display for Thrown {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a script threw something")
    }
}

impl HostError for Thrown {}

impl Machine {
    /// Does something with the store. Nothing in there may run a script, except through a program.
    fn with<R>(&self, work: impl FnOnce(StoreContextMut<Inside>) -> R) -> R {
        let caller = self.caller.get();
        // SAFETY: Everything happens in one thread. While a program waits for a script, nobody uses
        // the store except through its caller, which stays in place until the script is done. While no
        // program waits, the store is free: whoever uses it gets here, and lets go of it before
        // scripts can run.
        unsafe {
            if caller.is_null() {
                work((*self.store.get()).as_context_mut())
            } else {
                work((*caller).as_context_mut())
            }
        }
    }

    /// The number of a thing, which is always the same for the same thing.
    fn number(&self, thing: Extern) -> u32 {
        let key = match thing {
            Extern::Func(func) => (0, key_of(func)),
            Extern::Memory(memory) => (1, key_of(memory)),
            Extern::Table(table) => (2, key_of(table)),
            Extern::Global(global) => (3, key_of(global)),
        };
        *self.numbers.borrow_mut().entry(key).or_insert_with(|| {
            let mut things = self.things.borrow_mut();
            things.push(thing);
            things.len() as u32 - 1
        })
    }

    fn thing(&self, ctx: &Ctx, number: u32) -> Result<Extern> {
        let thing = self.things.borrow().get(number as usize).copied();
        thing.ok_or_else(|| throw(ctx, "There is no such thing"))
    }

    fn func(&self, ctx: &Ctx, number: u32) -> Result<Func> {
        let thing = self.thing(ctx, number)?.into_func();
        thing.ok_or_else(|| throw(ctx, "This is not a function"))
    }

    fn memory(&self, ctx: &Ctx, number: u32) -> Result<Memory> {
        let thing = self.thing(ctx, number)?.into_memory();
        thing.ok_or_else(|| throw(ctx, "This is not a memory"))
    }

    fn table(&self, ctx: &Ctx, number: u32) -> Result<Table> {
        let thing = self.thing(ctx, number)?.into_table();
        thing.ok_or_else(|| throw(ctx, "This is not a table"))
    }

    fn global(&self, ctx: &Ctx, number: u32) -> Result<Global> {
        let thing = self.thing(ctx, number)?.into_global();
        thing.ok_or_else(|| throw(ctx, "This is not a variable"))
    }

    fn room<'js>(&self, ctx: &Ctx<'js>) -> Result<Object<'js>> {
        if let Some(room) = &*self.open_room.borrow() {
            return room.clone().restore(ctx);
        }
        let room = self.room.get();
        let room = room.ok_or_else(|| throw(ctx, "This program is gone"))?;
        // SAFETY: The handle still has it. The new value counts as one more use.
        let room = unsafe {
            let room = qjs::JS_DupValue(ctx.as_raw().as_ptr(), room);
            Object::from_value(Value::from_raw(ctx.clone(), room))?
        };
        let deref: Function = room.get("deref")?;
        let room: Object = deref.call((This(room),))?;
        if self.depth.get() > 0 {
            let room = Persistent::save(ctx, room.clone());
            self.open_room.replace(Some(room));
        }
        Ok(room)
    }

    /// Takes the memory that has moved or grown away from the buffers that showed it. This has to
    /// happen before scripts run again.
    fn settle(&self, ctx: &Ctx) {
        let moved = |(number, view): (&u32, &View)| {
            let thing = self.things.borrow()[*number as usize];
            let memory = thing.into_memory()?;
            let now = self.with(|store| (memory.data_ptr(&store), memory.data_size(&store)));
            (now != (view.start, view.size)).then_some(view.buffer)
        };
        let moved: Vec<_> = self.views.borrow().iter().filter_map(moved).collect();
        for buffer in moved {
            // SAFETY: The buffer is still there, or it would have removed itself from the list. This
            // drops its `Lent`, which does that now.
            unsafe { qjs::JS_DetachArrayBuffer(ctx.as_raw().as_ptr(), buffer) };
        }
    }

    /// The buffer that shows a memory to scripts.
    fn buffer<'js>(self: &Rc<Self>, ctx: &Ctx<'js>, number: u32) -> Result<Value<'js>> {
        let memory = self.memory(ctx, number)?;
        if let Some(view) = self.views.borrow().get(&number) {
            // SAFETY: as in `settle`. The new value counts as one more use.
            return Ok(unsafe {
                let buffer = qjs::JS_DupValue(ctx.as_raw().as_ptr(), view.buffer);
                Value::from_raw(ctx.clone(), buffer)
            });
        }
        let (start, size) = self.with(|store| (memory.data_ptr(&store), memory.data_size(&store)));
        let programs = &self.shared.programs;
        let id = programs.count.get() + 1;
        programs.count.set(id);
        let lent = Lent {
            machine: self.clone(),
            number,
            id,
            start,
            size,
        };
        let buffer = ArrayBuffer::from_source(ctx.clone(), lent)?.into_value();
        let view = View {
            id,
            buffer: buffer.as_raw(),
            start,
            size,
        };
        self.views.borrow_mut().insert(number, view);
        programs.lent.borrow_mut().insert(place_of(&buffer), id);
        Ok(buffer)
    }

    /// Lets a script call a function.
    fn call<'js>(
        &self,
        ctx: &Ctx<'js>,
        func: Func,
        kind: &FuncType,
        args: &[Value<'js>],
    ) -> Result<Value<'js>> {
        self.depth.set(self.depth.get() + 1);
        let result = (|| {
            let mut inputs = Vec::with_capacity(kind.params().len());
            for (at, kind) in kind.params().iter().enumerate() {
                let arg = args.get(at).cloned();
                let arg = arg.unwrap_or_else(|| Value::new_undefined(ctx.clone()));
                inputs.push(self.to_program(ctx, arg, *kind)?);
            }
            let mut outputs = vec![Val::I32(0); kind.results().len()];
            self.run(ctx, func, &inputs, &mut outputs)?;
            match &outputs[..] {
                [] => Ok(Value::new_undefined(ctx.clone())),
                [output] => self.to_script(ctx, output),
                outputs => {
                    let list = Array::new(ctx.clone())?;
                    for (at, output) in outputs.iter().enumerate() {
                        list.set(at, self.to_script(ctx, output)?)?;
                    }
                    Ok(list.into_value())
                }
            }
        })();
        let depth = self.depth.get() - 1;
        self.depth.set(depth);
        if depth == 0 {
            let is_much = result.is_ok() && {
                let values = self.values.borrow();
                values.known_or_not() > values.many
            };
            let swept = if is_much { self.sweep(ctx) } else { Ok(()) };
            self.open_room.take();
            swept?;
        }
        result
    }

    fn run(&self, ctx: &Ctx, func: Func, inputs: &[Val], outputs: &mut [Val]) -> Result<()> {
        let mut state = self.with(|store| func.call_resumable(store, inputs, outputs));
        loop {
            self.settle(ctx);
            let problem = match state {
                Ok(ResumableCall::Finished) => return Ok(()),
                Ok(ResumableCall::OutOfFuel(rest)) => {
                    if self.shared.has_to_stop() {
                        return Err(interrupt(ctx));
                    }
                    let steps = STEPS.max(rest.required_fuel());
                    state = self.with(|mut store| {
                        store.set_fuel(steps)?;
                        rest.resume(store, outputs)
                    });
                    continue;
                }
                Ok(ResumableCall::HostTrap(trap)) => trap.into_host_error(),
                Err(error) => error,
            };
            return Err(self.explain(ctx, &problem));
        }
    }

    /// Throws what went wrong in a program.
    fn explain(&self, ctx: &Ctx, problem: &wasmi::Error) -> Error {
        if problem.downcast_ref::<Thrown>().is_some()
            && let Some(thrown) = self.thrown.take()
        {
            return match thrown.restore(ctx) {
                Ok(thrown) => ctx.throw(thrown),
                Err(error) => error,
            };
        }
        let (kind, text) = match (problem.as_trap_code(), problem.kind()) {
            (Some(TrapCode::StackOverflow), _) => ("range", "Maximum call stack size exceeded"),
            // Some scripts look for these texts, which are those of Chrome.
            (Some(code), _) => ("run", trap_text(code)),
            (None, ErrorKind::Instantiation(InstantiationError::FailedToInstantiateMemory(_))) => {
                ("range", "There is not enough memory")
            }
            (None, ErrorKind::Instantiation(_) | ErrorKind::Linker(_) | ErrorKind::Memory(_)) => {
                ("link", "")
            }
            _ => ("run", ""),
        };
        let text = if text.is_empty() {
            problem.to_string()
        } else {
            text.to_owned()
        };
        fail(ctx, &self.shared, kind, &text)
    }

    /// Lets a program call a function of a script.
    fn ask<'js>(
        &self,
        ctx: &Ctx<'js>,
        number: usize,
        inputs: &[Val],
        outputs: &mut [Val],
    ) -> Result<()> {
        self.settle(ctx);
        let imports: Array = self.room(ctx)?.get("imports")?;
        let function: Function = imports.get(number)?;
        let mut args = rquickjs::function::Args::new(ctx.clone(), inputs.len());
        for input in inputs {
            args.push_arg(self.to_script(ctx, input)?)?;
        }
        let result: Value = function.call_arg(args)?;
        match outputs {
            [] => {}
            [output] => *output = self.to_program(ctx, result, output.ty())?,
            outputs => {
                let list = to_list(ctx, result)?;
                if list.len() != outputs.len() {
                    return Err(throw(ctx, "The function gave the wrong number of values"));
                }
                for (output, value) in outputs.iter_mut().zip(list) {
                    *output = self.to_program(ctx, value, output.ty())?;
                }
            }
        }
        Ok(())
    }

    fn to_program<'js>(&self, ctx: &Ctx<'js>, value: Value<'js>, kind: ValType) -> Result<Val> {
        Ok(match kind {
            ValType::I32 => Val::I32(match value.as_int() {
                Some(value) => value,
                None => value.get::<Coerced<i32>>()?.0,
            }),
            ValType::I64 => {
                let mut result = 0;
                // SAFETY: both pointers are valid.
                let state = unsafe {
                    qjs::JS_ToBigInt64(ctx.as_raw().as_ptr(), &raw mut result, value.as_raw())
                };
                if state < 0 {
                    return Err(Error::Exception);
                }
                Val::I64(result)
            }
            ValType::F32 => Val::F32(F32::from(value.get::<Coerced<f64>>()?.0 as f32)),
            ValType::F64 => Val::F64(F64::from(value.get::<Coerced<f64>>()?.0)),
            ValType::V128 => return Err(throw(ctx, "Scripts cannot use this kind of value")),
            ValType::FuncRef => Val::FuncRef(self.to_func(ctx, value)?),
            ValType::ExternRef => Val::ExternRef(self.keep(ctx, value)?),
        })
    }

    fn to_script<'js>(&self, ctx: &Ctx<'js>, value: &Val) -> Result<Value<'js>> {
        match value {
            Val::I32(value) => value.into_js(ctx),
            Val::I64(value) => BigInt::from_i64(ctx.clone(), *value)?.into_js(ctx),
            Val::F32(value) => f64::from(value.to_float()).into_js(ctx),
            Val::F64(value) => value.to_float().into_js(ctx),
            Val::V128(_) => Err(throw(ctx, "Scripts cannot use this kind of value")),
            Val::FuncRef(Nullable::Null) | Val::ExternRef(Nullable::Null) => {
                Ok(Value::new_null(ctx.clone()))
            }
            Val::FuncRef(Nullable::Val(func)) => {
                let (room, number) = (self.room(ctx)?, self.number(Extern::Func(*func)));
                let function_of: Function = room.get("functionOf")?;
                function_of.call((This(room), number))
            }
            Val::ExternRef(Nullable::Val(kept)) => {
                let at = self.with(|store| kept.data(&store).downcast_ref::<u32>().copied());
                let values: Array = self.room(ctx)?.get("values")?;
                values.get(at.unwrap_or(u32::MAX) as usize)
            }
        }
    }

    /// The function of a program that a script has given.
    fn to_func<'js>(&self, ctx: &Ctx<'js>, value: Value<'js>) -> Result<Nullable<Func>> {
        if value.is_null() {
            return Ok(Nullable::Null);
        }
        let room = self.room(ctx)?;
        let number_of: Function = room.get("numberOf")?;
        let number = number_of.call((This(room), value))?;
        self.func(ctx, number).map(Nullable::Val)
    }

    /// Lets programs hold a value of a script.
    fn keep<'js>(&self, ctx: &Ctx<'js>, value: Value<'js>) -> Result<Nullable<ExternRef>> {
        if value.is_null() {
            return Ok(Nullable::Null);
        }
        // Objects cannot go away as long as they are in the room, so nothing else can be there.
        let place = value.is_object().then(|| place_of(&value));
        let mut values = self.values.borrow_mut();
        if let Some(at) = place.and_then(|place| values.known.get(&place)) {
            return Ok(Nullable::Val(values.refs[*at as usize]));
        }
        let at = values.free.pop().unwrap_or_else(|| {
            let at = values.refs.len() as u32;
            values
                .refs
                .push(self.with(|store| ExternRef::new(store, at)));
            at
        });
        if let Some(place) = place {
            values.known.insert(place, at);
        }
        let kept = values.refs[at as usize];
        drop(values);
        let list: Array = self.room(ctx)?.get("values")?;
        list.set(at as usize, value)?;
        Ok(Nullable::Val(kept))
    }

    /// Lets go of the values that no program holds any more. No program may be running, because then
    /// they are only in tables and variables.
    fn sweep(&self, ctx: &Ctx) -> Result<()> {
        let mut values = self.values.borrow_mut();
        let mut is_used = vec![false; values.refs.len()];
        let mut find = |kept: Nullable<ExternRef>| {
            let Nullable::Val(kept) = kept else { return };
            let at = self.with(|store| kept.data(&store).downcast_ref::<u32>().copied());
            if let Some(is_used) = at.and_then(|at| is_used.get_mut(at as usize)) {
                *is_used = true;
            }
        };
        for thing in &*self.things.borrow() {
            match thing {
                Extern::Table(table) => {
                    let size = self.with(|store| table.size(&store));
                    for at in 0..size {
                        match self.with(|store| table.get(&store, at)) {
                            Some(Ref::Extern(kept)) => find(kept),
                            _ => break,
                        }
                    }
                }
                Extern::Global(global) => {
                    if let Val::ExternRef(kept) = self.with(|store| global.get(&store)) {
                        find(kept);
                    }
                }
                _ => {}
            }
        }
        for at in &values.free {
            is_used[*at as usize] = true;
        }
        let list: Array = self.room(ctx)?.get("values")?;
        for at in (0..is_used.len()).filter(|at| !is_used[*at]) {
            list.set(at, Value::new_undefined(ctx.clone()))?;
            values.free.push(at as u32);
        }
        let free: Vec<_> = std::mem::take(&mut values.free);
        values.known.retain(|_, at| is_used[*at as usize]);
        values.free = free;
        let count = values.refs.len() - values.free.len();
        values.many = MANY_VALUES.max(count * 2);
        Ok(())
    }

    /// Makes a function of a script something that programs can call.
    fn link<'js>(&self, ctx: &Ctx<'js>, function: Value<'js>, kind: FuncType) -> Result<Func> {
        let imports: Array = self.room(ctx)?.get("imports")?;
        let number = imports.len();
        imports.set(number, function)?;
        let work = move |mut caller: Caller<Inside>, inputs: &[Val], outputs: &mut [Val]| {
            // SAFETY: The machine owns the store that is running this. The context belongs to the
            // engine that started the program.
            let (machine, ctx) = unsafe {
                let machine = &*caller.data().machine;
                (machine, Ctx::from_raw(machine.ctx))
            };
            let before = machine.caller.replace((&raw mut caller).cast());
            let result = machine.ask(&ctx, number, inputs, outputs);
            machine.caller.set(before);
            result.map_err(|error| {
                let thrown = match CaughtError::from_error(&ctx, error) {
                    CaughtError::Exception(error) => error.into_value(),
                    CaughtError::Value(value) => value,
                    CaughtError::Error(error) => {
                        throw(&ctx, &error.to_string());
                        ctx.catch()
                    }
                };
                machine.thrown.replace(Some(Persistent::save(&ctx, thrown)));
                wasmi::Error::host(Thrown)
            })
        };
        Ok(self.with(|store| Func::new(store, kind, work)))
    }

    /// Starts a program with what scripts give it, and says what it offers.
    fn start<'js>(
        &self,
        ctx: &Ctx<'js>,
        program: &Program,
        given: &Array<'js>,
    ) -> Result<Vec<Array<'js>>> {
        let mut imports = Vec::with_capacity(given.len());
        let outline = &program.outline;
        for (at, import) in program.module.imports().enumerate() {
            let at = outline.imports.iter().position(|other| *other == at);
            let value: Value = given.get(at.unwrap_or(usize::MAX))?;
            imports.push(match (value.as_int(), import.ty()) {
                (Some(number), _) => self.thing(ctx, number as u32)?,
                (None, ExternType::Func(kind)) => self.link(ctx, value, kind.clone())?.into(),
                (None, ExternType::Global(kind)) => {
                    let value: Value = value.get::<Array>()?.get(0)?;
                    if value.is_big_int() != (kind.content() == ValType::I64) {
                        let text = format!("{}: this has the wrong type", import.name());
                        return Err(fail(ctx, &self.shared, "link", &text));
                    }
                    let value = self.to_program(ctx, value, kind.content())?;
                    self.with(|store| Global::new(store, value, Mutability::Const))
                        .into()
                }
                _ => return Err(throw(ctx, "Something is missing")),
            });
        }
        self.values.borrow_mut().are_hidden |= outline.hides_values;
        let instance = self.with(|mut store| {
            store.set_fuel(FIRST_STEPS)?;
            let instance = Instance::new(&mut store, &program.module, &imports);
            store.set_fuel(STEPS)?;
            instance
        });
        self.settle(ctx);
        let instance = instance.map_err(|error| self.explain(ctx, &error))?;
        let exports = outline.exports.iter().map(|(name, at)| {
            let thing = self.with(|store| instance.get_export(&store, name));
            let thing = thing.ok_or_else(|| throw(ctx, "Something is missing"))?;
            let line = Array::new(ctx.clone())?;
            line.set(0, name)?;
            line.set(1, kind_name(&self.with(|store| thing.ty(&store))))?;
            line.set(2, self.number(thing))?;
            line.set(3, *at)?;
            Ok(line)
        });
        exports.collect()
    }
}

impl Values {
    /// How many places are in use, or none if it cannot be known which ones are.
    fn known_or_not(&self) -> usize {
        if self.are_hidden {
            return 0;
        }
        self.refs.len() - self.free.len()
    }
}

/// Tells things of the same kind in the same store apart.
fn key_of<T: Copy>(thing: T) -> u64 {
    const { assert!(size_of::<T>() == size_of::<u64>()) };
    // SAFETY: These are two numbers: that of the store, and that of the thing in there.
    unsafe { std::mem::transmute_copy(&thing) }
}

/// Where the engine has an object.
fn place_of(value: &Value) -> usize {
    // SAFETY: only asked for objects.
    unsafe { qjs::JS_VALUE_GET_PTR(value.as_raw()) as usize }
}

fn trap_text(code: TrapCode) -> &'static str {
    match code {
        TrapCode::UnreachableCodeReached => "unreachable",
        TrapCode::MemoryOutOfBounds => "memory access out of bounds",
        TrapCode::TableOutOfBounds => "table index is out of bounds",
        TrapCode::IndirectCallToNull | TrapCode::BadSignature => {
            "null function or function signature mismatch"
        }
        TrapCode::IntegerDivisionByZero => "divide by zero",
        TrapCode::IntegerOverflow => "divide result unrepresentable",
        TrapCode::BadConversionToInteger => "float unrepresentable in integer range",
        TrapCode::OutOfFuel => "the program took too long to start",
        _ => "out of memory",
    }
}

fn kind_name(kind: &ExternType) -> &'static str {
    match kind {
        ExternType::Func(_) => "function",
        ExternType::Memory(_) => "memory",
        ExternType::Table(_) => "table",
        ExternType::Global(_) => "global",
    }
}

fn value_kind(ctx: &Ctx, name: &str) -> Result<ValType> {
    Ok(match name {
        "i32" => ValType::I32,
        "i64" => ValType::I64,
        "f32" => ValType::F32,
        "f64" => ValType::F64,
        "v128" => ValType::V128,
        "anyfunc" | "funcref" => ValType::FuncRef,
        "externref" => ValType::ExternRef,
        _ => {
            return Err(throw(
                ctx,
                &format!("There are no values of the kind {name}"),
            ));
        }
    })
}

/// Throws one of the errors that only WebAssembly has.
fn fail(ctx: &Ctx, shared: &Shared, kind: &str, text: &str) -> Error {
    let problem = shared.web_function(ctx, "problem").ok_or(Error::Unknown);
    match problem.and_then(|problem| problem.call((kind, text))) {
        Ok(error) => ctx.throw(error),
        Err(error) => error,
    }
}

/// Stops the scripts that are waiting for a program. They cannot prevent it.
fn interrupt(ctx: &Ctx) -> Error {
    match Exception::from_message(ctx.clone(), "interrupted") {
        Ok(error) => {
            let error = error.into_value();
            // SAFETY: both belong together.
            unsafe { qjs::JS_SetUncatchableError(ctx.as_raw().as_ptr(), error.as_raw()) };
            ctx.throw(error)
        }
        Err(error) => error,
    }
}

/// Everything in something that scripts can go through.
fn to_list<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> Result<Vec<Value<'js>>> {
    let array: Object = ctx.globals().get("Array")?;
    let from: Function = array.get("from")?;
    from.call((This(array), value))
}

/// Finds out what wasmi does not tell about a program.
fn outline(code: &[u8], module: &Module) -> Option<Outline> {
    let mut wanted: Vec<_> = module.imports().map(Some).collect();
    let mut outline = Outline::default();
    // Which tables and variables there are, and whether they can hold values of scripts.
    let (mut tables, mut globals) = (Vec::new(), Vec::new());
    let mut shown = Vec::new();
    for payload in Parser::new(0).parse_all(code) {
        match payload.ok()? {
            Payload::ImportSection(imports) => {
                for import in imports {
                    let import = import.ok()?;
                    let kind = match import.ty {
                        TypeRef::Table(_) => "table",
                        TypeRef::Global(_) => "global",
                        TypeRef::Memory(_) => "memory",
                        _ => "function",
                    };
                    match kind {
                        "table" => tables.push(false),
                        "global" => globals.push(false),
                        _ => {}
                    }
                    let is_this = |other: &Option<ImportType>| {
                        other.as_ref().is_some_and(|other| {
                            (other.module(), other.name(), kind_name(other.ty()))
                                == (import.module, import.name, kind)
                        })
                    };
                    let at = wanted.iter().position(is_this)?;
                    wanted[at] = None;
                    outline.imports.push(at);
                }
            }
            Payload::TableSection(section) => {
                for table in section {
                    tables.push(table.ok()?.ty.element_type.is_extern_ref());
                }
            }
            Payload::GlobalSection(section) => {
                for global in section {
                    let kind = global.ok()?.ty.content_type;
                    let holds_values =
                        matches!(kind, wasmparser::ValType::Ref(kind) if kind.is_extern_ref());
                    globals.push(holds_values);
                }
            }
            Payload::ExportSection(section) => {
                for export in section {
                    let export = export.ok()?;
                    shown.push((export.kind, export.index as usize));
                    outline.exports.push((export.name.to_owned(), export.index));
                }
            }
            _ => {}
        }
    }
    let hides = |kind, all: &[bool]| {
        let mut all = all.iter().enumerate();
        all.any(|(at, holds_values)| *holds_values && !shown.contains(&(kind, at)))
    };
    outline.hides_values =
        hides(ExternalKind::Table, &tables) || hides(ExternalKind::Global, &globals);
    Some(outline)
}

/// What `web/programs.js` needs.
pub fn define<'js>(ctx: &Ctx<'js>, host: &Object<'js>, shared: &Rc<Shared>) -> Result<()> {
    /// The same as `host_steps!`, but with the engine and with results that can fail.
    macro_rules! steps {
        ($($name:ident = |$ctx:ident $(, $arg:ident: $kind:ty)*| -> $result:ty $body:block)*) => {
            $({
                let step = |$ctx: Ctx<'js>, $($arg: $kind),*| -> Result<$result> { $body };
                host.set(stringify!($name), Function::new(ctx.clone(), step)?)?;
            })*
        };
    }

    let it = shared.clone();
    // Gives what is wrong with the code if it is not a program.
    let compile = move |ctx: Ctx<'js>, code: TypedArray<'js, u8>| -> Result<Value<'js>> {
        let code = super::engine::bytes_of(&code);
        match Module::new(it.programs.engine(), &code) {
            Ok(module) => {
                let outline = outline(&code, &module);
                let outline = outline.ok_or_else(|| throw(&ctx, "The program cannot be read"))?;
                Class::instance(ctx.clone(), Program { module, outline })?.into_js(&ctx)
            }
            Err(error) => error.to_string().into_js(&ctx),
        }
    };
    host.set("compile", Function::new(ctx.clone(), compile)?)?;

    let it = shared.clone();
    let machine = move |ctx: Ctx<'js>, room: Object<'js>| -> Result<Class<'js, Handle<'js>>> {
        let programs = &it.programs;
        if programs.used.get() > MOST_MEMORY / 2 {
            // JavaScript does not know how much memory it would get back.
            ctx.run_gc();
        }
        let quota = Quota {
            used: programs.used.clone(),
            mine: 0,
            last: 0,
        };
        let inside = Inside {
            machine: ptr::null(),
            quota,
        };
        let mut store = wasmi::Store::new(programs.engine(), inside);
        store.limiter(|inside| &mut inside.quota);
        store.set_fuel(STEPS).map_err(|_| Error::Unknown)?;
        let mut machine = Rc::new(Machine {
            store: UnsafeCell::new(store),
            caller: Cell::new(ptr::null_mut()),
            ctx: ctx.as_raw(),
            shared: it.clone(),
            things: RefCell::default(),
            numbers: RefCell::default(),
            views: RefCell::default(),
            room: Cell::new(Some(room.as_raw())),
            open_room: RefCell::default(),
            depth: Cell::new(0),
            thrown: RefCell::default(),
            values: RefCell::default(),
        });
        let place = Rc::as_ptr(&machine);
        if let Some(machine) = Rc::get_mut(&mut machine) {
            machine.store.get_mut().data_mut().machine = place;
            machine.values.get_mut().many = MANY_VALUES;
        }
        Class::instance(ctx, Handle { machine, room })
    };
    host.set("machine", Function::new(ctx.clone(), machine)?)?;

    let it = shared.clone();
    // Whether a buffer shows the memory of a program. These cannot be given away.
    let is_lent = move |value: Value<'js>| {
        let lent = it.programs.lent.borrow();
        !lent.is_empty() && value.is_object() && lent.contains_key(&place_of(&value))
    };
    host.set("is_lent", Function::new(ctx.clone(), is_lent)?)?;

    steps! {
        program_imports = |ctx, program: Class<'js, Program>| -> Vec<Vec<String>> {
            let _ = ctx;
            let program = program.borrow();
            let imports: Vec<_> = program.module.imports().collect();
            let imports = program.outline.imports.iter().map(|at| &imports[*at]);
            Ok(imports
                .map(|import| {
                    let kind = kind_name(import.ty());
                    vec![import.module().into(), import.name().into(), kind.into()]
                })
                .collect())
        }
        program_exports = |ctx, program: Class<'js, Program>| -> Vec<Vec<String>> {
            let _ = ctx;
            let program = program.borrow();
            let exports = program.outline.exports.iter().filter_map(|(name, _)| {
                let kind = program.module.get_export(name)?;
                Some(vec![name.clone(), kind_name(&kind).into()])
            });
            Ok(exports.collect())
        }
        program_sections = |ctx, program: Class<'js, Program>, name: Text| -> Vec<ArrayBuffer<'js>> {
            let program = program.borrow();
            let sections = program.module.custom_sections();
            let sections = sections.filter(|section| section.name() == name.0);
            sections.map(|section| ArrayBuffer::new_copy(ctx.clone(), section.data())).collect()
        }
        program_start = |ctx, machine: Class<'js, Handle<'js>>, program: Class<'js, Program>, given: Array<'js>| -> Vec<Array<'js>> {
            let machine = machine.borrow().machine.clone();
            machine.start(&ctx, &program.borrow(), &given)
        }
        program_function = |ctx, machine: Class<'js, Handle<'js>>, number: u32, name: u32| -> Function<'js> {
            let machine = machine.borrow().machine.clone();
            let func = machine.func(&ctx, number)?;
            let kind = machine.with(|store| func.ty(&store));
            let count = kind.params().len();
            let call = move |ctx: Ctx<'js>, args: Rest<Value<'js>>| machine.call(&ctx, func, &kind, &args.0);
            Function::new(ctx, call)?.with_name(name.to_string())?.with_length(count)
        }
        // Lets a machine use a function that belongs to another one.
        program_adopt = |ctx, machine: Class<'js, Handle<'js>>, function: Value<'js>, other: Class<'js, Handle<'js>>, number: u32| -> u32 {
            let (machine, other) = (machine.borrow().machine.clone(), other.borrow().machine.clone());
            let func = other.func(&ctx, number)?;
            let kind = other.with(|store| func.ty(&store));
            let func = machine.link(&ctx, function, kind)?;
            Ok(machine.number(func.into()))
        }
        memory_new = |ctx, machine: Class<'js, Handle<'js>>, least: u32, most: Option<u32>| -> u32 {
            let machine = machine.borrow().machine.clone();
            let memory = machine.with(|store| Memory::new(store, MemoryType::new(least, most)));
            let memory = memory.map_err(|_| Exception::throw_range(&ctx, "There is not enough memory"))?;
            Ok(machine.number(memory.into()))
        }
        memory_buffer = |ctx, machine: Class<'js, Handle<'js>>, number: u32| -> Value<'js> {
            let machine = machine.borrow().machine.clone();
            machine.buffer(&ctx, number)
        }
        memory_grow = |ctx, machine: Class<'js, Handle<'js>>, number: u32, more: u32| -> f64 {
            let machine = machine.borrow().machine.clone();
            let memory = machine.memory(&ctx, number)?;
            let before = machine.with(|store| memory.grow(store, more.into()));
            machine.settle(&ctx);
            let before = before.map_err(|_| Exception::throw_range(&ctx, "The memory cannot grow this much"))?;
            Ok(before as f64)
        }
        table_new = |ctx, machine: Class<'js, Handle<'js>>, kind: Text, least: u32, most: Option<u32>, value: Value<'js>| -> u32 {
            let machine = machine.borrow().machine.clone();
            let (kind, value) = machine.entry(&ctx, value_kind(&ctx, &kind.0)?, value)?;
            let table = machine.with(|store| Table::new(store, TableType::new(kind, least, most), value));
            let table = table.map_err(|_| Exception::throw_range(&ctx, "The table is too large"))?;
            Ok(machine.number(table.into()))
        }
        table_size = |ctx, machine: Class<'js, Handle<'js>>, number: u32| -> f64 {
            let machine = machine.borrow().machine.clone();
            let table = machine.table(&ctx, number)?;
            Ok(machine.with(|store| table.size(&store)) as f64)
        }
        table_get = |ctx, machine: Class<'js, Handle<'js>>, number: u32, at: u32| -> Value<'js> {
            let machine = machine.borrow().machine.clone();
            let table = machine.table(&ctx, number)?;
            let entry = machine.with(|store| table.get(&store, at.into()));
            let entry = entry.ok_or_else(|| Exception::throw_range(&ctx, "The table has no such entry"))?;
            machine.to_script(&ctx, &entry.into())
        }
        table_set = |ctx, machine: Class<'js, Handle<'js>>, number: u32, at: u32, value: Value<'js>, is_given: bool| -> () {
            let machine = machine.borrow().machine.clone();
            let table = machine.table(&ctx, number)?;
            let kind = machine.with(|store| table.ty(&store).element());
            if kind == RefType::Func && is_given && value.is_undefined() {
                return Err(throw(&ctx, "This is not a function of a WebAssembly program"));
            }
            let (_, value) = machine.entry(&ctx, kind.into(), value)?;
            let result = machine.with(|store| table.set(store, at.into(), value));
            result.map_err(|_| Exception::throw_range(&ctx, "The table has no such entry"))
        }
        table_grow = |ctx, machine: Class<'js, Handle<'js>>, number: u32, more: u32, value: Value<'js>| -> f64 {
            let machine = machine.borrow().machine.clone();
            let table = machine.table(&ctx, number)?;
            let kind = machine.with(|store| table.ty(&store).element());
            let (_, value) = machine.entry(&ctx, kind.into(), value)?;
            let before = machine.with(|store| table.grow(store, more.into(), value));
            let before = before.map_err(|_| Exception::throw_range(&ctx, "The table cannot grow this much"))?;
            Ok(before as f64)
        }
        global_new = |ctx, machine: Class<'js, Handle<'js>>, kind: Text, can_change: bool, value: Value<'js>| -> u32 {
            let machine = machine.borrow().machine.clone();
            let kind = value_kind(&ctx, &kind.0)?;
            if kind == ValType::V128 {
                return Err(throw(&ctx, "Scripts cannot use this kind of value"));
            }
            // Everything has a value to begin with.
            let value = if value.is_undefined() && kind != ValType::ExternRef {
                Val::default_for_ty(kind)
            } else {
                machine.to_program(&ctx, value, kind)?
            };
            let can_change = if can_change { Mutability::Var } else { Mutability::Const };
            let global = machine.with(|store| Global::new(store, value, can_change));
            Ok(machine.number(global.into()))
        }
        global_get = |ctx, machine: Class<'js, Handle<'js>>, number: u32| -> Value<'js> {
            let machine = machine.borrow().machine.clone();
            let global = machine.global(&ctx, number)?;
            let value = machine.with(|store| global.get(&store));
            machine.to_script(&ctx, &value)
        }
        global_set = |ctx, machine: Class<'js, Handle<'js>>, number: u32, value: Value<'js>| -> () {
            let machine = machine.borrow().machine.clone();
            let global = machine.global(&ctx, number)?;
            let kind = machine.with(|store| global.ty(&store));
            if !kind.mutability().is_mut() {
                return Err(throw(&ctx, "This variable cannot be changed"));
            }
            let kind = kind.content();
            let value = machine.to_program(&ctx, value, kind)?;
            let result = machine.with(|store| global.set(store, value));
            result.map_err(|_| throw(&ctx, "This variable cannot be changed"))
        }
    }
    Ok(())
}

impl Machine {
    /// What a script wants to have in a table.
    fn entry<'js>(
        &self,
        ctx: &Ctx<'js>,
        kind: ValType,
        value: Value<'js>,
    ) -> Result<(RefType, Ref)> {
        let kind = match kind {
            ValType::FuncRef => RefType::Func,
            ValType::ExternRef => RefType::Extern,
            _ => return Err(throw(ctx, "Tables cannot have this kind of value")),
        };
        if kind == RefType::Func && value.is_undefined() {
            return Ok((kind, Ref::null(kind)));
        }
        let value = match self.to_program(ctx, value, kind.into())? {
            Val::FuncRef(func) => Ref::Func(func),
            Val::ExternRef(kept) => Ref::Extern(kept),
            _ => Ref::null(kind),
        };
        Ok((kind, value))
    }
}
