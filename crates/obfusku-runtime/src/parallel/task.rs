//! `⋔` tasks and `≋` channels (`ADR-045`).
//!
//! A task is a thread with its own values. What goes in or out is copied as
//! `⇶` copies it; only handles are shared.

use super::transfer::{Graph, Packed, Packer, Unpacker};
use super::{HOST, Host, WORKER_STACK, failure};
use crate::cycles;
use crate::eval::{EvalResult, Raised, apply_value, context};
use crate::value::Value;
use crate::variants;
use obfusku_diagnostics::Span;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

thread_local! {
    /// The host functions of this thread, built once: every value received
    /// may refer to them.
    pub(super) static NATIVES: RefCell<Option<Rc<HashMap<String, Value>>>> =
        const { RefCell::new(None) };
}

/// This thread's host functions, loaded once per host.
fn natives() -> Rc<HashMap<String, Value>> {
    NATIVES.with(|cache| {
        let build = || {
            let host = HOST.with(|h| h.borrow().clone());
            Rc::new(host.map_or_else(HashMap::new, |h| h()))
        };
        Rc::clone(cache.borrow_mut().get_or_insert_with(build))
    })
}

/// A poisoned lock still holds consistent data: nothing here panics midway.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A value on its way to another thread.
struct Parcel {
    /// The code the value needs.
    graph: Graph,
    /// The value itself.
    value: Packed,
}

impl Parcel {
    /// Copies `value` so another thread can take it.
    fn of(value: &Value) -> Result<Parcel, Raised> {
        let mut packer = Packer::default();
        let value = packer.value(value).map_err(failure)?;
        Ok(Parcel {
            graph: packer.finish(),
            value,
        })
    }

    /// Rebuilds the value on this thread.
    fn open(&self) -> EvalResult {
        Unpacker::new(&self.graph, &natives()).value(&self.value)
    }
}

/// What a task ended with: its value, or what it raised and where.
type Outcome = Result<Parcel, Box<(Parcel, Option<Span>)>>;

/// One spawned task.
#[derive(Default)]
struct Task {
    /// Set once, when it ends.
    outcome: Mutex<Option<Outcome>>,
    /// Signalled when `outcome` is set.
    ended: Condvar,
}

/// Records an outcome however the thread ends, so nobody waits for ever.
struct Ending(Arc<Task>);

impl Drop for Ending {
    fn drop(&mut self) {
        let mut outcome = lock(&self.0.outcome);
        if outcome.is_none() {
            let value = Packed::invalid_operation("a task stopped without a result");
            let graph = Packer::default().finish();
            *outcome = Some(Err(Box::new((Parcel { graph, value }, None))));
        }
        self.0.ended.notify_all();
    }
}

/// Runs a task's function and packs what it returned or raised.
fn run(work: &Parcel) -> Outcome {
    let applied = work.open().and_then(|f| apply_value(&f, Value::Unit));
    let span = context::take_raise_span();
    let (exception, span) = match applied.and_then(|value| Parcel::of(&value)) {
        Ok(parcel) => return Ok(parcel),
        Err(Raised(exception)) => (exception, span),
    };
    // An exception that cannot cross says so instead.
    let parcel = Parcel::of(&exception).unwrap_or_else(|_| Parcel {
        graph: Packer::default().finish(),
        value: Packed::invalid_operation("what the task raised cannot cross threads"),
    });
    Err(Box::new((parcel, span)))
}

/// Starts `f ∅` on a thread of its own.
///
/// # Errors
///
/// `☇∄` if `f` captured something that cannot be copied, or no
/// thread could be started.
pub fn spawn(f: &Value) -> EvalResult {
    let work = Parcel::of(f)?;
    let task = Arc::new(Task::default());
    let ending = Ending(Arc::clone(&task));
    let variants = variants::snapshot();
    let limit = context::limit();
    let host: Option<Host> = HOST.with(|h| h.borrow().clone());
    std::thread::Builder::new()
        .stack_size(WORKER_STACK)
        .spawn(move || {
            crate::eval::set_recursion_limit(limit);
            variants::restore(&variants);
            if let Some(host) = host {
                super::set_host(host);
            }
            let outcome = run(&work);
            *lock(&ending.0.outcome) = Some(outcome);
            NATIVES.take();
            cycles::collect();
        })
        .map_err(|_| failure("could not start a task"))?;
    Ok(Value::handle(task))
}

/// The object behind a handle, or `☇∄` saying `what` was expected.
fn downcast<'a, T: 'static>(value: &'a Value, what: &str) -> Result<&'a T, Raised> {
    match value {
        Value::Handle(handle) => handle.downcast_ref(),
        _ => None,
    }
    .ok_or_else(|| failure(what))
}

/// Waits for a task and gives its value.
///
/// # Errors
///
/// What the task raised.
pub fn join(task: &Value) -> EvalResult {
    let task: &Arc<Task> = downcast(task, "'⋔↓' expects a task")?;
    let outcome = task
        .ended
        .wait_while(lock(&task.outcome), |o| o.is_none())
        .unwrap_or_else(PoisonError::into_inner);
    match outcome.as_ref() {
        Some(Ok(parcel)) => parcel.open(),
        Some(Err(raised)) => {
            let (parcel, span) = &**raised;
            if let Some(span) = span {
                context::mark_raise(*span);
            }
            Err(Raised(parcel.open()?))
        }
        None => Err(failure("a task stopped without a result")),
    }
}

/// What a channel holds.
struct Queue {
    /// Values sent and not yet received.
    items: VecDeque<Parcel>,
    /// No more values will be accepted.
    closed: bool,
}

/// A bounded queue shared between threads.
struct Channel {
    /// Values the queue holds before a sender waits.
    room: usize,
    /// The values and whether it is closed.
    queue: Mutex<Queue>,
    /// Signalled on every send, receive and close.
    changed: Condvar,
}

/// A channel holding up to `room` values.
///
/// # Errors
///
/// `☇∄` if `room` is not positive.
pub fn channel(room: i64) -> EvalResult {
    let room = usize::try_from(room)
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| failure("a channel needs room for at least one value"))?;
    Ok(Value::handle(Arc::new(Channel {
        room,
        queue: Mutex::new(Queue {
            items: VecDeque::new(),
            closed: false,
        }),
        changed: Condvar::new(),
    })))
}

/// The channel behind `value`, or `☇∄` naming `op`.
fn channel_of<'a>(value: &'a Value, op: &str) -> Result<&'a Channel, Raised> {
    let channel: &Arc<Channel> = downcast(value, &format!("'{op}' expects a channel"))?;
    Ok(channel)
}

/// Puts a copy of `value` in the channel, waiting while it is full.
///
/// # Errors
///
/// `☇∄` if the channel is closed or `value` cannot be copied.
pub fn send(channel: &Value, value: &Value) -> EvalResult {
    let channel = channel_of(channel, "≋↑")?;
    let parcel = Parcel::of(value)?;
    let full = |q: &mut Queue| !q.closed && q.items.len() >= channel.room;
    let mut queue = channel
        .changed
        .wait_while(lock(&channel.queue), full)
        .unwrap_or_else(PoisonError::into_inner);
    if queue.closed {
        return Err(failure("'≋↑' on a closed channel"));
    }
    queue.items.push_back(parcel);
    channel.changed.notify_all();
    Ok(Value::Unit)
}

/// The next value, waiting for one; `None` once closed and empty.
///
/// # Errors
///
/// `☇∄` if `channel` is not a channel.
pub fn receive(channel: &Value) -> Result<Option<Value>, Raised> {
    let channel = channel_of(channel, "≋↓")?;
    let empty = |q: &mut Queue| !q.closed && q.items.is_empty();
    let parcel = {
        let mut queue = channel
            .changed
            .wait_while(lock(&channel.queue), empty)
            .unwrap_or_else(PoisonError::into_inner);
        queue.items.pop_front()
    };
    channel.changed.notify_all();
    parcel.map(|p| p.open()).transpose()
}

/// Closes the channel: nothing more goes in, what is there can still be read.
///
/// # Errors
///
/// `☇∄` if `channel` is not a channel.
pub fn close(channel: &Value) -> EvalResult {
    let channel = channel_of(channel, "≋⊖")?;
    lock(&channel.queue).closed = true;
    channel.changed.notify_all();
    Ok(Value::Unit)
}
