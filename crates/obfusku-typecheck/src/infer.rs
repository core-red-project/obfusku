//! The inference engine: Algorithm W over the Core AST (`SEMANTIC_CORE.md`
//! §17, §19).
//!
//! One [`Checker`] owns everything inference mutates: the substitution built
//! by unification, the supply of fresh variables, the outstanding
//! generated-operation obligations (`ADR-025`) and the warnings found on the
//! way. The submodules each add the methods of one concern to it:
//!
//! | module | concern |
//! |---|---|
//! | `unify` | the substitution, unification, and reporting a mismatch |
//! | `scheme` | instantiation, generalization (§19.1), the value restriction |
//! | `obligation` | deferring and discharging `≡`/`<`/`⍕` requirements |
//! | `annotation` | turning a written type into checker types |
//! | `expression` | the typing rule of each core form |
//! | `group` | mutually recursive `LetRec` groups |
//! | `constructors` | constructors, arrays, record fields |
//! | `operator` | the closed operator table (§20.2) |
//! | `matching` | match typing and unreachable-arm detection |
//! | `exhaustive` | match exhaustiveness (§17) |
//!
//! Failures are `Vec<Diagnostic>` rather than one diagnostic because a few
//! rules (annotation arity, a group's members) legitimately report several
//! problems from one form.

mod annotation;
mod constructors;
mod exhaustive;
mod expression;
mod group;
mod matching;
mod obligation;
mod operator;
mod scheme;
mod unify;

pub use annotation::instantiate_core_type;

use crate::adt::AdtRegistry;
use crate::types::{Constraint, Scheme, Type, TypeVarId};
use obfusku_diagnostics::{Diagnostic, Span};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Names in scope, each with its type scheme.
///
/// Top-level schemes with no free variables are kept apart and shared:
/// generalizing never needs to look at them and entering a scope never copies
/// them, so checking a module stays linear in its bindings.
#[derive(Clone, Default)]
pub(crate) struct TypeEnv {
    /// The prelude's schemes, shared between environments.
    closed: Rc<HashMap<String, Scheme>>,
    /// Members of the recursive groups being inferred: shared too, since a
    /// group can be every function of a module. Shadows `closed`.
    group: Rc<HashMap<String, Scheme>>,
    /// Everything else; shadows both.
    open: HashMap<String, Scheme>,
}

impl TypeEnv {
    /// An empty environment.
    pub(crate) fn new() -> Self {
        TypeEnv::default()
    }

    /// Binds `name` in the current scope.
    pub(crate) fn insert(&mut self, name: String, scheme: Scheme) {
        self.open.insert(name, scheme);
    }

    /// Binds a member of a recursive group for the whole group.
    pub(crate) fn insert_member(&mut self, name: String, scheme: Scheme) {
        self.open.remove(&name);
        Rc::make_mut(&mut self.group).insert(name, scheme);
    }

    /// Binds a top-level `name`. `scheme` must already be resolved.
    pub(crate) fn insert_top(&mut self, name: String, scheme: Scheme) {
        let mut free = HashSet::new();
        scheme.ty.free_vars(&mut free);
        if free.iter().all(|v| scheme.vars.contains(v)) {
            self.open.remove(&name);
            Rc::make_mut(&mut self.closed).insert(name, scheme);
        } else {
            self.open.insert(name, scheme);
        }
    }

    /// The scheme of `name`.
    pub(crate) fn get(&self, name: &str) -> Option<&Scheme> {
        self.open
            .get(name)
            .or_else(|| self.group.get(name))
            .or_else(|| self.closed.get(name))
    }

    /// The schemes that may mention a variable free in the environment.
    pub(crate) fn open_schemes(&self) -> impl Iterator<Item = &Scheme> {
        self.open.values().chain(self.group.values())
    }
}

#[cfg(test)]
mod env_tests {
    use super::*;

    fn scheme(ty: Type) -> Scheme {
        Scheme::monomorphic(ty)
    }

    #[test]
    fn a_later_binding_shadows_in_whichever_layer_it_lives() {
        let mut env = TypeEnv::new();
        env.insert_top("x".into(), scheme(Type::Int));
        env.insert("x".into(), scheme(Type::Bool));
        assert_eq!(env.get("x").map(|s| &s.ty), Some(&Type::Bool));
        env.insert_member("x".into(), scheme(Type::Str));
        assert_eq!(env.get("x").map(|s| &s.ty), Some(&Type::Str));
        env.insert("x".into(), scheme(Type::Unit));
        assert_eq!(env.get("x").map(|s| &s.ty), Some(&Type::Unit));
        env.insert_top("x".into(), scheme(Type::Int));
        env.insert_top("y".into(), scheme(Type::Var(TypeVarId(7))));
        assert_eq!(env.open_schemes().count(), 2, "y and the group member");
    }
}

/// The result of a typing rule: the answer, or every diagnostic it raised.
pub(crate) type Infer<T> = Result<T, Vec<Diagnostic>>;

/// Fails a typing rule with one error at `span`.
pub(crate) fn reject<T>(span: Span, message: impl Into<String>) -> Infer<T> {
    Err(vec![Diagnostic::error(message, span)])
}

/// A generated operation required of `ty`, discharged once `ty` is known
/// (`ADR-025`). Deferred because the operand's type is often still a
/// variable at the point the operator is seen.
struct Obligation {
    /// The type that must satisfy the constraint.
    ty: Type,
    /// What it must satisfy.
    constraint: Constraint,
    /// Where it was required.
    span: Span,
}

/// The mutable state of one module's type check.
pub(crate) struct Checker {
    /// Constraints to check once types are known.
    obligations: Vec<Obligation>,
    /// Errors found while discharging obligations inside `generalize`, which
    /// cannot itself fail; surfaced by `finish`.
    deferred: Vec<Diagnostic>,
    /// What each variable stands for.
    subst: HashMap<TypeVarId, Type>,
    /// The next fresh variable.
    next_var: u32,
    /// Every expression's type, kept only when a tool asks for them.
    pub(crate) seen: Option<Vec<(Span, Type)>>,
    /// Known data types.
    adt_registry: AdtRegistry,
    /// Non-fatal findings, currently unreachable `Match` arms.
    pub(crate) warnings: Vec<Diagnostic>,
    /// One shared variable per type-variable name written in a `Lambda`
    /// annotation. Cached checker-wide because desugaring renames them to be
    /// module-unique, so equal names mean the same variable by construction.
    lambda_param_vars: HashMap<String, Type>,
    /// Each known interface's methods (`ADR-034`).
    pub(crate) interfaces: HashMap<String, Vec<(String, Scheme)>>,
    /// Which types implement what, with where it was declared.
    pub(crate) implementations: HashMap<(&'static str, String), String>,
}

impl Checker {
    /// How many parameters the declared type `name` takes.
    pub(crate) fn type_parameters(&self, name: &str) -> Option<usize> {
        self.adt_registry
            .adts
            .get(name)
            .map(|info| info.type_params.len())
    }

    /// A checker with no variables, bindings or obligations yet.
    pub(crate) fn new(adt_registry: AdtRegistry) -> Self {
        Checker {
            obligations: Vec::new(),
            deferred: Vec::new(),
            subst: HashMap::new(),
            next_var: 0,
            seen: None,
            adt_registry,
            warnings: Vec::new(),
            lambda_param_vars: HashMap::new(),
            interfaces: HashMap::new(),
            implementations: HashMap::new(),
        }
    }

    /// A variable no other call has returned.
    pub(crate) fn fresh_id(&mut self) -> TypeVarId {
        let id = TypeVarId(self.next_var);
        self.next_var += 1;
        id
    }

    /// A fresh unification variable, as a type.
    pub(crate) fn fresh(&mut self) -> Type {
        Type::Var(self.fresh_id())
    }

    /// `ty` as a diagnostic should print it: with everything learned so far
    /// applied.
    pub(crate) fn show(&self, ty: &Type) -> String {
        self.resolve(ty).describe()
    }
}

#[cfg(test)]
mod testing {
    //! Builders shared by the engine's unit tests.

    use super::Checker;
    use crate::adt::AdtRegistry;
    use obfusku_core::ast::{Expr, Literal};
    use obfusku_diagnostics::{SourceId, Span};
    use std::rc::Rc;

    pub(super) fn span() -> Span {
        Span::point(SourceId(0), 0)
    }

    pub(super) fn checker() -> Checker {
        Checker::new(AdtRegistry::build(&[]).expect("built-ins always build"))
    }

    pub(super) fn int(value: i64) -> Expr {
        Expr::Lit(Literal::Int(value), span())
    }

    pub(super) fn boolean(is_true: bool) -> Expr {
        Expr::Lit(Literal::Bool(is_true), span())
    }

    pub(super) fn string(value: &str) -> Expr {
        Expr::Lit(Literal::Str(value.to_string()), span())
    }

    pub(super) fn var(name: &str) -> Expr {
        Expr::Var(name.to_string(), span())
    }

    pub(super) fn lambda(param: &str, body: Expr) -> Expr {
        Expr::Lambda {
            param: param.to_string(),
            param_ty: None,
            body: Rc::new(body),
            span: span(),
        }
    }

    pub(super) fn apply(func: Expr, arg: Expr) -> Expr {
        Expr::Apply {
            func: Box::new(func),
            arg: Box::new(arg),
            span: span(),
        }
    }
}
