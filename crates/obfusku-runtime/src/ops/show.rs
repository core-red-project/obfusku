//! Canonical rendering of a value as source-like text.

use crate::value::Value;
use crate::variants;
use std::borrow::Cow;
use std::fmt::Write as _;

/// Renders `v` the way a program would write it.
///
/// Used for `show`, for the REPL, and for the "uncaught exception: …"
/// message, so all three agree. Works from a list of pending parts, so data
/// nested deeper than the stack still renders.
#[must_use]
pub fn show(v: &Value) -> String {
    let mut out = String::new();
    // The next part to write is on top.
    let mut pending = vec![Part::Value(v.clone())];
    while let Some(part) = pending.pop() {
        match part {
            Part::Text(text) => out.push_str(&text),
            Part::Value(value) => {
                let mark = pending.len();
                open(&value, &mut out, &mut pending);
                pending[mark..].reverse();
            }
        }
    }
    out
}

/// Work left when rendering without recursion.
enum Part {
    /// A value still to render.
    Value(Value),
    /// Punctuation to append.
    Text(Cow<'static, str>),
}

/// Fixed punctuation.
fn text(s: &'static str) -> Part {
    Part::Text(Cow::Borrowed(s))
}

/// Appends `s` as a string literal.
fn escape(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Comma-separated values.
fn queue_seq<'a>(items: impl Iterator<Item = &'a Value>, pending: &mut Vec<Part>) {
    for (i, x) in items.enumerate() {
        if i > 0 {
            pending.push(text(", "));
        }
        pending.push(Part::Value(x.clone()));
    }
}

/// The non-finite floats have their own spelling.
fn float(r: f64, out: &mut String, finite: impl FnOnce(&mut String)) {
    if r.is_nan() {
        out.push_str("NaN");
    } else if r.is_infinite() {
        out.push_str(if r > 0.0 { "∞" } else { "−∞" });
    } else {
        finite(out);
    }
}

/// Writes what `v` starts with and queues the rest, in reading order.
fn open(v: &Value, out: &mut String, pending: &mut Vec<Part>) {
    match v {
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Real(r) => float(*r, out, |out| {
            let _ = write!(out, "{r:?}");
        }),
        Value::Real32(r) => float(f64::from(*r), out, |out| {
            let _ = write!(out, "{r:?}");
        }),
        Value::Int32(i) => out.push_str(&i.to_string()),
        Value::Int128(i) => out.push_str(&i.to_string()),
        Value::Dec128(d) => out.push_str(&d.to_string()),
        Value::Str(s) => escape(s, out),
        Value::Bool(true) => out.push('◉'),
        Value::Bool(false) => out.push('◎'),
        Value::Unit => out.push('∅'),
        Value::Closure(_) => out.push_str("<function>"),
        Value::Native(f) => drop(write!(out, "<native {}>", f.name)),
        Value::Handle(_) => out.push_str("<handle>"),
        Value::Cell(c) => {
            out.push_str("˚(");
            pending.extend([Part::Value(c.borrow().clone()), text(")")]);
        }
        Value::Array(a) => {
            out.push('[');
            queue_seq(a.iter(), pending);
            pending.push(text("]"));
        }
        Value::Map(m) => {
            out.push_str("⍬[");
            for (i, (k, val)) in m.entries().into_iter().enumerate() {
                if i > 0 {
                    pending.push(text(", "));
                }
                pending.extend([Part::Value(k), text(" ↦ "), Part::Value(val)]);
            }
            pending.push(text("]"));
        }
        Value::Set(s) => {
            out.push_str("⍭[");
            queue_seq(s.entries().iter().map(|(k, _)| k), pending);
            pending.push(text("]"));
        }
        Value::Hash(m) => {
            out.push_str("⧈[");
            for (i, (k, val)) in m.iter().enumerate() {
                if i > 0 {
                    pending.push(text(", "));
                }
                pending.extend([
                    Part::Value(k.clone()),
                    text(" ↦ "),
                    Part::Value(val.clone()),
                ]);
            }
            pending.push(text("]"));
        }
        Value::Bytes(b) => {
            out.push_str("⌭\"");
            for byte in b.iter() {
                let _ = write!(out, "{byte:02x}");
            }
            out.push('"');
        }
        Value::Adt(adt) => open_adt(&adt.tag, &adt.args, out, pending),
    }
}

/// A constructor application: a record, or a plain `Tag(args)`.
fn open_adt(tag: &str, args: &[Value], out: &mut String, pending: &mut Vec<Part>) {
    // A tuple has no name to write (`ADR-038`).
    if !tag.starts_with('(') {
        out.push_str(tag);
    }
    if args.is_empty() {
        return;
    }
    match variants::variant(tag).and_then(|m| m.field_names) {
        Some(names) if names.len() == args.len() => {
            out.push_str(" { ");
            for (i, (name, arg)) in names.iter().zip(args).enumerate() {
                if i > 0 {
                    pending.push(text(" ⟢ "));
                }
                pending.push(Part::Text(Cow::Owned(format!("{name}: "))));
                pending.push(Part::Value(arg.clone()));
            }
            pending.push(text(" }"));
        }
        _ => {
            out.push('(');
            queue_seq(args.iter(), pending);
            pending.push(text(")"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistent::{PMap, PVec, Text};
    use std::rc::Rc;

    fn adt(tag: &str, args: Vec<Value>) -> Value {
        Value::adt(Rc::from(tag), args)
    }

    #[test]
    fn scalars_render_with_the_languages_glyphs() {
        assert_eq!(show(&Value::Int(-3)), "-3");
        assert_eq!(show(&Value::Bool(true)), "◉");
        assert_eq!(show(&Value::Bool(false)), "◎");
        assert_eq!(show(&Value::Unit), "∅");
    }

    #[test]
    fn reals_render_with_a_decimal_point_and_special_values_by_name() {
        assert_eq!(show(&Value::Real(2.0)), "2.0");
        assert_eq!(show(&Value::Real(f64::NAN)), "NaN");
        assert_eq!(show(&Value::Real(f64::INFINITY)), "∞");
        assert_eq!(show(&Value::Real(f64::NEG_INFINITY)), "−∞");
    }

    #[test]
    fn strings_are_quoted_and_escaped() {
        let s = Value::Str(Text::from("a\"b\\c\nd"));
        assert_eq!(show(&s), "\"a\\\"b\\\\c\\nd\"");
    }

    #[test]
    fn arrays_maps_sets_and_bytes_render_their_contents() {
        let arr = Value::Array(PVec::from_vec(vec![Value::Int(1), Value::Int(2)]));
        assert_eq!(show(&arr), "[1, 2]");
        let map = Value::Map(PMap::new().insert(Value::Int(1), Value::Int(2)));
        assert_eq!(show(&map), "⍬[1 ↦ 2]");
        let set = Value::Set(PMap::new().insert(Value::Int(1), Value::Unit));
        assert_eq!(show(&set), "⍭[1]");
        assert_eq!(
            show(&Value::Bytes(Rc::new(vec![0xab_u8, 0x01]))),
            "⌭\"ab01\""
        );
    }

    #[test]
    fn a_cell_shows_its_contents() {
        let cell = Value::Cell(Rc::new(std::cell::RefCell::new(Value::Int(5))));
        assert_eq!(show(&cell), "˚(5)");
    }

    #[test]
    fn constructors_render_positionally() {
        assert_eq!(show(&adt("None", vec![])), "None");
        assert_eq!(
            show(&adt("Pair", vec![Value::Int(1), Value::Int(2)])),
            "Pair(1, 2)"
        );
    }

    #[test]
    fn lists_render_as_nested_cons_and_survive_great_length() {
        let list = adt(
            "⁝",
            vec![Value::Int(1), adt("⁝", vec![Value::Int(2), Value::Unit])],
        );
        assert_eq!(show(&list), "⁝(1, ⁝(2, ∅))");

        let mut long = Value::Unit;
        for i in 0..50_000 {
            long = adt("⁝", vec![Value::Int(i), long]);
        }
        assert!(show(&long).ends_with(&")".repeat(50_000)));
    }

    #[test]
    fn records_render_with_their_field_names() {
        crate::variants::register(&[obfusku_core::ast::TypeDecl {
            tag: "ShowPoint".into(),
            type_params: vec![],
            variants: vec![obfusku_core::ast::VariantDecl {
                tag: "ShowPoint".into(),
                fields: vec![],
                field_names: Some(vec!["x".into(), "y".into()]),
                span: obfusku_diagnostics::Span::default(),
            }],
            span: obfusku_diagnostics::Span::default(),
        }]);
        assert_eq!(
            show(&adt("ShowPoint", vec![Value::Int(1), Value::Int(2)])),
            "ShowPoint { x: 1 ⟢ y: 2 }"
        );
    }

    #[test]
    fn functions_render_without_internals() {
        let native = crate::value::NativeFn::value("f", 1, Rc::new(|a| Ok(a[0].clone())));
        assert_eq!(show(&native), "<native f>");
    }
}
