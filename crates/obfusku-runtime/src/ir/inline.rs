//! Compiling a small top-level function into its caller (`ADR-041`).

use super::node::{Node, Source};
use super::{Compiler, GlobalCell, Globals};
use obfusku_core::ast::{Expr, Pattern};
use obfusku_diagnostics::Span;
use std::collections::HashMap;
use std::rc::Rc;

/// The largest body copied, counting what it copies in turn.
const LIMIT: usize = 64;

/// What is needed to compile a function again at a call.
#[derive(Debug)]
pub(crate) struct Template {
    /// The name it keeps in call traces.
    name: Rc<str>,
    /// Parameter names.
    params: Vec<String>,
    /// The body to copy.
    body: Rc<Expr>,
    /// The top-level names the body meant where it was written.
    globals: HashMap<String, Rc<GlobalCell>>,
    /// Nodes in the body, counted against the inlining budget.
    size: usize,
    /// Where it is written.
    at: Span,
}

impl Template {
    /// Parameters.
    pub(crate) fn arity(&self) -> usize {
        self.params.len()
    }

    /// The template for the function `name ≔ value`, if it is one worth
    /// copying: small, making no closure, cell or handler of its own, and
    /// naming none of the `pending` functions that has no template, itself
    /// included. So a recursive function never gets one.
    pub(crate) fn of(
        name: &str,
        value: &Expr,
        globals: &Globals,
        pending: &[&str],
    ) -> Option<Rc<Template>> {
        let Expr::Lambda { span, .. } = value else {
            return None;
        };
        let mut params = Vec::new();
        let mut body = None;
        let mut e = value;
        while let Expr::Lambda {
            param, body: inner, ..
        } = e
        {
            params.push(param.clone());
            body = Some(Rc::clone(inner));
            e = inner;
        }
        let body = body?;
        let mut template = Template {
            name: Rc::from(name),
            params,
            globals: HashMap::new(),
            size: 0,
            at: *span,
            body: Rc::clone(&body),
        };
        let mut bound = template.params.clone();
        template.measure(&body, globals, pending, &mut bound)?;
        Some(Rc::new(template))
    }

    /// Adds up `e` and records the globals it names; `None` rules it out.
    fn measure(
        &mut self,
        e: &Expr,
        globals: &Globals,
        pending: &[&str],
        bound: &mut Vec<String>,
    ) -> Option<()> {
        self.size += 1;
        if self.size > LIMIT {
            return None;
        }
        match e {
            Expr::Var(name, _) => {
                if !bound.contains(name) {
                    let cell = globals.get(name)?;
                    if cell.template().is_none() && pending.contains(&name.as_str()) {
                        return None;
                    }
                    self.size += cell.template().map_or(0, |t| t.size);
                    self.globals.insert(name.clone(), Rc::clone(cell));
                }
            }
            Expr::Lit(..) => {}
            Expr::Apply { func, arg, .. } => {
                self.measure(func, globals, pending, bound)?;
                self.measure(arg, globals, pending, bound)?;
            }
            Expr::BinaryOp { lhs, rhs, .. } => {
                self.measure(lhs, globals, pending, bound)?;
                self.measure(rhs, globals, pending, bound)?;
            }
            Expr::UnaryOp { operand, .. } => self.measure(operand, globals, pending, bound)?,
            Expr::Constructor { args, .. } => {
                for arg in args {
                    self.measure(arg, globals, pending, bound)?;
                }
            }
            Expr::ArrayLiteral { elements, .. } => {
                for element in elements {
                    self.measure(element, globals, pending, bound)?;
                }
            }
            Expr::Index { array, index, .. } => {
                self.measure(array, globals, pending, bound)?;
                self.measure(index, globals, pending, bound)?;
            }
            Expr::Field { base, .. } => self.measure(base, globals, pending, bound)?,
            Expr::Update { base, fields, .. } => {
                self.measure(base, globals, pending, bound)?;
                for (_, value) in fields {
                    self.measure(value, globals, pending, bound)?;
                }
            }
            Expr::Raise { value, .. } => self.measure(value, globals, pending, bound)?,
            Expr::MutRead { cell, .. } => self.measure(cell, globals, pending, bound)?,
            Expr::MutRebind {
                cell, new_value, ..
            } => {
                self.measure(cell, globals, pending, bound)?;
                self.measure(new_value, globals, pending, bound)?;
            }
            Expr::Let {
                name, value, body, ..
            } => {
                self.measure(value, globals, pending, bound)?;
                bound.push(name.clone());
                self.measure(body, globals, pending, bound)?;
                bound.pop();
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                self.measure(scrutinee, globals, pending, bound)?;
                for arm in arms {
                    let outer = bound.len();
                    bound.extend(
                        Pattern::binders(&arm.pattern)
                            .iter()
                            .map(ToString::to_string),
                    );
                    self.measure(&arm.result, globals, pending, bound)?;
                    bound.truncate(outer);
                }
            }
            Expr::Lambda { .. }
            | Expr::LetRec { .. }
            | Expr::Catch { .. }
            | Expr::MutCell { .. } => return None,
        }
        Some(())
    }
}

/// The body being copied, which sees its own names and nothing of the
/// caller's.
pub(super) struct Scope {
    /// The first of the caller's binder positions the body may see.
    base: usize,
    /// Parameters and where each argument is.
    params: Vec<(String, Source)>,
    /// The function being copied.
    template: Rc<Template>,
}

impl Scope {
    /// What `name` means in the body, `binders` being the running function's.
    pub(super) fn node(&self, name: &str, binders: &[String], span: Span) -> Node {
        let own = binders.iter().skip(self.base).rposition(|b| b == name);
        if let Some(i) = own {
            return Node::Local((self.base + i) as u32);
        }
        if let Some((_, source)) = self.params.iter().rev().find(|(p, _)| p == name) {
            return match *source {
                Source::Local(slot) => Node::Local(slot),
                Source::Captured(i) => Node::Captured(i),
                Source::Sibling(i) => Node::Sibling(i),
            };
        }
        match self.template.globals.get(name) {
            Some(cell) => Node::Global(Rc::clone(cell), span),
            None => Node::Unbound(Rc::from(name), span),
        }
    }
}

impl Compiler<'_> {
    /// `template` applied to `args`, one per parameter: each argument that is
    /// not already a variable is bound, then the body follows.
    pub(super) fn inline(&mut self, template: &Rc<Template>, args: &[(&Expr, Span)]) -> Node {
        let call = args.last().map_or_else(Span::default, |(_, s)| *s);
        self.bind_arguments(template, args, Vec::new(), call)
    }

    /// Puts each argument where the copied body will read it.
    fn bind_arguments(
        &mut self,
        template: &Rc<Template>,
        args: &[(&Expr, Span)],
        mut params: Vec<(String, Source)>,
        call: Span,
    ) -> Node {
        let Some(((arg, _), rest)) = args.split_first() else {
            return self.body_of(template, params, call);
        };
        let name = template.params[params.len()].clone();
        let value = self.expr(arg, None);
        let source = match value {
            Node::Local(slot) => Some(Source::Local(slot)),
            Node::Captured(i) => Some(Source::Captured(i)),
            Node::Sibling(i) => Some(Source::Sibling(i)),
            _ => None,
        };
        if let Some(source) = source {
            params.push((name, source));
            return self.bind_arguments(template, rest, params, call);
        }
        // Unnamed while the later arguments are compiled.
        self.scoped(vec![String::new()], |c, slot| {
            params.push((name.clone(), Source::Local(slot)));
            Node::Let {
                slot,
                name: Rc::from(name.as_str()),
                span: call,
                value: Box::new(value),
                body: Rc::new(c.bind_arguments(template, rest, params, call)),
            }
        })
    }

    /// Compiles the copied body in place of a call.
    fn body_of(
        &mut self,
        template: &Rc<Template>,
        params: Vec<(String, Source)>,
        call: Span,
    ) -> Node {
        let scope = Scope {
            base: self.binder_count(),
            params,
            template: Rc::clone(template),
        };
        let outer = self.inlining.replace(scope);
        let body = self.expr(&template.body, None);
        self.inlining = outer;
        Node::Inlined {
            name: Rc::clone(&template.name),
            call,
            at: template.at,
            body: Box::new(body),
        }
    }
}
