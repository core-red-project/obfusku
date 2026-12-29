//! What evaluation produces: [`Value`] and its function representations.
//!
//! `⦰` and `✓` are not variants here: they are ordinary
//! user-declared ADTs (`SEMANTIC_CORE.md` §9, §19), so [`Value::Adt`] is all
//! they need. Keeping the set of variants closed and small is what lets the
//! generated equality, ordering and rendering (`ops`) be total functions.

use crate::eval::EvalResult;
use crate::eval::Proto;
use crate::persistent::{HMap, PMap, PVec, Text};
use rust_decimal::Decimal;
use std::any::Any;
use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

/// A function written in Obfusku: code plus the environment it was created
/// in (`SEMANTIC_CORE.md` §13).
///
/// Free variables are captured by value. Whether a mutation is *seen* by the
/// closure is decided by whether the captured value is the cell itself or a
/// read of it, not by how capture works.
pub struct ClosureData {
    /// The compiled function.
    pub(crate) proto: Rc<Proto>,
    /// Arguments of a partial application, fewer than the function takes.
    pub args: Vec<Value>,
    /// The outer values the body uses.
    pub captured: Rc<[Value]>,
    /// The recursive group it is a member of, if any.
    pub group: Option<Rc<Group>>,
}

/// What the members of one activation of a local recursive group share.
pub struct Group {
    /// The functions.
    pub(crate) members: Rc<[Rc<Proto>]>,
    /// The outer values they use.
    pub captured: Rc<[Value]>,
}

impl fmt::Debug for ClosureData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<function {}>", self.proto.name)
    }
}

/// A function provided by the host (`ADR-021`): effects and combinators the
/// language cannot express itself.
///
/// It takes one argument and returns a value, exactly like a closure. A
/// multi-argument native is a native returning a native (currying), so the
/// evaluator has one calling convention. `name` is for `Debug` and `show`
/// only.
pub struct NativeFn {
    /// The source name, for diagnostics and rendering.
    pub name: Cow<'static, str>,
    /// How many arguments `func` takes; at least one.
    pub arity: u32,
    /// Arguments already supplied by partial application.
    pub args: Vec<Value>,
    /// The host function; only ever called with exactly `arity` arguments.
    pub func: NativeImpl,
}

/// The body of a native. Shared, so a partial application copies only its
/// arguments. The slice is the native's to consume: taking a collection out
/// of it lets an unshared one be updated in place.
pub type NativeImpl = Rc<dyn Fn(&mut [Value]) -> EvalResult>;

impl NativeFn {
    /// A native value with no argument supplied yet.
    #[must_use]
    pub fn value(name: impl Into<Cow<'static, str>>, arity: u32, func: NativeImpl) -> Value {
        Value::Native(Rc::new(NativeFn {
            name: name.into(),
            arity,
            args: Vec::new(),
            func,
        }))
    }
}

impl fmt::Debug for NativeFn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<native fn {}>", self.name)
    }
}

/// A constructed value: the constructor's tag and its fields.
#[derive(Debug)]
pub struct Adt {
    /// The constructor tag.
    pub tag: Rc<str>,
    /// The fields, in declaration order.
    pub args: Box<[Value]>,
}

// Every slot, element and field holds a `Value`, so no variant may carry more
// than one word (`ADR-031`).
const _: () = assert!(size_of::<Value>() == 16);

/// A runtime value.
///
/// `Clone` is cheap by construction: scalars are `Copy`-sized and every
/// compound payload is behind an `Rc` (or is itself a persistent structure),
/// because evaluating a variable clones its value and must not be O(size).
#[derive(Debug, Clone)]
pub enum Value {
    /// `⟁`: a 64-bit signed integer.
    Int(i64),
    /// `⧆`: an IEEE-754 double.
    Real(f64),
    /// A 32-bit integer (`ADR-033`).
    Int32(i32),
    /// A 128-bit integer, boxed to keep a value two words.
    Int128(Rc<i128>),
    /// An IEEE-754 single.
    Real32(f32),
    /// An exact decimal, boxed like `Int128`.
    Dec128(Rc<Decimal>),
    /// `⌘`: an immutable string, stored as a rope.
    Str(Text),
    /// `○`: `◉` or `◎`.
    Bool(bool),
    /// `∅`.
    Unit,
    /// A function written in Obfusku. Never equal to anything.
    Closure(Rc<ClosureData>),
    /// A host function. Never equal to anything, like `Closure`.
    Native(Rc<NativeFn>),
    /// `SEMANTIC_CORE.md` §12: a mutable cell.
    ///
    /// `Rc<RefCell<_>>` gives cell *identity*: copies of the `Rc` alias one
    /// allocation, so a write through one is visible through the others.
    Cell(Rc<RefCell<Value>>),
    /// §9: an ordinary ADT value, `tag(args…)`.
    ///
    /// `Rc<[Value]>` rather than `Vec`: values are persistent, so cloning
    /// (every `Var` lookup) must share structure, not copy it.
    Adt(Rc<Adt>),
    /// §9.2: a persistent, immutable sequence.
    Array(PVec),
    /// A persistent ordered map; keys ordered by the generated total order.
    Map(PMap),
    /// A persistent ordered set (a map whose values are all `Unit`).
    Set(PMap),
    /// A hash map that lists in insertion order (`ADR-037`).
    Hash(HMap),
    /// An immutable byte string (`⌭`, `ADR-027`).
    Bytes(Rc<Vec<u8>>),
    /// What the host shares between threads: a task, a channel, a connection
    /// (`ADR-045`). Equal only to itself.
    Handle(Arc<Box<dyn Any + Send + Sync>>),
}

/// Frees a long `Cons` chain (or any deep ADT spine) without recursing.
///
/// The default drop would recurse once per element and overflow the stack on
/// a long list. The uniquely owned spine is instead unlinked iteratively, so
/// every node is dropped shallow.
impl Drop for Value {
    // Every value drop lands here, so the common case is inlined and only a
    // spine about to be freed pays for the call.
    #[inline]
    fn drop(&mut self) {
        if let Value::Adt(adt) = self
            && !adt.args.is_empty()
            && Rc::strong_count(adt) == 1
        {
            drop_spine(adt);
        }
    }
}

/// Drops a long chain of constructors without recursing.
fn drop_spine(adt: &mut Rc<Adt>) {
    fn take_nested(adt: &mut Rc<Adt>, out: &mut Vec<Value>) {
        if let Some(adt) = Rc::get_mut(adt) {
            for item in &mut adt.args {
                // Only a child about to be freed can recurse; a shared one is
                // a refcount decrement, not worth queueing.
                if matches!(item, Value::Adt(a)
                    if !a.args.is_empty() && Rc::strong_count(a) == 1)
                {
                    out.push(std::mem::replace(item, Value::Unit));
                }
            }
        }
    }
    let mut pending = Vec::new();
    take_nested(adt, &mut pending);
    while let Some(mut node) = pending.pop() {
        if let Value::Adt(adt) = &mut node {
            take_nested(adt, &mut pending);
        }
    }
}

impl Value {
    /// A [`Value::Handle`] on `shared`.
    #[must_use]
    pub fn handle(shared: impl Any + Send + Sync) -> Value {
        Value::Handle(Arc::new(Box::new(shared)))
    }

    /// The value built by constructor `tag` from `args`.
    #[must_use]
    pub fn adt(tag: impl Into<Rc<str>>, args: impl Into<Box<[Value]>>) -> Value {
        Value::Adt(Rc::new(Adt {
            tag: tag.into(),
            args: args.into(),
        }))
    }

    /// Generated structural equality (`SEMANTIC_CORE.md` §18).
    ///
    /// Total and language-defined, never user-supplied. Cells compare by
    /// identity, not contents (§12.1), and closures and natives are never
    /// equal to anything (the final `_` arm), which the type checker rules
    /// out reaching here from source. `NaN` equals itself, unlike the
    /// ordering operators, so `≡` is an equivalence relation.
    #[must_use]
    pub fn structural_eq(&self, other: &Value) -> bool {
        // A worklist, not recursion: data may nest deeper than the stack.
        let mut rest = Vec::new();
        if !eq_heads(self, other, &mut rest) {
            return false;
        }
        while let Some((a, b)) = rest.pop() {
            if !eq_heads(&a, &b, &mut rest) {
                return false;
            }
        }
        true
    }
}

/// Compares everything but the compound children, which are queued on `rest`.
fn eq_heads(a: &Value, b: &Value, rest: &mut Vec<(Value, Value)>) -> bool {
    match (a, b) {
        (Value::Int(a), Value::Int(b)) => a == b,
        (Value::Real(a), Value::Real(b)) => a == b || (a.is_nan() && b.is_nan()),
        (Value::Int32(a), Value::Int32(b)) => a == b,
        (Value::Int128(a), Value::Int128(b)) => a == b,
        (Value::Real32(a), Value::Real32(b)) => a == b || (a.is_nan() && b.is_nan()),
        (Value::Dec128(a), Value::Dec128(b)) => a == b,
        (Value::Str(a), Value::Str(b)) => a == b,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Unit, Value::Unit) => true,
        (Value::Cell(a), Value::Cell(b)) => Rc::ptr_eq(a, b),
        (Value::Adt(a), Value::Adt(b)) => {
            a.tag == b.tag && a.args.len() == b.args.len() && eq_items(&*a.args, &*b.args, rest)
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && eq_items(a.iter(), b.iter(), rest)
        }
        (Value::Set(a), Value::Set(b)) => {
            let (ea, eb) = (a.entries(), b.entries());
            ea.len() == eb.len()
                && eq_items(ea.iter().map(|(k, _)| k), eb.iter().map(|(k, _)| k), rest)
        }
        (Value::Map(a), Value::Map(b)) => {
            let (ea, eb) = (a.entries(), b.entries());
            ea.len() == eb.len()
                && eq_items(
                    ea.iter().flat_map(|(k, v)| [k, v]),
                    eb.iter().flat_map(|(k, v)| [k, v]),
                    rest,
                )
        }
        (Value::Hash(a), Value::Hash(b)) => {
            let (ea, eb) = (a.sorted(), b.sorted());
            ea.len() == eb.len()
                && eq_items(
                    ea.iter().flat_map(|(k, v)| [k, v]),
                    eb.iter().flat_map(|(k, v)| [k, v]),
                    rest,
                )
        }
        (Value::Bytes(a), Value::Bytes(b)) => a == b,
        (Value::Handle(a), Value::Handle(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// Scalars are compared on the spot, so flat data never allocates.
fn eq_items<'a>(
    a: impl IntoIterator<Item = &'a Value>,
    b: impl IntoIterator<Item = &'a Value>,
    rest: &mut Vec<(Value, Value)>,
) -> bool {
    a.into_iter().zip(b).all(|(x, y)| {
        if x.is_compound() {
            rest.push((x.clone(), y.clone()));
            true
        } else {
            eq_heads(x, y, rest)
        }
    })
}

impl Value {
    /// Whether comparing this value means visiting other values.
    pub(crate) fn is_compound(&self) -> bool {
        matches!(
            self,
            Value::Adt(_) | Value::Array(_) | Value::Map(_) | Value::Set(_) | Value::Hash(_)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adt(tag: &str, args: Vec<Value>) -> Value {
        Value::adt(Rc::from(tag), args)
    }

    fn native() -> Value {
        NativeFn::value("f", 1, Rc::new(|a| Ok(a[0].clone())))
    }

    #[test]
    fn scalars_compare_by_value() {
        assert!(Value::Int(1).structural_eq(&Value::Int(1)));
        assert!(!Value::Int(1).structural_eq(&Value::Int(2)));
        assert!(Value::Str(Text::from("a")).structural_eq(&Value::Str(Text::from("a"))));
        assert!(Value::Unit.structural_eq(&Value::Unit));
        assert!(Value::Bool(true).structural_eq(&Value::Bool(true)));
    }

    #[test]
    fn values_of_different_kinds_are_never_equal() {
        assert!(!Value::Int(1).structural_eq(&Value::Real(1.0)));
        assert!(!Value::Unit.structural_eq(&Value::Bool(false)));
    }

    #[test]
    fn nan_equals_itself_unlike_ieee() {
        assert!(Value::Real(f64::NAN).structural_eq(&Value::Real(f64::NAN)));
        assert!(Value::Real(0.0).structural_eq(&Value::Real(-0.0)));
    }

    #[test]
    fn adts_compare_tag_and_fields() {
        let a = adt("Some", vec![Value::Int(1)]);
        assert!(a.structural_eq(&adt("Some", vec![Value::Int(1)])));
        assert!(!a.structural_eq(&adt("Some", vec![Value::Int(2)])));
        assert!(!a.structural_eq(&adt("Other", vec![Value::Int(1)])));
        assert!(!a.structural_eq(&adt("Some", vec![])));
    }

    #[test]
    fn cells_compare_by_identity_not_contents() {
        let a = Value::Cell(Rc::new(RefCell::new(Value::Int(1))));
        let alias = a.clone();
        let twin = Value::Cell(Rc::new(RefCell::new(Value::Int(1))));
        assert!(a.structural_eq(&alias));
        assert!(!a.structural_eq(&twin));
    }

    #[test]
    fn functions_are_never_equal_even_to_themselves() {
        let f = native();
        assert!(!f.structural_eq(&f.clone()));
    }

    #[test]
    fn arrays_compare_elementwise() {
        let arr =
            |xs: &[i64]| Value::Array(PVec::from_vec(xs.iter().map(|&i| Value::Int(i)).collect()));
        assert!(arr(&[1, 2]).structural_eq(&arr(&[1, 2])));
        assert!(!arr(&[1, 2]).structural_eq(&arr(&[1, 3])));
        assert!(!arr(&[1, 2]).structural_eq(&arr(&[1])));
    }

    #[test]
    fn maps_compare_keys_and_values_sets_compare_keys_only() {
        let map = |v: i64| Value::Map(PMap::new().insert(Value::Int(1), Value::Int(v)));
        assert!(map(1).structural_eq(&map(1)));
        assert!(!map(1).structural_eq(&map(2)));
        let set = |v: i64| Value::Set(PMap::new().insert(Value::Int(1), Value::Int(v)));
        assert!(set(1).structural_eq(&set(2)));
    }

    #[test]
    fn bytes_compare_by_content() {
        let b = |xs: &[u8]| Value::Bytes(Rc::new(xs.to_vec()));
        assert!(b(&[1, 2]).structural_eq(&b(&[1, 2])));
        assert!(!b(&[1, 2]).structural_eq(&b(&[2, 1])));
    }

    #[test]
    fn debug_names_functions() {
        assert_eq!(format!("{:?}", native()), "Native(<native fn f>)");
    }

    #[test]
    fn dropping_a_long_spine_does_not_overflow() {
        let mut list = adt("Nil", vec![]);
        for i in 0..200_000 {
            list = adt("Cons", vec![Value::Int(i), list]);
        }
        drop(list);
    }
}
