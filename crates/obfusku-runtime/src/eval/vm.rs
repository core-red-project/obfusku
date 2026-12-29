//! The loop that runs instructions (`ADR-032`).
//!
//! One [`Vm`] holds every frame of one evaluation in one value stack. A
//! native that calls back into the program gets its own `Vm`, taken from a
//! per-thread pool.

use super::access::{eval_field, eval_index, eval_update};
use super::arith::{eval_binop, eval_unop};
use super::code::{ArrayOp, Cmp, Op, Proto, Reg, Source};
use super::context::{self, TraceFrame, mark_raise};
use super::raise::{EvalResult, Raised, err_value, limit_error, non_exhaustive_match};
use super::watch;
use crate::persistent::PVec;
use crate::value::{ClosureData, Group, NativeFn, Value};
use obfusku_core::ast::BinOp;
use obfusku_diagnostics::Span;
use std::cell::RefCell;
use std::rc::Rc;

/// Depth units one native activation is charged: it uses the Rust stack,
/// which the limit protects only here.
const NATIVE_DEPTH_COST: usize = 16;

/// The deepest natives may nest, each level being Rust stack.
const MAX_NATIVE_NESTING: usize = if cfg!(debug_assertions) {
    1_000
} else {
    20_000
};

/// One function activation.
pub(super) struct Frame {
    /// The function running.
    pub(super) proto: Rc<Proto>,
    /// The next instruction.
    pub(super) pc: usize,
    /// Where register 0 is in the value stack.
    pub(super) base: usize,
    /// The closure's captured values.
    pub(super) captured: Rc<[Value]>,
    /// The recursive group it belongs to.
    group: Option<Rc<Group>>,
    /// Where the caller wants the result.
    dst: usize,
    /// Arguments the result is still to be applied to, the next first. A
    /// boxed slice keeps the frame small, which every call moves.
    then: Box<[Value]>,
    /// The call's location, for traces; `None` for an entry frame.
    pub(super) call_site: Option<Span>,
}

/// A `☊` in effect.
struct Handler {
    /// Frames below the one that installed it.
    depth: usize,
    /// Register that receives the exception.
    slot: Reg,
    /// Where the handler starts.
    to: u32,
}

/// The virtual machine of one thread.
#[derive(Default)]
pub(super) struct Vm {
    /// Registers of every frame, contiguous.
    pub(super) stack: Vec<Value>,
    /// Frames waiting for a call to return.
    pub(super) callers: Vec<Frame>,
    /// Handlers in effect, innermost last.
    handlers: Vec<Handler>,
    /// Deepest call nesting allowed.
    limit: usize,
    /// Frames of the loops around the native that started this one.
    outer: usize,
}

thread_local! {
    static POOL: RefCell<Vec<Vm>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` on this thread's machine.
fn with_vm(f: impl FnOnce(&mut Vm) -> EvalResult) -> EvalResult {
    let mut vm = POOL.with(|p| p.borrow_mut().pop()).unwrap_or_default();
    vm.limit = context::limit();
    vm.outer = context::outer().0;
    let out = f(&mut vm);
    vm.stack.clear();
    vm.callers.clear();
    vm.handlers.clear();
    POOL.with(|p| p.borrow_mut().push(vm));
    out
}

/// What one frame adds to a trace: the functions copied around the
/// instruction it is at, then its own call.
fn frames_of(f: &Frame) -> impl Iterator<Item = TraceFrame> {
    let pc = f.pc.saturating_sub(1) as u32;
    let copied = f.proto.inlined.iter();
    let copied = copied.filter(move |i| i.from <= pc && pc < i.to);
    let own = f.call_site.map(|call_site| TraceFrame {
        function: Rc::clone(&f.proto.name),
        call_site,
    });
    copied
        .map(|i| TraceFrame {
            function: Rc::clone(&i.name),
            call_site: i.call,
        })
        .chain(own)
}

/// The first frame of a function.
fn entry(proto: Rc<Proto>, captured: Rc<[Value]>, group: Option<Rc<Group>>) -> Frame {
    Frame {
        proto,
        pc: 0,
        base: 0,
        captured,
        group,
        dst: 0,
        then: Box::default(),
        call_site: None,
    }
}

/// Runs a top-level expression.
pub(super) fn run(proto: Rc<Proto>) -> EvalResult {
    context::end_trace();
    with_vm(|vm| {
        vm.reserve(proto.registers as usize);
        vm.execute(entry(proto, Rc::from(Vec::new()), None))
    })
}

/// Runs a closure given exactly the arguments it was missing.
fn enter(c: &ClosureData, args: impl IntoIterator<Item = Value>) -> EvalResult {
    with_vm(|vm| {
        if vm.outer >= vm.limit {
            return Err(Raised(limit_error(Span::default())));
        }
        vm.stack.extend(c.args.iter().cloned());
        vm.stack.extend(args);
        vm.reserve(c.proto.registers as usize);
        vm.execute(entry(
            Rc::clone(&c.proto),
            Rc::clone(&c.captured),
            c.group.clone(),
        ))
    })
}

/// A closure given fewer arguments than it takes.
fn partial(c: &ClosureData, more: &[Value]) -> Value {
    let mut args = Vec::with_capacity(c.args.len() + more.len());
    args.extend_from_slice(&c.args);
    args.extend_from_slice(more);
    Value::Closure(Rc::new(ClosureData {
        proto: Rc::clone(&c.proto),
        args,
        captured: Rc::clone(&c.captured),
        group: c.group.clone(),
    }))
}

/// A host function given fewer arguments than it takes.
fn partial_native(n: &NativeFn, more: &[Value]) -> Value {
    let mut args = n.args.clone();
    args.extend_from_slice(more);
    Value::Native(Rc::new(NativeFn {
        name: n.name.clone(),
        arity: n.arity,
        args,
        func: Rc::clone(&n.func),
    }))
}

/// `☇∄`: a call of something that is not a function.
fn not_a_function(value: &Value, span: Span) -> Raised {
    let message = format!("attempted to call a non-function value: {value:?}");
    Raised(err_value(span, message))
}

/// `fv(a)`, for a native calling the program.
pub(super) fn apply(fv: &Value, a: Value) -> EvalResult {
    match fv {
        Value::Closure(c) if c.proto.arity as usize == c.args.len() + 1 => enter(c, [a]),
        Value::Closure(c) => Ok(partial(c, &[a])),
        Value::Native(n) if n.arity as usize > n.args.len() + 1 => Ok(partial_native(n, &[a])),
        Value::Native(n) if n.args.is_empty() => {
            call_native(n, &mut [a], context::outer().0, Span::default())
        }
        Value::Native(n) => {
            let mut args = n.args.clone();
            args.push(a);
            call_native(n, &mut args, context::outer().0, Span::default())
        }
        other => Err(not_a_function(other, Span::default())),
    }
}

/// `fv(a)(b)`.
pub(super) fn apply_two(fv: &Value, a: Value, b: Value) -> EvalResult {
    match fv {
        Value::Closure(c) if c.proto.arity as usize == c.args.len() + 2 => enter(c, [a, b]),
        _ => apply(&apply(fv, a)?, b),
    }
}

/// The register `$r` of the running frame.
macro_rules! reg {
    ($vm:ident, $f:ident, $r:expr) => {
        $vm.stack[$f.base + $r as usize]
    };
}

/// An integer instruction with its common case inline.
macro_rules! int_op {
    ($vm:ident, $f:ident, $op:expr, $checked:ident, $dst:expr, $a:expr, $rhs:expr) => {{
        let fast = match (&reg!($vm, $f, $a), &$rhs) {
            (Value::Int(x), Value::Int(y)) => x.$checked(*y),
            _ => None,
        };
        match fast {
            // Overwriting an integer in place skips the drop of what was there.
            Some(n) => match &mut reg!($vm, $f, $dst) {
                Value::Int(slot) => *slot = n,
                other => *other = Value::Int(n),
            },
            None => {
                let lhs = reg!($vm, $f, $a).clone();
                let out = eval_binop($op, lhs, $rhs.clone(), $f.proto.spans[$f.pc - 1])?;
                reg!($vm, $f, $dst) = out;
            }
        }
    }};
}

/// Whether a relational operator holds.
fn holds(cmp: Cmp, a: &Value, b: &Value, span: Span) -> Result<bool, Raised> {
    if let (Value::Int(a), Value::Int(b)) = (a, b) {
        return Ok(holds_int(cmp, *a, *b));
    }
    let op = match cmp {
        Cmp::Eq => BinOp::Eq,
        Cmp::Ne => BinOp::NotEq,
        Cmp::Lt => BinOp::Lt,
        Cmp::Le => BinOp::Le,
        Cmp::Gt => BinOp::Gt,
        Cmp::Ge => BinOp::Ge,
    };
    eval_binop(op, a.clone(), b.clone(), span).map(|v| matches!(v, Value::Bool(true)))
}

/// [`holds`] for two integers.
fn holds_int(cmp: Cmp, a: i64, b: i64) -> bool {
    match cmp {
        Cmp::Eq => a == b,
        Cmp::Ne => a != b,
        Cmp::Lt => a < b,
        Cmp::Le => a <= b,
        Cmp::Gt => a > b,
        Cmp::Ge => a >= b,
    }
}

/// The value a closure captures from `source`.
fn read(source: Source, stack: &[Value], f: &Frame) -> Value {
    match source {
        Source::Local(slot) => stack[f.base + slot as usize].clone(),
        Source::Captured(i) => f.captured[i as usize].clone(),
        Source::Sibling(i) => f
            .group
            .as_ref()
            .map_or(Value::Unit, |g| member(g, i as usize)),
    }
}

/// The closure for member `i` of `group`.
fn member(group: &Rc<Group>, i: usize) -> Value {
    Value::Closure(Rc::new(ClosureData {
        proto: Rc::clone(&group.members[i]),
        args: Vec::new(),
        captured: Rc::clone(&group.captured),
        group: Some(Rc::clone(group)),
    }))
}

/// Calls a host function with all its arguments.
fn call_native(f: &NativeFn, args: &mut [Value], depth: usize, span: Span) -> EvalResult {
    let inside = depth + NATIVE_DEPTH_COST;
    let before = context::outer();
    if inside > context::limit() || before.1 >= MAX_NATIVE_NESTING {
        return Err(Raised(limit_error(span)));
    }
    context::set_outer((inside, before.1 + 1));
    let out = (f.func)(args);
    context::set_outer(before);
    out
}

impl Vm {
    /// Runs instructions until `f` returns or raises.
    fn execute(&mut self, mut f: Frame) -> EvalResult {
        loop {
            let ran = if watch::is_watching() {
                self.step::<true>(&mut f)
            } else {
                self.step::<false>(&mut f)
            };
            match ran {
                Ok(v) => return Ok(v),
                Err(Raised(payload)) => {
                    let handled = self.handlers.pop();
                    context::record_trace(
                        std::iter::once(&f)
                            .chain(self.callers.iter().rev())
                            .flat_map(frames_of),
                    );
                    let Some(handler) = handled else {
                        return Err(Raised(payload));
                    };
                    context::end_trace();
                    if handler.depth < self.callers.len() {
                        self.callers.truncate(handler.depth + 1);
                        if let Some(caller) = self.callers.pop() {
                            f = caller;
                        }
                    }
                    reg!(self, f, handler.slot) = payload;
                    f.pc = handler.to as usize;
                }
            }
        }
    }

    /// Frames in use, this one included, plus those of the natives around.
    pub(super) fn depth(&self) -> usize {
        self.outer + self.callers.len() + 1
    }

    /// Makes `callee`, whose arguments are already at its base, the running
    /// frame.
    #[inline(always)]
    #[allow(clippy::inline_always)]
    fn push(&mut self, f: &mut Frame, callee: Frame) -> Result<(), Raised> {
        let span = callee.call_site.unwrap_or_default();
        if self.depth() >= self.limit {
            return Err(Raised(limit_error(span)));
        }
        self.reserve(callee.base + callee.proto.registers as usize);
        self.callers.push(std::mem::replace(f, callee));
        Ok(())
    }

    /// Grows the register stack to at least `len`.
    #[inline(always)]
    #[allow(clippy::inline_always)]
    fn reserve(&mut self, len: usize) {
        if self.stack.len() < len {
            self.stack.resize(len, Value::Unit);
        }
    }

    /// Moves `argc` values from `from` down to `to`.
    #[inline]
    fn slide(&mut self, from: usize, to: usize, argc: usize) {
        if from != to {
            for i in 0..argc {
                self.stack.swap(from + i, to + i);
            }
        }
    }

    /// Returns `value` from the running frame. `Some` ends the evaluation.
    fn ret(&mut self, f: &mut Frame, value: Value) -> Result<Option<Value>, Raised> {
        if !f.then.is_empty() {
            // Over-application: the result takes the remaining arguments.
            let rest = std::mem::take(&mut f.then);
            let base = f.base;
            self.reserve(base + 1 + rest.len());
            let argc = rest.len();
            self.stack[base] = value;
            for (slot, arg) in self.stack[base + 1..].iter_mut().zip(rest) {
                *slot = arg;
            }
            return self.call(f, base, argc, None, f.call_site.unwrap_or_default());
        }
        match self.callers.pop() {
            Some(caller) => {
                let dst = f.dst;
                *f = caller;
                self.stack[dst] = value;
                Ok(None)
            }
            None => Ok(Some(value)),
        }
    }

    /// Calls the value at `at` with the `argc` values after it. With a `dst`
    /// the result goes there and the running frame continues; without one it
    /// is a tail call. `Some` ends the evaluation.
    fn call(
        &mut self,
        f: &mut Frame,
        at: usize,
        argc: usize,
        dst: Option<usize>,
        span: Span,
    ) -> Result<Option<Value>, Raised> {
        let callee = std::mem::replace(&mut self.stack[at], Value::Unit);
        match &callee {
            Value::Closure(c) => {
                let arity = c.proto.arity as usize;
                let missing = arity - c.args.len();
                if argc < missing {
                    let value = partial(c, &self.stack[at + 1..at + 1 + argc]);
                    return self.deliver(f, value, dst);
                }
                let extra: Vec<Value> = if argc > missing {
                    self.stack[at + 1 + missing..at + 1 + argc].to_vec()
                } else {
                    Vec::new()
                };
                // A tail call takes over the frame; its arguments come first
                // so that nothing they need is overwritten.
                let base = match dst {
                    Some(_) => at + 1,
                    None => f.base,
                };
                self.reserve(base + (c.proto.registers as usize).max(c.args.len() + missing));
                self.slide(at + 1, base, missing);
                if !c.args.is_empty() {
                    for i in (0..missing).rev() {
                        self.stack.swap(base + i, base + c.args.len() + i);
                    }
                    for (slot, arg) in self.stack[base..].iter_mut().zip(&c.args) {
                        *slot = arg.clone();
                    }
                }
                let proto = Rc::clone(&c.proto);
                let captured = Rc::clone(&c.captured);
                let group = c.group.clone();
                if let Some(dst) = dst {
                    let next = Frame {
                        proto,
                        pc: 0,
                        base,
                        captured,
                        group,
                        dst,
                        then: extra.into(),
                        call_site: Some(span),
                    };
                    self.push(f, next)?;
                } else {
                    self.reserve(base + proto.registers as usize);
                    f.proto = proto;
                    f.pc = 0;
                    f.captured = captured;
                    f.group = group;
                    f.call_site = Some(span);
                    if !extra.is_empty() {
                        f.then = extra
                            .into_iter()
                            .chain(std::mem::take(&mut f.then))
                            .collect();
                    }
                }
                Ok(None)
            }
            Value::Native(n) => {
                let arity = n.arity as usize;
                let missing = arity - n.args.len();
                if argc < missing {
                    let value = partial_native(n, &self.stack[at + 1..at + 1 + argc]);
                    return self.deliver(f, value, dst);
                }
                let depth = self.depth();
                let given = &mut self.stack[at + 1..at + 1 + missing];
                let out = if n.args.is_empty() {
                    call_native(n, given, depth, span)
                } else {
                    let mut args = n.args.clone();
                    args.extend_from_slice(given);
                    call_native(n, &mut args, depth, span)
                }
                .inspect_err(|_| mark_raise(span))?;
                if argc > missing {
                    let left = argc - missing;
                    self.stack[at] = out;
                    for i in 0..left {
                        self.stack.swap(at + 1 + i, at + 1 + missing + i);
                    }
                    return self.call(f, at, left, dst, span);
                }
                self.deliver(f, out, dst)
            }
            other => Err(not_a_function(other, span)),
        }
    }

    /// Calls top-level `g` with the `argc` values after `base`, entering a
    /// plain function of that arity without copying its closure.
    #[inline(always)]
    #[allow(clippy::inline_always)]
    fn call_global(
        &mut self,
        f: &mut Frame,
        g: u32,
        base: Reg,
        argc: u32,
        dst: Option<usize>,
        keep: u32,
    ) -> Result<Option<Value>, Raised> {
        let span = f.proto.spans[f.pc - 1];
        let at = f.base + base as usize;
        let cell = &f.proto.globals[g as usize];
        let value = cell.value.borrow();
        let plain = match value.as_ref() {
            Some(Value::Closure(c))
                if c.args.is_empty() && c.group.is_none() && c.proto.arity == argc =>
            {
                Some(c)
            }
            _ => None,
        };
        let kept = |i: u32| i < u32::BITS && keep & (1 << i) != 0;
        // Self-recursion keeps the frame's own code and captures.
        let is_self = dst.is_none()
            && plain.is_some_and(|c| {
                Rc::ptr_eq(&c.proto, &f.proto) && Rc::ptr_eq(&c.captured, &f.captured)
            });
        if is_self {
            drop(value);
            for i in 0..argc {
                if !kept(i) {
                    self.stack.swap(at + 1 + i as usize, f.base + i as usize);
                }
            }
            f.pc = 0;
            f.group = None;
            f.call_site = Some(span);
            return Ok(None);
        }
        // Anything else needs every argument in its place. The frame is being
        // left, so they are moved, which keeps a collection unshared.
        for i in (0..argc).filter(|i| kept(*i)) {
            let param = std::mem::replace(&mut self.stack[f.base + i as usize], Value::Unit);
            self.stack[at + 1 + i as usize] = param;
        }
        let Some(c) = plain else {
            let Some(callee) = value.clone() else {
                let message = format!("unbound variable '{}'", cell.name);
                return Err(Raised(err_value(span, message)));
            };
            drop(value);
            self.stack[at] = callee;
            return self.call(f, at, argc as usize, dst, span);
        };
        let (proto, captured) = (Rc::clone(&c.proto), Rc::clone(&c.captured));
        drop(value);
        if let Some(dst) = dst {
            let next = Frame {
                proto,
                pc: 0,
                base: at + 1,
                captured,
                group: None,
                dst,
                then: Box::default(),
                call_site: Some(span),
            };
            self.push(f, next)?;
        } else {
            self.slide(at + 1, f.base, argc as usize);
            self.reserve(f.base + proto.registers as usize);
            f.proto = proto;
            f.pc = 0;
            f.captured = captured;
            f.group = None;
            f.call_site = Some(span);
        }
        Ok(None)
    }

    /// The result of a call that needed no frame.
    fn deliver(
        &mut self,
        f: &mut Frame,
        value: Value,
        dst: Option<usize>,
    ) -> Result<Option<Value>, Raised> {
        match dst {
            Some(dst) => {
                self.stack[dst] = value;
                Ok(None)
            }
            None => self.ret(f, value),
        }
    }

    /// Runs from `f` until the entry frame returns or something is raised.
    fn step<const WATCHED: bool>(&mut self, f: &mut Frame) -> EvalResult {
        loop {
            if WATCHED {
                watch::notify(self, f);
            }
            let op = f.proto.code[f.pc];
            f.pc += 1;
            match op {
                Op::Move { dst, src } => {
                    let v = reg!(self, f, src).clone();
                    reg!(self, f, dst) = v;
                }
                Op::Take { dst, src } => {
                    let v = std::mem::replace(&mut reg!(self, f, src), Value::Unit);
                    reg!(self, f, dst) = v;
                }
                Op::Int { dst, value } => reg!(self, f, dst) = Value::Int(i64::from(value)),
                Op::Const { dst, k } => {
                    let v = f.proto.consts[k as usize].clone();
                    reg!(self, f, dst) = v;
                }
                Op::Captured { dst, index } => {
                    let v = f.captured[index as usize].clone();
                    reg!(self, f, dst) = v;
                }
                Op::Sibling { dst, index } => {
                    let v = read(Source::Sibling(index), &self.stack, f);
                    reg!(self, f, dst) = v;
                }
                Op::Global { dst, g } => {
                    let cell = &f.proto.globals[g as usize];
                    let Some(v) = cell.value.borrow().clone() else {
                        let message = format!("unbound variable '{}'", cell.name);
                        return Err(Raised(err_value(f.proto.spans[f.pc - 1], message)));
                    };
                    reg!(self, f, dst) = v;
                }
                Op::Unbound { name } => {
                    let message = format!("unbound variable '{}'", f.proto.names[name as usize]);
                    return Err(Raised(err_value(f.proto.spans[f.pc - 1], message)));
                }
                Op::Closure { dst, child } => {
                    let (proto, captures) = &f.proto.children[child as usize];
                    let v = Value::Closure(Rc::new(ClosureData {
                        proto: Rc::clone(proto),
                        args: Vec::new(),
                        captured: captures.iter().map(|s| read(*s, &self.stack, f)).collect(),
                        group: None,
                    }));
                    reg!(self, f, dst) = v;
                }
                Op::Group { slot, group } => {
                    let proto = &f.proto.groups[group as usize];
                    let built = Rc::new(Group {
                        members: Rc::clone(&proto.members),
                        captured: proto
                            .captures
                            .iter()
                            .map(|s| read(*s, &self.stack, f))
                            .collect(),
                    });
                    for i in 0..built.members.len() {
                        reg!(self, f, slot + i as u32) = member(&built, i);
                    }
                }
                Op::Call { dst, base, argc } => {
                    let span = f.proto.spans[f.pc - 1];
                    let (at, dst) = (f.base + base as usize, f.base + dst as usize);
                    if let Some(v) = self.call(f, at, argc as usize, Some(dst), span)? {
                        return Ok(v);
                    }
                }
                Op::TailCall { base, argc } => {
                    let span = f.proto.spans[f.pc - 1];
                    let at = f.base + base as usize;
                    if let Some(v) = self.call(f, at, argc as usize, None, span)? {
                        return Ok(v);
                    }
                }
                Op::CallGlobal { dst, g, base, argc } => {
                    let dst = f.base + dst as usize;
                    if let Some(v) = self.call_global(f, g, base, argc, Some(dst), 0)? {
                        return Ok(v);
                    }
                }
                Op::TailGlobal {
                    g,
                    base,
                    argc,
                    keep,
                } => {
                    if let Some(v) = self.call_global(f, g, base, argc, None, keep)? {
                        return Ok(v);
                    }
                }
                Op::CallSibling { dst, member, base } => {
                    let Some(group) = f.group.clone() else {
                        return Err(Raised(non_exhaustive_match()));
                    };
                    let next = Frame {
                        proto: Rc::clone(&group.members[member as usize]),
                        pc: 0,
                        base: f.base + base as usize,
                        captured: Rc::clone(&group.captured),
                        group: Some(group),
                        dst: f.base + dst as usize,
                        then: Box::default(),
                        call_site: Some(f.proto.spans[f.pc - 1]),
                    };
                    self.push(f, next)?;
                }
                Op::TailSibling { member, base, argc } => {
                    let Some(group) = &f.group else {
                        return Err(Raised(non_exhaustive_match()));
                    };
                    let proto = Rc::clone(&group.members[member as usize]);
                    let span = f.proto.spans[f.pc - 1];
                    self.slide(f.base + base as usize, f.base, argc as usize);
                    self.reserve(f.base + proto.registers as usize);
                    // Same group, so the captures stay.
                    f.proto = proto;
                    f.pc = 0;
                    f.call_site = Some(span);
                }
                Op::OnArray {
                    op,
                    dst,
                    native,
                    base,
                } => {
                    let first = f.base + base as usize;
                    let v = if let Some(v) = self.array_op(op, first) {
                        v
                    } else {
                        let span = f.proto.spans[f.pc - 1];
                        let depth = self.depth();
                        call_native(
                            &f.proto.natives[native as usize],
                            &mut self.stack[first..first + op.arity() as usize],
                            depth,
                            span,
                        )
                        .inspect_err(|_| mark_raise(span))?
                    };
                    reg!(self, f, dst) = v;
                }
                Op::Native {
                    dst,
                    native,
                    base,
                    argc,
                } => {
                    let span = f.proto.spans[f.pc - 1];
                    let first = f.base + base as usize;
                    let depth = self.depth();
                    let v = call_native(
                        &f.proto.natives[native as usize],
                        &mut self.stack[first..first + argc as usize],
                        depth,
                        span,
                    )
                    .inspect_err(|_| mark_raise(span))?;
                    reg!(self, f, dst) = v;
                }
                Op::Return { src } => {
                    let v = std::mem::replace(&mut reg!(self, f, src), Value::Unit);
                    if let Some(v) = self.ret(f, v)? {
                        return Ok(v);
                    }
                }
                Op::Jump { to } => f.pc = to as usize,
                Op::Unless { src, to } => {
                    if !matches!(reg!(self, f, src), Value::Bool(true)) {
                        f.pc = to as usize;
                    }
                }
                Op::UnlessCmp { cmp, a, b, to } => {
                    let span = f.proto.spans[f.pc - 1];
                    if !holds(cmp, &reg!(self, f, a), &reg!(self, f, b), span)? {
                        f.pc = to as usize;
                    }
                }
                Op::UnlessCmpInt { cmp, a, b, to } => {
                    let held = match &reg!(self, f, a) {
                        Value::Int(a) => holds_int(cmp, *a, i64::from(b)),
                        other => holds(
                            cmp,
                            other,
                            &Value::Int(i64::from(b)),
                            f.proto.spans[f.pc - 1],
                        )?,
                    };
                    if !held {
                        f.pc = to as usize;
                    }
                }
                Op::UnlessCon {
                    src,
                    tag,
                    arity,
                    to,
                } => {
                    let tag = &f.proto.tags[tag as usize];
                    let matched = matches!(&reg!(self, f, src), Value::Adt(v)
                        if (Rc::ptr_eq(&v.tag, tag) || *v.tag == **tag)
                            && v.args.len() == arity as usize);
                    if !matched {
                        f.pc = to as usize;
                    }
                }
                Op::UnlessLit { src, k, to } => {
                    if !f.proto.consts[k as usize].structural_eq(&reg!(self, f, src)) {
                        f.pc = to as usize;
                    }
                }
                Op::Arg { dst, src, index } => {
                    let v = match &reg!(self, f, src) {
                        Value::Adt(v) => v.args[index as usize].clone(),
                        _ => return Err(Raised(non_exhaustive_match())),
                    };
                    reg!(self, f, dst) = v;
                }
                Op::Add { dst, a, b } => {
                    int_op!(self, f, BinOp::Add, checked_add, dst, a, reg!(self, f, b));
                }
                Op::Sub { dst, a, b } => {
                    int_op!(self, f, BinOp::Sub, checked_sub, dst, a, reg!(self, f, b));
                }
                Op::Mul { dst, a, b } => {
                    int_op!(self, f, BinOp::Mul, checked_mul, dst, a, reg!(self, f, b));
                }
                Op::AddInt { dst, a, b } => {
                    let b = Value::Int(i64::from(b));
                    int_op!(self, f, BinOp::Add, checked_add, dst, a, b);
                }
                Op::SubInt { dst, a, b } => {
                    let b = Value::Int(i64::from(b));
                    int_op!(self, f, BinOp::Sub, checked_sub, dst, a, b);
                }
                Op::Mod { dst, a, b } => {
                    int_op!(self, f, BinOp::Mod, checked_rem, dst, a, reg!(self, f, b));
                }
                Op::ModInt { dst, a, b } => {
                    let b = Value::Int(i64::from(b));
                    int_op!(self, f, BinOp::Mod, checked_rem, dst, a, b);
                }
                Op::Compare { cmp, dst, a, b } => {
                    let span = f.proto.spans[f.pc - 1];
                    let v = holds(cmp, &reg!(self, f, a), &reg!(self, f, b), span)?;
                    reg!(self, f, dst) = Value::Bool(v);
                }
                Op::Binary { op, dst, a, b } => {
                    let (a, b) = (reg!(self, f, a).clone(), reg!(self, f, b).clone());
                    let v = eval_binop(op, a, b, f.proto.spans[f.pc - 1])?;
                    reg!(self, f, dst) = v;
                }
                Op::Unary { op, dst, src } => {
                    let v = eval_unop(op, &reg!(self, f, src), f.proto.spans[f.pc - 1])?;
                    reg!(self, f, dst) = v;
                }
                Op::Cell { dst, src } => {
                    let v = reg!(self, f, src).clone();
                    reg!(self, f, dst) = Value::Cell(Rc::new(RefCell::new(v)));
                }
                Op::Read { dst, src } => {
                    let v = match &reg!(self, f, src) {
                        Value::Cell(c) => c.borrow().clone(),
                        other => {
                            let message = format!("attempted to read a non-cell value: {other:?}");
                            return Err(Raised(err_value(f.proto.spans[f.pc - 1], message)));
                        }
                    };
                    reg!(self, f, dst) = v;
                }
                Op::Write { dst, cell, src } => {
                    let v = reg!(self, f, src).clone();
                    match &reg!(self, f, cell) {
                        Value::Cell(c) => {
                            *c.borrow_mut() = v;
                            crate::cycles::note_write(c);
                        }
                        other => {
                            let message =
                                format!("attempted to rebind a non-cell value: {other:?}");
                            return Err(Raised(err_value(f.proto.spans[f.pc - 1], message)));
                        }
                    }
                    reg!(self, f, dst) = Value::Unit;
                }
                Op::Construct {
                    dst,
                    tag,
                    base,
                    argc,
                } => {
                    let tag = Rc::clone(&f.proto.tags[tag as usize]);
                    let v = Value::adt(tag, self.row(f, base, argc));
                    reg!(self, f, dst) = v;
                }
                Op::Array { dst, base, len } => {
                    let v = Value::Array(PVec::from_vec(self.row(f, base, len)));
                    reg!(self, f, dst) = v;
                }
                Op::Index { dst, array, index } => {
                    let span = f.proto.spans[f.pc - 1];
                    let v = eval_index(&reg!(self, f, array), &reg!(self, f, index), span)?;
                    reg!(self, f, dst) = v;
                }
                Op::Field { dst, src, field } => {
                    let (name, cache) = &f.proto.fields[field as usize];
                    let span = f.proto.spans[f.pc - 1];
                    let v = eval_field(&reg!(self, f, src), name, cache, span)?;
                    reg!(self, f, dst) = v;
                }
                Op::Update {
                    dst,
                    src,
                    update,
                    base,
                } => {
                    let names = &f.proto.updates[update as usize];
                    let values = self.row(f, base, names.len() as u32);
                    let fields = names
                        .iter()
                        .zip(values)
                        .map(|((name, cache), v)| (name, cache, v))
                        .collect();
                    let span = f.proto.spans[f.pc - 1];
                    let v = eval_update(&reg!(self, f, src), fields, span)?;
                    reg!(self, f, dst) = v;
                }
                Op::Raise { src } => {
                    mark_raise(f.proto.spans[f.pc - 1]);
                    return Err(Raised(reg!(self, f, src).clone()));
                }
                Op::Handler { slot, to } => self.handlers.push(Handler {
                    depth: self.callers.len(),
                    slot,
                    to,
                }),
                Op::PopHandler => {
                    self.handlers.pop();
                }
                Op::NoMatch => return Err(Raised(non_exhaustive_match())),
                Op::Dispatch => {
                    let value = reg!(self, f, 0).clone();
                    let found = f.proto.table.as_ref().and_then(|table| {
                        crate::variants::type_key(&value)
                            .and_then(|key| table.borrow().get(key.as_ref()).cloned())
                    });
                    let Some(implementation) = found else {
                        let message =
                            format!("no implementation of '{}' for {value:?}", f.proto.name);
                        return Err(Raised(err_value(f.call_site.unwrap_or_default(), message)));
                    };
                    reg!(self, f, 1) = value;
                    reg!(self, f, 0) = implementation;
                }
            }
        }
    }

    /// The plain case of `op` on the temporaries at `first`, consuming them;
    /// `None`, with them untouched, for anything the host must report.
    fn array_op(&mut self, op: ArrayOp, first: usize) -> Option<Value> {
        let Value::Array(array) = &self.stack[first] else {
            return None;
        };
        let at = match op {
            ArrayOp::Len => return Some(Value::Int(array.len() as i64)),
            ArrayOp::Push => None,
            ArrayOp::Set => match self.stack[first + 1] {
                Value::Int(i) => Some(usize::try_from(i).ok().filter(|i| *i < array.len())?),
                _ => return None,
            },
        };
        let array = array.clone();
        // The only other reference, so an unshared array is updated in place.
        self.stack[first] = Value::Unit;
        let from = first + if at.is_some() { 2 } else { 1 };
        let value = std::mem::replace(&mut self.stack[from], Value::Unit);
        match at {
            Some(i) => array.set(i, value).map(Value::Array),
            None => Some(Value::Array(array.push(value))),
        }
    }

    /// Moves `len` temporaries out of the frame.
    fn row(&mut self, f: &Frame, base: Reg, len: u32) -> Vec<Value> {
        let first = f.base + base as usize;
        self.stack[first..first + len as usize]
            .iter_mut()
            .map(|v| std::mem::replace(v, Value::Unit))
            .collect()
    }
}
