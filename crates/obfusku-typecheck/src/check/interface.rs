//! Declaring interfaces and checking their implementations (`ADR-034`).

use super::session::{Pending, Session};
use crate::adt::free_params;
use crate::infer::Checker;
use crate::types::{Constraint, Scheme, Type, TypeVarId, interface_symbol};
use obfusku_core::ast::{Binding, Implementation, Interface};
use obfusku_core::types::Type as CoreType;
use obfusku_diagnostics::{Diagnostic, Span};
use std::collections::{HashMap, HashSet};

/// Prefixes of the prelude entries that carry declarations between modules.
/// The space keeps them apart from every name source can write.
const METHOD: &str = "⌬ ";
/// Marks the binding name of an implementation.
const IMPLEMENTS: &str = "⊨ ";

/// The built-in types an interface may be implemented for, with how many
/// arguments each takes.
const BUILTIN_GENERICS: [(&str, usize); 6] =
    [("[]", 1), ("⍬", 2), ("⍭", 1), ("⧈", 2), ("⌭", 0), ("☈", 0)];

impl Checker {
    /// Takes in a prelude entry that records a declaration.
    pub(super) fn restore_fact(&mut self, name: &str, scheme: &Scheme) -> bool {
        if let Some(rest) = name.strip_prefix(METHOD) {
            if let Some((interface, method)) = rest.split_once(' ') {
                self.interfaces
                    .entry(interface.to_string())
                    .or_default()
                    .push((method.to_string(), scheme.clone()));
            }
        } else if let Some(rest) = name.strip_prefix(IMPLEMENTS) {
            if let (Some((interface, key)), Type::Adt(origin, _)) =
                (rest.split_once(' '), &scheme.ty)
            {
                self.implementations.insert(
                    (interface_symbol(interface), key.to_string()),
                    origin.clone(),
                );
            }
        } else {
            return false;
        }
        true
    }

    /// The prelude entries [`restore_fact`](Self::restore_fact) reads.
    pub(super) fn facts(&self) -> super::Prelude {
        let methods = self.interfaces.iter().flat_map(
            |(interface, methods): (&String, &Vec<(String, Scheme)>)| {
                methods.iter().map(move |(method, scheme)| {
                    (format!("{METHOD}{interface} {method}"), scheme.clone())
                })
            },
        );
        let implementations = self.implementations.iter().map(
            |((interface, key), origin): (&(&str, String), &String)| {
                (
                    format!("{IMPLEMENTS}{interface} {key}"),
                    Scheme::monomorphic(Type::Adt(origin.clone(), Vec::new())),
                )
            },
        );
        methods.chain(implementations).collect()
    }
}

impl Session {
    /// Records an error.
    fn fail(&mut self, span: Span, message: String) {
        self.errors.push(Diagnostic::error(message, span));
    }

    /// Binds each method at `∀… . interface a ⇒ signature`.
    pub(super) fn declare_interface(&mut self, interface: &Interface) {
        let name = &interface.name;
        if self.checker.interfaces.contains_key(name) {
            self.fail(
                interface.span,
                format!("interface '{name}' is declared twice"),
            );
            return;
        }
        let symbol = interface_symbol(name);
        let mut methods = Vec::new();
        for signature in &interface.methods {
            let leads_with_param = matches!(
                &signature.ty,
                CoreType::Function(from, _)
                    if matches!(&**from, CoreType::Param(p) if *p == interface.param)
            );
            if !leads_with_param {
                self.fail(
                    signature.span,
                    format!(
                        "method '{}' must take the interface's '{}' as its first argument",
                        signature.name, interface.param
                    ),
                );
                continue;
            }
            let mut names = Vec::new();
            free_params(&signature.ty, &mut names);
            let vars: HashMap<String, TypeVarId> = names
                .into_iter()
                .map(|n| (n, self.checker.fresh_id()))
                .collect();
            let types: HashMap<String, Type> = vars
                .iter()
                .map(|(n, v): (&String, &TypeVarId)| (n.clone(), Type::Var(*v)))
                .collect();
            let ty = crate::instantiate_core_type(&signature.ty, &types);
            let scheme = Scheme::constrained(
                vars.values().copied().collect(),
                vec![(vars[&interface.param], Constraint::Implements(symbol))],
                ty,
            );
            self.env.insert_top(signature.name.clone(), scheme.clone());
            self.pending.push(Pending {
                name: signature.name.clone(),
                is_exported: true,
                span: signature.span,
                raw_ty: scheme.ty.clone(),
                generalized: Some(scheme.clone()),
            });
            methods.push((signature.name.clone(), scheme));
        }
        self.checker.interfaces.insert(name.clone(), methods);
    }

    /// Checks a `⊨` against its `⌬`.
    pub(super) fn check_implementation(&mut self, implementation: &Implementation) {
        let interface = &implementation.interface;
        let span = implementation.span;
        let Some(methods) = self.checker.interfaces.get(interface).cloned() else {
            self.fail(span, format!("unknown interface '{interface}'"));
            return;
        };
        let Some((key, arity)) = self.target(&implementation.target, span) else {
            return;
        };
        let symbol = interface_symbol(interface);
        let origin = format!("{span:?}");
        if self
            .checker
            .implementations
            .insert((symbol, key.clone()), origin)
            .is_some()
        {
            self.fail(
                span,
                format!("'{interface}' is already implemented for '{key}'"),
            );
            return;
        }

        let mut given = HashSet::new();
        for method in &implementation.methods {
            if !methods.iter().any(|(name, _)| *name == method.name) {
                self.fail(
                    method.span,
                    format!("'{interface}' has no method '{}'", method.name),
                );
            } else if !given.insert(method.name.as_str()) {
                self.fail(method.span, format!("'{}' is given twice", method.name));
            }
        }
        for (name, scheme) in &methods {
            if self.env.get(name).is_none() {
                self.fail(
                    span,
                    format!("import the module declaring '{interface}' to implement it"),
                );
                return;
            }
            let Some(method) = implementation.methods.iter().find(|m| m.name == *name) else {
                self.fail(span, format!("the implementation lacks '{name}'"));
                continue;
            };
            self.check_method(method, scheme, &implementation.target, arity);
        }
    }

    /// The key and argument count of an implementation's target.
    fn target(&mut self, target: &CoreType, span: Span) -> Option<(String, usize)> {
        let arity = match target {
            CoreType::Adt(name, args) if args.is_empty() => BUILTIN_GENERICS
                .iter()
                .find(|(builtin, _)| builtin == name)
                .map(|(_, arity)| *arity)
                .or_else(|| self.checker.type_parameters(name)),
            CoreType::Adt(..) | CoreType::Param(_) => None,
            other => other.key().map(|_| 0),
        };
        let found = arity.zip(target.key()).map(|(a, k)| (k.to_string(), a));
        if found.is_none() {
            self.fail(
                span,
                format!("an interface is implemented for a type by name, not for '{target}'"),
            );
        }
        found
    }

    /// The method must have the signature with its first variable replaced by
    /// the target, and be no less general than that.
    fn check_method(
        &mut self,
        method: &Binding,
        signature: &Scheme,
        target: &CoreType,
        arity: usize,
    ) {
        let mut rigid: Vec<Type> = Vec::new();
        let mut args = Vec::new();
        for _ in 0..arity {
            args.push(self.checker.fresh());
        }
        rigid.extend(args.iter().cloned());
        let target = match target {
            CoreType::Adt(name, _) => Type::Adt(name.clone(), args),
            base => crate::instantiate_core_type(base, &HashMap::new()),
        };
        let self_var = signature.constraints.first().map(|(v, _)| *v);
        let mapping: HashMap<TypeVarId, Type> = signature
            .vars
            .iter()
            .map(|v| {
                if Some(*v) == self_var {
                    (*v, target.clone())
                } else {
                    let fresh = self.checker.fresh();
                    rigid.push(fresh.clone());
                    (*v, fresh)
                }
            })
            .collect();
        let expected = signature.ty.replace_vars(&|v| mapping.get(&v).cloned());

        // Under a name source cannot write, so that the body's own use of
        // the method goes through the interface.
        let mut hidden = method.clone();
        hidden.name = format!("{METHOD}{}", method.name);
        let Some(types) =
            self.checker
                .infer_group(std::slice::from_ref(&hidden), &self.env, &mut self.errors)
        else {
            return;
        };
        for ty in types {
            if let Err(d) = self.checker.unify(&ty, &expected, method.span) {
                self.errors.push(d);
                return;
            }
        }

        let mut seen = HashSet::new();
        for var in &rigid {
            match self.checker.resolve(var) {
                Type::Var(v) if seen.insert(v) => {}
                _ => {
                    self.fail(
                        method.span,
                        format!(
                            "'{}' is less general than the interface requires",
                            method.name
                        ),
                    );
                    return;
                }
            }
        }
        let vars: Vec<TypeVarId> = seen.into_iter().collect();
        if !self.checker.constraints_on(&vars).is_empty() {
            self.fail(
                method.span,
                format!(
                    "'{}' requires something of a type argument, which an implementation cannot",
                    method.name
                ),
            );
        }
    }
}
