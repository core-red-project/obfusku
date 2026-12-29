//! Running the resolved IR (`spec/SEMANTIC_CORE.md` §12–§15).
//!
//! Each tree is lowered to instructions over registers and run by one loop
//! (`ADR-032`), so recursion and tail calls use no Rust stack.
//!
//! | Module | Provides |
//! |---|---|
//! | `code` | compiled functions and the instruction set |
//! | `lower` | the resolved tree to instructions |
//! | `vm` | the loop |
//! | `context` | recursion limit, call trace and raise location (per thread) |
//! | `raise` | [`Raised`], [`EvalResult`] and the runtime's own exceptions |
//! | `arith` | the operator table |
//! | `access` | field read/update and array indexing |

mod access;
mod arith;
pub(crate) mod code;
pub(crate) mod context;
mod last_use;
mod lower;
mod raise;
mod vm;
mod watch;

pub use code::Proto;
pub use context::{TraceFrame, set_recursion_limit, take_trace};
pub use raise::{EvalResult, Raised};
pub(crate) use watch::is_keeping;
pub use watch::{Spot, Watcher, set_watcher};

use crate::ir::Node;
use crate::value::{ClosureData, Value};
use context::take_raise_span;
use obfusku_diagnostics::{Diagnostic, Span};
use std::rc::Rc;

/// A method of an interface: a function with no implementations yet
/// (`ADR-034`).
pub(crate) fn method(name: &str) -> Value {
    let name: Rc<str> = Rc::from(name);
    Value::Closure(Rc::new(ClosureData {
        proto: lower::dispatcher(name, Rc::default()),
        args: Vec::new(),
        captured: Rc::from(Vec::new()),
        group: None,
    }))
}

/// Files `implementation` under the type `key` of a [`method`].
pub(crate) fn implement(method: &Value, key: &str, implementation: Value) {
    if let Value::Closure(c) = method
        && let Some(table) = &c.proto.table
    {
        table.borrow_mut().insert(key.into(), implementation);
    }
}

/// Evaluates a top-level expression.
pub fn eval(node: &Node) -> EvalResult {
    vm::run(lower::lower(node, Span::default()))
}

/// [`eval`], converting an uncaught `raise` into a [`Diagnostic`].
///
/// The call trace of that raise stays available through [`take_trace`].
/// `fallback` locates the error when the raise recorded no location of its
/// own (the enclosing top-level binding).
pub fn eval_top(node: &Node, fallback: Span) -> Result<Value, Diagnostic> {
    vm::run(lower::lower(node, fallback)).map_err(|Raised(payload)| {
        Diagnostic::error(
            format!("uncaught exception: {}", crate::ops::show(&payload)),
            take_raise_span().unwrap_or(fallback),
        )
    })
}

/// Applies a function value to one argument, for a host native (`ADR-021`)
/// calling a caller-supplied function.
pub fn apply_value(fv: &Value, av: Value) -> EvalResult {
    vm::apply(fv, av)
}

/// `fv(a)(b)`. A function still missing exactly those two arguments takes
/// them in one frame, with no partial application in between; this is what a
/// fold calls once per element.
pub fn apply_two(fv: &Value, a: Value, b: Value) -> EvalResult {
    vm::apply_two(fv, a, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{Compiler, Globals};
    use crate::value::NativeFn;
    use obfusku_core::ast::{BinOp, Expr, Literal};
    use std::cell::RefCell;
    use std::rc::Rc;

    fn sp() -> Span {
        Span::default()
    }

    fn int(v: i64) -> Expr {
        Expr::Lit(Literal::Int(v), sp())
    }

    fn lambda(param: &str, body: Expr) -> Expr {
        Expr::Lambda {
            param: param.into(),
            param_ty: None,
            body: Rc::new(body),
            span: sp(),
        }
    }

    fn apply(f: Expr, a: Expr) -> Expr {
        Expr::Apply {
            func: Box::new(f),
            arg: Box::new(a),
            span: sp(),
        }
    }

    fn run_expr(e: &Expr) -> EvalResult {
        let node = Compiler::new(&mut Globals::new()).expr(e, None);
        eval(&node)
    }

    #[test]
    fn a_lambda_applied_to_an_argument_returns_it() {
        let got = run_expr(&apply(lambda("x", Expr::Var("x".into(), sp())), int(5)));
        assert!(matches!(got, Ok(Value::Int(5))));
    }

    #[test]
    fn a_partial_application_is_reusable() {
        // let f = λa.λb. a - b in let g = f(10) in g(1) - g(4)
        let sub = |a, b| Expr::BinaryOp {
            op: BinOp::Sub,
            lhs: Box::new(a),
            rhs: Box::new(b),
            span: sp(),
        };
        let var = |n: &str| Expr::Var(n.into(), sp());
        let bind = |name: &str, value, body| Expr::Let {
            name: name.into(),
            value: Box::new(value),
            body: Rc::new(body),
            span: sp(),
        };
        let e = bind(
            "f",
            lambda("a", lambda("b", sub(var("a"), var("b")))),
            bind(
                "g",
                apply(var("f"), int(10)),
                sub(apply(var("g"), int(1)), apply(var("g"), int(4))),
            ),
        );
        assert!(matches!(run_expr(&e), Ok(Value::Int(3))));
    }

    #[test]
    fn an_over_applied_function_runs_before_its_later_arguments() {
        let raise = |tag: &str| Expr::Raise {
            value: Box::new(Expr::Constructor {
                tag: tag.into(),
                args: vec![],
                span: sp(),
            }),
            span: sp(),
        };
        // (λx. raise First)(1)(raise Second)
        let got = run_expr(&apply(
            apply(lambda("x", raise("First")), int(1)),
            raise("Second"),
        ));
        assert!(matches!(got, Err(Raised(Value::Adt(ref a))) if &*a.tag == "First"));
    }

    #[test]
    fn applying_a_non_function_is_an_error_value_not_a_panic() {
        let got = run_expr(&apply(int(1), int(2)));
        assert!(matches!(got, Err(Raised(Value::Adt(ref a))) if &*a.tag == "☇∄"));
    }

    #[test]
    fn apply_value_calls_a_closure_and_a_native() {
        let closure = run_expr(&lambda("x", Expr::Var("x".into(), sp()))).unwrap();
        assert!(matches!(
            apply_value(&closure, Value::Int(3)),
            Ok(Value::Int(3))
        ));
        let native = NativeFn::value(
            "inc",
            1,
            Rc::new(|a| match &a[0] {
                Value::Int(i) => Ok(Value::Int(i + 1)),
                other => Ok(other.clone()),
            }),
        );
        assert!(matches!(
            apply_value(&native, Value::Int(3)),
            Ok(Value::Int(4))
        ));
    }

    #[test]
    fn apply_value_on_a_non_function_raises() {
        assert!(apply_value(&Value::Int(1), Value::Unit).is_err());
    }

    #[test]
    fn an_uncaught_raise_becomes_a_diagnostic_at_its_span() {
        let at = Span::new(obfusku_diagnostics::SourceId(0), 4, 9);
        let node = Compiler::new(&mut Globals::new()).expr(
            &Expr::Raise {
                value: Box::new(Expr::Constructor {
                    tag: "Boom".into(),
                    args: vec![],
                    span: sp(),
                }),
                span: at,
            },
            None,
        );
        let d = eval_top(&node, sp()).unwrap_err();
        assert_eq!(d.primary, at);
        assert_eq!(d.message, "uncaught exception: Boom");
    }

    #[test]
    fn deep_native_recursion_hits_the_limit_instead_of_the_stack() {
        set_recursion_limit(10_000);
        let native = Rc::new(RefCell::new(None::<Value>));
        let slot = Rc::clone(&native);
        let recurse = NativeFn::value(
            "recurse",
            1,
            Rc::new(move |a| {
                let me = slot.borrow().clone().unwrap();
                apply_value(&me, a[0].clone())
            }),
        );
        *native.borrow_mut() = Some(recurse.clone());
        let got = apply_value(&recurse, Value::Unit);
        set_recursion_limit(usize::MAX);
        *native.borrow_mut() = None;
        assert!(matches!(got, Err(Raised(Value::Adt(ref a))) if &*a.tag == "☇∄"));
    }

    #[test]
    fn applying_two_arguments_matches_applying_them_in_turn() {
        let var = |n: &str| Expr::Var(n.into(), sp());
        let sub = Expr::BinaryOp {
            op: BinOp::Sub,
            lhs: Box::new(var("a")),
            rhs: Box::new(var("b")),
            span: sp(),
        };
        let f = run_expr(&lambda("a", lambda("b", sub))).unwrap();
        let direct = apply_two(&f, Value::Int(10), Value::Int(3)).unwrap();
        assert!(matches!(direct, Value::Int(7)));
        let half = apply_value(&f, Value::Int(10)).unwrap();
        assert!(matches!(
            apply_value(&half, Value::Int(3)),
            Ok(Value::Int(7))
        ));
    }
}
