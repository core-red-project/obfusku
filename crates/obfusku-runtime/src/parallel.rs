//! `⇶`: applying a function to the elements of an array on several threads
//! (`ADR-036`).
//!
//! Values are not `Send`, so nothing is shared: what a worker needs is copied
//! into a `Graph` of plain data and rebuilt on its own thread.

mod task;
mod transfer;

pub use task::{channel, close, join, receive, send, spawn};

use crate::cycles;
use crate::eval::{EvalResult, Raised, apply_value, context};
use crate::persistent::{PVec, Text};
use crate::value::Value;
use crate::variants;
use obfusku_diagnostics::Span;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use transfer::{Graph, Packed, Packer, Unpacker};

/// Builds, on a new thread, the host functions the program was given, by
/// name.
pub type Host = Arc<dyn Fn() -> HashMap<String, Value> + Send + Sync>;

/// Stack for each worker: as much as the evaluator is given elsewhere, only
/// reserved.
const WORKER_STACK: usize = 1 << 30;

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    static IS_WORKER: Cell<bool> = const { Cell::new(false) };
}

/// Sets how workers of programs run from this thread get host functions.
pub fn set_host(host: Host) {
    HOST.with(|h| *h.borrow_mut() = Some(host));
    task::NATIVES.take();
}

/// A `☇∄` raised on this thread.
fn failure(message: &str) -> Raised {
    Raised(Value::adt("☇∄", vec![Value::Str(Text::from(message))]))
}

/// What one application gave: a value or an exception, and where the latter
/// was raised.
struct Outcome {
    /// Position of the element in the input.
    index: usize,
    /// The code the result needs.
    graph: Graph,
    /// The result, or what was raised and where.
    result: Result<Packed, (Packed, Option<Span>)>,
}

/// `f` applied to each of `items`, in order.
///
/// # Errors
///
/// What the lowest-indexed failing application raised, or
/// `☇∄` if something cannot be copied to another thread.
pub fn parallel_map(f: &Value, items: &PVec) -> EvalResult {
    if IS_WORKER.get() {
        let results = items
            .iter()
            .map(|item| apply_value(f, item.clone()))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(Value::Array(PVec::from_vec(results)));
    }

    let mut packer = Packer::default();
    let function = packer.value(f).map_err(failure)?;
    let packed = items
        .iter()
        .map(|item| packer.value(item))
        .collect::<Result<Vec<_>, _>>()
        .map_err(failure)?;
    if packed.is_empty() {
        return Ok(Value::Array(PVec::new()));
    }
    let graph = packer.finish();
    let variants = variants::snapshot();
    let limit = context::limit();
    let host = HOST.with(|h| h.borrow().clone());
    let workers = std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(packed.len());

    // The next element to take, and the lowest index that has failed.
    let next = AtomicUsize::new(0);
    let failed = AtomicUsize::new(usize::MAX);
    let (send, receive) = mpsc::channel::<Outcome>();

    let work = |send: mpsc::Sender<Outcome>| {
        IS_WORKER.set(true);
        crate::eval::set_recursion_limit(limit);
        variants::restore(&variants);
        // A worker may start tasks and receive from channels (`ADR-045`).
        if let Some(host) = &host {
            set_host(host.clone());
        }
        let natives = host.as_ref().map_or_else(HashMap::new, |h| h());
        {
            let mut unpacker = Unpacker::new(&graph, &natives);
            let function = unpacker.value(&function);
            loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                if index >= packed.len() || index > failed.load(Ordering::Relaxed) {
                    break;
                }
                let applied = match &function {
                    Ok(f) => unpacker
                        .value(&packed[index])
                        .and_then(|item| apply_value(f, item)),
                    Err(Raised(exception)) => Err(Raised(exception.clone())),
                };
                let span = context::take_raise_span();
                let mut packer = Packer::default();
                let result = match applied {
                    Ok(value) => packer.value(&value).map_err(failure),
                    Err(raised) => Err(raised),
                };
                let result = result.map_err(|Raised(exception)| {
                    failed.fetch_min(index, Ordering::Relaxed);
                    // An exception that cannot cross says so instead.
                    let exception = packer
                        .value(&exception)
                        .unwrap_or_else(Packed::invalid_operation);
                    (exception, span)
                });
                let graph = packer.finish();
                if send
                    .send(Outcome {
                        index,
                        graph,
                        result,
                    })
                    .is_err()
                {
                    break;
                }
            }
        }
        drop(natives);
        cycles::collect();
    };

    std::thread::scope(|scope| {
        for _ in 0..workers {
            let send = send.clone();
            std::thread::Builder::new()
                .stack_size(WORKER_STACK)
                .spawn_scoped(scope, || work(send))
                .map_err(|_| failure("could not start a worker thread"))?;
        }
        Ok::<(), Raised>(())
    })?;
    drop(send);

    let mut outcomes: Vec<Outcome> = receive.into_iter().collect();
    outcomes.sort_by_key(|o| o.index);
    let natives = host.as_ref().map_or_else(HashMap::new, |h| h());
    let mut results = Vec::with_capacity(packed.len());
    for outcome in outcomes {
        let mut unpacker = Unpacker::new(&outcome.graph, &natives);
        match outcome.result {
            Ok(value) => results.push(unpacker.value(&value)?),
            Err((exception, span)) => {
                if let Some(span) = span {
                    context::mark_raise(span);
                }
                return Err(Raised(unpacker.value(&exception)?));
            }
        }
    }
    if results.len() < packed.len() {
        return Err(failure("a worker thread stopped"));
    }
    Ok(Value::Array(PVec::from_vec(results)))
}
