//! The resolved tree to instructions (`ADR-032`).
//!
//! Registers below `slots` are the tree's own slots; temporaries are taken
//! above them like a stack, so a call's arguments are always the topmost
//! registers and can become the callee's frame.

use super::code::{ArrayOp, Cmp, GroupProto, Inlined, Op, Proto, Reg, Table};
use super::watch::{At, Var};
use crate::ir::{Arm, Member, Names, Node, Pat, Source};
use crate::value::Value;
use crate::variants::FieldCache;
use obfusku_core::ast::{BinOp, UnOp};
use obfusku_diagnostics::Span;
use std::rc::Rc;

/// Lowers a top-level expression.
pub(super) fn lower(node: &Node, at: Span) -> Rc<Proto> {
    let names = Names {
        span: at,
        ..Names::default()
    };
    function(Rc::from("λ"), 0, slots_needed(node), node, &[], &names)
}

/// Compiles one function body to a [`Proto`].
fn function(
    name: Rc<str>,
    arity: u32,
    slots: u32,
    body: &Node,
    siblings: &[u32],
    names: &Names,
) -> Rc<Proto> {
    let mut f = Lowerer {
        proto: Proto {
            name,
            arity,
            registers: slots.max(arity),
            code: Vec::new(),
            spans: Vec::new(),
            consts: Vec::new(),
            tags: Vec::new(),
            globals: Vec::new(),
            names: Vec::new(),
            natives: Vec::new(),
            children: Vec::new(),
            groups: Vec::new(),
            fields: Vec::new(),
            updates: Vec::new(),
            table: None,
            vars: Vec::new(),
            inlined: Vec::new(),
        },
        here: names.span,
        top: slots.max(arity),
        siblings: siblings.to_vec(),
        unboxed: Vec::new(),
        loops: Vec::new(),
    };
    for (slot, param) in (0..).zip(&names.params) {
        f.proto.vars.push(Var {
            name: Rc::clone(param),
            at: At::Register(slot),
            from: 0,
            to: u32::MAX,
        });
    }
    for (index, captured) in (0..).zip(&names.captures) {
        f.proto.vars.push(Var {
            name: Rc::clone(captured),
            at: At::Captured(index),
            from: 0,
            to: u32::MAX,
        });
    }
    f.tail(body);
    if !super::watch::is_keeping() {
        super::last_use::take_dead_moves(&mut f.proto);
    }
    Rc::new(f.proto)
}

/// The function an interface method is: it looks its implementation up by
/// its first argument and tail calls it.
pub(super) fn dispatcher(name: Rc<str>, table: Rc<Table>) -> Rc<Proto> {
    let mut proto = function(name, 1, 1, &Node::Lit(Value::Unit), &[], &Names::default());
    if let Some(p) = Rc::get_mut(&mut proto) {
        p.registers = 2;
        p.code = vec![Op::Dispatch, Op::TailCall { base: 0, argc: 1 }];
        p.spans = vec![Span::default(); 2];
        p.table = Some(table);
    }
    proto
}

/// The slots a top-level expression binds outside any function.
fn slots_needed(node: &Node) -> u32 {
    let mut most = 0;
    let mut pending = vec![node];
    while let Some(node) = pending.pop() {
        most = most.max(match node {
            Node::Let { slot, .. } | Node::Catch { slot, .. } | Node::Loop { slot, .. } => slot + 1,
            Node::LetRec { slot, members, .. } => slot + members.len() as u32,
            Node::Match { arms, .. } => arms.iter().map(|a| a.slot + a.vars).max().unwrap_or(0),
            _ => 0,
        });
        pending.extend(node.children());
    }
    most
}

/// Whether `node` uses `slot` other than to read or rebind the cell in it, so
/// the cell has to exist.
fn escapes(node: &Node, slot: u32) -> bool {
    let is_slot = |n: &Node| matches!(n, Node::Local(s) if *s == slot);
    let mut pending = vec![node];
    while let Some(node) = pending.pop() {
        match node {
            Node::Local(s) if *s == slot => return true,
            Node::Lambda { captures, .. } | Node::LetRec { captures, .. }
                if captures.contains(&Source::Local(slot)) =>
            {
                return true;
            }
            _ => {}
        }
        match node {
            Node::MutRead(cell, _) if is_slot(cell) => {}
            Node::MutRebind { cell, value, .. } if is_slot(cell) => pending.push(value),
            _ => pending.extend(node.children()),
        }
    }
    false
}

/// Whether evaluating `node` can neither run other code nor read a cell, so
/// it may be evaluated before the function it is an argument of runs.
fn is_inert(node: &Node) -> bool {
    match node {
        Node::Local(_)
        | Node::Captured(_)
        | Node::Sibling(_)
        | Node::Global(..)
        | Node::Lit(_)
        | Node::Lambda { .. } => true,
        // Arithmetic can raise; comparison and logic cannot.
        Node::Binary { op, lhs, rhs, .. } => {
            (comparison(*op).is_some() || *op == BinOp::Xor) && is_inert(lhs) && is_inert(rhs)
        }
        Node::Unary {
            op: UnOp::Not,
            operand,
            ..
        } => is_inert(operand),
        Node::Constructor { args, .. } => args.iter().all(is_inert),
        Node::Array(items) => items.iter().all(is_inert),
        _ => false,
    }
}

/// The comparison instruction for `op`, if it has one.
fn comparison(op: BinOp) -> Option<Cmp> {
    Some(match op {
        BinOp::Eq => Cmp::Eq,
        BinOp::NotEq => Cmp::Ne,
        BinOp::Lt => Cmp::Lt,
        BinOp::Le => Cmp::Le,
        BinOp::Gt => Cmp::Gt,
        BinOp::Ge => Cmp::Ge,
        _ => return None,
    })
}

/// `node` as an integer that fits in an instruction.
fn small_int(node: &Node) -> Option<i32> {
    match node {
        Node::Lit(Value::Int(i)) => i32::try_from(*i).ok(),
        _ => None,
    }
}

/// `⟡ c { ◉ → a ⟢ ◎ → b }` in either order, the second arm possibly `_`.
fn as_branch(arms: &[Arm]) -> Option<(&Node, &Node)> {
    let [first, second] = arms else { return None };
    let Pat::Lit(Value::Bool(value)) = first.pattern else {
        return None;
    };
    match second.pattern {
        Pat::Lit(Value::Bool(other)) if other != value => {}
        Pat::Wild => {}
        _ => return None,
    }
    Some(if value {
        (&first.result, &second.result)
    } else {
        (&second.result, &first.result)
    })
}

/// The state of one function being compiled.
struct Lowerer {
    /// The function built so far.
    proto: Proto,
    /// The next free temporary.
    top: Reg,
    /// Arity of each member of the running group, empty outside one.
    siblings: Vec<u32>,
    /// Slots that hold a mutable variable itself, not a cell.
    unboxed: Vec<Reg>,
    /// `(slot, first instruction)` of each enclosing loop.
    loops: Vec<(Reg, u32)>,
    /// What instructions without a place of their own are attributed to.
    here: Span,
}

impl Lowerer {
    /// Appends an instruction with its source and returns its position.
    fn emit(&mut self, op: Op, span: Span) -> usize {
        self.proto.code.push(op);
        let span = if span == Span::default() {
            self.here
        } else {
            span
        };
        self.proto.spans.push(span);
        self.proto.code.len() - 1
    }

    /// [`Self::emit`] for an instruction that cannot fail.
    fn op(&mut self, op: Op) -> usize {
        self.emit(op, Span::default())
    }

    /// Points the jump at `at` to the next instruction.
    fn land(&mut self, at: usize) {
        let target = self.proto.code.len() as u32;
        self.proto.code[at] = self.proto.code[at].jumping_to(target);
    }

    /// Reserves `n` consecutive registers.
    fn take(&mut self, n: u32) -> Reg {
        let first = self.top;
        self.top += n;
        self.proto.registers = self.proto.registers.max(self.top);
        first
    }

    /// The index of a constant.
    fn constant(&mut self, value: Value) -> u32 {
        self.proto.consts.push(value);
        self.proto.consts.len() as u32 - 1
    }

    /// The index of a constructor name.
    fn tag(&mut self, tag: &Rc<str>) -> u32 {
        self.proto.tags.push(Rc::clone(tag));
        self.proto.tags.len() as u32 - 1
    }

    /// A register holding `node`: its own slot, else a new temporary.
    fn operand(&mut self, node: &Node) -> Reg {
        if let Node::Local(slot) = node {
            return *slot;
        }
        let reg = self.take(1);
        self.value(node, reg);
        reg
    }

    /// The slot of the variable `cell` names, if it has no cell.
    fn unboxed(&self, cell: &Node) -> Option<Reg> {
        match cell {
            Node::Local(slot) if self.unboxed.contains(slot) => Some(*slot),
            _ => None,
        }
    }

    /// [`operand`](Self::operand) of an instruction that runs right after
    /// `later` is evaluated: a variable is read where it lives when nothing
    /// in between can rebind it.
    fn source(&mut self, node: &Node, later: Option<&Node>) -> Reg {
        let pure = |n: &Node| match n {
            Node::Local(_) | Node::Captured(_) | Node::Lit(_) => true,
            Node::MutRead(cell, _) => self.unboxed(cell).is_some(),
            _ => false,
        };
        if let Node::MutRead(cell, _) = node
            && let Some(slot) = self.unboxed(cell)
            && later.is_none_or(pure)
        {
            return slot;
        }
        self.operand(node)
    }

    /// `nodes` in consecutive new temporaries; returns the first.
    fn row<'a>(&mut self, nodes: impl ExactSizeIterator<Item = &'a Node>) -> Reg {
        let base = self.take(nodes.len() as u32);
        for (reg, node) in (base..).zip(nodes) {
            self.value(node, reg);
        }
        base
    }

    /// Runs `inner` with `name` visible in `register`.
    fn naming(&mut self, name: &Rc<str>, register: Reg, inner: impl FnOnce(&mut Self)) {
        let var = self.proto.vars.len();
        self.proto.vars.push(Var {
            name: Rc::clone(name),
            at: At::Register(register),
            from: self.proto.code.len() as u32,
            to: u32::MAX,
        });
        inner(self);
        self.proto.vars[var].to = self.proto.code.len() as u32;
    }

    /// Runs `inner` as the body of the function `name`, written at `at` and
    /// copied over `call`.
    fn copied(&mut self, name: &Rc<str>, call: Span, at: Span, inner: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.here, at);
        let from = self.proto.code.len() as u32;
        inner(self);
        self.proto.inlined.push(Inlined {
            from,
            to: self.proto.code.len() as u32,
            name: Rc::clone(name),
            call,
        });
        self.here = outer;
    }

    /// Code leaving the value of `node` in `dst`.
    fn value(&mut self, node: &Node, dst: Reg) {
        let mark = self.top;
        match node {
            Node::Local(src) => {
                if *src != dst {
                    self.op(Op::Move { dst, src: *src });
                }
            }
            Node::Captured(index) => {
                self.op(Op::Captured { dst, index: *index });
            }
            Node::Sibling(index) => {
                self.op(Op::Sibling { dst, index: *index });
            }
            Node::Global(cell, span) => {
                self.proto.globals.push(Rc::clone(cell));
                let g = self.proto.globals.len() as u32 - 1;
                self.emit(Op::Global { dst, g }, *span);
            }
            Node::Unbound(name, span) => {
                self.proto.names.push(Rc::clone(name));
                let name = self.proto.names.len() as u32 - 1;
                self.emit(Op::Unbound { name }, *span);
            }
            Node::Lit(v) => match v {
                Value::Int(i) if i32::try_from(*i).is_ok() => {
                    self.op(Op::Int {
                        dst,
                        value: *i as i32,
                    });
                }
                _ => {
                    let k = self.constant(v.clone());
                    self.op(Op::Const { dst, k });
                }
            },
            Node::Lambda {
                arity,
                slots,
                captures,
                body,
                name,
                names,
            } => {
                let child = function(Rc::clone(name), *arity, *slots, body, &[], names);
                self.proto.children.push((child, captures.clone()));
                let child = self.proto.children.len() as u32 - 1;
                self.op(Op::Closure { dst, child });
            }
            Node::Apply { func, args } => self.apply(func, args, Some(dst)),
            Node::Native { func, args } => {
                // Locals are copied last: reading one has no effect, and by
                // then the earlier reads of it are over, so it can be moved.
                let base = self.take(args.len() as u32);
                for local in [false, true] {
                    for (reg, (arg, _)) in (base..).zip(args) {
                        if matches!(arg, Node::Local(_)) == local {
                            self.value(arg, reg);
                        }
                    }
                }
                self.proto.natives.push(Rc::clone(func));
                let native = self.proto.natives.len() as u32 - 1;
                let argc = args.len() as u32;
                let span = args.last().map_or_else(Span::default, |(_, s)| *s);
                let op = match ArrayOp::of(&func.name, argc) {
                    Some(op) => Op::OnArray {
                        op,
                        dst,
                        native,
                        base,
                    },
                    None => Op::Native {
                        dst,
                        native,
                        base,
                        argc,
                    },
                };
                self.emit(op, span);
            }
            Node::MutCell(initial) => {
                let src = self.operand(initial);
                self.op(Op::Cell { dst, src });
            }
            Node::MutRead(cell, span) => {
                if let Some(src) = self.unboxed(cell) {
                    if src != dst {
                        self.op(Op::Move { dst, src });
                    }
                } else {
                    let src = self.operand(cell);
                    self.emit(Op::Read { dst, src }, *span);
                }
            }
            Node::MutRebind { cell, value, span } => {
                if let Some(slot) = self.unboxed(cell) {
                    self.value(value, slot);
                    let k = self.constant(Value::Unit);
                    self.op(Op::Const { dst, k });
                } else {
                    let cell = self.operand(cell);
                    let src = self.operand(value);
                    self.emit(Op::Write { dst, cell, src }, *span);
                }
            }
            Node::Loop { slot, first, step } => {
                self.value(first, *slot);
                self.loops.push((*slot, self.proto.code.len() as u32));
                // Every way out of `step` leaves `∅` in `dst`.
                self.value(step, dst);
                self.loops.pop();
            }
            Node::Again(next) => {
                if let Some(&(slot, to)) = self.loops.last() {
                    self.value(next, slot);
                    self.op(Op::Jump { to });
                }
            }
            Node::Constructor { tag, args } => {
                let base = self.row(args.iter());
                let tag = self.tag(tag);
                let argc = args.len() as u32;
                self.op(Op::Construct {
                    dst,
                    tag,
                    base,
                    argc,
                });
            }
            Node::Raise(value, span) => {
                let src = self.operand(value);
                self.emit(Op::Raise { src }, *span);
            }
            Node::Binary { op, lhs, rhs, span } => self.binary(*op, lhs, rhs, dst, *span),
            Node::Unary { op, operand, span } => {
                let src = self.operand(operand);
                self.emit(Op::Unary { op: *op, dst, src }, *span);
            }
            Node::Array(items) => {
                let base = self.row(items.iter());
                let len = items.len() as u32;
                self.op(Op::Array { dst, base, len });
            }
            Node::Index { array, index, span } => {
                let array = self.source(array, Some(index));
                let index = self.source(index, None);
                self.emit(Op::Index { dst, array, index }, *span);
            }
            Node::Field {
                base,
                name,
                span,
                cache: _,
            } => {
                let src = self.operand(base);
                self.proto
                    .fields
                    .push((name.clone(), FieldCache::default()));
                let field = self.proto.fields.len() as u32 - 1;
                self.emit(Op::Field { dst, src, field }, *span);
            }
            Node::Update { base, fields, span } => {
                let src = self.operand(base);
                let first = self.row(fields.iter().map(|(_, _, e)| e));
                let names = fields
                    .iter()
                    .map(|(n, _, _)| (n.clone(), FieldCache::default()))
                    .collect();
                self.proto.updates.push(names);
                let update = self.proto.updates.len() as u32 - 1;
                self.emit(
                    Op::Update {
                        dst,
                        src,
                        update,
                        base: first,
                    },
                    *span,
                );
            }
            Node::Match { .. } | Node::Catch { .. } | Node::Let { .. } | Node::LetRec { .. } => {
                self.block(node, Some(dst));
            }
            Node::Inlined {
                name,
                call,
                at,
                body,
            } => self.copied(name, *call, *at, |f| f.value(body, dst)),
        }
        self.top = mark;
    }

    /// Code returning the value of `node` from the function.
    fn tail(&mut self, node: &Node) {
        let mark = self.top;
        match node {
            Node::Apply { func, args } => self.apply(func, args, None),
            Node::Inlined {
                name,
                call,
                at,
                body,
            } => self.copied(name, *call, *at, |f| f.tail(body)),
            Node::Match { .. } | Node::Catch { .. } | Node::Let { .. } | Node::LetRec { .. } => {
                self.block(node, None);
            }
            _ => {
                let src = self.operand(node);
                self.op(Op::Return { src });
            }
        }
        self.top = mark;
    }

    /// `node` into `dst`, or in tail position when there is none.
    fn into(&mut self, node: &Node, dst: Option<Reg>) {
        match dst {
            Some(dst) => self.value(node, dst),
            None => self.tail(node),
        }
    }

    /// The forms that continue with a sub-expression.
    fn block(&mut self, node: &Node, dst: Option<Reg>) {
        match node {
            Node::Let {
                slot,
                name,
                span,
                value,
                body,
            } => {
                self.here = *span;
                match &**value {
                    Node::MutCell(initial) if !escapes(body, *slot) => {
                        self.value(initial, *slot);
                        self.unboxed.push(*slot);
                        self.naming(name, *slot, |f| f.into(body, dst));
                        self.unboxed.pop();
                        return;
                    }
                    // A rebind whose `∅` nobody reads.
                    Node::MutRebind { cell, value, .. }
                        if self.unboxed(cell).is_some() && !escapes(body, *slot) =>
                    {
                        if let Some(variable) = self.unboxed(cell) {
                            self.value(value, variable);
                        }
                    }
                    _ => self.value(value, *slot),
                }
                self.naming(name, *slot, |f| f.into(body, dst));
            }
            Node::LetRec {
                slot,
                members,
                captures,
                body,
            } => {
                self.group(*slot, members, captures);
                self.into(body, dst);
            }
            Node::Catch {
                body,
                slot,
                name,
                handler,
            } => {
                let guard = self.op(Op::Handler { slot: *slot, to: 0 });
                // The body is not a tail position: the handler must still be
                // there while it runs (`SEMANTIC_CORE.md` §14.1).
                let result = dst.unwrap_or_else(|| self.take(1));
                self.value(body, result);
                self.op(Op::PopHandler);
                let done = if dst.is_some() {
                    Some(self.op(Op::Jump { to: 0 }))
                } else {
                    self.op(Op::Return { src: result });
                    None
                };
                self.land(guard);
                self.naming(name, *slot, |f| f.into(handler, dst));
                if let Some(done) = done {
                    self.land(done);
                }
            }
            Node::Match { scrutinee, arms } => self.matching(scrutinee, arms, dst),
            _ => self.into(node, dst),
        }
    }

    /// Emits a recursive group into the slots from `slot`.
    fn group(&mut self, slot: u32, members: &Rc<[Member]>, captures: &[crate::ir::Source]) {
        let arities: Vec<u32> = members.iter().map(|m| m.arity).collect();
        let protos = members
            .iter()
            .map(|m| {
                let name = Rc::clone(&m.name);
                function(name, m.arity, m.slots, &m.body, &arities, &m.names)
            })
            .collect();
        self.proto.groups.push(GroupProto {
            members: protos,
            captures: captures.into(),
        });
        let group = self.proto.groups.len() as u32 - 1;
        self.op(Op::Group { slot, group });
    }

    /// Emits a match; with no `dst` each arm is in tail position.
    fn matching(&mut self, scrutinee: &Node, arms: &[Arm], dst: Option<Reg>) {
        if let Some((yes, no)) = as_branch(arms) {
            let skip = self.condition(scrutinee);
            self.into(yes, dst);
            let done = dst.map(|_| self.op(Op::Jump { to: 0 }));
            self.land(skip);
            self.into(no, dst);
            if let Some(done) = done {
                self.land(done);
            }
            return;
        }
        // A copy: an arm's binders may reuse the slot the scrutinee is in.
        let src = self.take(1);
        self.value(scrutinee, src);
        let mut done = Vec::new();
        for arm in arms {
            let mark = self.top;
            let mut failures = Vec::new();
            let mut next = arm.slot;
            self.pattern(&arm.pattern, src, &mut next, &mut failures);
            let from = self.proto.code.len() as u32;
            let first = self.proto.vars.len();
            for (register, name) in (arm.slot..).zip(&arm.names) {
                self.proto.vars.push(Var {
                    name: Rc::clone(name),
                    at: At::Register(register),
                    from,
                    to: u32::MAX,
                });
            }
            self.into(&arm.result, dst);
            let to = self.proto.code.len() as u32;
            for var in &mut self.proto.vars[first..first + arm.names.len()] {
                var.to = to;
            }
            if dst.is_some() {
                done.push(self.op(Op::Jump { to: 0 }));
            }
            let irrefutable = failures.is_empty();
            for failure in failures {
                self.land(failure);
            }
            self.top = mark;
            if irrefutable {
                break;
            }
        }
        self.op(Op::NoMatch);
        for jump in done {
            self.land(jump);
        }
    }

    /// Code falling through when the condition holds; returns the jump to
    /// patch for when it does not.
    fn condition(&mut self, node: &Node) -> usize {
        let mark = self.top;
        let jump = match node {
            Node::Binary { op, lhs, rhs, span } if comparison(*op).is_some() => {
                let cmp = comparison(*op).unwrap_or(Cmp::Eq);
                let a = self.source(lhs, Some(rhs));
                if let Some(b) = small_int(rhs) {
                    self.emit(Op::UnlessCmpInt { cmp, a, b, to: 0 }, *span)
                } else {
                    let b = self.source(rhs, None);
                    self.emit(Op::UnlessCmp { cmp, a, b, to: 0 }, *span)
                }
            }
            _ => {
                let src = self.operand(node);
                self.op(Op::Unless { src, to: 0 })
            }
        };
        self.top = mark;
        jump
    }

    /// Emits the tests and bindings of one pattern, collecting the jumps to patch.
    fn pattern(&mut self, pat: &Pat, src: Reg, next: &mut Reg, failures: &mut Vec<usize>) {
        match pat {
            Pat::Wild => {}
            Pat::Var => {
                self.op(Op::Move { dst: *next, src });
                *next += 1;
            }
            Pat::Lit(v) => {
                let k = self.constant(v.clone());
                failures.push(self.op(Op::UnlessLit { src, k, to: 0 }));
            }
            Pat::Con { tag, args } => {
                let tag = self.tag(tag);
                let arity = args.len() as u32;
                failures.push(self.op(Op::UnlessCon {
                    src,
                    tag,
                    arity,
                    to: 0,
                }));
                for (index, sub) in (0..).zip(args) {
                    if matches!(sub, Pat::Wild) {
                        continue;
                    }
                    let field = self.take(1);
                    self.op(Op::Arg {
                        dst: field,
                        src,
                        index,
                    });
                    self.pattern(sub, field, next, failures);
                }
            }
        }
    }

    /// Emits a binary operator, preferring the immediate forms.
    fn binary(&mut self, op: BinOp, lhs: &Node, rhs: &Node, dst: Reg, span: Span) {
        let a = self.source(lhs, Some(rhs));
        let immediate = small_int(rhs);
        let fused = match (op, immediate) {
            (BinOp::Mod, Some(b)) => Some(Op::ModInt { dst, a, b }),
            (BinOp::Add, Some(b)) => Some(Op::AddInt { dst, a, b }),
            (BinOp::Sub, Some(b)) => Some(Op::SubInt { dst, a, b }),
            _ => None,
        };
        if let Some(fused) = fused {
            self.emit(fused, span);
            return;
        }
        let b = self.source(rhs, None);
        let instruction = match (op, comparison(op)) {
            (BinOp::Add, _) => Op::Add { dst, a, b },
            (BinOp::Sub, _) => Op::Sub { dst, a, b },
            (BinOp::Mul, _) => Op::Mul { dst, a, b },
            (BinOp::Mod, _) => Op::Mod { dst, a, b },
            (_, Some(cmp)) => Op::Compare { cmp, dst, a, b },
            _ => Op::Binary { op, dst, a, b },
        };
        self.emit(instruction, span);
    }

    /// The call into `dst`, or a tail call when there is none.
    ///
    /// Arguments past the first are evaluated before the function runs only
    /// when that cannot be observed, or when the callee is known to take
    /// them all; otherwise the call is made one argument at a time.
    fn apply(&mut self, func: &Node, args: &[(Node, Span)], dst: Option<Reg>) {
        let known = match func {
            Node::Sibling(i) => self.siblings.get(*i as usize).copied(),
            Node::Global(cell, _) => cell.arity(),
            _ => None,
        };
        let whole = known.is_some_and(|n| n as usize >= args.len())
            || args.iter().skip(1).all(|(a, _)| is_inert(a));
        let argc = args.len() as u32;
        let span = args.last().map_or_else(Span::default, |(_, s)| *s);
        if let Node::Sibling(member) = func
            && known == Some(argc)
        {
            let base = self.row(args.iter().map(|(a, _)| a));
            let member = *member;
            let op = match dst {
                Some(dst) => Op::CallSibling { dst, member, base },
                None => Op::TailSibling { member, base, argc },
            };
            self.emit(op, span);
            return;
        }
        if let Node::Global(cell, _) = func
            && known == Some(argc)
        {
            let base = self.take(argc + 1);
            let mut keep = 0;
            for (i, (arg, _)) in (0..).zip(args) {
                // Most tail calls are a loop passing its parameters on.
                if dst.is_none()
                    && i < self.proto.arity.min(u32::BITS)
                    && matches!(arg, Node::Local(slot) if *slot == i)
                {
                    keep |= 1 << i;
                } else {
                    self.value(arg, base + 1 + i);
                }
            }
            self.proto.globals.push(Rc::clone(cell));
            let g = self.proto.globals.len() as u32 - 1;
            let op = match dst {
                Some(dst) => Op::CallGlobal { dst, g, base, argc },
                None => Op::TailGlobal {
                    g,
                    base,
                    argc,
                    keep,
                },
            };
            self.emit(op, span);
            return;
        }
        if whole {
            let base = self.take(argc + 1);
            self.value(func, base);
            for (reg, (arg, _)) in (base + 1..).zip(args) {
                self.value(arg, reg);
            }
            self.finish_call(base, argc, dst, span);
            return;
        }
        let base = self.take(2);
        self.value(func, base);
        for (i, (arg, span)) in args.iter().enumerate() {
            self.value(arg, base + 1);
            let last = i + 1 == args.len();
            self.finish_call(base, 1, if last { dst } else { Some(base) }, *span);
        }
    }

    /// Emits the call of the registers from `base`; no `dst` means a tail call.
    fn finish_call(&mut self, base: Reg, argc: u32, dst: Option<Reg>, span: Span) {
        let op = match dst {
            Some(dst) => Op::Call { dst, base, argc },
            None => Op::TailCall { base, argc },
        };
        self.emit(op, span);
    }
}
