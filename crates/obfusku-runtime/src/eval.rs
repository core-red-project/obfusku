//! The evaluator over the resolved IR (`spec/SEMANTIC_CORE.md` §12–§15).
//!
//! **Shape.** [`eval`] is a trampoline. Every node in *tail position* (a
//! function body reached by `Apply`, a `Match` arm's result, a `Let` body)
//! makes the loop continue in place, so tail recursion runs in constant Rust
//! stack (§14.1). Every other sub-evaluation is a genuine recursive call,
//! which is also what makes `Catch`'s TCO carve-out fall out for free: a
//! `Raised` unwinding through the Rust frames of `body` is caught right
//! there.
//!
//! | Module | Provides |
//! |---|---|
//! | `context` | recursion limit, call trace and raise location (per thread) |
//! | `raise` | [`Raised`], [`EvalResult`] and the runtime's own exceptions |
//! | `arith` | the operator table |
//! | `access` | field read/update and array indexing |
//! | `pattern` | matching a value against a compiled pattern |

mod access;
mod arith;
mod context;
mod pattern;
mod raise;

pub use context::{TraceFrame, set_recursion_limit, take_trace};
pub use raise::{EvalResult, Raised};

use crate::env::Env;
use crate::ir::{Arm, GlobalCell, Member, Node, Source};
use crate::persistent::PVec;
use crate::value::{ClosureData, Group, NativeFn, Value};
use crate::variants::FieldCache;
use access::{eval_field, eval_index, eval_update};
use arith::{eval_binop, eval_unop};
use context::{Ctx, mark_raise, take_raise_span};
use obfusku_core::ast::{BinOp, UnOp};
use obfusku_diagnostics::{Diagnostic, Span};
use pattern::bind_pattern;
use raise::{err_value, limit_error, non_exhaustive_match};
use std::cell::RefCell;
use std::rc::Rc;

/// Evaluates `node`, converting an uncaught `raise` into a [`Diagnostic`].
///
/// The call trace of that raise stays available through [`take_trace`].
/// `fallback` locates the error when the raise recorded no location of its
/// own (the enclosing top-level binding).
pub fn eval_top(node: &Node, env: &Env, fallback: Span) -> Result<Value, Diagnostic> {
    match eval(node, env) {
        Ok(v) => Ok(v),
        Err(Raised(payload)) => Err(Diagnostic::error(
            format!("uncaught exception: {}", crate::ops::show(&payload)),
            take_raise_span().unwrap_or(fallback),
        )),
    }
}

/// Applies an already-evaluated function value to an already-evaluated
/// argument: the same dispatch `Node::Apply` performs, for a host native
/// (`ADR-021`) calling a caller-supplied function.
///
/// Deliberately not trampolined: a native calling this is never in tail
/// position, and the combinators that need it iterate in an ordinary Rust
/// loop.
pub fn apply_value(fv: &Value, av: Value) -> EvalResult {
    let mut cx = Ctx::acquire();
    let out = match fv {
        Value::Closure(c) => {
            let mut args = Vec::with_capacity(c.slots.max(c.arity) as usize);
            args.extend_from_slice(&c.args);
            args.push(av);
            if args.len() < c.arity as usize {
                Ok(partial(c, args))
            } else {
                eval_in(&c.body, &mut frame(c, args), &mut cx)
            }
        }
        Value::Native(f) if f.arity == 1 => call_native(f, std::slice::from_ref(&av), &mut cx),
        Value::Native(f) => {
            let mut args = Vec::with_capacity(f.arity as usize);
            args.extend_from_slice(&f.args);
            args.push(av);
            if args.len() < f.arity as usize {
                Ok(partial_native(f, args))
            } else {
                call_native(f, &args, &mut cx)
            }
        }
        other => Err(Raised(err_value(
            Span::default(),
            format!("attempted to call a non-function value: {other:?}"),
        ))),
    };
    cx.release();
    out
}

/// `fv(a)(b)`. A function still missing exactly those two arguments takes
/// them in one frame, with no partial application in between; this is what a
/// fold calls once per element.
pub fn apply_two(fv: &Value, a: Value, b: Value) -> EvalResult {
    match fv {
        Value::Closure(c) if c.arity as usize == c.args.len() + 2 => {
            let mut args = Vec::with_capacity(c.slots.max(c.arity) as usize);
            args.extend_from_slice(&c.args);
            args.push(a);
            args.push(b);
            let mut cx = Ctx::acquire();
            let out = eval_in(&c.body, &mut frame(c, args), &mut cx);
            cx.release();
            out
        }
        _ => apply_value(&apply_value(fv, a)?, b),
    }
}

/// Depth units one native activation is charged: its Rust frames (the
/// native, its closure, the callback entry) are several times an `eval`
/// level, and the limit is sized for `eval` frames.
const NATIVE_DEPTH_COST: usize = 16;

/// Runs a native with the context parked where its callbacks find it.
fn call_native(f: &NativeFn, args: &[Value], cx: &mut Ctx) -> EvalResult {
    if cx.depth.saturating_add(NATIVE_DEPTH_COST) > cx.limit {
        return Err(Raised(limit_error(cx)));
    }
    cx.depth += NATIVE_DEPTH_COST;
    std::mem::take(cx).release();
    let out = (f.func)(args);
    *cx = Ctx::acquire();
    cx.depth = cx.depth.saturating_sub(NATIVE_DEPTH_COST);
    out
}

/// What one evaluation step produced: a finished value, or a node in tail
/// position to continue with in its own environment. The `TraceFrame` is set
/// when the continuation is a function body.
enum Step {
    Done(Value),
    /// Continue in tail position, in a new frame when a function is entered.
    Tail(Rc<Node>, Option<Env>, Option<TraceFrame>),
}

// Same signature as the other `step_*` helpers, so call sites stay uniform.
#[allow(clippy::unnecessary_wraps)]
fn done(v: Value) -> Result<Step, Raised> {
    Ok(Step::Done(v))
}

/// The node being run: borrowed from the caller's tree on entry, owned
/// (an `Rc` clone) once the trampoline has followed a tail call.
enum Cur<'a> {
    Borrowed(&'a Node),
    Owned(Rc<Node>),
}

impl Cur<'_> {
    fn get(&self) -> &Node {
        match self {
            Cur::Borrowed(n) => n,
            Cur::Owned(rc) => rc,
        }
    }
}

/// Evaluates `node` in `env`, starting a fresh evaluation (or continuing the
/// one a native parked).
pub fn eval(node: &Node, env: &Env) -> EvalResult {
    let mut cx = Ctx::acquire();
    cx.is_captured = false;
    let out = eval_in(node, &mut env.clone(), &mut cx);
    cx.release();
    out
}

/// Leaves inline at the call site; everything else enters [`eval_in`].
// Leaf fast path of the evaluator: forcing the inline was measured faster.
#[allow(clippy::inline_always)]
#[inline(always)]
fn ev(node: &Node, env: &mut Env, cx: &mut Ctx) -> EvalResult {
    match node {
        Node::Local(slot) => Ok(env.slots[*slot as usize].clone()),
        Node::Lit(v) => Ok(v.clone()),
        _ => eval_in(node, env, cx),
    }
}

fn eval_in(node: &Node, env: &mut Env, cx: &mut Ctx) -> EvalResult {
    // Leaves are most evaluations and cannot recurse.
    match node {
        Node::Local(slot) => return Ok(env.slots[*slot as usize].clone()),
        Node::Captured(i) => return Ok(env.captured[*i as usize].clone()),
        Node::Lit(v) => return Ok(v.clone()),
        Node::Global(cell, span) => return step_global(cell, *span),
        _ => {}
    }
    cx.depth += 1;
    let depth = cx.depth;
    // The limit is checked every 16 levels: the stack bound it protects is
    // coarse, and the check is a hot-path cost.
    if depth.trailing_zeros() >= 4 && depth > cx.limit {
        cx.depth -= 1;
        return Err(Raised(limit_error(cx)));
    }
    let (out, pushed) = run(node, env, cx);
    cx.depth -= 1;
    if pushed {
        cx.calls.pop();
    }
    out
}

/// The trampoline: returns the result and whether it left a trace entry for
/// the caller to pop.
fn run(node: &Node, frame: &mut Env, cx: &mut Ctx) -> (EvalResult, bool) {
    let mut pushed = false;
    let mut cur: Cur = Cur::Borrowed(node);
    // The frame of a tail-called function; until then, the caller's.
    let mut entered: Option<Env> = None;

    // Every arm that does real work is its own `#[inline(never)]`
    // function, so this recursive frame stays small even unoptimized.
    loop {
        let env: &mut Env = match entered.as_mut() {
            Some(own) => own,
            None => &mut *frame,
        };
        let result = match cur.get() {
            Node::Local(slot) => return (Ok(env.slots[*slot as usize].clone()), pushed),
            Node::Captured(i) => return (Ok(env.captured[*i as usize].clone()), pushed),
            Node::Sibling(i) => return (Ok(read(Source::Sibling(*i), env)), pushed),
            Node::Lit(v) => return (Ok(v.clone()), pushed),
            Node::Global(cell, span) => return (step_global(cell, *span), pushed),
            Node::Unbound(name, span) => Err(Raised(err_value(
                *span,
                format!("unbound variable '{name}'"),
            ))),
            Node::Lambda {
                arity,
                slots,
                captures,
                body,
                name,
            } => {
                return (
                    Ok(Value::Closure(Rc::new(ClosureData {
                        arity: *arity,
                        args: Vec::new(),
                        slots: *slots,
                        body: Rc::clone(body),
                        captured: captures.iter().map(|s| read(*s, env)).collect(),
                        name: Rc::clone(name),
                        group: None,
                    }))),
                    pushed,
                );
            }
            Node::Apply { func, args } => step_apply(func, args, env, cx),
            Node::Native { func, args } => step_native(func, args, env, cx),
            Node::MutCell(initial) => step_mut_cell(initial, env, cx),
            Node::MutRead(cell, span) => step_mut_read(cell, *span, env, cx),
            Node::MutRebind { cell, value, span } => step_mut_rebind(cell, value, *span, env, cx),
            Node::Constructor { tag, args } => step_constructor(tag, args, env, cx),
            Node::Match { scrutinee, arms } => step_match(scrutinee, arms, env, cx),
            Node::Raise(value, span) => step_raise(value, *span, env, cx),
            Node::Catch {
                body,
                slot,
                handler,
            } => step_catch(body, *slot, handler, env, cx),
            Node::Binary { op, lhs, rhs, span } => step_binop(*op, lhs, rhs, *span, env, cx),
            Node::Unary { op, operand, span } => step_unop(*op, operand, *span, env, cx),
            Node::Let { slot, value, body } => step_let(*slot, value, body, env, cx),
            Node::LetRec {
                slot,
                members,
                captures,
                body,
            } => Ok(step_letrec(*slot, members, captures, body, env)),
            Node::Array(elements) => step_array(elements, env, cx),
            Node::Index { array, index, span } => step_index(array, index, *span, env, cx),
            Node::Field {
                base,
                name,
                cache,
                span,
            } => step_field(base, name, cache, *span, env, cx),
            Node::Update { base, fields, span } => step_update(base, fields, *span, env, cx),
        };
        match result {
            Ok(Step::Done(v)) => return (Ok(v), pushed),
            Ok(Step::Tail(next, new_frame, call)) => {
                if let Some(frame) = call {
                    if pushed {
                        *cx.calls.last_mut().expect("pushed") = frame;
                    } else {
                        cx.calls.push(frame);
                        pushed = true;
                    }
                }
                cur = Cur::Owned(next);
                if new_frame.is_some() {
                    entered = new_frame;
                }
            }
            Err(e) => {
                cx.capture();
                return (Err(e), pushed);
            }
        }
    }
}

#[inline(never)]
fn step_global(cell: &GlobalCell, span: Span) -> EvalResult {
    match &*cell.value.borrow() {
        Some(v) => Ok(v.clone()),
        None => Err(Raised(err_value(
            span,
            format!("unbound variable '{}'", cell.name),
        ))),
    }
}

/// The frame a saturated call of `c` starts in.
fn frame(c: &ClosureData, args: Vec<Value>) -> Env {
    Env::new(args, Rc::clone(&c.captured), c.group.clone())
}

fn read(source: Source, env: &Env) -> Value {
    match source {
        Source::Local(slot) => env.slots[slot as usize].clone(),
        Source::Captured(i) => env.captured[i as usize].clone(),
        // Only a member body names a sibling, and it always runs in a group.
        Source::Sibling(i) => env
            .group
            .as_ref()
            .map_or(Value::Unit, |g| member(g, i as usize)),
    }
}

/// The closure for member `i` of `group`.
fn member(group: &Rc<Group>, i: usize) -> Value {
    let m = &group.members[i];
    Value::Closure(Rc::new(ClosureData {
        arity: m.arity,
        args: Vec::new(),
        slots: m.slots,
        body: Rc::clone(&m.body),
        captured: Rc::clone(&group.captured),
        name: Rc::clone(&m.name),
        group: Some(Rc::clone(group)),
    }))
}

fn partial(c: &ClosureData, args: Vec<Value>) -> Value {
    Value::Closure(Rc::new(ClosureData {
        arity: c.arity,
        args,
        slots: c.slots,
        body: Rc::clone(&c.body),
        captured: Rc::clone(&c.captured),
        name: Rc::clone(&c.name),
        group: c.group.clone(),
    }))
}

/// Applies a spine left to right. Arguments are only evaluated as far as the
/// callee's arity, so the body of an over-applied function runs before the
/// remaining arguments, as one-at-a-time application would.
fn partial_native(f: &NativeFn, args: Vec<Value>) -> Value {
    Value::Native(Rc::new(NativeFn {
        name: f.name.clone(),
        arity: f.arity,
        args,
        func: Rc::clone(&f.func),
    }))
}

#[inline(never)]
fn step_apply(
    func: &Node,
    args: &[(Node, Span)],
    env: &mut Env,
    cx: &mut Ctx,
) -> Result<Step, Raised> {
    // A saturated call to a sibling enters it without building its closure.
    if let Node::Sibling(i) = func
        && let Some(group) = &env.group
        && group.members[*i as usize].arity as usize == args.len()
    {
        let group = Rc::clone(group);
        let m = &group.members[*i as usize];
        let mut values = Vec::with_capacity(m.slots.max(m.arity) as usize);
        for (arg, _) in args {
            values.push(ev(arg, env, cx)?);
        }
        let call = TraceFrame {
            function: Rc::clone(&m.name),
            call_site: args[args.len() - 1].1,
        };
        let body = Rc::clone(&m.body);
        let callee = Env::new(values, Rc::clone(&group.captured), Some(group));
        return Ok(Step::Tail(body, Some(callee), Some(call)));
    }
    let mut fv = ev(func, env, cx)?;
    let mut next = 0;
    loop {
        let (arg, span) = &args[next];
        match &fv {
            Value::Closure(c) => {
                let missing = c.arity as usize - c.args.len();
                let used = missing.min(args.len() - next);
                let mut values = Vec::with_capacity(c.slots.max(c.arity) as usize);
                values.extend_from_slice(&c.args);
                for (arg, _) in &args[next..next + used] {
                    values.push(ev(arg, env, cx)?);
                }
                if used < missing {
                    return done(partial(c, values));
                }
                let mut callee = frame(c, values);
                next += used;
                let call = TraceFrame {
                    function: Rc::clone(&c.name),
                    call_site: args[next - 1].1,
                };
                if next == args.len() {
                    return Ok(Step::Tail(Rc::clone(&c.body), Some(callee), Some(call)));
                }
                fv = call_inner(&c.body, &mut callee, call, cx)?;
            }
            // A host-provided native has no body to trampoline into, so this
            // is an ordinary (non-tail) Rust call.
            Value::Native(f) => {
                let out = if f.arity == 1 {
                    let av = ev(arg, env, cx)?;
                    next += 1;
                    call_native(f, std::slice::from_ref(&av), cx)
                } else {
                    let missing = f.arity as usize - f.args.len();
                    let used = missing.min(args.len() - next);
                    let mut values = Vec::with_capacity(f.args.len() + used);
                    values.extend_from_slice(&f.args);
                    for (arg, _) in &args[next..next + used] {
                        values.push(ev(arg, env, cx)?);
                    }
                    if used < missing {
                        return done(partial_native(f, values));
                    }
                    next += used;
                    call_native(f, &values, cx)
                };
                fv = out.inspect_err(|_| mark_raise(args[next - 1].1))?;
                if next == args.len() {
                    return done(fv);
                }
            }
            other => {
                ev(arg, env, cx)?;
                return Err(Raised(err_value(
                    *span,
                    format!("attempted to call a non-function value: {other:?}"),
                )));
            }
        }
    }
}

/// A call whose result is itself applied, so it cannot be a tail call.
#[inline(never)]
fn call_inner(body: &Node, frame: &mut Env, call: TraceFrame, cx: &mut Ctx) -> EvalResult {
    cx.calls.push(call);
    let out = eval_in(body, frame, cx);
    cx.calls.pop();
    out
}

#[inline(never)]
fn step_native(
    f: &NativeFn,
    args: &[(Node, Span)],
    env: &mut Env,
    cx: &mut Ctx,
) -> Result<Step, Raised> {
    let out = if let [(arg, _)] = args {
        let av = ev(arg, env, cx)?;
        call_native(f, std::slice::from_ref(&av), cx)
    } else {
        let mut values = Vec::with_capacity(args.len());
        for (arg, _) in args {
            values.push(ev(arg, env, cx)?);
        }
        call_native(f, &values, cx)
    };
    out.map(Step::Done)
        .inspect_err(|_| mark_raise(args[args.len() - 1].1))
}

#[inline(never)]
fn step_mut_cell(initial: &Node, env: &mut Env, cx: &mut Ctx) -> Result<Step, Raised> {
    let v = ev(initial, env, cx)?;
    done(Value::Cell(Rc::new(RefCell::new(v))))
}

#[inline(never)]
fn step_mut_read(cell: &Node, span: Span, env: &mut Env, cx: &mut Ctx) -> Result<Step, Raised> {
    match &ev(cell, env, cx)? {
        Value::Cell(c) => done(c.borrow().clone()),
        other => Err(Raised(err_value(
            span,
            format!("attempted to read a non-cell value: {other:?}"),
        ))),
    }
}

#[inline(never)]
fn step_mut_rebind(
    cell: &Node,
    new_value: &Node,
    span: Span,
    env: &mut Env,
    cx: &mut Ctx,
) -> Result<Step, Raised> {
    let cv = ev(cell, env, cx)?;
    let nv = ev(new_value, env, cx)?;
    match &cv {
        Value::Cell(c) => {
            *c.borrow_mut() = nv;
            done(Value::Unit)
        }
        other => Err(Raised(err_value(
            span,
            format!("attempted to rebind a non-cell value: {other:?}"),
        ))),
    }
}

#[inline(never)]
fn step_constructor(
    tag: &Rc<str>,
    args: &[Node],
    env: &mut Env,
    cx: &mut Ctx,
) -> Result<Step, Raised> {
    let mut values = Vec::with_capacity(args.len());
    for a in args {
        values.push(ev(a, env, cx)?);
    }
    done(Value::adt(Rc::clone(tag), values))
}

#[inline(never)]
fn step_match(scrutinee: &Node, arms: &[Arm], env: &mut Env, cx: &mut Ctx) -> Result<Step, Raised> {
    let sv = ev(scrutinee, env, cx)?;
    for arm in arms {
        // An arm without binders writes nothing, so it needs no free slot.
        let matched = if arm.vars == 0 {
            bind_pattern(&arm.pattern, &sv, &mut Vec::new())
        } else {
            env.slots.truncate(arm.slot as usize);
            bind_pattern(&arm.pattern, &sv, &mut env.slots)
        };
        if matched {
            return Ok(Step::Tail(Rc::clone(&arm.result), None, None));
        }
    }
    // Defensive: unreachable once typecheck's exhaustiveness check (§17)
    // has run.
    Err(Raised(non_exhaustive_match()))
}

#[inline(never)]
fn step_raise(value: &Node, span: Span, env: &mut Env, cx: &mut Ctx) -> Result<Step, Raised> {
    let v = ev(value, env, cx)?;
    mark_raise(span);
    Err(Raised(v))
}

/// Non-tail: `body` needs its own frame so a `Raised` unwinding through it
/// is caught here, not skipped by a trampoline continuation (§14.1's TCO
/// carve-out). The handler itself runs in tail position.
#[inline(never)]
fn step_catch(
    body: &Node,
    slot: u32,
    handler: &Rc<Node>,
    env: &mut Env,
    cx: &mut Ctx,
) -> Result<Step, Raised> {
    match ev(body, env, cx) {
        Ok(v) => done(v),
        Err(Raised(payload)) => {
            cx.is_captured = false;
            env.bind(slot, payload);
            Ok(Step::Tail(Rc::clone(handler), None, None))
        }
    }
}

#[inline(never)]
fn step_binop(
    op: BinOp,
    lhs: &Node,
    rhs: &Node,
    span: Span,
    env: &mut Env,
    cx: &mut Ctx,
) -> Result<Step, Raised> {
    let lv = ev(lhs, env, cx)?;
    let rv = ev(rhs, env, cx)?;
    eval_binop(op, lv, rv, span).map(Step::Done)
}

#[inline(never)]
fn step_unop(
    op: UnOp,
    operand: &Node,
    span: Span,
    env: &mut Env,
    cx: &mut Ctx,
) -> Result<Step, Raised> {
    let v = ev(operand, env, cx)?;
    eval_unop(op, v, span).map(Step::Done)
}

#[inline(never)]
fn step_let(
    slot: u32,
    value: &Node,
    body: &Rc<Node>,
    env: &mut Env,
    cx: &mut Ctx,
) -> Result<Step, Raised> {
    let v = ev(value, env, cx)?;
    env.bind(slot, v);
    Ok(Step::Tail(Rc::clone(body), None, None))
}

/// Allocates the group's frame first, filling it as each member
/// evaluates: a member's `Lambda` safely captures a reference to a
/// still-filling frame, since a slot is only read when its closure is
/// later applied (§11).
#[inline(never)]
fn step_letrec(
    slot: u32,
    members: &Rc<[Member]>,
    captures: &[Source],
    body: &Rc<Node>,
    env: &mut Env,
) -> Step {
    let group = Rc::new(Group {
        members: Rc::clone(members),
        captured: captures.iter().map(|s| read(*s, env)).collect(),
    });
    env.slots.truncate(slot as usize);
    env.slots
        .extend((0..members.len()).map(|i| member(&group, i)));
    Step::Tail(Rc::clone(body), None, None)
}

#[inline(never)]
fn step_field(
    base: &Node,
    name: &str,
    cache: &FieldCache,
    span: Span,
    env: &mut Env,
    cx: &mut Ctx,
) -> Result<Step, Raised> {
    let bv = ev(base, env, cx)?;
    eval_field(&bv, name, cache, span).map(Step::Done)
}

#[inline(never)]
fn step_update(
    base: &Node,
    fields: &[(String, FieldCache, Node)],
    span: Span,
    env: &mut Env,
    cx: &mut Ctx,
) -> Result<Step, Raised> {
    let bv = ev(base, env, cx)?;
    let mut new_values = Vec::with_capacity(fields.len());
    for (name, cache, e) in fields {
        new_values.push((name, cache, ev(e, env, cx)?));
    }
    eval_update(&bv, new_values, span).map(Step::Done)
}

#[inline(never)]
fn step_array(elements: &[Node], env: &mut Env, cx: &mut Ctx) -> Result<Step, Raised> {
    let mut values = Vec::with_capacity(elements.len());
    for e in elements {
        values.push(ev(e, env, cx)?);
    }
    done(Value::Array(PVec::from_vec(values)))
}

#[inline(never)]
fn step_index(
    array: &Node,
    index: &Node,
    span: Span,
    env: &mut Env,
    cx: &mut Ctx,
) -> Result<Step, Raised> {
    let av = ev(array, env, cx)?;
    let iv = ev(index, env, cx)?;
    eval_index(&av, &iv, span).map(Step::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{Compiler, Globals};
    use obfusku_core::ast::{Expr, Literal};
    use std::rc::Rc;

    fn sp() -> Span {
        Span::default()
    }

    fn int(v: i64) -> Expr {
        Expr::Lit(Literal::Int(v), sp())
    }

    fn lambda(param: &str, body: Expr) -> Expr {
        Expr::Lambda {
            param: param.into(),
            param_ty: None,
            body: Rc::new(body),
            span: sp(),
        }
    }

    fn apply(f: Expr, a: Expr) -> Expr {
        Expr::Apply {
            func: Box::new(f),
            arg: Box::new(a),
            span: sp(),
        }
    }

    fn run_expr(e: &Expr) -> EvalResult {
        let node = Compiler::new(&mut Globals::new()).expr(e, None);
        eval(&node, &Env::root())
    }

    #[test]
    fn a_lambda_applied_to_an_argument_returns_it() {
        let got = run_expr(&apply(lambda("x", Expr::Var("x".into(), sp())), int(5)));
        assert!(matches!(got, Ok(Value::Int(5))));
    }

    #[test]
    fn a_partial_application_is_reusable() {
        // let f = λa.λb. a - b in let g = f(10) in g(1) - g(4)
        let sub = |a, b| Expr::BinaryOp {
            op: BinOp::Sub,
            lhs: Box::new(a),
            rhs: Box::new(b),
            span: sp(),
        };
        let var = |n: &str| Expr::Var(n.into(), sp());
        let bind = |name: &str, value, body| Expr::Let {
            name: name.into(),
            value: Box::new(value),
            body: Rc::new(body),
            span: sp(),
        };
        let e = bind(
            "f",
            lambda("a", lambda("b", sub(var("a"), var("b")))),
            bind(
                "g",
                apply(var("f"), int(10)),
                sub(apply(var("g"), int(1)), apply(var("g"), int(4))),
            ),
        );
        assert!(matches!(run_expr(&e), Ok(Value::Int(3))));
    }

    #[test]
    fn an_over_applied_function_runs_before_its_later_arguments() {
        let raise = |tag: &str| Expr::Raise {
            value: Box::new(Expr::Constructor {
                tag: tag.into(),
                args: vec![],
                span: sp(),
            }),
            span: sp(),
        };
        // (λx. raise First)(1)(raise Second)
        let got = run_expr(&apply(
            apply(lambda("x", raise("First")), int(1)),
            raise("Second"),
        ));
        assert!(matches!(got, Err(Raised(Value::Adt(ref a))) if &*a.tag == "First"));
    }

    #[test]
    fn applying_a_non_function_is_an_error_value_not_a_panic() {
        let got = run_expr(&apply(int(1), int(2)));
        assert!(matches!(got, Err(Raised(Value::Adt(ref a))) if &*a.tag == "InvalidOperation"));
    }

    #[test]
    fn apply_value_calls_a_closure_and_a_native() {
        let closure = run_expr(&lambda("x", Expr::Var("x".into(), sp()))).unwrap();
        assert!(matches!(
            apply_value(&closure, Value::Int(3)),
            Ok(Value::Int(3))
        ));
        let native = NativeFn::value(
            "inc",
            1,
            Rc::new(|a| match &a[0] {
                Value::Int(i) => Ok(Value::Int(i + 1)),
                other => Ok(other.clone()),
            }),
        );
        assert!(matches!(
            apply_value(&native, Value::Int(3)),
            Ok(Value::Int(4))
        ));
    }

    #[test]
    fn apply_value_on_a_non_function_raises() {
        assert!(apply_value(&Value::Int(1), Value::Unit).is_err());
    }

    #[test]
    fn an_uncaught_raise_becomes_a_diagnostic_at_its_span() {
        let at = Span::new(obfusku_diagnostics::SourceId(0), 4, 9);
        let node = Compiler::new(&mut Globals::new()).expr(
            &Expr::Raise {
                value: Box::new(Expr::Constructor {
                    tag: "Boom".into(),
                    args: vec![],
                    span: sp(),
                }),
                span: at,
            },
            None,
        );
        let d = eval_top(&node, &Env::root(), sp()).unwrap_err();
        assert_eq!(d.primary, at);
        assert_eq!(d.message, "uncaught exception: Boom");
    }

    #[test]
    fn deep_native_recursion_hits_the_limit_instead_of_the_stack() {
        set_recursion_limit(10_000);
        let native = Rc::new(RefCell::new(None::<Value>));
        let slot = Rc::clone(&native);
        let recurse = NativeFn::value(
            "recurse",
            1,
            Rc::new(move |a| {
                let me = slot.borrow().clone().unwrap();
                apply_value(&me, a[0].clone())
            }),
        );
        *native.borrow_mut() = Some(recurse.clone());
        let got = apply_value(&recurse, Value::Unit);
        set_recursion_limit(usize::MAX);
        *native.borrow_mut() = None;
        assert!(matches!(got, Err(Raised(Value::Adt(ref a))) if &*a.tag == "InvalidOperation"));
    }

    #[test]
    fn applying_two_arguments_matches_applying_them_in_turn() {
        let var = |n: &str| Expr::Var(n.into(), sp());
        let sub = Expr::BinaryOp {
            op: BinOp::Sub,
            lhs: Box::new(var("a")),
            rhs: Box::new(var("b")),
            span: sp(),
        };
        let f = run_expr(&lambda("a", lambda("b", sub))).unwrap();
        let direct = apply_two(&f, Value::Int(10), Value::Int(3)).unwrap();
        assert!(matches!(direct, Value::Int(7)));
        let half = apply_value(&f, Value::Int(10)).unwrap();
        assert!(matches!(
            apply_value(&half, Value::Int(3)),
            Ok(Value::Int(7))
        ));
    }
}
