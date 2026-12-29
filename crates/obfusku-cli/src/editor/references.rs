//! Everywhere a name is used, and what follows from knowing it.

use super::names::{Binder, NameKind, Occurrence, occurrences};
use super::query::{Location, at, imports, module_file};
use super::{Buffers, Symbol, View, outline, parse, read};
use crate::pipeline::buffer_root;
use crate::project::matching_files;
use obfusku_diagnostics::Span;
use obfusku_syntax::lexer::TokenKind;
use std::path::{Path, PathBuf};

/// Every module under `root`.
fn modules(root: &Path) -> Vec<PathBuf> {
    matching_files(root, &["**/*.obk".to_string()])
}

/// Every module of the buffer's Project except the buffer itself.
fn others<'a>(view: &View<'a>) -> impl Iterator<Item = (PathBuf, String)> + use<'a> {
    let own = view.path.canonicalize().ok();
    let open = view.open;
    buffer_root(view.path)
        .map_or_else(Vec::new, |root| modules(&root))
        .into_iter()
        .filter(move |f| f.canonicalize().ok() != own)
        .filter_map(move |f| {
            let text = read(open, &f)?;
            Some((f, text))
        })
}

/// The uses in other modules of `name`, which `home` exports.
fn importers(view: &View, name: &str) -> Vec<Location> {
    let same = |a: &Path| a.canonicalize().ok() == view.path.canonicalize().ok();
    let mut found = Vec::new();
    for (file, text) in others(view) {
        let Some(module) = parse(&text) else { continue };
        let brings_it = imports(&module)
            .any(|(module, _)| module_file(&file, module).is_some_and(|f| same(&f)));
        if !brings_it {
            continue;
        }
        for o in occurrences(&text, &module) {
            if o.name == name && o.binder == Binder::Elsewhere {
                found.push(Location {
                    path: Some(file.clone()),
                    text: text.clone(),
                    span: o.at,
                });
            }
        }
    }
    found
}

/// Every use of the name at `offset`, with its binding if `with_binding`.
#[must_use]
pub fn references(view: &View, offset: u32, with_binding: bool) -> Vec<Location> {
    let source = view.source;
    let Some(module) = parse(source) else {
        return Vec::new();
    };
    let found = occurrences(source, &module);
    let Some(target) = at(&found, offset) else {
        return Vec::new();
    };
    let is_same = |o: &Occurrence| match target.binder {
        Binder::Elsewhere => o.binder == Binder::Elsewhere && o.name == target.name,
        binder => o.binder == binder,
    };
    let mut places: Vec<Location> = found
        .iter()
        .filter(|o| is_same(o) && (with_binding || !o.is_binding()))
        .map(|o| Location {
            path: None,
            text: source.to_string(),
            span: o.at,
        })
        .collect();
    if target.is_exported && matches!(target.binder, Binder::Top(_)) {
        places.extend(importers(view, &target.name));
    }
    places
}

/// Where to write `new` to rename the name at `offset` within the buffer.
///
/// # Errors
///
/// Why it cannot be renamed safely: only what no other module and no type
/// annotation can mention is.
pub fn rename(source: &str, offset: u32, new: &str) -> Result<Vec<Span>, &'static str> {
    let module = parse(source).ok_or("the file does not parse")?;
    let found = occurrences(source, &module);
    let target = at(&found, offset).ok_or("there is no name here")?;
    match target.kind {
        Some(NameKind::Parameter | NameKind::Local | NameKind::Function | NameKind::Value) => {}
        Some(_) => return Err("types, constructors and interfaces cannot be renamed yet"),
        None => return Err("a built-in or imported name cannot be renamed here"),
    }
    if target.is_exported {
        return Err("an exported name is used by other modules");
    }
    let tokens = obfusku_syntax::lexer::tokenize(new, obfusku_diagnostics::SourceId(0));
    let is_name = tokens
        .is_ok_and(|t| matches!(t.first().map(|t| &t.kind), Some(TokenKind::Ident(n)) if n == new));
    if !is_name || !new.starts_with(|c: char| c.is_lowercase() || c == '_') {
        return Err("a name starts with a lowercase letter and has no spaces or symbols");
    }
    // Any other use of `new` could capture, or be captured.
    if found.iter().any(|o| o.name == new) {
        return Err("that name is already used in this file");
    }
    let mut spans: Vec<Span> = found
        .iter()
        .filter(|o| o.binder == target.binder)
        .map(|o| o.at)
        .collect();
    spans.sort_by_key(|s| s.start);
    spans.dedup_by_key(|s| s.start);
    Ok(spans)
}

/// The declarations under `roots` whose name contains `query`, ignoring
/// case, each with its file and that file's text.
#[must_use]
pub fn workspace_symbols(
    roots: &[PathBuf],
    query: &str,
    open: &Buffers,
) -> Vec<(PathBuf, String, Symbol)> {
    let query = query.to_lowercase();
    // One root may lie inside another.
    let mut files: Vec<PathBuf> = roots
        .iter()
        .flat_map(|root| modules(root))
        .filter_map(|f| f.canonicalize().ok())
        .collect();
    files.sort();
    files.dedup();
    let mut matches = Vec::new();
    for file in files {
        let Some(text) = read(open, &file) else {
            continue;
        };
        for top in outline(&text).unwrap_or_default() {
            for symbol in std::iter::once(&top).chain(&top.children) {
                if symbol.name.to_lowercase().contains(&query) {
                    matches.push((file.clone(), text.clone(), symbol.clone()));
                }
            }
        }
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offset(source: &str, needle: &str) -> u32 {
        source.find(needle).unwrap() as u32
    }

    #[test]
    fn renaming_touches_one_binding_and_refuses_what_it_cannot_see() {
        let source = "x ≔ 1\nλf(x: ⟁): ⟁ → x ✚ x\ny ≔⟳ x\n❧\n";
        let spans = rename(source, offset(source, "x:"), "n").unwrap();
        assert_eq!(spans.len(), 3);
        assert!(rename(source, offset(source, "y "), "z").is_err());
        assert!(rename(source, offset(source, "x:"), "y").is_err());
        assert!(rename(source, offset(source, "x:"), "N m").is_err());
    }

    #[test]
    fn an_exported_name_is_followed_into_its_importers() {
        let dir = std::env::temp_dir().join(format!("obk-refs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lib = "one ≔⟳ 1\n❧\n";
        std::fs::write(dir.join("lib.obk"), lib).unwrap();
        std::fs::write(dir.join("main.obk"), "⟲ lib\nr ≔ one\n❧\n").unwrap();
        let path = dir.join("lib.obk");
        let open = Buffers::new();
        let view = View {
            path: &path,
            source: lib,
            open: &open,
        };
        let found = references(&view, 0, true);
        assert_eq!(found.len(), 2);
        assert!(found[1].path.as_ref().unwrap().ends_with("main.obk"));
        assert_eq!(
            workspace_symbols(std::slice::from_ref(&dir), "ON", &open).len(),
            1
        );

        // What is typed but not saved counts, and so does another Project.
        let other = dir.with_extension("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("alone.obk"), "onward ≔ 1\n❧\n").unwrap();
        let unsaved = "⟲ lib\nr ≔ one ✚ one\n❧\n".to_string();
        let open = Buffers::from([(dir.join("main.obk").canonicalize().unwrap(), unsaved)]);
        let view = View {
            open: &open,
            ..view
        };
        assert_eq!(references(&view, 0, true).len(), 3);
        assert_eq!(workspace_symbols(&[dir, other], "on", &open).len(), 2);
    }
}
