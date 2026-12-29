//! Compiled functions: [`Proto`] and its instructions.

use crate::ir::GlobalCell;
use crate::value::{NativeFn, Value};
use crate::variants::FieldCache;
use obfusku_core::ast::{BinOp, UnOp};
use obfusku_diagnostics::Span;
use std::rc::Rc;

/// A register of the running frame.
pub(crate) type Reg = u32;

/// An arithmetic or relational operator with its own instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// The array primitives with an instruction of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArrayOp {
    Set,
    Push,
    Len,
}

impl ArrayOp {
    /// The primitive a host function of this name and arity is.
    pub(crate) fn of(name: &str, arity: u32) -> Option<ArrayOp> {
        match (name, arity) {
            ("⊙", 3) => Some(ArrayOp::Set),
            ("⊕", 2) => Some(ArrayOp::Push),
            ("#" | obfusku_core::loops::LENGTH, 1) => Some(ArrayOp::Len),
            _ => None,
        }
    }

    pub(crate) fn arity(self) -> u32 {
        match self {
            ArrayOp::Set => 3,
            ArrayOp::Push => 2,
            ArrayOp::Len => 1,
        }
    }
}

/// One instruction. `dst` is written only as the last effect of the sequence
/// that produces a value, so it may name a slot the sequence also reads.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Op {
    Move {
        dst: Reg,
        src: Reg,
    },
    /// A `Move` from a register nothing reads again: the value changes owner.
    Take {
        dst: Reg,
        src: Reg,
    },
    Int {
        dst: Reg,
        value: i32,
    },
    Const {
        dst: Reg,
        k: u32,
    },
    Captured {
        dst: Reg,
        index: u32,
    },
    Sibling {
        dst: Reg,
        index: u32,
    },
    Global {
        dst: Reg,
        g: u32,
    },
    Unbound {
        name: u32,
    },
    Closure {
        dst: Reg,
        child: u32,
    },
    /// Writes the closures of a recursive group to consecutive slots.
    Group {
        slot: Reg,
        group: u32,
    },
    /// Calls the value in `base` with the `argc` registers after it.
    Call {
        dst: Reg,
        base: Reg,
        argc: u32,
    },
    TailCall {
        base: Reg,
        argc: u32,
    },
    /// `Call` of a top-level function, saturated: the callee is not copied
    /// into `base` first.
    CallGlobal {
        dst: Reg,
        g: u32,
        base: Reg,
        argc: u32,
    },
    /// Bit `i` of `keep`: argument `i` is parameter `i` unchanged, so it was
    /// not copied to `base + i`. A self call leaves it where it is.
    TailGlobal {
        g: u32,
        base: Reg,
        argc: u32,
        keep: u32,
    },
    /// Calls member `member` of the running group, saturated.
    CallSibling {
        dst: Reg,
        member: u32,
        base: Reg,
    },
    TailSibling {
        member: u32,
        base: Reg,
        argc: u32,
    },
    /// `⊙`, `⊕` or `#` on the registers from `base`. Anything but the plain
    /// case goes to the host function `native`, which reports the error.
    OnArray {
        op: ArrayOp,
        dst: Reg,
        native: u32,
        base: Reg,
    },
    /// A host function given all its arguments.
    Native {
        dst: Reg,
        native: u32,
        base: Reg,
        argc: u32,
    },
    Return {
        src: Reg,
    },
    Jump {
        to: u32,
    },
    /// Jumps unless `src` is `◉`.
    Unless {
        src: Reg,
        to: u32,
    },
    /// Jumps unless the comparison holds.
    UnlessCmp {
        cmp: Cmp,
        a: Reg,
        b: Reg,
        to: u32,
    },
    UnlessCmpInt {
        cmp: Cmp,
        a: Reg,
        b: i32,
        to: u32,
    },
    /// Jumps unless `src` was built by constructor `tag` with `arity` fields.
    UnlessCon {
        src: Reg,
        tag: u32,
        arity: u32,
        to: u32,
    },
    UnlessLit {
        src: Reg,
        k: u32,
        to: u32,
    },
    /// Field `index` of a constructor already tested.
    Arg {
        dst: Reg,
        src: Reg,
        index: u32,
    },
    Add {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    AddInt {
        dst: Reg,
        a: Reg,
        b: i32,
    },
    Sub {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    SubInt {
        dst: Reg,
        a: Reg,
        b: i32,
    },
    Mul {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    Mod {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    ModInt {
        dst: Reg,
        a: Reg,
        b: i32,
    },
    Compare {
        cmp: Cmp,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    /// Every other binary operator.
    Binary {
        op: BinOp,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    Unary {
        op: UnOp,
        dst: Reg,
        src: Reg,
    },
    Cell {
        dst: Reg,
        src: Reg,
    },
    Read {
        dst: Reg,
        src: Reg,
    },
    Write {
        dst: Reg,
        cell: Reg,
        src: Reg,
    },
    Construct {
        dst: Reg,
        tag: u32,
        base: Reg,
        argc: u32,
    },
    Array {
        dst: Reg,
        base: Reg,
        len: u32,
    },
    Index {
        dst: Reg,
        array: Reg,
        index: Reg,
    },
    Field {
        dst: Reg,
        src: Reg,
        field: u32,
    },
    /// The replaced fields are in the registers from `base`.
    Update {
        dst: Reg,
        src: Reg,
        update: u32,
        base: Reg,
    },
    Raise {
        src: Reg,
    },
    /// Until `PopHandler`, a `raise` binds `slot` and continues at `to`.
    Handler {
        slot: Reg,
        to: u32,
    },
    PopHandler,
    NoMatch,
    /// Puts the implementation for the value in register 0 there, and that
    /// value after it, ready to be tail called.
    Dispatch,
}

impl Op {
    /// The same instruction jumping to `target`.
    pub(crate) fn jumping_to(mut self, target: u32) -> Op {
        match &mut self {
            Op::Jump { to }
            | Op::Unless { to, .. }
            | Op::UnlessCmp { to, .. }
            | Op::UnlessCmpInt { to, .. }
            | Op::UnlessCon { to, .. }
            | Op::UnlessLit { to, .. }
            | Op::Handler { to, .. } => *to = target,
            _ => {}
        }
        self
    }
}

/// Where a closure's captured value is copied from.
pub(crate) use crate::ir::Source;

/// What a `Group` instruction builds.
pub(crate) struct GroupProto {
    pub(crate) members: Rc<[Rc<Proto>]>,
    pub(crate) captures: Box<[Source]>,
}

/// One compiled function body.
pub struct Proto {
    /// The name it was bound to, for call traces; `λ` if anonymous.
    pub(crate) name: Rc<str>,
    /// Parameters.
    pub(crate) arity: u32,
    /// Registers a frame needs.
    pub(crate) registers: u32,
    pub(crate) code: Vec<Op>,
    /// Where each instruction came from.
    pub(crate) spans: Vec<Span>,
    pub(crate) consts: Vec<Value>,
    pub(crate) tags: Vec<Rc<str>>,
    pub(crate) globals: Vec<Rc<GlobalCell>>,
    pub(crate) names: Vec<Rc<str>>,
    pub(crate) natives: Vec<Rc<NativeFn>>,
    /// Functions written inside this one, with what each captures.
    pub(crate) children: Vec<(Rc<Proto>, Box<[Source]>)>,
    pub(crate) groups: Vec<GroupProto>,
    pub(crate) fields: Vec<(String, FieldCache)>,
    pub(crate) updates: Vec<Vec<(String, FieldCache)>>,
    /// The implementations an interface method chooses among (`ADR-034`).
    pub(crate) table: Option<Rc<Table>>,
    /// Source names, for a debugger.
    pub(crate) vars: Vec<super::watch::Var>,
    /// The copied functions, inner ones first.
    pub(crate) inlined: Vec<Inlined>,
}

/// The instructions `from..to` that are the body of a function written
/// elsewhere (`ADR-041`).
#[derive(Debug, Clone)]
pub(crate) struct Inlined {
    pub(crate) from: u32,
    pub(crate) to: u32,
    pub(crate) name: Rc<str>,
    pub(crate) call: Span,
}

/// Type key to implementation.
pub(crate) type Table = std::cell::RefCell<std::collections::HashMap<Box<str>, Value>>;
