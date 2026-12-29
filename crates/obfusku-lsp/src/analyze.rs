//! Checking an editor buffer.

use crate::convert::{SOURCE_NAME, foreign_diagnostics, to_lsp_diagnostics};
use lsp_types::{Diagnostic as LspDiagnostic, DiagnosticSeverity};
use obfusku_cli::editor::Buffers;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What one check found: in the buffer, and in the modules it imports.
pub(crate) struct Analysis {
    /// Diagnostics to show in the buffer.
    pub(crate) own: Vec<LspDiagnostic>,
    /// Diagnostics to show in imported files.
    pub(crate) imported: BTreeMap<PathBuf, Vec<LspDiagnostic>>,
}

/// The LSP diagnostics for `source`, the text of the buffer at `path`.
///
/// It is the pipeline of `obfusku_cli::check_file`
/// (`IMPLEMENTATION_ARCHITECTURE.md` §12) with one difference: the entry
/// file's text comes from the editor, so results reflect unsaved edits, and
/// `path` only locates the Project root for imports and the stdlib prelude.
/// A buffer that is not on disk yet is therefore checked, not reported
/// unreadable.
///
/// Imports of files in `open` are checked as typed, not as saved.
///
/// **Panic isolation.** The checker is large and the server holds every open
/// file; a bug on one input must not take them all down. A panic becomes one
/// diagnostic asking for a report, and the server keeps running.
pub(crate) fn diagnostics_for(path: &Path, source: &str, open: &Buffers) -> Analysis {
    std::panic::catch_unwind(|| {
        let (source_map, diagnostics) = obfusku_cli::analyze_buffer(path, source, open);
        Analysis {
            own: to_lsp_diagnostics(&source_map, &diagnostics),
            imported: foreign_diagnostics(&source_map, &diagnostics),
        }
    })
    .unwrap_or_else(|_| Analysis {
        own: vec![internal_error()],
        imported: BTreeMap::new(),
    })
}

/// What is published when the checker panics.
fn internal_error() -> LspDiagnostic {
    LspDiagnostic {
        message: "internal error: the checker panicked on this file; please report it".to_string(),
        severity: Some(DiagnosticSeverity::ERROR),
        source: Some(SOURCE_NAME.to_string()),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unsaved(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("obk-lsp-{name}-does-not-exist.obk"))
    }

    #[test]
    fn a_buffer_not_yet_on_disk_is_checked_not_reported_unreadable() {
        let out = diagnostics_for(&unsaved("clean"), "x ≔ 1\n❧\n", &Buffers::new()).own;
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn a_type_error_is_reported_with_its_position() {
        let out = diagnostics_for(&unsaved("bad"), "x ≔ 1 ✚ \"a\"\n❧\n", &Buffers::new()).own;
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].severity, Some(DiagnosticSeverity::ERROR));
        assert_eq!(out[0].range.start.line, 0);
    }

    #[test]
    fn a_syntax_error_is_reported() {
        let out = diagnostics_for(&unsaved("syntax"), "x ≔\n❧\n", &Buffers::new()).own;
        assert_ne!(out, [] as [lsp_types::Diagnostic; 0]);
    }

    #[test]
    fn the_internal_error_diagnostic_asks_for_a_report() {
        let d = internal_error();
        assert_eq!(d.severity, Some(DiagnosticSeverity::ERROR));
        assert!(d.message.contains("please report"));
    }
}
