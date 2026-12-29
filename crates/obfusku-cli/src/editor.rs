//! What an editor asks about a buffer (`ADR-046`).
//!
//! All offsets are bytes into the buffer: the protocol's own positions are the
//! language server's concern.
//!
//! | Module | Answers |
//! |---|---|
//! | `outline` | what the file declares |
//! | `names` | which binding each name stands for |
//! | `query` | where a name is defined, and what type something has |
//! | `references` | everywhere a name is used, renaming it, symbols of the Project |
//! | `annotate` | inferred types and the role of each name |
//! | `assist` | what could be typed here, and what folds |

mod annotate;
mod assist;
mod names;
mod outline;
mod query;
mod references;

pub use crate::project::modules::Buffers;
pub use annotate::{Hint, Token, hints, tokens};
pub use assist::{Candidate, CandidateKind, completions, folding};
pub use names::NameKind;
pub use outline::{Symbol, SymbolKind, outline};
pub use query::{Location, definition, hover, project_of};
pub use references::{references, rename, workspace_symbols};

use crate::project::modules::ModuleSource;
use obfusku_diagnostics::{SourceId, Span};
use obfusku_syntax::ast::Module;
use std::path::Path;

/// The buffer being asked about, and what else the editor holds.
#[derive(Debug, Clone, Copy)]
pub struct View<'a> {
    /// The buffer's file.
    pub path: &'a Path,
    /// Its text as it is now.
    pub source: &'a str,
    /// The other open files, which may not be saved.
    pub open: &'a Buffers,
}

/// The text of `file` as the editor sees it.
fn read(open: &Buffers, file: &Path) -> Option<String> {
    ModuleSource::Overlay(open).read(file).ok()
}

/// The syntax tree of `source`, if it parses.
fn parse(source: &str) -> Option<Module> {
    let id = SourceId(0);
    let tokens = obfusku_syntax::lexer::tokenize(source, id).ok()?;
    obfusku_syntax::parser::parse(&tokens, id).ok()
}

/// Where `name` is written within `span`: the tree records the extent of a
/// declaration, not always that of the name it introduces.
fn name_in(source: &str, span: Span, name: &str) -> Span {
    let (start, end) = (span.start as usize, span.end as usize);
    let text = source.get(start..end).unwrap_or_default();
    // `λ` is a letter to Unicode but a glyph here.
    let is_part = |c: char| (c.is_alphanumeric() && c != 'λ') || c == '_';
    let found = text.match_indices(name).find(|(at, _)| {
        !text[..*at].chars().next_back().is_some_and(is_part)
            && !text[at + name.len()..].chars().next().is_some_and(is_part)
    });
    found.map_or(span, |(at, _)| {
        let from = span.start + at as u32;
        Span::new(span.source, from, from + name.len() as u32)
    })
}
