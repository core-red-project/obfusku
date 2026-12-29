//! The generated total order and the comparison operators built on it.

use crate::value::Value;
use crate::variants;
use std::cmp::Ordering;

/// A total order, consistent with structural equality
/// (`SEMANTIC_CORE.md` §18).
///
/// `NaN` equals itself and sorts above every other `Real`, and `-0.0` equals
/// `0.0`, so sorting and map keys are deterministic. Strings compare by
/// bytes (which for UTF-8 is code-point order); constructors of one type
/// compare by declaration order, then their fields left to right; sequences
/// compare lexicographically with the shorter first.
#[must_use]
pub fn cmp_total(a: &Value, b: &Value) -> Ordering {
    // The usual map keys, settled without the worklist.
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => return x.cmp(y),
        (Value::Str(x), Value::Str(y)) => return x.as_bytes().cmp(y.as_bytes()),
        _ => {}
    }
    // A worklist, not recursion: data may nest deeper than the stack.
    let mut rest = Vec::new();
    let mut order = cmp_heads(a, b, &mut rest);
    while order == Ordering::Equal {
        order = match rest.pop() {
            Some(Task::Pair(a, b)) => cmp_heads(&a, &b, &mut rest),
            Some(Task::Settle(length)) => length,
            None => break,
        };
    }
    order
}

/// What is left to compare, the next on top.
enum Task {
    /// Two values still to compare.
    Pair(Value, Value),
    /// The verdict of a sequence whose common prefix compared equal.
    Settle(Ordering),
}

/// `NaN` sorts after every number, and equal to itself.
fn cmp_float(x: f64, y: f64) -> Ordering {
    match (x.is_nan(), y.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
    }
}

/// Orders two values as far as possible without their compound children.
fn cmp_heads(a: &Value, b: &Value, rest: &mut Vec<Task>) -> Ordering {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => x.cmp(y),
        (Value::Real(x), Value::Real(y)) => cmp_float(*x, *y),
        (Value::Real32(x), Value::Real32(y)) => cmp_float(f64::from(*x), f64::from(*y)),
        (Value::Int32(x), Value::Int32(y)) => x.cmp(y),
        (Value::Int128(x), Value::Int128(y)) => x.cmp(y),
        (Value::Dec128(x), Value::Dec128(y)) => x.cmp(y),
        (Value::Str(x), Value::Str(y)) => x.as_bytes().cmp(y.as_bytes()),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Unit, Value::Unit) => Ordering::Equal,
        (Value::Adt(a), Value::Adt(b)) => {
            // The same constructor (the common case when sorting) needs no
            // declaration-order lookup.
            if a.tag == b.tag {
                return cmp_seq(a.args.iter(), b.args.iter(), rest);
            }
            variants::ordinal(&a.tag)
                .cmp(&variants::ordinal(&b.tag))
                .then_with(|| a.tag.cmp(&b.tag))
        }
        (Value::Array(x), Value::Array(y)) => cmp_seq(x.iter(), y.iter(), rest),
        (Value::Map(x), Value::Map(y)) => {
            let (ex, ey) = (x.entries(), y.entries());
            cmp_seq(
                ex.iter().flat_map(|(k, v)| [k, v]),
                ey.iter().flat_map(|(k, v)| [k, v]),
                rest,
            )
        }
        (Value::Set(x), Value::Set(y)) => {
            let (ex, ey) = (x.entries(), y.entries());
            cmp_seq(ex.iter().map(|(k, _)| k), ey.iter().map(|(k, _)| k), rest)
        }
        (Value::Hash(x), Value::Hash(y)) => {
            let (ex, ey) = (x.sorted(), y.sorted());
            cmp_seq(
                ex.iter().flat_map(|(k, v)| [k, v]),
                ey.iter().flat_map(|(k, v)| [k, v]),
                rest,
            )
        }
        (Value::Bytes(x), Value::Bytes(y)) => x.cmp(y),
        // Unreachable through well-typed source (no order for functions or
        // cells, or across kinds); defined only so the function is total.
        _ => Ordering::Equal,
    }
}

/// Lexicographic comparison, shorter first when one is a prefix. Leading
/// scalars are settled on the spot, so flat data never allocates; from the
/// first compound item on, pairs are queued.
fn cmp_seq<'a>(
    mut a: impl Iterator<Item = &'a Value>,
    mut b: impl Iterator<Item = &'a Value>,
    rest: &mut Vec<Task>,
) -> Ordering {
    let mark = rest.len();
    let length = loop {
        match (a.next(), b.next()) {
            (None, None) => break Ordering::Equal,
            (None, Some(_)) => break Ordering::Less,
            (Some(_), None) => break Ordering::Greater,
            (Some(x), Some(y)) if rest.len() == mark && !x.is_compound() => {
                let order = cmp_heads(x, y, rest);
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => rest.push(Task::Pair(x.clone(), y.clone())),
        }
    };
    if rest.len() == mark {
        return length;
    }
    rest.push(Task::Settle(length));
    rest[mark..].reverse();
    Ordering::Equal
}

/// The ordering behind `<`, `>`, `≤`, `≥`.
///
/// A bare `Real` follows IEEE-754: `NaN` is unordered, so `None` and every
/// comparison is `false`. Everything else uses [`cmp_total`]. (A `Real`
/// *inside* a structure is ordered totally, so sorting a list holding `NaN`
/// still works.)
#[must_use]
pub fn cmp_operator(a: &Value, b: &Value) -> Option<Ordering> {
    match (a, b) {
        (Value::Real(x), Value::Real(y)) => x.partial_cmp(y),
        (Value::Real32(x), Value::Real32(y)) => x.partial_cmp(y),
        _ => Some(cmp_total(a, b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistent::{PMap, PVec, Text};
    use std::rc::Rc;

    fn int(i: i64) -> Value {
        Value::Int(i)
    }
    fn real(r: f64) -> Value {
        Value::Real(r)
    }
    fn text(s: &str) -> Value {
        Value::Str(Text::from(s))
    }
    fn adt(tag: &str, args: Vec<Value>) -> Value {
        Value::adt(Rc::from(tag), args)
    }
    fn array(xs: &[i64]) -> Value {
        Value::Array(PVec::from_vec(xs.iter().map(|&i| int(i)).collect()))
    }

    #[test]
    fn integers_order_numerically() {
        assert_eq!(cmp_total(&int(-1), &int(2)), Ordering::Less);
        assert_eq!(cmp_total(&int(2), &int(2)), Ordering::Equal);
    }

    #[test]
    fn nan_is_equal_to_itself_and_above_everything() {
        let nan = real(f64::NAN);
        assert_eq!(cmp_total(&nan, &nan), Ordering::Equal);
        assert_eq!(cmp_total(&nan, &real(f64::INFINITY)), Ordering::Greater);
        assert_eq!(cmp_total(&real(1.0), &nan), Ordering::Less);
    }

    #[test]
    fn negative_zero_equals_zero() {
        assert_eq!(cmp_total(&real(-0.0), &real(0.0)), Ordering::Equal);
    }

    #[test]
    fn strings_compare_by_bytes() {
        assert_eq!(cmp_total(&text("a"), &text("b")), Ordering::Less);
        assert_eq!(cmp_total(&text("ab"), &text("a")), Ordering::Greater);
    }

    #[test]
    fn false_sorts_before_true() {
        assert_eq!(
            cmp_total(&Value::Bool(false), &Value::Bool(true)),
            Ordering::Less
        );
    }

    #[test]
    fn constructors_of_one_type_order_by_declaration() {
        crate::variants::register(&[obfusku_core::ast::TypeDecl {
            tag: "OrdKind".into(),
            type_params: vec![],
            variants: ["OrdFirst", "OrdSecond"]
                .iter()
                .map(|t| obfusku_core::ast::VariantDecl {
                    tag: (*t).into(),
                    fields: vec![],
                    field_names: None,
                    span: obfusku_diagnostics::Span::default(),
                })
                .collect(),
            span: obfusku_diagnostics::Span::default(),
        }]);
        assert_eq!(
            cmp_total(&adt("OrdFirst", vec![]), &adt("OrdSecond", vec![])),
            Ordering::Less
        );
    }

    #[test]
    fn the_same_constructor_compares_its_fields_left_to_right() {
        let a = adt("Pair", vec![int(1), int(9)]);
        let b = adt("Pair", vec![int(2), int(0)]);
        assert_eq!(cmp_total(&a, &b), Ordering::Less);
    }

    #[test]
    fn sequences_are_lexicographic_and_shorter_first() {
        assert_eq!(cmp_total(&array(&[1, 2]), &array(&[1, 3])), Ordering::Less);
        assert_eq!(cmp_total(&array(&[1]), &array(&[1, 0])), Ordering::Less);
        assert_eq!(cmp_total(&array(&[]), &array(&[])), Ordering::Equal);
    }

    #[test]
    fn maps_compare_by_their_interleaved_entries() {
        let m = |k: i64| Value::Map(PMap::new().insert(int(k), int(0)));
        assert_eq!(cmp_total(&m(1), &m(2)), Ordering::Less);
    }

    #[test]
    fn bytes_compare_lexicographically() {
        let b = |xs: &[u8]| Value::Bytes(Rc::new(xs.to_vec()));
        assert_eq!(cmp_total(&b(&[1, 2]), &b(&[1, 3])), Ordering::Less);
    }

    #[test]
    fn unrelated_kinds_are_defined_as_equal_to_stay_total() {
        assert_eq!(cmp_total(&int(1), &text("a")), Ordering::Equal);
    }

    #[test]
    fn the_operator_ordering_of_nan_is_unordered() {
        assert_eq!(cmp_operator(&real(f64::NAN), &real(1.0)), None);
        assert_eq!(cmp_operator(&real(1.0), &real(2.0)), Some(Ordering::Less));
    }

    #[test]
    fn the_operator_ordering_of_other_kinds_is_total() {
        assert_eq!(cmp_operator(&int(1), &int(2)), Some(Ordering::Less));
        assert_eq!(
            cmp_operator(&array(&[1]), &array(&[1])),
            Some(Ordering::Equal)
        );
    }

    #[test]
    fn nesting_deeper_than_the_stack_compares_and_shows() {
        let chain = |end: i64| (0..2_000_000).fold(int(end), |v, _| adt("N", vec![v, int(0)]));
        let small = std::thread::Builder::new().stack_size(256 * 1024);
        let done = small.spawn(move || {
            let (a, b, c) = (chain(1), chain(1), chain(2));
            assert_eq!(cmp_total(&a, &b), Ordering::Equal);
            assert_eq!(cmp_total(&a, &c), Ordering::Less);
            assert!(a.structural_eq(&b) && !a.structural_eq(&c));
            assert!(crate::ops::show(&a).starts_with("N(N("));
        });
        done.unwrap().join().unwrap();
    }

    #[test]
    fn an_earlier_field_decides_before_a_later_nested_one() {
        let v = |first: i64, deep: i64| {
            adt(
                "P",
                vec![adt("Q", vec![int(first)]), adt("Q", vec![int(deep)])],
            )
        };
        assert_eq!(cmp_total(&v(1, 9), &v(2, 0)), Ordering::Less);
        assert_eq!(cmp_total(&v(1, 0), &v(1, 9)), Ordering::Less);
    }
}
