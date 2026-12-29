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
    /// `≡`.
    Eq,
    /// `≠`.
    Ne,
    /// `<`.
    Lt,
    /// `≤`.
    Le,
    /// `>`.
    Gt,
    /// `≥`.
    Ge,
}

/// The array primitives with an instruction of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArrayOp {
    /// `⊙`: replaces one element.
    Set,
    /// `⊕`: appends one element.
    Push,
    /// `#`: the length.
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

    /// Arguments the primitive takes.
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
    /// Copies a register.
    Move {
        /// Register that receives the result.
        dst: Reg,
        /// Register read.
        src: Reg,
    },
    /// A `Move` from a register nothing reads again: the value changes owner.
    Take {
        /// Register that receives the result.
        dst: Reg,
        /// Register read.
        src: Reg,
    },
    /// Loads an integer that fits the instruction.
    Int {
        /// Register that receives the result.
        dst: Reg,
        /// The integer.
        value: i32,
    },
    /// Loads `consts[k]`.
    Const {
        /// Register that receives the result.
        dst: Reg,
        /// Index into `consts`.
        k: u32,
    },
    /// Loads a captured value of the running closure.
    Captured {
        /// Register that receives the result.
        dst: Reg,
        /// Position of the value.
        index: u32,
    },
    /// Loads a member of the running recursive group.
    Sibling {
        /// Register that receives the result.
        dst: Reg,
        /// Position of the value.
        index: u32,
    },
    /// Loads a top-level binding; fails while it is still unbound.
    Global {
        /// Register that receives the result.
        dst: Reg,
        /// Index into `globals`.
        g: u32,
    },
    /// Fails: `names[name]` has no binding.
    Unbound {
        /// Index into `names`.
        name: u32,
    },
    /// Builds `children[child]` with its captures.
    Closure {
        /// Register that receives the result.
        dst: Reg,
        /// Index into `children`.
        child: u32,
    },
    /// Writes the closures of a recursive group to consecutive slots.
    Group {
        /// First register written.
        slot: Reg,
        /// Index into `groups`.
        group: u32,
    },
    /// Calls the value in `base` with the `argc` registers after it.
    Call {
        /// Register that receives the result.
        dst: Reg,
        /// First register of the operands.
        base: Reg,
        /// Number of arguments.
        argc: u32,
    },
    /// `Call` whose result is the caller's: the frame is reused.
    TailCall {
        /// First register of the operands.
        base: Reg,
        /// Number of arguments.
        argc: u32,
    },
    /// `Call` of a top-level function, saturated: the callee is not copied
    /// into `base` first.
    CallGlobal {
        /// Register that receives the result.
        dst: Reg,
        /// Index into `globals`.
        g: u32,
        /// First register of the operands.
        base: Reg,
        /// Number of arguments.
        argc: u32,
    },
    /// Bit `i` of `keep`: argument `i` is parameter `i` unchanged, so it was
    /// not copied to `base + i`. A self call leaves it where it is.
    TailGlobal {
        /// Index into `globals`.
        g: u32,
        /// First register of the operands.
        base: Reg,
        /// Number of arguments.
        argc: u32,
        /// The arguments left where they are.
        keep: u32,
    },
    /// Calls member `member` of the running group, saturated.
    CallSibling {
        /// Register that receives the result.
        dst: Reg,
        /// Position in the group.
        member: u32,
        /// First register of the operands.
        base: Reg,
    },
    /// `CallSibling` in tail position.
    TailSibling {
        /// Position in the group.
        member: u32,
        /// First register of the operands.
        base: Reg,
        /// Number of arguments.
        argc: u32,
    },
    /// `⊙`, `⊕` or `#` on the registers from `base`. Anything but the plain
    /// case goes to the host function `native`, which reports the error.
    OnArray {
        /// Which operation.
        op: ArrayOp,
        /// Register that receives the result.
        dst: Reg,
        /// Index into `natives`.
        native: u32,
        /// First register of the operands.
        base: Reg,
    },
    /// A host function given all its arguments.
    Native {
        /// Register that receives the result.
        dst: Reg,
        /// Index into `natives`.
        native: u32,
        /// First register of the operands.
        base: Reg,
        /// Number of arguments.
        argc: u32,
    },
    /// Ends the frame with the value of `src`.
    Return {
        /// Register read.
        src: Reg,
    },
    /// Continues at `to`.
    Jump {
        /// Jump target.
        to: u32,
    },
    /// Jumps unless `src` is `◉`.
    Unless {
        /// Register read.
        src: Reg,
        /// Jump target.
        to: u32,
    },
    /// Jumps unless the comparison holds.
    UnlessCmp {
        /// The comparison.
        cmp: Cmp,
        /// Left operand.
        a: Reg,
        /// Right operand.
        b: Reg,
        /// Jump target.
        to: u32,
    },
    /// `UnlessCmp` against an integer held in the instruction.
    UnlessCmpInt {
        /// The comparison.
        cmp: Cmp,
        /// Left operand.
        a: Reg,
        /// Right operand.
        b: i32,
        /// Jump target.
        to: u32,
    },
    /// Jumps unless `src` was built by constructor `tag` with `arity` fields.
    UnlessCon {
        /// Register read.
        src: Reg,
        /// Index into `tags`.
        tag: u32,
        /// Fields the constructor has.
        arity: u32,
        /// Jump target.
        to: u32,
    },
    /// Jumps unless `src` equals `consts[k]`.
    UnlessLit {
        /// Register read.
        src: Reg,
        /// Index into `consts`.
        k: u32,
        /// Jump target.
        to: u32,
    },
    /// Field `index` of a constructor already tested.
    Arg {
        /// Register that receives the result.
        dst: Reg,
        /// Register read.
        src: Reg,
        /// Position of the value.
        index: u32,
    },
    /// `✚`.
    Add {
        /// Register that receives the result.
        dst: Reg,
        /// Left operand.
        a: Reg,
        /// Right operand.
        b: Reg,
    },
    /// `✚` with an integer held in the instruction.
    AddInt {
        /// Register that receives the result.
        dst: Reg,
        /// Left operand.
        a: Reg,
        /// Right operand.
        b: i32,
    },
    /// `☠︎`.
    Sub {
        /// Register that receives the result.
        dst: Reg,
        /// Left operand.
        a: Reg,
        /// Right operand.
        b: Reg,
    },
    /// `☠︎` with an integer held in the instruction.
    SubInt {
        /// Register that receives the result.
        dst: Reg,
        /// Left operand.
        a: Reg,
        /// Right operand.
        b: i32,
    },
    /// `✱`.
    Mul {
        /// Register that receives the result.
        dst: Reg,
        /// Left operand.
        a: Reg,
        /// Right operand.
        b: Reg,
    },
    /// `⌗`.
    Mod {
        /// Register that receives the result.
        dst: Reg,
        /// Left operand.
        a: Reg,
        /// Right operand.
        b: Reg,
    },
    /// `⌗` with an integer held in the instruction.
    ModInt {
        /// Register that receives the result.
        dst: Reg,
        /// Left operand.
        a: Reg,
        /// Right operand.
        b: i32,
    },
    /// A relational operator, giving `○`.
    Compare {
        /// The comparison.
        cmp: Cmp,
        /// Register that receives the result.
        dst: Reg,
        /// Left operand.
        a: Reg,
        /// Right operand.
        b: Reg,
    },
    /// Every other binary operator.
    Binary {
        /// Which operation.
        op: BinOp,
        /// Register that receives the result.
        dst: Reg,
        /// Left operand.
        a: Reg,
        /// Right operand.
        b: Reg,
    },
    /// A unary operator.
    Unary {
        /// Which operation.
        op: UnOp,
        /// Register that receives the result.
        dst: Reg,
        /// Register read.
        src: Reg,
    },
    /// Makes a new cell holding `src`.
    Cell {
        /// Register that receives the result.
        dst: Reg,
        /// Register read.
        src: Reg,
    },
    /// Reads the cell in `src`.
    Read {
        /// Register that receives the result.
        dst: Reg,
        /// Register read.
        src: Reg,
    },
    /// Rebinds the cell in `cell`.
    Write {
        /// Register that receives the result.
        dst: Reg,
        /// Register holding the cell.
        cell: Reg,
        /// Register read.
        src: Reg,
    },
    /// Builds constructor `tags[tag]` from `argc` registers.
    Construct {
        /// Register that receives the result.
        dst: Reg,
        /// Index into `tags`.
        tag: u32,
        /// First register of the operands.
        base: Reg,
        /// Number of arguments.
        argc: u32,
    },
    /// Builds an array from `len` registers.
    Array {
        /// Register that receives the result.
        dst: Reg,
        /// First register of the operands.
        base: Reg,
        /// Number of elements.
        len: u32,
    },
    /// `array[index]`, raising `☇∄` out of bounds.
    Index {
        /// Register that receives the result.
        dst: Reg,
        /// Register holding the array.
        array: Reg,
        /// Position of the value.
        index: Reg,
    },
    /// Reads record field `fields[field]`.
    Field {
        /// Register that receives the result.
        dst: Reg,
        /// Register read.
        src: Reg,
        /// Index into `fields`.
        field: u32,
    },
    /// The replaced fields are in the registers from `base`.
    Update {
        /// Register that receives the result.
        dst: Reg,
        /// Register read.
        src: Reg,
        /// Index into `updates`.
        update: u32,
        /// First register of the operands.
        base: Reg,
    },
    /// `☄`: unwinds to the nearest handler.
    Raise {
        /// Register read.
        src: Reg,
    },
    /// Until `PopHandler`, a `raise` binds `slot` and continues at `to`.
    Handler {
        /// First register written.
        slot: Reg,
        /// Jump target.
        to: u32,
    },
    /// Removes the innermost handler.
    PopHandler,
    /// No match arm applied (`☇⟡`).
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
    /// The functions of the group.
    pub(crate) members: Rc<[Rc<Proto>]>,
    /// What the group captures, shared by its members.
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
    /// The instructions.
    pub(crate) code: Vec<Op>,
    /// Where each instruction came from.
    pub(crate) spans: Vec<Span>,
    /// Constants the code loads.
    pub(crate) consts: Vec<Value>,
    /// Constructor names the code tests and builds.
    pub(crate) tags: Vec<Rc<str>>,
    /// Top-level bindings the code reads.
    pub(crate) globals: Vec<Rc<GlobalCell>>,
    /// Names reported when unbound.
    pub(crate) names: Vec<Rc<str>>,
    /// Host functions the code calls directly.
    pub(crate) natives: Vec<Rc<NativeFn>>,
    /// Functions written inside this one, with what each captures.
    pub(crate) children: Vec<(Rc<Proto>, Box<[Source]>)>,
    /// Recursive groups built inside this function.
    pub(crate) groups: Vec<GroupProto>,
    /// Record fields read, each with its cached position.
    pub(crate) fields: Vec<(String, FieldCache)>,
    /// Record fields replaced, one list per `Update`.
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
    /// First instruction of the copy.
    pub(crate) from: u32,
    /// The instruction after its last.
    pub(crate) to: u32,
    /// The copied function's name.
    pub(crate) name: Rc<str>,
    /// Where it was called.
    pub(crate) call: Span,
}

/// Type key to implementation.
pub(crate) type Table = std::cell::RefCell<std::collections::HashMap<Box<str>, Value>>;
