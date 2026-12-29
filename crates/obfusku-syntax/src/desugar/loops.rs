//! `↻` and `∀` to a local function that calls itself in tail position
//! (`ADR-039`). The names it makes start with `$`, which no source name can.

use super::lowerer::{Lowered, Lowerer, both};
use crate::ast::{Expression, Loop, LoopKind, Statement};
use obfusku_core::ast::{self as core, BinOp, Literal};
use obfusku_core::loops::{LENGTH, LOOP};
use obfusku_diagnostics::Span;
use std::rc::Rc;

/// What follows the last statement of a pass.
type Tail<'a> = dyn FnOnce(&mut Lowerer) -> Lowered<core::Expr> + 'a;

impl Lowerer {
    /// Lowers a loop followed by the rest of its chain.
    pub(super) fn lower_loop(
        &mut self,
        looping: &Loop,
        rest: Option<&Expression>,
        pipe_ref: Option<&str>,
    ) -> Lowered<core::Expr> {
        let lowered = self.lower_loop_alone(looping, pipe_ref);
        let Some(rest) = rest else {
            return lowered;
        };
        let (lowered, rest) = both(lowered, self.lower_expr(rest, pipe_ref))?;
        Ok(bind("$done", lowered, rest, looping.span))
    }

    /// The recursive function a loop stands for.
    fn lower_loop_alone(&mut self, looping: &Loop, pipe_ref: Option<&str>) -> Lowered<core::Expr> {
        let span = looping.span;
        let body = &looping.body;
        let again = move || call(var(LOOP, span), unit(span), span);
        match &looping.kind {
            LoopKind::While(condition) => {
                let condition = self.lower_expr(condition, pipe_ref);
                let pass = self.lower_statements(
                    body,
                    Box::new(move |_: &mut Lowerer| Ok(again())),
                    pipe_ref,
                );
                let (condition, pass) = both(condition, pass)?;
                let step = when(condition, pass, span);
                Ok(repeat(step, unit(span), span))
            }
            LoopKind::DoWhile(condition) => {
                // The test is part of the pass, so it sees the body's names.
                let step = self.lower_statements(
                    body,
                    Box::new(move |l: &mut Lowerer| {
                        Ok(when(l.lower_expr(condition, pipe_ref)?, again(), span))
                    }),
                    pipe_ref,
                )?;
                Ok(repeat(step, unit(span), span))
            }
            LoopKind::For { name, array } => {
                let array = self.lower_expr(array, pipe_ref);
                let next = binary(BinOp::Add, var("$i", span), int(1, span), span);
                let pass = self.with_mutability([(name.clone(), false)], |l| {
                    let tail = move |_: &mut Lowerer| Ok(call(var(LOOP, span), next, span));
                    l.lower_statements(body, Box::new(tail), pipe_ref)
                });
                let (array, pass) = both(array, pass)?;
                let element = core::Expr::Index {
                    array: Box::new(var("$array", span)),
                    index: Box::new(var("$i", span)),
                    span,
                };
                let length = call(var(LENGTH, span), var("$array", span), span);
                let more = binary(BinOp::Lt, var("$i", span), length, span);
                let step = when(more, bind(name, element, pass, span), span);
                Ok(bind(
                    "$array",
                    array,
                    repeat(step, int(0, span), span),
                    span,
                ))
            }
        }
    }

    /// Lowers the statements of a body in front of `rest`.
    fn lower_statements<'a>(
        &mut self,
        statements: &'a [Statement],
        tail: Box<Tail<'a>>,
        pipe_ref: Option<&'a str>,
    ) -> Lowered<core::Expr> {
        let Some((first, others)) = statements.split_first() else {
            return tail(self);
        };
        let (name, value, mutable) = match first {
            Statement::Bind(decl) => (
                decl.name.as_str(),
                self.lower_binding_value(decl, pipe_ref),
                Some(decl.is_mutable),
            ),
            Statement::Run(e) => ("$done", self.lower_expr(e, pipe_ref), None),
        };
        let scope = mutable.map(|m| (name.to_string(), m));
        let others = self.with_mutability(scope, |l| l.lower_statements(others, tail, pipe_ref));
        let (value, others) = both(value, others)?;
        let span = match first {
            Statement::Bind(decl) => decl.span,
            Statement::Run(e) => e.span(),
        };
        Ok(bind(name, value, others, span))
    }
}

/// A Core variable.
fn var(name: &str, span: Span) -> core::Expr {
    core::Expr::Var(name.to_string(), span)
}

/// A Core integer.
fn int(value: i64, span: Span) -> core::Expr {
    core::Expr::Lit(Literal::Int(value), span)
}

/// Core unit.
fn unit(span: Span) -> core::Expr {
    core::Expr::Lit(Literal::Unit, span)
}

/// A Core call.
fn call(func: core::Expr, arg: core::Expr, span: Span) -> core::Expr {
    core::Expr::Apply {
        func: Box::new(func),
        arg: Box::new(arg),
        span,
    }
}

/// A Core binary operation.
fn binary(op: BinOp, lhs: core::Expr, rhs: core::Expr, span: Span) -> core::Expr {
    core::Expr::BinaryOp {
        op,
        lhs: Box::new(lhs),
        rhs: Box::new(rhs),
        span,
    }
}

/// A Core `let`.
fn bind(name: &str, value: core::Expr, body: core::Expr, span: Span) -> core::Expr {
    core::Expr::Let {
        name: name.to_string(),
        value: Box::new(value),
        body: Rc::new(body),
        span,
    }
}

/// `condition` true: `then`; otherwise nothing.
fn when(condition: core::Expr, then: core::Expr, span: Span) -> core::Expr {
    let arm = |is: bool, result: core::Expr| core::MatchArm {
        pattern: core::Pattern::Lit(Literal::Bool(is), span),
        result: Rc::new(result),
        span,
    };
    core::Expr::Match {
        scrutinee: Box::new(condition),
        arms: vec![arm(true, then), arm(false, unit(span))],
        span,
    }
}

/// `$loop ≔ λ$i → step`, started at `first`. `$i` is the index of a `∀` and
/// unused by `↻`.
fn repeat(step: core::Expr, first: core::Expr, span: Span) -> core::Expr {
    let function = core::Binding {
        name: LOOP.to_string(),
        value: core::Expr::Lambda {
            param: "$i".to_string(),
            param_ty: None,
            body: Rc::new(step),
            span,
        },
        is_exported: false,
        span,
        declared_type: None,
    };
    core::Expr::LetRec {
        bindings: vec![function],
        body: Rc::new(call(var(LOOP, span), first, span)),
        span,
    }
}
