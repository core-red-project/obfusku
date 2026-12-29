//! What can be drawn over the text: inferred types and the role of each name.

use super::names::{NameKind, occurrences};
use super::query::type_of;
use super::{View, parse};
use crate::pipeline::inspect_text;
use obfusku_diagnostics::Span;

/// A type to show after a name that was written without one.
#[derive(Debug)]
pub struct Hint {
    /// The end of the name.
    pub offset: u32,
    /// The inferred type.
    pub ty: String,
}

/// A name and what it stands for.
#[derive(Debug)]
pub struct Token {
    /// Where it is written.
    pub span: Span,
    /// What it is.
    pub kind: NameKind,
    /// Whether it is introduced here.
    pub is_binding: bool,
}

/// The inferred types worth showing in the buffer.
#[must_use]
pub fn hints(view: &View) -> Vec<Hint> {
    let View { path, source, open } = *view;
    let Some(module) = parse(source) else {
        return Vec::new();
    };
    let found = occurrences(source, &module);
    let types = inspect_text(path, source, open);
    found
        .iter()
        .filter(|o| o.wants_type)
        .filter_map(|o| {
            Some(Hint {
                offset: o.at.end,
                ty: type_of(&types, &found, o)?,
            })
        })
        .collect()
}

/// The names of `source` whose role the file itself shows, in order.
#[must_use]
pub fn tokens(source: &str) -> Vec<Token> {
    let Some(module) = parse(source) else {
        return Vec::new();
    };
    let mut tokens: Vec<Token> = occurrences(source, &module)
        .iter()
        // A span that is not the name itself would colour the wrong text.
        .filter(|o| source.get(o.at.start as usize..o.at.end as usize) == Some(o.name.as_str()))
        .filter_map(|o| {
            Some(Token {
                span: o.at,
                kind: o.kind?,
                is_binding: o.is_binding(),
            })
        })
        .collect();
    tokens.sort_by_key(|t| t.span.start);
    tokens.dedup_by_key(|t| t.span.start);
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_binding_without_a_type_gets_a_hint_and_each_name_a_role() {
        let source = "λf(n: ⟁): ⟁ → n\ny ≔ f(1)\n❧\n";
        let path = std::env::temp_dir().join("obk-hints-does-not-exist.obk");
        let open = crate::editor::Buffers::new();
        let shown = hints(&View {
            path: &path,
            source,
            open: &open,
        });
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].ty, "Int");
        assert_eq!(shown[0].offset as usize, source.find("y ").unwrap() + 1);
        let kinds: Vec<_> = tokens(source).iter().map(|t| t.kind).collect();
        use NameKind::{Function, Parameter, Value};
        assert_eq!(kinds, [Function, Parameter, Parameter, Value, Function]);
    }
}
