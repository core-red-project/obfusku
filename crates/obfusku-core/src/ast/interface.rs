//! User-declared interfaces and their implementations (`ADR-034`).

use super::Binding;
use crate::types::Type;
use obfusku_diagnostics::Span;

/// `⌬ name(param) { … }`.
#[derive(Debug, Clone)]
pub struct Interface {
    /// The interface's name.
    pub name: String,
    /// The type variable every signature starts with.
    pub param: String,
    /// The methods, in declaration order.
    pub methods: Vec<Signature>,
    /// The whole declaration.
    pub span: Span,
}

/// One method of an [`Interface`].
#[derive(Debug, Clone)]
pub struct Signature {
    /// The method's name, an ordinary top-level one.
    pub name: String,
    /// Its type, over [`Type::Param`]s.
    pub ty: Type,
    /// The signature.
    pub span: Span,
}

/// `⊨ interface(target) { … }`.
#[derive(Debug, Clone)]
pub struct Implementation {
    /// The interface implemented.
    pub interface: String,
    /// A base type, or `Adt(name, [])` standing for every instance of it.
    pub target: Type,
    /// One function per method, named after it.
    pub methods: Vec<Binding>,
    /// The whole declaration.
    pub span: Span,
}
