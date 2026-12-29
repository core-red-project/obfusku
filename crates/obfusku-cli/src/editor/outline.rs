//! The declarations of a file, as a tree.

use super::{name_in, parse};
use obfusku_diagnostics::Span;
use obfusku_syntax::ast::{Declaration, Expression};

/// What a [`Symbol`] declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    /// A function, `λ` or a binding of one.
    Function,
    /// Any other `≔`.
    Value,
    /// A data type.
    Type,
    /// A constructor.
    Constructor,
    /// A `⌬`.
    Interface,
    /// A `⊨`.
    Implementation,
    /// A method of either.
    Method,
}

/// One entry of the outline.
#[derive(Debug, Clone)]
pub struct Symbol {
    /// What it is called.
    pub name: String,
    /// What it declares.
    pub kind: SymbolKind,
    /// The whole declaration.
    pub span: Span,
    /// Its name within it.
    pub name_span: Span,
    /// Constructors or methods.
    pub children: Vec<Symbol>,
}

/// The outline of `source`, or `None` while it does not parse.
#[must_use]
pub fn outline(source: &str) -> Option<Vec<Symbol>> {
    let symbol = |name: &str, kind, span: Span, children| Symbol {
        name: name.to_string(),
        kind,
        span,
        name_span: name_in(source, span, name),
        children,
    };
    let module = parse(source)?;
    let symbols = module.declarations.iter().filter_map(|decl| {
        Some(match decl {
            Declaration::Value(v) => {
                let kind = match v.value {
                    Expression::Lambda { .. } => SymbolKind::Function,
                    _ => SymbolKind::Value,
                };
                symbol(&v.name, kind, v.span, Vec::new())
            }
            Declaration::Function(f) => symbol(&f.name, SymbolKind::Function, f.span, Vec::new()),
            Declaration::Type(t) => {
                let variants = t
                    .variants
                    .iter()
                    // A record or tuple's one variant is the type itself.
                    .filter(|v| v.tag != t.tag)
                    .map(|v| symbol(&v.tag, SymbolKind::Constructor, v.span, Vec::new()))
                    .collect();
                symbol(&t.tag, SymbolKind::Type, t.span, variants)
            }
            Declaration::Exception(v) => {
                symbol(&v.tag, SymbolKind::Constructor, v.span, Vec::new())
            }
            Declaration::Interface(i) => {
                let methods = i
                    .methods
                    .iter()
                    .map(|(name, _, span)| symbol(name, SymbolKind::Method, *span, Vec::new()))
                    .collect();
                symbol(&i.name, SymbolKind::Interface, i.span, methods)
            }
            Declaration::Implement(i) => {
                let methods = i
                    .methods
                    .iter()
                    .map(|f| symbol(&f.name, SymbolKind::Method, f.span, Vec::new()))
                    .collect();
                symbol(&i.interface, SymbolKind::Implementation, i.span, methods)
            }
            Declaration::Import(_) => return None,
        })
    });
    Some(symbols.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_interfaces_and_bindings_are_listed() {
        let source = "T ≔ { A ⟢ B(⟁) }\nλf(x: ⟁): ⟁ → x\ny ≔ 1\n❧\n";
        let symbols = outline(source).unwrap();
        let names: Vec<_> = symbols.iter().map(|s| (s.name.as_str(), s.kind)).collect();
        assert_eq!(
            names,
            [
                ("T", SymbolKind::Type),
                ("f", SymbolKind::Function),
                ("y", SymbolKind::Value)
            ]
        );
        assert_eq!(symbols[0].children.len(), 2);
        assert!(outline("x ≔").is_none());
    }
}
