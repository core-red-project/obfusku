//! The resolved tree to instructions (`ADR-032`).
//!
//! Registers below `slots` are the tree's own slots; temporaries are taken
//! above them like a stack, so a call's arguments are always the topmost
//! registers and can become the callee's frame.

use super::code::{Cmp, GroupProto, Op, Proto, Reg, Table};
use crate::ir::{Arm, Member, Node, Pat};
use crate::value::Value;
use crate::variants::FieldCache;
use obfusku_core::ast::{BinOp, UnOp};
use obfusku_diagnostics::Span;
use std::rc::Rc;

/// Lowers a top-level expression.
pub(super) fn lower(node: &Node) -> Rc<Proto> {
    function(Rc::from("λ"), 0, slots_needed(node), node, &[])
}

fn function(name: Rc<str>, arity: u32, slots: u32, body: &Node, siblings: &[u32]) -> Rc<Proto> {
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
        },
        top: slots.max(arity),
        siblings: siblings.to_vec(),
    };
    f.tail(body);
    super::last_use::take_dead_moves(&mut f.proto);
    Rc::new(f.proto)
}

/// The function an interface method is: it looks its implementation up by
/// its first argument and tail calls it.
pub(super) fn dispatcher(name: Rc<str>, table: Rc<Table>) -> Rc<Proto> {
    let mut proto = function(name, 1, 1, &Node::Lit(Value::Unit), &[]);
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
        match node {
            Node::Let { slot, value, body } => {
                most = most.max(slot + 1);
                pending.extend([&**value, &**body]);
            }
            Node::LetRec {
                slot,
                members,
                body,
                ..
            } => {
                most = most.max(slot + members.len() as u32);
                pending.push(body);
            }
            Node::Catch {
                body,
                slot,
                handler,
            } => {
                most = most.max(slot + 1);
                pending.extend([&**body, &**handler]);
            }
            Node::Match { scrutinee, arms } => {
                pending.push(scrutinee);
                for arm in arms {
                    most = most.max(arm.slot + arm.vars);
                    pending.push(&arm.result);
                }
            }
            Node::Apply { func, args } => {
                pending.push(func);
                pending.extend(args.iter().map(|(a, _)| a));
            }
            Node::Native { args, .. } => pending.extend(args.iter().map(|(a, _)| a)),
            Node::MutCell(a)
            | Node::MutRead(a, _)
            | Node::Raise(a, _)
            | Node::Unary { operand: a, .. }
            | Node::Field { base: a, .. } => pending.push(a),
            Node::MutRebind {
                cell: a, value: b, ..
            }
            | Node::Binary { lhs: a, rhs: b, .. }
            | Node::Index {
                array: a, index: b, ..
            } => pending.extend([&**a, &**b]),
            Node::Constructor { args, .. } => pending.extend(args.iter()),
            Node::Array(items) => pending.extend(items.iter()),
            Node::Update { base, fields, .. } => {
                pending.push(base);
                pending.extend(fields.iter().map(|(_, _, e)| e));
            }
            Node::Local(_)
            | Node::Captured(_)
            | Node::Sibling(_)
            | Node::Global(..)
            | Node::Unbound(..)
            | Node::Lit(_)
            | Node::Lambda { .. } => {}
        }
    }
    most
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

struct Lowerer {
    proto: Proto,
    /// The next free temporary.
    top: Reg,
    /// Arity of each member of the running group, empty outside one.
    siblings: Vec<u32>,
}

impl Lowerer {
    fn emit(&mut self, op: Op, span: Span) -> usize {
        self.proto.code.push(op);
        self.proto.spans.push(span);
        self.proto.code.len() - 1
    }

    fn op(&mut self, op: Op) -> usize {
        self.emit(op, Span::default())
    }

    /// Points the jump at `at` to the next instruction.
    fn land(&mut self, at: usize) {
        let target = self.proto.code.len() as u32;
        self.proto.code[at] = self.proto.code[at].jumping_to(target);
    }

    fn take(&mut self, n: u32) -> Reg {
        let first = self.top;
        self.top += n;
        self.proto.registers = self.proto.registers.max(self.top);
        first
    }

    fn constant(&mut self, value: Value) -> u32 {
        self.proto.consts.push(value);
        self.proto.consts.len() as u32 - 1
    }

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

    /// `nodes` in consecutive new temporaries; returns the first.
    fn row<'a>(&mut self, nodes: impl ExactSizeIterator<Item = &'a Node>) -> Reg {
        let base = self.take(nodes.len() as u32);
        for (reg, node) in (base..).zip(nodes) {
            self.value(node, reg);
        }
        base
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
            } => {
                let child = function(Rc::clone(name), *arity, *slots, body, &[]);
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
                self.emit(
                    Op::Native {
                        dst,
                        native,
                        base,
                        argc,
                    },
                    span,
                );
            }
            Node::MutCell(initial) => {
                let src = self.operand(initial);
                self.op(Op::Cell { dst, src });
            }
            Node::MutRead(cell, span) => {
                let src = self.operand(cell);
                self.emit(Op::Read { dst, src }, *span);
            }
            Node::MutRebind { cell, value, span } => {
                let cell = self.operand(cell);
                let src = self.operand(value);
                self.emit(Op::Write { dst, cell, src }, *span);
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
                let array = self.operand(array);
                let index = self.operand(index);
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
        }
        self.top = mark;
    }

    /// Code returning the value of `node` from the function.
    fn tail(&mut self, node: &Node) {
        let mark = self.top;
        match node {
            Node::Apply { func, args } => self.apply(func, args, None),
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
            Node::Let { slot, value, body } => {
                self.value(value, *slot);
                self.into(body, dst);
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
                self.into(handler, dst);
                if let Some(done) = done {
                    self.land(done);
                }
            }
            Node::Match { scrutinee, arms } => self.matching(scrutinee, arms, dst),
            _ => self.into(node, dst),
        }
    }

    fn group(&mut self, slot: u32, members: &Rc<[Member]>, captures: &[crate::ir::Source]) {
        let arities: Vec<u32> = members.iter().map(|m| m.arity).collect();
        let protos = members
            .iter()
            .map(|m| function(Rc::clone(&m.name), m.arity, m.slots, &m.body, &arities))
            .collect();
        self.proto.groups.push(GroupProto {
            members: protos,
            captures: captures.into(),
        });
        let group = self.proto.groups.len() as u32 - 1;
        self.op(Op::Group { slot, group });
    }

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
            self.into(&arm.result, dst);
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
                let a = self.operand(lhs);
                if let Some(b) = small_int(rhs) {
                    self.emit(Op::UnlessCmpInt { cmp, a, b, to: 0 }, *span)
                } else {
                    let b = self.operand(rhs);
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

    fn binary(&mut self, op: BinOp, lhs: &Node, rhs: &Node, dst: Reg, span: Span) {
        let a = self.operand(lhs);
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
        let b = self.operand(rhs);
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
            for (reg, (arg, _)) in (base + 1..).zip(args) {
                self.value(arg, reg);
            }
            self.proto.globals.push(Rc::clone(cell));
            let g = self.proto.globals.len() as u32 - 1;
            let op = match dst {
                Some(dst) => Op::CallGlobal { dst, g, base, argc },
                None => Op::TailGlobal { g, base, argc },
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

    fn finish_call(&mut self, base: Reg, argc: u32, dst: Option<Reg>, span: Span) {
        let op = match dst {
            Some(dst) => Op::Call { dst, base, argc },
            None => Op::TailCall { base, argc },
        };
        self.emit(op, span);
    }
}
