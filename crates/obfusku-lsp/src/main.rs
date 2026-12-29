//! `obfusku-lsp`: a Language Server Protocol server for Obfusku.
//!
//! It speaks JSON-RPC over stdio (`lsp-server`) and reports diagnostics for
//! every open document as it is edited, and answers formatting, outline,
//! definition, hover and the other navigation requests (`ADR-046`). Analysis is the CLI's own pipeline
//! (`obfusku_cli::analyze_text`), so the editor and `obfusku check` can never
//! disagree about what is an error. There is no language logic in this crate.
//!
//! **Why full-document sync.** Obfusku files are small and the checker
//! re-reads the whole module anyway, so incremental edits would add range
//! bookkeeping for no saving.
//!
//! # Map
//!
//! | Module | Role |
//! |---|---|
//! | `server` | the message loop, batching edits and publishing |
//! | `documents` | the open documents and text-sync notifications |
//! | `analyze` | checking a buffer, isolating checker panics |
//! | `convert` | Obfusku diagnostics to LSP diagnostics, byte to UTF-16 positions |
//! | `uri` | `file://` URIs to filesystem paths |

#![cfg_attr(not(test), warn(clippy::missing_docs_in_private_items))]

mod analyze;
mod convert;
mod documents;
mod requests;
mod server;
mod uri;

use lsp_server::Connection;
use lsp_types::{
    CompletionOptions, FoldingRangeProviderCapability, HoverProviderCapability, InitializeParams,
    OneOf, SemanticTokensFullOptions, SemanticTokensOptions, SemanticTokensServerCapabilities,
    ServerCapabilities, TextDocumentSyncCapability, TextDocumentSyncKind, TextDocumentSyncOptions,
    TextDocumentSyncSaveOptions,
};

/// The checker recurses over the syntax tree, so analysis runs on a thread
/// with the same large stack the CLI gives it.
const ANALYSIS_STACK_BYTES: usize = 256 << 20;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (connection, io_threads) = Connection::stdio();

    let capabilities = ServerCapabilities {
        // Saves matter too: an open document may import the file saved.
        text_document_sync: Some(TextDocumentSyncCapability::Options(
            TextDocumentSyncOptions {
                open_close: Some(true),
                change: Some(TextDocumentSyncKind::FULL),
                save: Some(TextDocumentSyncSaveOptions::Supported(true)),
                ..Default::default()
            },
        )),
        document_formatting_provider: Some(OneOf::Left(true)),
        document_symbol_provider: Some(OneOf::Left(true)),
        definition_provider: Some(OneOf::Left(true)),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        references_provider: Some(OneOf::Left(true)),
        rename_provider: Some(OneOf::Left(true)),
        inlay_hint_provider: Some(OneOf::Left(true)),
        completion_provider: Some(CompletionOptions::default()),
        folding_range_provider: Some(FoldingRangeProviderCapability::Simple(true)),
        workspace_symbol_provider: Some(OneOf::Left(true)),
        semantic_tokens_provider: Some(SemanticTokensServerCapabilities::SemanticTokensOptions(
            SemanticTokensOptions {
                legend: requests::token_legend(),
                full: Some(SemanticTokensFullOptions::Bool(true)),
                ..Default::default()
            },
        )),
        ..Default::default()
    };
    let init_params = connection.initialize(serde_json::to_value(capabilities)?)?;
    let params: InitializeParams = serde_json::from_value(init_params)?;
    let folders: Vec<std::path::PathBuf> = params
        .workspace_folders
        .unwrap_or_default()
        .iter()
        .filter_map(|folder| uri::to_path(&folder.uri))
        .collect();

    // The worker takes ownership of `connection` and drops it before
    // returning: its sender must be released before `io_threads.join()`, or
    // the writer thread waits forever for a channel that never closes.
    let worker = std::thread::Builder::new()
        .stack_size(ANALYSIS_STACK_BYTES)
        .spawn(move || {
            let result = server::run(&connection, &folders).map_err(|e| e.to_string());
            drop(connection);
            result
        })?;
    worker
        .join()
        .map_err(|_| "the language server thread panicked")??;

    io_threads.join()?;
    Ok(())
}
