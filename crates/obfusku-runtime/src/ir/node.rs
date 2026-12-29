//! The compiled tree the evaluator walks.

use crate::value::{NativeFn, Value};
use obfusku_core::ast::{BinOp, UnOp};
use obfusku_diagnostics::Span;
use std::rc::Rc;

use super::GlobalCell;
use crate::variants::FieldCache;

/// One compiled expression. Mirrors `obfusku_core::ast::Expr` with names
/// resolved away; each variant keeps the [`Span`] of the places that can
/// fail at run time, so a runtime error can point at source.
///
/// Subtrees that a closure or a branch re-enters (`body`, `handler`, arm
/// results) are `Rc<Node>`, so entering them is a pointer clone and the
/// trampoline can hold onto one without borrowing the original tree.
pub enum Node {
    /// A binder of the running function, by frame slot.
    Local(u32),
    /// A value the running closure captured, by position.
    Captured(u32),
    /// Another function of the running function's recursive group, or itself,
    /// by position in the group.
    Sibling(u32),
    /// A top-level or prelude name.
    Global(Rc<GlobalCell>, Span),
    /// A name that resolved to nothing. Kept (instead of failing compile) so
    /// it errors only if evaluated, as the checker would normally have
    /// rejected it earlier.
    Unbound(Rc<str>, Span),
    /// A literal value.
    Lit(Value),
    /// A chain of `λ`, run as one function.
    Lambda {
        /// Parameters the body's frame starts with.
        arity: u32,
        /// Slots the body needs, parameters included.
        slots: u32,
        /// The outer values the body uses, copied when the closure is made.
        captures: Box<[Source]>,
        /// The compiled body.
        body: Rc<Node>,
        /// The name it was bound to, for call traces; `λ` if anonymous.
        name: Rc<str>,
        /// The source names a debugger shows.
        names: Rc<Names>,
    },
    /// Function application: a whole spine `f(a)(b)…`.
    Apply {
        /// The callee.
        func: Box<Node>,
        /// The arguments, never empty, each with the call site of its own
        /// application, recorded in call traces.
        args: Box<[(Node, Span)]>,
    },
    /// A host function given all its arguments, found at compile time.
    Native {
        /// The function; `args` matches its arity.
        func: Rc<NativeFn>,
        /// The arguments, each with its call span.
        args: Box<[(Node, Span)]>,
    },
    /// `˚ initial`: allocates a mutable cell.
    MutCell(Box<Node>),
    /// Reads a cell's current value.
    MutRead(Box<Node>, Span),
    /// `cell ⚙︎ value`: overwrites a cell.
    MutRebind {
        /// Evaluates to the cell.
        cell: Box<Node>,
        /// Evaluates to the new contents.
        value: Box<Node>,
        /// Where a non-cell target is reported.
        span: Span,
    },
    /// Builds an ADT value.
    Constructor {
        /// The interned constructor tag.
        tag: Rc<str>,
        /// The field expressions, in order.
        args: Vec<Node>,
    },
    /// `⟡`: pattern match, first matching arm wins.
    Match {
        /// The value matched on.
        scrutinee: Box<Node>,
        /// The arms, tried in order.
        arms: Vec<Arm>,
    },
    /// `☄`: raises an exception.
    Raise(Box<Node>, Span),
    /// `☊`: runs `body`, and on a raise runs `handler` with the payload.
    Catch {
        /// The protected expression.
        body: Box<Node>,
        /// The slot the exception is bound to.
        slot: u32,
        /// The exception's source name.
        name: Rc<str>,
        /// The handler, run in tail position.
        handler: Rc<Node>,
    },
    /// A binary operator.
    Binary {
        /// The operator.
        op: BinOp,
        /// Left operand, evaluated first.
        lhs: Box<Node>,
        /// Right operand, always evaluated (no short circuit).
        rhs: Box<Node>,
        /// Where the operation's failure (overflow, division) is reported.
        span: Span,
    },
    /// A unary operator.
    Unary {
        /// The operator.
        op: UnOp,
        /// The operand.
        operand: Box<Node>,
        /// Where a failure (negating `i64::MIN`) is reported.
        span: Span,
    },
    /// A single local binding scoping over `body`.
    Let {
        /// The slot bound.
        slot: u32,
        /// Its source name.
        name: Rc<str>,
        /// Where the binding was written.
        span: Span,
        /// The bound expression.
        value: Box<Node>,
        /// Run with the value pushed on the environment.
        body: Rc<Node>,
    },
    /// A function's body copied where it was called, its arguments already
    /// bound; kept apart so traces still name it.
    Inlined {
        /// The copied function.
        name: Rc<str>,
        /// The call it replaces.
        call: Span,
        /// Where the function was written.
        at: Span,
        /// Its body.
        body: Box<Node>,
    },
    /// Local functions that see each other.
    LetRec {
        /// The slot of the first member; the others follow it.
        slot: u32,
        /// The functions, in declaration order.
        members: Rc<[Member]>,
        /// The outer values any of them uses, shared by all.
        captures: Box<[Source]>,
        /// The expression the members are visible in.
        body: Rc<Node>,
    },
    /// A loop (`ADR-039`), in the running frame: `first` goes into `slot`,
    /// then `step` runs until it ends without reaching [`Node::Again`].
    Loop {
        /// The loop's own slot: a `∀`'s index.
        slot: u32,
        /// Its value on entry.
        first: Box<Node>,
        /// One pass.
        step: Box<Node>,
    },
    /// Back to the top of the enclosing loop with a new value for its slot.
    Again(Box<Node>),
    /// An array literal.
    Array(Vec<Node>),
    /// `array[index]`.
    Index {
        /// The array.
        array: Box<Node>,
        /// The position.
        index: Box<Node>,
        /// Where an out-of-range index is reported.
        span: Span,
    },
    /// `base.name`.
    Field {
        /// The record.
        base: Box<Node>,
        /// The field name.
        name: String,
        /// The field position found last time.
        cache: FieldCache,
        /// Where a missing field is reported.
        span: Span,
    },
    /// `base.{ name: value, … }`.
    Update {
        /// The record being copied.
        base: Box<Node>,
        /// The replaced fields, in written order.
        fields: Vec<(String, FieldCache, Node)>,
        /// Where a missing field is reported.
        span: Span,
    },
}

impl Node {
    /// The nodes evaluated in the same frame as this one.
    pub fn children(&self) -> Vec<&Node> {
        match self {
            Node::Local(_)
            | Node::Captured(_)
            | Node::Sibling(_)
            | Node::Global(..)
            | Node::Unbound(..)
            | Node::Lit(_)
            | Node::Lambda { .. } => Vec::new(),
            Node::MutCell(a)
            | Node::MutRead(a, _)
            | Node::Raise(a, _)
            | Node::Again(a)
            | Node::Unary { operand: a, .. }
            | Node::Field { base: a, .. } => vec![a],
            Node::MutRebind {
                cell: a, value: b, ..
            }
            | Node::Binary { lhs: a, rhs: b, .. }
            | Node::Index {
                array: a, index: b, ..
            }
            | Node::Loop {
                first: a, step: b, ..
            } => vec![a, b],
            Node::Let { value, body, .. } => vec![value, body],
            Node::Inlined { body, .. } => vec![body],
            Node::LetRec { body, .. } => vec![body],
            Node::Catch { body, handler, .. } => vec![body, handler],
            Node::Match { scrutinee, arms } => std::iter::once(&**scrutinee)
                .chain(arms.iter().map(|arm| &*arm.result))
                .collect(),
            Node::Apply { func, args } => std::iter::once(&**func)
                .chain(args.iter().map(|(a, _)| a))
                .collect(),
            Node::Native { args, .. } => args.iter().map(|(a, _)| a).collect(),
            Node::Constructor { args, .. } => args.iter().collect(),
            Node::Array(items) => items.iter().collect(),
            Node::Update { base, fields, .. } => std::iter::once(&**base)
                .chain(fields.iter().map(|(_, _, e)| e))
                .collect(),
        }
    }
}

/// What a function's own slots and captures were called.
#[derive(Default)]
pub struct Names {
    /// The parameters, in slot order.
    pub params: Box<[Rc<str>]>,
    /// The captured values, in capture order.
    pub captures: Box<[Rc<str>]>,
    /// Where the function was written.
    pub span: Span,
}

/// Where a captured value is read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A slot of the running function's frame.
    Local(u32),
    /// A position in the running closure's captures.
    Captured(u32),
    /// A function of the running recursive group.
    Sibling(u32),
}

/// One function of a local recursive group. Members reach each other through
/// the group, not through captures, so a group never holds a reference to its
/// own closures and is freed with the last of them.
pub struct Member {
    /// Parameters the body's frame starts with.
    pub arity: u32,
    /// Slots the body needs, parameters included.
    pub slots: u32,
    /// The compiled body.
    pub body: Rc<Node>,
    /// The declared name, for call traces.
    pub name: Rc<str>,
    /// The source names a debugger shows.
    pub names: Rc<Names>,
}

/// One compiled match arm.
pub struct Arm {
    /// What the arm matches.
    pub pattern: Pat,
    /// How many variables the pattern binds.
    pub vars: u32,
    /// The slot of the first of them.
    pub slot: u32,
    /// The arm's result, run in tail position.
    pub result: Rc<Node>,
    /// The variables' source names, in slot order.
    pub names: Box<[Rc<str>]>,
}

/// A compiled pattern. Variable names are gone: the `n`-th binder (left to
/// right) fills the `n`-th slot from the arm's first.
pub enum Pat {
    /// `_`: matches anything, binds nothing.
    Wild,
    /// A variable: matches anything and binds it.
    Var,
    /// A literal, compared with structural equality.
    Lit(Value),
    /// A constructor with sub-patterns.
    Con {
        /// The interned constructor tag.
        tag: Rc<str>,
        /// One sub-pattern per field.
        args: Vec<Pat>,
    },
}
