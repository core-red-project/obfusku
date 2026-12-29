//! Core AST to [`Node`]: name resolution.

use super::inline::Scope;
use super::node::Names;
use super::node::{Arm, Member, Node, Pat, Source};
use super::{Globals, intern};
use crate::persistent::Text;
use crate::value::{NativeFn, Value};
use crate::variants::FieldCache;
use obfusku_core::ast::{Binding, Expr, Literal, MatchArm, Pattern};
use obfusku_core::loops::LOOP;
use obfusku_diagnostics::Span;
use std::rc::Rc;

/// The runtime value of a literal.
#[must_use]
pub fn literal_value(lit: &Literal) -> Value {
    match lit {
        Literal::Int(v) => Value::Int(*v),
        Literal::Real(v) => Value::Real(*v),
        Literal::Int32(v) => Value::Int32(*v),
        Literal::Int128(v) => Value::Int128(Rc::new(*v)),
        Literal::Real32(v) => Value::Real32(*v),
        // The lexer accepted the digits with the same parser.
        Literal::Dec128(v) => Value::Dec128(Rc::new(v.parse().unwrap_or_default())),
        Literal::Str(v) => Value::Str(Text::from(v.as_str())),
        Literal::Bool(v) => Value::Bool(*v),
        Literal::Unit => Value::Unit,
    }
}

/// What one function has bound and captured while its body is compiled.
#[derive(Default)]
struct Function {
    /// Binders in scope; a name's position is its slot at run time.
    binders: Vec<String>,
    /// The names of the recursive group this function belongs to.
    siblings: Rc<[String]>,
    /// Outer values this function uses.
    captures: Vec<Capture>,
    /// The most binders in scope at once.
    slots: usize,
}

/// One captured name.
struct Capture {
    /// The name.
    name: String,
    /// Where the enclosing function has it.
    from: Source,
}

/// Compiles Core expressions, resolving each name against the enclosing
/// binders first and the top-level [`Globals`] second.
pub struct Compiler<'a> {
    /// Top-level names; extended by the caller as bindings are evaluated.
    pub globals: &'a mut Globals,
    /// The functions being compiled, outermost (the top level) first.
    functions: Vec<Function>,
    /// Set while a copied body is compiled.
    pub(super) inlining: Option<Scope>,
}

impl<'a> Compiler<'a> {
    /// A compiler with no local binders in scope.
    pub fn new(globals: &'a mut Globals) -> Self {
        Compiler {
            globals,
            functions: vec![Function::default()],
            inlining: None,
        }
    }

    /// Where function `level` finds `name`, capturing it through every
    /// function in between. The innermost binder wins, so a pattern that
    /// repeats a name binds its later occurrence.
    fn resolve(&mut self, level: usize, name: &str) -> Option<Source> {
        let function = &self.functions[level];
        if let Some(slot) = function.binders.iter().rposition(|b| b == name) {
            return Some(Source::Local(slot as u32));
        }
        if let Some(i) = function.siblings.iter().position(|s| s == name) {
            return Some(Source::Sibling(i as u32));
        }
        if let Some(i) = function.captures.iter().position(|c| c.name == name) {
            return Some(Source::Captured(i as u32));
        }
        let from = self.resolve(level.checked_sub(1)?, name)?;
        let captures = &mut self.functions[level].captures;
        captures.push(Capture {
            name: name.to_string(),
            from,
        });
        Some(Source::Captured(captures.len() as u32 - 1))
    }

    /// The function being compiled.
    fn current(&mut self) -> &mut Function {
        let last = self.functions.len() - 1;
        &mut self.functions[last]
    }

    /// Registers used so far by the current function.
    pub(super) fn binder_count(&mut self) -> usize {
        self.current().binders.len()
    }

    /// Compiles with `names` bound to the next free slots, and passes `f` the
    /// first of those slots.
    pub(super) fn scoped<T>(
        &mut self,
        names: Vec<String>,
        f: impl FnOnce(&mut Self, u32) -> T,
    ) -> T {
        let function = self.current();
        let base = function.binders.len();
        function.binders.extend(names);
        function.slots = function.slots.max(function.binders.len());
        let out = f(self, base as u32);
        self.current().binders.truncate(base);
        out
    }

    /// Compiles `body` as a function starting out as `function`, returning it
    /// with what it turned out to need.
    fn function(&mut self, function: Function, body: &Expr) -> (Node, Function) {
        let params = function.binders.len();
        self.functions.push(function);
        self.current().slots = params;
        let body = self.expr(body, None);
        (body, self.functions.pop().unwrap_or_default())
    }

    /// The members of a local recursive group and what they capture together.
    fn group(&mut self, bindings: &[Binding]) -> (Rc<[Member]>, Box<[Source]>) {
        let siblings: Rc<[String]> = bindings.iter().map(|b| b.name.clone()).collect();
        let mut captures = Vec::new();
        let members = bindings
            .iter()
            .map(|b| {
                let (params, body) = lambda_chain(&b.value);
                let param_names = names_of(&params);
                let start = Function {
                    binders: params,
                    siblings: Rc::clone(&siblings),
                    captures: std::mem::take(&mut captures),
                    slots: 0,
                };
                let arity = start.binders.len() as u32;
                let (body, done) = self.function(start, body);
                captures = done.captures;
                // The grammar only declares functions in a local group.
                let body = if arity == 0 {
                    Node::Unbound(Rc::from(b.name.as_str()), b.span)
                } else {
                    body
                };
                Member {
                    arity: arity.max(1),
                    slots: done.slots as u32,
                    body: Rc::new(body),
                    name: Rc::from(b.name.as_str()),
                    names: Rc::new(Names {
                        params: param_names,
                        captures: captures.iter().map(|c| Rc::from(c.name.as_str())).collect(),
                        span: b.span,
                    }),
                }
            })
            .collect();
        (members, captures.into_iter().map(|c| c.from).collect())
    }

    /// Compiles `e`. `hint` names a `Lambda` bound directly to a name, so
    /// call traces can say which function was running.
    pub fn expr(&mut self, e: &Expr, hint: Option<&str>) -> Node {
        match e {
            Expr::Var(name, span) if self.inlining.is_some() => {
                let binders = self.functions.last().map_or(&[][..], |f| &f.binders);
                match &self.inlining {
                    Some(scope) => scope.node(name, binders, *span),
                    None => Node::Unbound(Rc::from(name.as_str()), *span),
                }
            }
            Expr::Var(name, span) => match self.resolve(self.functions.len() - 1, name) {
                Some(Source::Local(slot)) => Node::Local(slot),
                Some(Source::Captured(i)) => Node::Captured(i),
                Some(Source::Sibling(i)) => Node::Sibling(i),
                None => match self.globals.get(name) {
                    Some(cell) => Node::Global(Rc::clone(cell), *span),
                    None => Node::Unbound(Rc::from(name.as_str()), *span),
                },
            },
            Expr::Lit(lit, _) => Node::Lit(literal_value(lit)),
            Expr::Lambda { .. } => {
                let (params, body) = lambda_chain(e);
                let param_names = names_of(&params);
                let arity = params.len() as u32;
                let start = Function {
                    binders: params,
                    ..Function::default()
                };
                let (body, function) = self.function(start, body);
                let names = Rc::new(Names {
                    params: param_names,
                    captures: function
                        .captures
                        .iter()
                        .map(|c| Rc::from(c.name.as_str()))
                        .collect(),
                    span: e.span(),
                });
                Node::Lambda {
                    names,
                    arity,
                    slots: function.slots as u32,
                    captures: function.captures.into_iter().map(|c| c.from).collect(),
                    body: Rc::new(body),
                    name: Rc::from(hint.unwrap_or("λ")),
                }
            }
            Expr::Apply { func, arg, .. } if matches!(&**func, Expr::Var(n, _) if n == LOOP) => {
                Node::Again(Box::new(self.expr(arg, None)))
            }
            Expr::Apply { .. } => {
                let mut func = e;
                let mut spine = Vec::new();
                while let Expr::Apply {
                    func: inner,
                    arg,
                    span,
                } = func
                {
                    spine.push((&**arg, *span));
                    func = inner;
                }
                let func = self.expr(func, None);
                spine.reverse();
                // A debugger shows the calls as written.
                if let Node::Global(cell, _) = &func
                    && let Some(template) = cell.template()
                    && template.arity() == spine.len()
                    && !crate::eval::is_keeping()
                {
                    let template = Rc::clone(template);
                    return self.inline(&template, &spine);
                }
                let args: Box<[(Node, Span)]> = spine
                    .into_iter()
                    .map(|(arg, span)| (self.expr(arg, None), span))
                    .collect();
                match saturated_native(&func, args.len()) {
                    Some(func) => Node::Native { func, args },
                    None => Node::Apply {
                        func: Box::new(func),
                        args,
                    },
                }
            }
            Expr::MutCell { initial, .. } => Node::MutCell(Box::new(self.expr(initial, None))),
            Expr::MutRead { cell, span } => Node::MutRead(Box::new(self.expr(cell, None)), *span),
            Expr::MutRebind {
                cell,
                new_value,
                span,
            } => Node::MutRebind {
                cell: Box::new(self.expr(cell, None)),
                value: Box::new(self.expr(new_value, None)),
                span: *span,
            },
            Expr::Constructor { tag, args, .. } => Node::Constructor {
                tag: intern(tag),
                args: args.iter().map(|a| self.expr(a, None)).collect(),
            },
            Expr::Match {
                scrutinee, arms, ..
            } => {
                let scrutinee = Box::new(self.expr(scrutinee, None));
                let arms = arms.iter().map(|arm| self.arm(arm)).collect();
                Node::Match { scrutinee, arms }
            }
            Expr::Raise { value, span } => Node::Raise(Box::new(self.expr(value, None)), *span),
            Expr::Catch {
                body,
                handler_param,
                handler_body,
                ..
            } => {
                let body = Box::new(self.expr(body, None));
                self.scoped(vec![handler_param.clone()], |c, slot| Node::Catch {
                    body,
                    slot,
                    name: Rc::from(handler_param.as_str()),
                    handler: Rc::new(c.expr(handler_body, None)),
                })
            }
            Expr::BinaryOp { op, lhs, rhs, span } => Node::Binary {
                op: *op,
                lhs: Box::new(self.expr(lhs, None)),
                rhs: Box::new(self.expr(rhs, None)),
                span: *span,
            },
            Expr::UnaryOp { op, operand, span } => Node::Unary {
                op: *op,
                operand: Box::new(self.expr(operand, None)),
                span: *span,
            },
            Expr::Let {
                name,
                value,
                body,
                span,
            } => {
                let value = Box::new(self.expr(value, Some(name)));
                self.scoped(vec![name.clone()], |c, slot| Node::Let {
                    slot,
                    name: Rc::from(name.as_str()),
                    span: *span,
                    value,
                    body: Rc::new(c.expr(body, None)),
                })
            }
            Expr::LetRec { bindings, body, .. } if bindings.iter().any(|b| b.name == LOOP) => {
                self.looping(bindings, body)
            }
            Expr::LetRec { bindings, body, .. } => {
                let (members, captures) = self.group(bindings);
                let names = bindings.iter().map(|b| b.name.clone()).collect();
                self.scoped(names, |c, slot| Node::LetRec {
                    slot,
                    members,
                    captures,
                    body: Rc::new(c.expr(body, None)),
                })
            }
            Expr::ArrayLiteral { elements, .. } => {
                Node::Array(elements.iter().map(|x| self.expr(x, None)).collect())
            }
            Expr::Index { array, index, span } => Node::Index {
                array: Box::new(self.expr(array, None)),
                index: Box::new(self.expr(index, None)),
                span: *span,
            },
            Expr::Field { base, name, span } => Node::Field {
                base: Box::new(self.expr(base, None)),
                name: name.clone(),
                cache: FieldCache::default(),
                span: *span,
            },
            Expr::Update { base, fields, span } => Node::Update {
                base: Box::new(self.expr(base, None)),
                fields: fields
                    .iter()
                    .map(|(n, v)| (n.clone(), FieldCache::default(), self.expr(v, None)))
                    .collect(),
                span: *span,
            },
        }
    }

    /// One match arm: the pattern's binders become the arm's frame, in the
    /// order [`Pattern::binders`] lists them, which is the order the
    /// evaluator pushes matched values.
    /// `letrec $loop = λi → step in $loop(first)`, the only shape the
    /// desugarer makes.
    fn looping(&mut self, bindings: &[Binding], body: &Expr) -> Node {
        let (
            Some(Expr::Lambda {
                param, body: step, ..
            }),
            Expr::Apply { arg, .. },
        ) = (bindings.first().map(|b| &b.value), body)
        else {
            return Node::Unbound(Rc::from(LOOP), Span::default());
        };
        let first = Box::new(self.expr(arg, None));
        self.scoped(vec![param.clone()], |c, slot| Node::Loop {
            slot,
            first,
            step: Box::new(c.expr(step, None)),
        })
    }

    /// Compiles one match arm.
    fn arm(&mut self, arm: &MatchArm) -> Arm {
        let names: Vec<String> = arm
            .pattern
            .binders()
            .into_iter()
            .map(str::to_string)
            .collect();
        let vars = names.len() as u32;
        let shown = names_of(&names);
        let (slot, result) = self.scoped(names, |c, slot| (slot, c.expr(&arm.result, None)));
        Arm {
            slot,
            pattern: lower_pattern(&arm.pattern),
            vars,
            result: Rc::new(result),
            names: shown,
        }
    }
}

/// Shares names with the compiled tree.
fn names_of(names: &[String]) -> Box<[Rc<str>]> {
    names.iter().map(|n| Rc::from(n.as_str())).collect()
}

/// The native `func` names, when `args` arguments are exactly what it takes.
///
/// A global already holding a value is never reassigned, so what it holds now
/// is what it will hold when the call runs.
fn saturated_native(func: &Node, args: usize) -> Option<Rc<NativeFn>> {
    let Node::Global(cell, _) = func else {
        return None;
    };
    match &*cell.value.borrow() {
        Some(Value::Native(f)) if f.args.is_empty() && f.arity as usize == args => {
            Some(Rc::clone(f))
        }
        _ => None,
    }
}

/// The parameters of a chain of `λ`, which runs as one function, and the
/// body under them.
fn lambda_chain(e: &Expr) -> (Vec<String>, &Expr) {
    let mut params = Vec::new();
    let mut body = e;
    while let Expr::Lambda {
        param, body: inner, ..
    } = body
    {
        params.push(param.clone());
        body = inner;
    }
    (params, body)
}

/// Lowers a Core pattern.
fn lower_pattern(p: &Pattern) -> Pat {
    match p {
        Pattern::Wildcard(_) => Pat::Wild,
        Pattern::Var(..) => Pat::Var,
        Pattern::Lit(lit, _) => Pat::Lit(literal_value(lit)),
        Pattern::Constructor { tag, args, .. } => Pat::Con {
            tag: intern(tag),
            args: args.iter().map(lower_pattern).collect(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::GlobalCell;
    use obfusku_core::ast::{BinOp, MatchArm};
    use obfusku_diagnostics::Span;

    fn sp() -> Span {
        Span::default()
    }
    fn var(n: &str) -> Expr {
        Expr::Var(n.into(), sp())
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
    fn compile(e: &Expr) -> Node {
        Compiler::new(&mut Globals::new()).expr(e, None)
    }

    #[test]
    fn a_parameter_resolves_to_its_slot() {
        let Node::Lambda { body, .. } = compile(&lambda("x", var("x"))) else {
            panic!("expected a lambda");
        };
        assert!(matches!(*body, Node::Local(0)));
    }

    #[test]
    fn a_lambda_chain_shares_one_frame() {
        let Node::Lambda { arity, body, .. } = compile(&lambda("x", lambda("y", var("x")))) else {
            panic!("expected a lambda");
        };
        assert_eq!(arity, 2);
        assert!(matches!(*body, Node::Local(0)));
    }

    #[test]
    fn a_shadowing_binder_wins() {
        let Node::Lambda { body, .. } = compile(&lambda("x", lambda("x", var("x")))) else {
            panic!("expected a lambda");
        };
        assert!(matches!(*body, Node::Local(1)));
    }

    #[test]
    fn a_known_global_becomes_a_shared_cell() {
        let mut globals = Globals::new();
        let cell = crate::ir::GlobalCell::new("g", Some(Value::Int(1)));
        globals.insert("g".into(), Rc::clone(&cell));
        let node = Compiler::new(&mut globals).expr(&var("g"), None);
        assert!(matches!(node, Node::Global(c, _) if Rc::ptr_eq(&c, &cell)));
    }

    #[test]
    fn an_unknown_name_compiles_to_unbound() {
        assert!(matches!(compile(&var("nope")), Node::Unbound(n, _) if &*n == "nope"));
    }

    #[test]
    fn a_bound_lambda_keeps_its_name() {
        let e = lambda("a", lambda("b", int(0)));
        let node = Compiler::new(&mut Globals::new()).expr(&e, Some("f"));
        assert!(matches!(node, Node::Lambda { name, .. } if &*name == "f"));
    }

    #[test]
    fn an_anonymous_lambda_is_called_lambda() {
        assert!(
            matches!(compile(&lambda("x", int(0))), Node::Lambda { name, .. } if &*name == "λ")
        );
    }

    #[test]
    fn match_arm_binders_fill_slots_left_to_right() {
        let pattern = Pattern::Constructor {
            tag: "Pair".into(),
            args: vec![
                Pattern::Var("a".into(), sp()),
                Pattern::Var("b".into(), sp()),
            ],
            span: sp(),
        };
        let e = Expr::Match {
            scrutinee: Box::new(int(0)),
            arms: vec![MatchArm {
                pattern,
                result: Rc::new(Expr::BinaryOp {
                    op: BinOp::Sub,
                    lhs: Box::new(var("a")),
                    rhs: Box::new(var("b")),
                    span: sp(),
                }),
                span: sp(),
            }],
            span: sp(),
        };
        let Node::Match { arms, .. } = compile(&e) else {
            panic!("expected a match");
        };
        assert_eq!(arms[0].vars, 2);
        let Node::Binary { lhs, rhs, .. } = &*arms[0].result else {
            panic!("expected a binary node");
        };
        assert!(matches!(**lhs, Node::Local(0)));
        assert!(matches!(**rhs, Node::Local(1)));
    }

    #[test]
    fn an_arm_without_binders_pushes_no_frame() {
        let e = Expr::Match {
            scrutinee: Box::new(int(0)),
            arms: vec![MatchArm {
                pattern: Pattern::Wildcard(sp()),
                result: Rc::new(int(1)),
                span: sp(),
            }],
            span: sp(),
        };
        let Node::Match { arms, .. } = compile(&e) else {
            panic!("expected a match");
        };
        assert_eq!(arms[0].vars, 0);
    }

    #[test]
    fn literals_convert_to_their_values() {
        assert!(matches!(literal_value(&Literal::Int(3)), Value::Int(3)));
        assert!(matches!(
            literal_value(&Literal::Bool(true)),
            Value::Bool(true)
        ));
        assert!(matches!(literal_value(&Literal::Unit), Value::Unit));
        assert!(matches!(&literal_value(&Literal::Str("a".into())), Value::Str(t) if t == "a"));
    }

    #[test]
    fn only_a_fully_applied_native_is_called_directly() {
        let mut globals = Globals::new();
        let value = NativeFn::value("two", 2, Rc::new(|a| Ok(a[0].clone())));
        globals.insert("two".into(), GlobalCell::new("two", Some(value)));
        let func = Node::Global(Rc::clone(&globals["two"]), Span::default());
        assert!(saturated_native(&func, 2).is_some());
        assert!(saturated_native(&func, 1).is_none());
        assert!(saturated_native(&func, 3).is_none());
    }

    #[test]
    fn a_free_variable_is_captured_through_every_function() {
        // λx → [λy → [x]]: the arrays keep the two lambdas from collapsing.
        let inner = lambda("y", var("x"));
        let outer = lambda(
            "x",
            Expr::ArrayLiteral {
                elements: vec![inner],
                span: sp(),
            },
        );
        let Node::Lambda { body, captures, .. } = compile(&outer) else {
            panic!("expected a lambda");
        };
        assert!(captures.is_empty());
        let Node::Array(items) = &*body else {
            panic!("expected an array");
        };
        let Node::Lambda { body, captures, .. } = &items[0] else {
            panic!("expected a lambda");
        };
        assert_eq!(**captures, [Source::Local(0)]);
        assert!(matches!(**body, Node::Captured(0)));
    }
}
