//! Explicit `Int ↔ Real` conversion (`SEMANTIC_CORE.md` §20.3,
//! `GLYPH_SYSTEM_DESIGN.md` §10.6) — host-provided natives for the same
//! reason `Array`'s combinators are (`ADR-021`): there is no Core
//! primitive that crosses between `Int` and `Real`, and none should be
//! added (§20.2's "no implicit coercion" stays true at the operator
//! level; these are the two explicit escape hatches).
//!
//! - `↗ : Int → Real` — total, never raises. May lose precision for
//!   `|n| > 2^53` (`f64`'s exact-integer range) — intentional, not an
//!   exceptional condition.
//! - `↘ : Real → Int` — partial. The three-way disjoint contract below
//!   is tested directly against §20.3's table rather than delegated to
//!   whatever Rust's own `as` cast does at its edges (which saturates,
//!   not what this language's contract specifies).

use super::marshal::{func, int_arg, invalid};
use super::registry::Registry;
use obfusku_runtime::Value;
use obfusku_runtime::eval::Raised;
use obfusku_runtime::ops::cmp_total;
use obfusku_typecheck::{Constraint, Prelude, Type, TypeVarId};
use rust_decimal::Decimal;
use std::collections::HashMap;
use std::rc::Rc;

/// The exact `i64` range as `f64` bounds — `i64::MAX as f64` itself
/// rounds *up* past the true maximum (`f64` cannot represent
/// `i64::MAX` exactly), so comparing against it directly would wrongly
/// accept some values that don't actually fit. `2.0^63` is exactly
/// representable in `f64` and is the correct exclusive upper bound;
/// `-2.0^63` (`i64::MIN`) is exactly representable and is the correct
/// inclusive lower bound.
const I64_MIN_AS_F64: f64 = -9_223_372_036_854_775_808.0;
/// `2^63`: the first `f64` outside `i64`'s range. The upper bound is
/// exclusive because `i64::MAX` itself is not exactly representable as `f64`.
const I64_MAX_EXCLUSIVE_AS_F64: f64 = 9_223_372_036_854_775_808.0;

/// The built-in `☇⟁` exception (`ADR-008`): arithmetic that
/// leaves `i64` raises instead of wrapping, so a wrong answer is never silent.
fn integer_overflow() -> Raised {
    Raised(Value::adt(Rc::from("☇⟁"), vec![]))
}

/// §20.3's table, applied directly — no reliance on `f64 as i64`'s own
/// (saturating, not raising) edge-case behavior.
fn real_to_int(r: f64) -> Result<i64, Raised> {
    if r.is_nan() || r.is_infinite() {
        return Err(invalid(format!(
            "'\u{2198}' expects a finite Real, found {r}"
        )));
    }
    let truncated = r.trunc();
    if !(I64_MIN_AS_F64..I64_MAX_EXCLUSIVE_AS_F64).contains(&truncated) {
        return Err(integer_overflow());
    }
    Ok(truncated as i64)
}

/// A binary operation on integers.
type IntOp = fn(i64, i64) -> i64;
/// A unary function on reals.
type RealFn = fn(f64) -> f64;
/// A binary operation on reals.
type RealOp = fn(f64, f64) -> f64;

/// Exponentiation by squaring; every multiply is checked, so an overflow
/// anywhere raises `☇⟁`.
fn int_pow(base: i64, exp: i64) -> Result<i64, Raised> {
    if exp < 0 {
        return Err(invalid(format!(
            "'⋆' expects a non-negative exponent, found {exp}"
        )));
    }
    let (mut acc, mut b, mut e) = (1i64, base, exp);
    while e > 0 {
        if e & 1 == 1 {
            acc = acc.checked_mul(b).ok_or_else(integer_overflow)?;
        }
        e >>= 1;
        if e > 0 {
            b = b.checked_mul(b).ok_or_else(integer_overflow)?;
        }
    }
    Ok(acc)
}

/// Shift counts outside `0..=63` raise `☇∄` instead of being
/// masked, so a shift by 64 is an error and not a silent shift by 0.
fn shift_count(op: &str, n: i64) -> Result<u32, Raised> {
    match u32::try_from(n) {
        Ok(c) if c < 64 => Ok(c),
        _ => Err(invalid(format!(
            "'{op}' expects a shift count in 0..=63, found {n}"
        ))),
    }
}

/// `v` as `Real`, or `☇∄` naming `op`.
fn real_arg(op: &str, v: &Value) -> Result<f64, Raised> {
    match v {
        Value::Real(r) => Ok(*r),
        other => Err(invalid(format!("'{op}' expects a Real, found {other:?}"))),
    }
}

/// A number of any width, held exactly enough to convert from.
enum Number {
    /// Any integer width.
    Int(i128),
    /// Either real width.
    Real(f64),
    /// An exact decimal.
    Dec(Decimal),
}

/// `v` as a number, or `☇∄` naming `op`.
fn number(op: &str, v: &Value) -> Result<Number, Raised> {
    Ok(match v {
        Value::Int(n) => Number::Int(i128::from(*n)),
        Value::Int32(n) => Number::Int(i128::from(*n)),
        Value::Int128(n) => Number::Int(**n),
        Value::Real(x) => Number::Real(*x),
        Value::Real32(x) => Number::Real(f64::from(*x)),
        Value::Dec128(d) => Number::Dec(**d),
        other => return Err(invalid(format!("'{op}' expects a number, found {other:?}"))),
    })
}

/// `2^127`, the first `f64` outside `i128`.
const I128_EXCLUSIVE_AS_F64: f64 = 170_141_183_460_469_231_731_687_303_715_884_105_728.0;

/// Truncation toward zero (`ADR-033`).
fn to_i128(op: &str, v: &Value) -> Result<i128, Raised> {
    match number(op, v)? {
        Number::Int(n) => Ok(n),
        Number::Real(x) if !x.is_finite() => Err(invalid(format!(
            "'{op}' expects a finite number, found {x}"
        ))),
        Number::Real(x) => {
            let whole = x.trunc();
            if (-I128_EXCLUSIVE_AS_F64..I128_EXCLUSIVE_AS_F64).contains(&whole) {
                Ok(whole as i128)
            } else {
                Err(integer_overflow())
            }
        }
        Number::Dec(d) => i128::try_from(d.trunc()).map_err(|_| integer_overflow()),
    }
}

/// `v` converted to a real.
fn to_f64(op: &str, v: &Value) -> Result<f64, Raised> {
    Ok(match number(op, v)? {
        Number::Int(n) => n as f64,
        Number::Real(x) => x,
        // Through the digits, which rounds to nearest.
        Number::Dec(d) => d.to_string().parse().unwrap_or(f64::NAN),
    })
}

/// `v` converted to an exact decimal.
fn to_decimal(op: &str, v: &Value) -> Result<Decimal, Raised> {
    match number(op, v)? {
        Number::Int(n) => Decimal::try_from_i128_with_scale(n, 0).map_err(|_| integer_overflow()),
        Number::Dec(d) => Ok(d),
        Number::Real(x) if !x.is_finite() => Err(invalid(format!(
            "'{op}' expects a finite number, found {x}"
        ))),
        // The shortest digits that read back as `x`, so `0.1` stays `0.1`.
        Number::Real(x) => {
            let digits = match v {
                Value::Real32(x) => x.to_string(),
                _ => x.to_string(),
            };
            digits.parse().map_err(|_| integer_overflow())
        }
    }
}

/// The type glyphs as functions (`ADR-033`).
fn conversions(r: &mut Registry) {
    let mut add = |name: &'static str, to: Type, f: fn(&Value) -> Result<Value, Raised>| {
        r.add(
            name,
            &[0],
            &[(0, Constraint::Numeric)],
            func(Type::Var(TypeVarId(0)), to),
            1,
            Rc::new(move |a| f(&a[0])),
        );
    };
    add("⟁", Type::Int, |v| {
        i64::try_from(to_i128("⟁", v)?)
            .map(Value::Int)
            .map_err(|_| integer_overflow())
    });
    add("⟁³²", Type::Int32, |v| {
        i32::try_from(to_i128("⟁³²", v)?)
            .map(Value::Int32)
            .map_err(|_| integer_overflow())
    });
    add("⟁¹²⁸", Type::Int128, |v| {
        to_i128("⟁¹²⁸", v).map(|n| Value::Int128(Rc::new(n)))
    });
    add("⧆", Type::Real, |v| to_f64("⧆", v).map(Value::Real));
    add("⧆³²", Type::Real32, |v| {
        to_f64("⧆³²", v).map(|x| Value::Real32(x as f32))
    });
    add("⧆¹²⁸", Type::Dec128, |v| {
        to_decimal("⧆¹²⁸", v).map(|d| Value::Dec128(Rc::new(d)))
    });
}

/// `↗` and `↘` with their type schemes.
#[must_use]
pub fn load() -> (Prelude, HashMap<String, Value>) {
    let mut r = Registry::default();
    conversions(&mut r);
    let (int, real) = (Type::Int, Type::Real);
    let binary = |t: &Type| func(t.clone(), func(t.clone(), t.clone()));
    let unary = |t: &Type| func(t.clone(), t.clone());

    r.add(
        "\u{2197}",
        &[],
        &[],
        func(Type::Int, Type::Real),
        1,
        Rc::new(|a| Ok(Value::Real(int_arg("\u{2197}", &a[0])? as f64))),
    );
    r.add(
        "\u{2198}",
        &[],
        &[],
        func(Type::Real, Type::Int),
        1,
        Rc::new(|a| real_to_int(real_arg("\u{2198}", &a[0])?).map(Value::Int)),
    );

    // Int (`ADR-027`).
    r.add(
        "∥",
        &[],
        &[],
        unary(&int),
        1,
        Rc::new(|a| {
            int_arg("∥", &a[0])?
                .checked_abs()
                .map(Value::Int)
                .ok_or_else(integer_overflow)
        }),
    );
    r.add(
        "⋆",
        &[],
        &[],
        binary(&int),
        2,
        Rc::new(|a| int_pow(int_arg("⋆", &a[0])?, int_arg("⋆", &a[1])?).map(Value::Int)),
    );
    let bitwise: [(&'static str, IntOp); 3] = [
        ("⊓", |x, y| x & y),
        ("⊔", |x, y| x | y),
        ("⊗", |x, y| x ^ y),
    ];
    for (name, op) in bitwise {
        r.add(
            name,
            &[],
            &[],
            binary(&int),
            2,
            Rc::new(move |a| Ok(Value::Int(op(int_arg(name, &a[0])?, int_arg(name, &a[1])?)))),
        );
    }
    r.add(
        "∼",
        &[],
        &[],
        unary(&int),
        1,
        Rc::new(|a| Ok(Value::Int(!int_arg("∼", &a[0])?))),
    );
    r.add(
        "⋘",
        &[],
        &[],
        binary(&int),
        2,
        Rc::new(|a| {
            let n = shift_count("⋘", int_arg("⋘", &a[1])?)?;
            Ok(Value::Int(((int_arg("⋘", &a[0])? as u64) << n) as i64))
        }),
    );
    r.add(
        "⋙",
        &[],
        &[],
        binary(&int),
        2,
        Rc::new(|a| {
            let n = shift_count("⋙", int_arg("⋙", &a[1])?)?;
            Ok(Value::Int(int_arg("⋙", &a[0])? >> n))
        }),
    );

    // Minimum and maximum over any ordered type, by the generated order.
    let a = Type::Var(TypeVarId(0));
    let ord = [(0, Constraint::Ord)];
    r.add(
        "⊥",
        &[0],
        &ord,
        binary(&a),
        2,
        Rc::new(|v| {
            Ok(if cmp_total(&v[1], &v[0]).is_lt() {
                v[1].clone()
            } else {
                v[0].clone()
            })
        }),
    );
    r.add(
        "⊤",
        &[0],
        &ord,
        binary(&a),
        2,
        Rc::new(|v| {
            Ok(if cmp_total(&v[1], &v[0]).is_gt() {
                v[1].clone()
            } else {
                v[0].clone()
            })
        }),
    );

    // Real: IEEE-754 — an argument outside a function's domain gives
    // `NaN`; nothing here raises.
    let unary_real: [(&'static str, RealFn); 9] = [
        ("√", f64::sqrt),
        ("⌊", f64::floor),
        ("⌃", f64::ceil),
        ("⌾", f64::round),
        ("ℯ", f64::exp),
        ("ℓ", f64::ln),
        ("∿", f64::sin),
        ("∾", f64::cos),
        ("∦", f64::abs),
    ];
    for (name, f) in unary_real {
        r.add(
            name,
            &[],
            &[],
            unary(&real),
            1,
            Rc::new(move |a| Ok(Value::Real(f(real_arg(name, &a[0])?)))),
        );
    }
    let binary_real: [(&'static str, RealOp); 2] = [("⋇", f64::powf), ("∠", f64::atan2)];
    for (name, f) in binary_real {
        r.add(
            name,
            &[],
            &[],
            binary(&real),
            2,
            Rc::new(move |a| {
                Ok(Value::Real(f(
                    real_arg(name, &a[0])?,
                    real_arg(name, &a[1])?,
                )))
            }),
        );
    }
    r.add(
        "⍥",
        &[],
        &[],
        func(real.clone(), Type::Bool),
        1,
        Rc::new(|a| Ok(Value::Bool(real_arg("⍥", &a[0])?.is_finite()))),
    );
    r.add(
        "ϖ",
        &[],
        &[],
        real.clone(),
        0,
        Rc::new(|_| Ok(Value::Real(std::f64::consts::PI))),
    );
    r.add(
        "∞",
        &[],
        &[],
        real,
        0,
        Rc::new(|_| Ok(Value::Real(f64::INFINITY))),
    );

    r.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use obfusku_runtime::eval::apply_value;

    fn call(name: &str, values: &HashMap<String, Value>, arg: Value) -> Result<Value, Raised> {
        match values.get(name).unwrap() {
            Value::Native(_) => apply_value(values.get(name).unwrap(), arg),
            _ => panic!("expected a native"),
        }
    }

    #[test]
    fn to_real_scheme_matches_actual_behavior() {
        let (_, values) = load();
        assert!(matches!(
            call("\u{2197}", &values, Value::Int(42)),
            Ok(Value::Real(r)) if r == 42.0
        ));
    }

    #[test]
    fn to_real_never_raises_even_for_large_magnitudes() {
        let (_, values) = load();
        assert!(call("\u{2197}", &values, Value::Int(i64::MAX)).is_ok());
        assert!(call("\u{2197}", &values, Value::Int(i64::MIN)).is_ok());
    }

    #[test]
    fn to_int_truncates_toward_zero_for_positive_and_negative_fractions() {
        let (_, values) = load();
        assert!(matches!(
            call("\u{2198}", &values, Value::Real(3.9)),
            Ok(Value::Int(3))
        ));
        assert!(matches!(
            call("\u{2198}", &values, Value::Real(-3.9)),
            Ok(Value::Int(-3))
        ));
    }

    #[test]
    fn to_int_rejects_nan_and_infinity_as_invalid() {
        let (_, values) = load();
        for r in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            match &call("\u{2198}", &values, Value::Real(r)) {
                Err(Raised(Value::Adt(a))) => assert_eq!(&*a.tag, "☇∄"),
                other => panic!("expected ☇∄, got {other:?}"),
            }
        }
    }

    #[test]
    fn to_int_rejects_out_of_i64_range_values_as_integer_overflow() {
        let (_, values) = load();
        for r in [1e30, -1e30, I64_MAX_EXCLUSIVE_AS_F64, I64_MIN_AS_F64 * 1.1] {
            match &call("\u{2198}", &values, Value::Real(r)) {
                Err(Raised(Value::Adt(a))) => assert_eq!(&*a.tag, "☇⟁"),
                other => panic!("expected ☇⟁, got {other:?}"),
            }
        }
    }

    #[test]
    fn to_int_accepts_the_exact_i64_boundaries() {
        let (_, values) = load();
        assert!(matches!(
            call("\u{2198}", &values, Value::Real(I64_MIN_AS_F64)),
            Ok(Value::Int(i64::MIN))
        ));
    }
}
