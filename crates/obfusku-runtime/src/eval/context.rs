//! Per-thread evaluation state: recursion depth, call trace, raise location.
//!
//! **Why thread-local.** A host native is a plain `Fn(Value) -> EvalResult`
//! with no evaluator handle (`ADR-021`), yet it may call back into
//! [`apply_value`](super::apply_value) (a `map` over a list calling the
//! user's function). That nested evaluation must continue the *same* depth
//! count, or recursion through a native would escape the limit, and the same
//! call trace, or the trace would lose every frame above the native. The
//! context is therefore parked in a thread-local while a native runs and
//! picked back up by whichever evaluation entry the native calls.

use obfusku_diagnostics::Span;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Innermost call-trace frames kept at a raise.
const TRACE_DEPTH: usize = 12;

/// One function activation seen from a raise: what was called, and where.
#[derive(Debug, Clone)]
pub struct TraceFrame {
    /// The callee's name; `λ` if anonymous.
    pub function: Rc<str>,
    /// The call expression that entered it.
    pub call_site: Span,
}

thread_local! {
    static LIMIT: Cell<usize> = const { Cell::new(usize::MAX) };
    /// Source location of the most recent raise, for `eval_top`'s diagnostic.
    static RAISE_SPAN: Cell<Option<Span>> = const { Cell::new(None) };
    /// The innermost call frames at the most recent raise.
    static RAISE_TRACE: RefCell<Vec<TraceFrame>> = const { RefCell::new(Vec::new()) };
    /// The active context while a native runs, so a callback continues the
    /// same depth count and call trace.
    static IS_RECORDING: Cell<bool> = const { Cell::new(false) };
    static OUTER: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

/// The state of one evaluation, threaded explicitly through the evaluator.
/// The innermost live frames of `frames`, which come innermost first.
///
/// Each nested loop adds its own as the raise leaves it, until one catches.
pub(crate) fn record_trace(frames: impl Iterator<Item = TraceFrame>) {
    RAISE_TRACE.with(|t| {
        let mut t = t.borrow_mut();
        if !IS_RECORDING.with(|r| r.replace(true)) {
            t.clear();
        }
        let room = TRACE_DEPTH.saturating_sub(t.len());
        t.extend(frames.take(room));
    });
}

/// Ends the trace of the last raise: it was caught, or a new run begins.
pub(crate) fn end_trace() {
    IS_RECORDING.with(|r| r.set(false));
}

/// The deepest call nesting allowed on this thread.
pub(crate) fn limit() -> usize {
    LIMIT.with(Cell::get)
}

/// Frames held by the loops around the running native, and how deeply
/// natives are nested.
pub(crate) fn outer() -> (usize, usize) {
    OUTER.with(Cell::get)
}

/// Sets what a nested machine inherits from the one that started it.
pub(crate) fn set_outer(value: (usize, usize)) {
    OUTER.with(|o| o.set(value));
}

/// Records where the latest exception was raised.
pub(crate) fn mark_raise(span: Span) {
    RAISE_SPAN.with(|s| s.set(Some(span)));
}

/// The location of the most recent raise, clearing it.
pub(crate) fn take_raise_span() -> Option<Span> {
    RAISE_SPAN.with(Cell::take)
}

/// The call trace of the most recent uncaught raise on this thread,
/// innermost first; cleared by taking it.
#[must_use]
pub fn take_trace() -> Vec<TraceFrame> {
    RAISE_TRACE.with(|t| std::mem::take(&mut *t.borrow_mut()))
}

/// Caps nested evaluation frames on this thread; exceeding it raises a
/// catchable `☇∄` instead of overflowing the Rust stack.
///
/// The caller must size its stack for the limit it sets: the evaluator
/// recurses on the Rust stack for everything that is not a tail call.
pub fn set_recursion_limit(limit: usize) {
    LIMIT.with(|l| l.set(limit));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(name: &str) -> TraceFrame {
        TraceFrame {
            function: Rc::from(name),
            call_site: Span::default(),
        }
    }

    fn names() -> Vec<String> {
        take_trace()
            .iter()
            .map(|f| f.function.to_string())
            .collect()
    }

    #[test]
    fn nested_loops_extend_one_trace_until_it_ends() {
        end_trace();
        record_trace([frame("inner")].into_iter());
        record_trace([frame("outer")].into_iter());
        assert_eq!(names(), ["inner", "outer"]);
        end_trace();
        record_trace([frame("next")].into_iter());
        assert_eq!(names(), ["next"]);
    }

    #[test]
    fn a_trace_is_bounded_to_the_innermost_frames() {
        end_trace();
        record_trace((0..100).map(|i| frame(&i.to_string())));
        let trace = names();
        assert_eq!(trace.len(), TRACE_DEPTH);
        assert_eq!(trace[0], "0");
    }

    #[test]
    fn the_raise_span_is_read_once() {
        let span = Span::new(obfusku_diagnostics::SourceId(0), 1, 2);
        mark_raise(span);
        assert_eq!(take_raise_span(), Some(span));
        assert_eq!(take_raise_span(), None);
    }
}
