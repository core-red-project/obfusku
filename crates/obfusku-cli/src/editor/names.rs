//! Resolving every name in a file to what binds it.

use super::name_in;
use obfusku_diagnostics::Span;
use obfusku_syntax::ast::{
    Argument, Declaration, Expression, FunctionDeclaration, LoopKind, Module, Pattern, Statement,
};

/// What kind of thing a binding introduces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameKind {
    /// A parameter, or a name a pattern or `∀` binds.
    Parameter,
    /// A local `≔` or local function.
    Local,
    /// A top-level function.
    Function,
    /// A top-level `≔`.
    Value,
    /// A data type.
    Type,
    /// A constructor.
    Constructor,
    /// A `⌬`.
    Interface,
    /// A method of one.
    Method,
}

/// What a name stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Binder {
    /// A parameter or a local binding, written there.
    Local(Span),
    /// A declaration of this file, written there.
    Top(Span),
    /// Imported or built in.
    Elsewhere,
}

/// One place a name is written, its own binding included.
#[derive(Debug)]
pub(super) struct Occurrence {
    /// The name.
    pub(super) name: String,
    /// Where it is written.
    pub(super) at: Span,
    /// What it stands for.
    pub(super) binder: Binder,
    /// The kind of its binding, if the file has it.
    pub(super) kind: Option<NameKind>,
    /// Whether `⟳` shows its binding to importers.
    pub(super) is_exported: bool,
    /// Whether this is the binding itself, with no type written.
    pub(super) wants_type: bool,
}

impl Occurrence {
    /// Whether this is where the name is introduced.
    pub(super) fn is_binding(&self) -> bool {
        matches!(self.binder, Binder::Local(at) | Binder::Top(at) if at == self.at)
    }
}

/// Every name written in `module`, parsed from `source`.
pub(super) fn occurrences(source: &str, module: &Module) -> Vec<Occurrence> {
    walked(source, module, "").found
}

/// The names bound around the first use of `marker`, if the tree has one.
pub(super) fn visible_at(source: &str, module: &Module, marker: &str) -> Option<Vec<String>> {
    walked(source, module, marker).seen
}

/// Walks the whole tree, noting what is in scope at `marker`.
fn walked<'a>(source: &'a str, module: &Module, marker: &'a str) -> Walk<'a> {
    let mut walk = Walk {
        source,
        marker,
        seen: None,
        top: Vec::new(),
        scope: Vec::new(),
        found: Vec::new(),
    };
    // Top-level names are visible before their declaration.
    for decl in &module.declarations {
        match decl {
            Declaration::Value(v) => {
                let kind = match v.value {
                    Expression::Lambda { .. } => NameKind::Function,
                    _ => NameKind::Value,
                };
                walk.top(&v.name, v.span, kind, v.is_exported);
                if v.ty.is_none() {
                    walk.wants_type();
                }
            }
            Declaration::Function(f) => {
                walk.top(&f.name, f.span, NameKind::Function, f.is_exported);
            }
            Declaration::Type(t) => {
                walk.top(&t.tag, t.span, NameKind::Type, true);
                for v in t.variants.iter().filter(|v| v.tag != t.tag) {
                    walk.top(&v.tag, v.span, NameKind::Constructor, true);
                }
            }
            Declaration::Exception(v) => {
                walk.top(&v.tag, v.span, NameKind::Constructor, true);
            }
            Declaration::Interface(i) => {
                walk.top(&i.name, i.span, NameKind::Interface, true);
                for (name, _, span) in &i.methods {
                    walk.top(name, *span, NameKind::Method, true);
                }
            }
            Declaration::Import(_) | Declaration::Implement(_) => {}
        }
    }
    for decl in &module.declarations {
        match decl {
            Declaration::Value(v) => walk.expression(&v.value),
            Declaration::Function(f) => walk.function(f),
            Declaration::Implement(i) => {
                walk.used(&i.interface, i.span);
                for f in &i.methods {
                    walk.function(f);
                }
            }
            _ => {}
        }
    }
    walk
}

/// A name in scope.
struct Named {
    /// The name.
    name: String,
    /// Where it is introduced.
    at: Span,
    /// What it is.
    kind: NameKind,
    /// Whether `⟳` marks it.
    is_exported: bool,
}

/// The names in scope while the tree is walked.
struct Walk<'a> {
    /// The text the tree came from.
    source: &'a str,
    /// The name whose surroundings are wanted.
    marker: &'a str,
    /// What was in scope where it was used.
    seen: Option<Vec<String>>,
    /// Declarations of the file.
    top: Vec<Named>,
    /// Local bindings, innermost last.
    scope: Vec<Named>,
    /// Occurrences so far.
    found: Vec<Occurrence>,
}

impl Walk<'_> {
    /// Records a top-level declaration.
    fn top(&mut self, name: &str, within: Span, kind: NameKind, is_exported: bool) {
        let at = name_in(self.source, within, name);
        self.top.push(Named {
            name: name.to_string(),
            at,
            kind,
            is_exported,
        });
        self.found.push(Occurrence {
            name: name.to_string(),
            at,
            binder: Binder::Top(at),
            kind: Some(kind),
            is_exported,
            wants_type: false,
        });
    }

    /// Marks the binding just recorded as written without a type.
    fn wants_type(&mut self) {
        if let Some(last) = self.found.last_mut() {
            last.wants_type = true;
        }
    }

    /// Brings a local name into scope.
    fn bind(&mut self, name: &str, within: Span, kind: NameKind) {
        let at = name_in(self.source, within, name);
        self.scope.push(Named {
            name: name.to_string(),
            at,
            kind,
            is_exported: false,
        });
        self.found.push(Occurrence {
            name: name.to_string(),
            at,
            binder: Binder::Local(at),
            kind: Some(kind),
            is_exported: false,
            wants_type: false,
        });
    }

    /// Records a use of a name.
    fn used(&mut self, name: &str, within: Span) {
        if name == self.marker && self.seen.is_none() {
            let visible = self.top.iter().chain(&self.scope);
            self.seen = Some(visible.map(|n| n.name.clone()).collect());
        }
        let local = self.scope.iter().rev().find(|n| n.name == name);
        let named = local.or_else(|| self.top.iter().find(|n| n.name == name));
        let binder = match (local, named) {
            (Some(n), _) => Binder::Local(n.at),
            (None, Some(n)) => Binder::Top(n.at),
            (None, None) => Binder::Elsewhere,
        };
        self.found.push(Occurrence {
            name: name.to_string(),
            at: name_in(self.source, within, name),
            binder,
            kind: named.map(|n| n.kind),
            is_exported: named.is_some_and(|n| n.is_exported),
            wants_type: false,
        });
    }

    /// Walks a function's parameters and body.
    fn function(&mut self, f: &FunctionDeclaration) {
        let outer = self.scope.len();
        for p in &f.params {
            self.bind(&p.name, p.span, NameKind::Parameter);
        }
        self.expression(&f.body);
        self.scope.truncate(outer);
    }

    /// Walks one expression, leaving the scope as it found it.
    fn expression(&mut self, e: &Expression) {
        let outer = self.scope.len();
        match e {
            Expression::Reference(name, span) | Expression::ExplicitRef(name, span) => {
                self.used(name, *span);
            }
            Expression::Rebind {
                name,
                name_span,
                value,
                ..
            } => {
                self.used(name, *name_span);
                self.expression(value);
            }
            Expression::Lambda { params, body, .. } => {
                for p in params {
                    self.bind(&p.name, p.span, NameKind::Parameter);
                    if p.ty.is_none() {
                        self.wants_type();
                    }
                }
                self.expression(body);
            }
            Expression::LocalValue { decl, body, .. } => {
                self.expression(&decl.value);
                self.local(&decl.name, decl.name_span);
                self.expression(body);
            }
            Expression::LocalFunctions { decls, body, .. } => {
                for f in decls {
                    self.bind(&f.name, f.name_span, NameKind::Local);
                }
                for f in decls {
                    self.function(f);
                }
                self.expression(body);
            }
            Expression::Match {
                scrutinee, arms, ..
            } => {
                self.expression(scrutinee);
                for arm in arms {
                    let before = self.scope.len();
                    self.pattern(&arm.pattern);
                    self.expression(&arm.result);
                    self.scope.truncate(before);
                }
            }
            Expression::NamedConstruction {
                tag, fields, span, ..
            } => {
                self.used(tag, *span);
                for (_, value) in fields {
                    self.expression(value);
                }
            }
            Expression::Application { callable, args, .. } => {
                self.expression(callable);
                for arg in args {
                    if let Argument::Expr(a) = arg {
                        self.expression(a);
                    }
                }
            }
            Expression::Loop { looping, rest, .. } => {
                match &looping.kind {
                    LoopKind::While(condition) => {
                        self.expression(condition);
                        self.statements(&looping.body);
                    }
                    LoopKind::DoWhile(condition) => {
                        self.statements(&looping.body);
                        self.expression(condition);
                    }
                    LoopKind::For { name, array } => {
                        self.expression(array);
                        self.bind(name, looping.span, NameKind::Parameter);
                        self.wants_type();
                        self.statements(&looping.body);
                    }
                }
                self.scope.truncate(outer);
                if let Some(rest) = rest {
                    self.expression(rest);
                }
            }
            other => {
                for child in other.children() {
                    self.expression(child);
                }
            }
        }
        self.scope.truncate(outer);
    }

    /// Brings a local `≔` into scope; no type is written on one.
    fn local(&mut self, name: &str, within: Span) {
        self.bind(name, within, NameKind::Local);
        self.wants_type();
    }

    /// Walks a loop body, whose bindings stay in scope to its end.
    fn statements(&mut self, body: &[Statement]) {
        for statement in body {
            match statement {
                Statement::Bind(decl) => {
                    self.expression(&decl.value);
                    self.local(&decl.name, decl.name_span);
                }
                Statement::Run(e) => self.expression(e),
            }
        }
    }

    /// Binds what a pattern binds and records the constructors it names.
    fn pattern(&mut self, pattern: &Pattern) {
        match pattern {
            Pattern::Var(name, span) => {
                self.bind(name, *span, NameKind::Parameter);
                self.wants_type();
            }
            Pattern::Constructor { tag, args, span } => {
                self.used(tag, *span);
                for p in args {
                    self.pattern(p);
                }
            }
            Pattern::NamedConstructor { tag, fields, span } => {
                self.used(tag, *span);
                for (_, p) in fields {
                    self.pattern(p);
                }
            }
            _ => {}
        }
    }
}
