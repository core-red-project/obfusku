//! Questions about the name or expression at a position.

use super::names::{Binder, Occurrence, occurrences};
use super::{View, name_in, outline, parse, read};
use crate::pipeline::{buffer_root, inspect_text};
use crate::project::deps;
use crate::project::modules::{ModuleSource, search_packages};
use crate::project::search::{ModuleIndex, ModuleSearch};
use obfusku_diagnostics::{SourceId, Span};
use obfusku_syntax::ast::{Declaration, Module};
use obfusku_typecheck::Inspection;
use std::path::{Path, PathBuf};

/// Somewhere in the buffer or in another module.
#[derive(Debug)]
pub struct Location {
    /// The module's file; `None` for the buffer itself.
    pub path: Option<PathBuf>,
    /// The text `span` refers to.
    pub text: String,
    /// The name defined there.
    pub span: Span,
}

/// The occurrence under `offset`, the end of a name included.
pub(super) fn at(found: &[Occurrence], offset: u32) -> Option<&Occurrence> {
    found
        .iter()
        .filter(|o| o.at.start <= offset && offset <= o.at.end)
        .min_by_key(|o| o.at.end - o.at.start)
}

/// The file of the module `name`, as imports of the buffer at `path` find it.
pub(super) fn module_file(path: &Path, name: &str) -> Option<PathBuf> {
    let root = buffer_root(path)?;
    let packages = deps::load_packages(&root).unwrap_or_default();
    let index = ModuleIndex::default();
    match search_packages(ModuleSource::Disk, &root, name, &packages, &index).0 {
        ModuleSearch::Found(file) => Some(file),
        _ => None,
    }
}

/// The names of the modules `module` imports, with where each is imported.
pub(super) fn imports(module: &Module) -> impl Iterator<Item = (&str, Span)> {
    module.declarations.iter().filter_map(|d| match d {
        Declaration::Import(i) => Some((i.module_name.as_str(), i.span)),
        _ => None,
    })
}

/// The Project the file at `path` belongs to.
#[must_use]
pub fn project_of(path: &Path) -> Option<PathBuf> {
    buffer_root(path)
}

/// Where the name at `offset` is defined. Built-ins have no source to show.
#[must_use]
pub fn definition(view: &View, offset: u32) -> Option<Location> {
    let View { path, source, open } = *view;
    let module = parse(source)?;
    if let Some((name, _)) =
        imports(&module).find(|(_, span)| span.start <= offset && offset <= span.end)
    {
        let file = module_file(path, name)?;
        let text = read(open, &file)?;
        return Some(Location {
            path: Some(file),
            text,
            span: Span::point(SourceId(0), 0),
        });
    }
    let found = occurrences(source, &module);
    let occurrence = at(&found, offset)?;
    match occurrence.binder {
        Binder::Local(span) | Binder::Top(span) => Some(Location {
            path: None,
            text: source.to_string(),
            span,
        }),
        Binder::Elsewhere => imports(&module).find_map(|(name, _)| {
            let file = module_file(path, name)?;
            let text = read(open, &file)?;
            let span = declared(&text, &occurrence.name)?;
            Some(Location {
                path: Some(file),
                text,
                span,
            })
        }),
    }
}

/// Where the module `text` declares `name` for its importers.
fn declared(text: &str, name: &str) -> Option<Span> {
    let module = parse(text)?;
    let is_hidden = module.declarations.iter().any(|d| match d {
        Declaration::Value(v) => v.name == name && !v.is_exported,
        Declaration::Function(f) => f.name == name && !f.is_exported,
        _ => false,
    });
    if is_hidden {
        return None;
    }
    let symbols = outline(text)?;
    symbols
        .iter()
        .flat_map(|s| std::iter::once(s).chain(&s.children))
        .find(|s| s.name == name)
        .map(|s| name_in(text, s.span, name))
}

/// The type of the name or expression at `offset`, as `name : type`.
#[must_use]
pub fn hover(view: &View, offset: u32) -> Option<(Span, String)> {
    let View { path, source, open } = *view;
    let module = parse(source)?;
    let found = occurrences(source, &module);
    let types = inspect_text(path, source, open);
    if let Some(occurrence) = at(&found, offset)
        && let Some(ty) = type_of(&types, &found, occurrence)
    {
        return Some((occurrence.at, format!("{} : {ty}", occurrence.name)));
    }
    types
        .expressions
        .iter()
        .filter(|(s, _)| s.source == SourceId(0) && s.start <= offset && offset < s.end)
        .min_by_key(|(s, _)| s.end - s.start)
        .map(|(span, ty)| (*span, ty.clone()))
}

/// The type of the name written at `occurrence`.
pub(super) fn type_of(
    types: &Inspection,
    found: &[Occurrence],
    occurrence: &Occurrence,
) -> Option<String> {
    // The last type recorded for a span is that of the outermost node there.
    let at_span = |span: Span| {
        let same = |s: &Span| s.start == span.start && s.end == span.end;
        types
            .expressions
            .iter()
            .rev()
            .find(|(s, _)| same(s))
            .map(|(_, t)| t.clone())
    };
    match occurrence.binder {
        // A binding's own name is not an expression: any use of it is.
        Binder::Local(binder) => at_span(occurrence.at).or_else(|| {
            found
                .iter()
                .filter(|o| o.binder == Binder::Local(binder))
                .find_map(|o| at_span(o.at))
        }),
        Binder::Top(_) | Binder::Elsewhere => types.names.get(&occurrence.name).cloned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Buffers;
    use std::sync::LazyLock;

    static NONE: LazyLock<Buffers> = LazyLock::new(Buffers::new);

    fn view<'a>(path: &'a Path, source: &'a str) -> View<'a> {
        View {
            path,
            source,
            open: &NONE,
        }
    }

    /// A buffer that is not on disk, in a directory of its own.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("obk-editor-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("main.obk")
    }

    /// The byte offset of the `n`th occurrence of `needle`, from zero.
    fn nth(source: &str, needle: &str, n: usize) -> u32 {
        source.match_indices(needle).nth(n).unwrap().0 as u32
    }

    #[test]
    fn a_use_leads_to_the_innermost_binding_of_its_name() {
        let source = "x ≔ 1\nλf(x: ⌘): ⌘ → x\ny ≔ x\n❧\n";
        let path = scratch("shadow");
        let inner = definition(&view(&path, source), nth(source, "x", 2)).unwrap();
        assert_eq!(inner.span.start, nth(source, "x", 1));
        let top = definition(&view(&path, source), nth(source, "x", 3)).unwrap();
        assert_eq!(top.span.start, 0);
    }

    #[test]
    fn a_definition_is_found_across_an_import() {
        let path = scratch("import");
        std::fs::write(path.with_file_name("lib.obk"), "one ≔⟳ 1\n❧\n").unwrap();
        let source = "⟲ lib\nr ≔ one\n❧\n";
        let found = definition(&view(&path, source), nth(source, "one", 0)).unwrap();
        assert!(found.path.unwrap().ends_with("lib.obk"));
        assert_eq!(found.span.start, 0);
    }

    #[test]
    fn hover_gives_the_type_of_names_parameters_and_expressions() {
        let source = "λtwice(n: ⟁): ⟁ → n ✚ n\nr ≔ twice(2)\nbad ≔ 1 ✚ \"a\"\n❧\n";
        let path = scratch("hover");
        let text = |offset| hover(&view(&path, source), offset).map(|(_, t)| t);
        assert_eq!(text(nth(source, "twice", 1)).unwrap(), "twice : Int → Int");
        // The binder of a parameter, taken from its uses.
        assert_eq!(text(nth(source, "n:", 0)).unwrap(), "n : Int");
        assert_eq!(text(nth(source, "2", 0)).unwrap(), "Int");
    }
}
