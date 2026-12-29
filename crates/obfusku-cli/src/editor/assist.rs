//! What could be typed at a position, and which lines fold.

use super::names::visible_at;
use super::{View, outline, parse};
use crate::pipeline::inspect_text;
use obfusku_diagnostics::{SourceId, Span};
use obfusku_syntax::lexer::{Token, TokenKind};
use std::collections::BTreeMap;

/// How a candidate is typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateKind {
    /// A name with a type.
    Name,
    /// A glyph of the grammar, found by the word for it.
    Glyph,
}

/// One completion.
#[derive(Debug)]
pub struct Candidate {
    /// The text inserted.
    pub text: String,
    /// Its type, or what the glyph does.
    pub detail: String,
    /// The word a glyph is found by; empty for a name.
    pub word: &'static str,
    /// Which kind it is.
    pub kind: CandidateKind,
}

/// The glyphs of the grammar, which no keyboard has: each with the word that
/// finds it.
const GLYPHS: &[(&str, &str, &str)] = &[
    ("λ", "lambda", "function"),
    ("≔", "bind", "binding"),
    ("→", "arrow", "function body or type"),
    ("⟡", "match", "match"),
    ("⟢", "separator", "separator"),
    ("▷", "pipe", "pipeline, type application"),
    ("◈", "piped", "the piped value"),
    ("•", "hole", "partial application"),
    ("❧", "seal", "end of module"),
    ("⟲", "import", "import"),
    ("⟳", "export", "export"),
    ("↻", "while", "loop"),
    ("∀", "for", "loop over an array"),
    ("←", "from", "loop source"),
    ("⌬", "interface", "interface"),
    ("⊨", "implement", "implementation"),
    ("☄", "raise", "raise"),
    ("☊", "catch", "catch"),
    ("☈", "exception", "new error variant"),
    ("⚙︎", "rebind", "rebind a mutable name"),
    ("˚", "mutable", "mutable"),
    ("◉", "true", "true"),
    ("◎", "false", "false"),
    ("∅", "unit", "unit"),
    ("✚", "add", "add"),
    ("☠︎", "subtract", "subtract"),
    ("✱", "multiply", "multiply"),
    ("÷", "divide", "divide"),
    ("⌗", "modulo", "remainder"),
    ("≡", "equals", "equal"),
    ("≠", "differs", "not equal"),
    ("≤", "atmost", "less or equal"),
    ("≥", "atleast", "greater or equal"),
    ("∧", "and", "and"),
    ("∨", "or", "or"),
    ("¬", "not", "not"),
    ("⟁", "int", "integer type"),
    ("⧆", "real", "real type"),
    ("⌘", "string", "text type"),
    ("○", "bool", "boolean type"),
];

/// A name no program has, put where the cursor is so the tree shows what is
/// in scope there.
const CURSOR: &str = "zz_cursor";

/// What could be typed at `offset`: ambient and imported names, the file's
/// declarations, the locals in scope and the glyphs.
///
/// It must work while a line is half typed, so the buffer is repaired around
/// the cursor to find the scope; where no repair parses, locals are left out
/// rather than guessed.
#[must_use]
pub fn completions(view: &View, offset: u32) -> Vec<Candidate> {
    let View { path, source, open } = *view;
    let types = if parse(source).is_some() {
        inspect_text(path, source, open)
    } else {
        let imports: String = source
            .lines()
            .filter(|l| l.trim_start().starts_with('⟲'))
            .flat_map(|l| [l, "\n"])
            .collect();
        inspect_text(path, &format!("{imports}❧\n"), open)
    };
    let mut names: BTreeMap<String, String> = types.names.into_iter().collect();
    for name in declared(source).into_iter().chain(in_scope(source, offset)) {
        names.entry(name).or_default();
    }
    let named = names
        .into_iter()
        // Names the desugarer makes up cannot be typed.
        .filter(|(name, _)| !name.starts_with(['$', '⌬', '⊨']) && name != CURSOR)
        .map(|(text, detail)| Candidate {
            text,
            detail,
            word: "",
            kind: CandidateKind::Name,
        });
    let glyphs = GLYPHS.iter().map(|(text, word, detail)| Candidate {
        text: (*text).to_string(),
        detail: (*detail).to_string(),
        word,
        kind: CandidateKind::Glyph,
    });
    named.chain(glyphs).collect()
}

/// The names bound where `offset` is.
fn in_scope(source: &str, offset: u32) -> Vec<String> {
    let cursor = source.floor_char_boundary(offset as usize);
    let is_part = |c: char| (c.is_alphanumeric() && c != 'λ') || c == '_';
    // A half-written name is what is being completed.
    let start = source[..cursor].trim_end_matches(is_part).len();
    let before = &source[..start];
    let mut closers: Vec<&str> = Vec::new();
    for token in lexed(before) {
        match before.get(token.span.start as usize..token.span.end as usize) {
            Some("(") => closers.push(")"),
            Some("{") => closers.push("}"),
            Some("[") => closers.push("]"),
            Some(")" | "}" | "]") => {
                closers.pop();
            }
            _ => {}
        }
    }
    closers.reverse();
    let plain: String = closers.concat();
    // A block ends in an expression, which the line being typed may not be.
    let ended: String = closers.iter().flat_map(|c| [" ", CURSOR, " ", c]).collect();
    let repairs = [
        format!("{before} {CURSOR} {}", &source[cursor..]),
        format!("{before} {CURSOR} {plain}\n❧\n"),
        format!("{before} {CURSOR} {ended}\n❧\n"),
    ];
    repairs
        .iter()
        .find_map(|text| visible_at(text, &parse(text)?, CURSOR))
        .unwrap_or_default()
}

/// The names declared outside every bracket, wherever the file breaks.
fn declared(source: &str) -> Vec<String> {
    let mut depth = 0u32;
    let tokens = lexed(source);
    let mut found = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        match source.get(token.span.start as usize..token.span.end as usize) {
            Some("(" | "{" | "[") => depth += 1,
            Some(")" | "}" | "]") => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth > 0 {
            continue;
        }
        let TokenKind::Ident(name) = &token.kind else {
            continue;
        };
        let is_bound = tokens.get(i + 1).is_some_and(|t| t.kind == TokenKind::Bind);
        let is_function = i > 0 && tokens[i - 1].kind == TokenKind::Lambda;
        if is_bound || is_function {
            found.push(name.clone());
        }
    }
    found
}

/// The tokens of `source`, up to the first it cannot read.
fn lexed(source: &str) -> Vec<Token> {
    let lex = |text: &str| obfusku_syntax::lexer::tokenize(text, SourceId(0));
    lex(source).unwrap_or_else(|d| {
        let end = source.floor_char_boundary(d.primary.start as usize);
        lex(&source[..end]).unwrap_or_default()
    })
}

/// The stretches that fold: bracketed blocks and declarations over several
/// lines.
#[must_use]
pub fn folding(source: &str) -> Vec<Span> {
    let mut open = Vec::new();
    let mut spans = Vec::new();
    for token in lexed(source) {
        match source.get(token.span.start as usize..token.span.end as usize) {
            Some("(" | "{" | "[") => open.push(token.span),
            Some(")" | "}" | "]") => {
                if let Some(from) = open.pop() {
                    spans.push(Span::new(from.source, from.start, token.span.end));
                }
            }
            _ => {}
        }
    }
    spans.extend(outline(source).unwrap_or_default().iter().map(|s| s.span));
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Whether completing at the end of `typed`, before `rest`, offers each
    /// of `names`.
    fn offers(typed: &str, rest: &str) -> impl Fn(&str) -> bool + use<> {
        let path = std::env::temp_dir().join("obk-complete-does-not-exist.obk");
        let source = format!("{typed}{rest}");
        let open = crate::editor::Buffers::new();
        let view = View {
            path: Path::new(&path),
            source: &source,
            open: &open,
        };
        let found = completions(&view, typed.len() as u32);
        move |text| found.iter().any(|c| c.text == text)
    }

    #[test]
    fn completion_follows_scope_while_the_line_is_half_typed() {
        let other = "total ≔ 1\nλf(mine: ⟁): ⟁ → mine\n";
        let has = offers(
            &format!("{other}λg(yours: ⟁): ⟁ → (\n  step ≔ 2\n  r ≔ "),
            "\n",
        );
        assert!(has("yours") && has("step") && has("total") && has("f"));
        assert!(!has("mine"), "a parameter of another function");
        assert!(has("⍷") && has("λ"));
        assert!(!has(CURSOR));

        let has = offers(&format!("{other}y ≔ f(to"), "\n❧\n");
        assert!(has("total") && !has("mine"));
        assert_eq!(folding("x ≔ [\n1\n]\n❧\n").len(), 2);
    }
}
