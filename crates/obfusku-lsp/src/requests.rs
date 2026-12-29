//! Answering what the client asks about a document (`ADR-046`).

use crate::convert::{offset, position, range};
use crate::documents::{Document, Documents};
use crate::uri;
use lsp_server::{ErrorCode, Request, Response};
use lsp_types::request::{
    Completion, DocumentSymbolRequest, FoldingRangeRequest, Formatting, GotoDefinition,
    HoverRequest, InlayHintRequest, References, Rename, Request as _, SemanticTokensFullRequest,
    WorkspaceSymbolRequest,
};
use lsp_types::{
    CompletionItem, CompletionItemKind, DocumentSymbol, FoldingRange, Hover, HoverContents,
    InlayHint, InlayHintKind, InlayHintLabel, Location, MarkupContent, MarkupKind, Position, Range,
    SemanticToken, SemanticTokenModifier, SemanticTokenType, SemanticTokens, SemanticTokensLegend,
    SymbolInformation, SymbolKind, TextDocumentPositionParams, TextEdit, Uri, WorkspaceEdit,
};
use obfusku_cli::editor::{self, Buffers, CandidateKind, NameKind, Symbol, View};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Each document's last outline that could be read, so it does not vanish
/// while a line is half typed.
pub(crate) type Outlines = HashMap<String, Vec<DocumentSymbol>>;

/// The reply to one request. A method the server does not offer is an error,
/// as the protocol asks, and so is a panic: neither may leave the client
/// waiting or stop the server.
pub(crate) fn answer(
    documents: &Documents,
    folders: &[PathBuf],
    outlines: &mut Outlines,
    request: &Request,
) -> Response {
    let id = request.id.clone();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        result(documents, folders, outlines, request)
    }));
    match outcome {
        Ok(Ok(value)) => Response::new_ok(id, value),
        Ok(Err((code, message))) => Response::new_err(id, code as i32, message),
        Err(_) => Response::new_err(
            id,
            ErrorCode::InternalError as i32,
            "the server panicked answering this; please report it".to_string(),
        ),
    }
}

/// Keeps the outline of `text`, if it has one.
pub(crate) fn remember_outline(outlines: &mut Outlines, key: &str, text: &str) {
    if let Some(symbols) = editor::outline(text) {
        let symbols = symbols.iter().map(|s| document_symbol(text, s)).collect();
        outlines.insert(key.to_string(), symbols);
    }
}

/// A failed request.
type Failed = (ErrorCode, String);

/// Routes a request to its answer; `null` means there is nothing to say.
fn result(
    documents: &Documents,
    folders: &[PathBuf],
    outlines: &mut Outlines,
    request: &Request,
) -> Result<Value, Failed> {
    match request.method.as_str() {
        Formatting::METHOD => {
            let params = read::<Formatting>(request)?;
            Ok(json!(format(documents, &params.text_document.uri)))
        }
        DocumentSymbolRequest::METHOD => {
            let params = read::<DocumentSymbolRequest>(request)?;
            let key = params.text_document.uri.as_str();
            if let Some(document) = documents.get(key) {
                remember_outline(outlines, key, &document.text);
            }
            Ok(json!(outlines.get(key)))
        }
        GotoDefinition::METHOD => {
            let params = read::<GotoDefinition>(request)?;
            Ok(json!(definition(
                documents,
                &params.text_document_position_params
            )))
        }
        HoverRequest::METHOD => {
            let params = read::<HoverRequest>(request)?;
            Ok(json!(hover(
                documents,
                &params.text_document_position_params
            )))
        }
        References::METHOD => {
            let params = read::<References>(request)?;
            Ok(json!(references(
                documents,
                &params.text_document_position,
                params.context.include_declaration
            )))
        }
        Rename::METHOD => {
            let params = read::<Rename>(request)?;
            rename(documents, &params.text_document_position, &params.new_name)
        }
        InlayHintRequest::METHOD => {
            let params = read::<InlayHintRequest>(request)?;
            Ok(json!(inlay_hints(
                documents,
                &params.text_document.uri,
                params.range
            )))
        }
        SemanticTokensFullRequest::METHOD => {
            let params = read::<SemanticTokensFullRequest>(request)?;
            Ok(json!(semantic_tokens(documents, &params.text_document.uri)))
        }
        Completion::METHOD => {
            let params = read::<Completion>(request)?;
            Ok(json!(completion(documents, &params.text_document_position)))
        }
        FoldingRangeRequest::METHOD => {
            let params = read::<FoldingRangeRequest>(request)?;
            Ok(json!(folding(documents, &params.text_document.uri)))
        }
        WorkspaceSymbolRequest::METHOD => {
            let params = read::<WorkspaceSymbolRequest>(request)?;
            Ok(json!(workspace_symbols(documents, folders, &params.query)))
        }
        other => Err((ErrorCode::MethodNotFound, format!("unsupported: {other}"))),
    }
}

/// A request's parameters.
fn read<R: lsp_types::request::Request>(request: &Request) -> Result<R::Params, Failed> {
    serde_json::from_value(request.params.clone())
        .map_err(|e| (ErrorCode::InvalidParams, e.to_string()))
}

/// The whole document rewritten, unless it does not parse.
fn format(documents: &Documents, uri: &Uri) -> Option<Vec<TextEdit>> {
    let text = &documents.get(uri.as_str())?.text;
    let formatted = obfusku_cli::pipeline::fmt_source(text).ok()?;
    let whole = Range::new(Position::new(0, 0), position(text, text.len() as u32));
    Some(vec![TextEdit::new(whole, formatted)])
}

/// The document and byte offset a position request points at.
fn target<'a>(
    documents: &'a Documents,
    params: &TextDocumentPositionParams,
) -> Option<(&'a Document, PathBuf, u32)> {
    let document = documents.get(params.text_document.uri.as_str())?;
    let path = uri::to_path(&document.uri)?;
    let at = offset(&document.text, params.position);
    Some((document, path, at))
}

/// A document as the editor queries see it.
fn view<'a>(document: &'a Document, path: &'a Path, open: &'a Buffers) -> View<'a> {
    View {
        path,
        source: &document.text,
        open,
    }
}

/// Where the name at the position is defined.
fn definition(documents: &Documents, params: &TextDocumentPositionParams) -> Option<Location> {
    let (document, path, at) = target(documents, params)?;
    let open = documents.buffers();
    let found = editor::definition(&view(document, &path, &open), at)?;
    let uri = match &found.path {
        Some(file) => uri::from_path(file)?,
        None => document.uri.clone(),
    };
    Some(Location::new(uri, range(&found.text, found.span)))
}

/// The type under the position.
fn hover(documents: &Documents, params: &TextDocumentPositionParams) -> Option<Hover> {
    let (document, path, at) = target(documents, params)?;
    let open = documents.buffers();
    let (span, shown) = editor::hover(&view(document, &path, &open), at)?;
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: format!("```obfusku\n{shown}\n```"),
        }),
        range: Some(range(&document.text, span)),
    })
}

/// Every use of the name at the position.
fn references(
    documents: &Documents,
    params: &TextDocumentPositionParams,
    with_binding: bool,
) -> Option<Vec<Location>> {
    let (document, path, at) = target(documents, params)?;
    let open = documents.buffers();
    let found = editor::references(&view(document, &path, &open), at, with_binding);
    Some(
        found
            .iter()
            .filter_map(|place| {
                let uri = match &place.path {
                    Some(file) => uri::from_path(file)?,
                    None => document.uri.clone(),
                };
                Some(Location::new(uri, range(&place.text, place.span)))
            })
            .collect(),
    )
}

/// The edits that rename the name at the position, or why it cannot be.
// A URI is what the protocol keys an edit by; its interior cache is not
// part of its hash.
#[allow(clippy::mutable_key_type)]
fn rename(
    documents: &Documents,
    params: &TextDocumentPositionParams,
    new: &str,
) -> Result<Value, Failed> {
    let Some((document, _, at)) = target(documents, params) else {
        return Ok(Value::Null);
    };
    let spans = editor::rename(&document.text, at, new)
        .map_err(|why| (ErrorCode::RequestFailed, why.to_string()))?;
    let edits = spans
        .into_iter()
        .map(|span| TextEdit::new(range(&document.text, span), new.to_string()))
        .collect();
    let changes = HashMap::from([(document.uri.clone(), edits)]);
    Ok(json!(WorkspaceEdit::new(changes)))
}

/// The inferred types to draw in the visible range.
fn inlay_hints(documents: &Documents, uri: &Uri, visible: Range) -> Option<Vec<InlayHint>> {
    let document = documents.get(uri.as_str())?;
    let path = uri::to_path(&document.uri)?;
    let open = documents.buffers();
    let hints = editor::hints(&view(document, &path, &open)).into_iter();
    Some(
        hints
            .map(|hint| InlayHint {
                position: position(&document.text, hint.offset),
                label: InlayHintLabel::String(format!(": {}", hint.ty)),
                kind: Some(InlayHintKind::TYPE),
                text_edits: None,
                tooltip: None,
                padding_left: Some(true),
                padding_right: None,
                data: None,
            })
            .filter(|h| h.position >= visible.start && h.position <= visible.end)
            .collect(),
    )
}

/// The token types, in the order their indexes refer to.
pub(crate) fn token_legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: vec![
            SemanticTokenType::PARAMETER,
            SemanticTokenType::VARIABLE,
            SemanticTokenType::FUNCTION,
            SemanticTokenType::TYPE,
            SemanticTokenType::ENUM_MEMBER,
            SemanticTokenType::INTERFACE,
            SemanticTokenType::METHOD,
        ],
        token_modifiers: vec![SemanticTokenModifier::DECLARATION],
    }
}

/// The role of each name, in the protocol's relative encoding.
fn semantic_tokens(documents: &Documents, uri: &Uri) -> Option<SemanticTokens> {
    let text = &documents.get(uri.as_str())?.text;
    let mut before = Position::new(0, 0);
    let data = editor::tokens(text)
        .into_iter()
        .map(|token| {
            let at = range(text, token.span);
            let delta_line = at.start.line - before.line;
            let delta_start = match delta_line {
                0 => at.start.character - before.character,
                _ => at.start.character,
            };
            before = at.start;
            SemanticToken {
                delta_line,
                delta_start,
                length: at.end.character - at.start.character,
                token_type: match token.kind {
                    NameKind::Parameter => 0,
                    NameKind::Local | NameKind::Value => 1,
                    NameKind::Function => 2,
                    NameKind::Type => 3,
                    NameKind::Constructor => 4,
                    NameKind::Interface => 5,
                    NameKind::Method => 6,
                },
                token_modifiers_bitset: u32::from(token.is_binding),
            }
        })
        .collect();
    Some(SemanticTokens {
        result_id: None,
        data,
    })
}

/// What could be typed in the document.
fn completion(
    documents: &Documents,
    params: &TextDocumentPositionParams,
) -> Option<Vec<CompletionItem>> {
    let (document, path, at) = target(documents, params)?;
    let open = documents.buffers();
    let candidates = editor::completions(&view(document, &path, &open), at).into_iter();
    Some(
        candidates
            .map(|c| CompletionItem {
                kind: Some(match c.kind {
                    CandidateKind::Glyph => CompletionItemKind::OPERATOR,
                    CandidateKind::Name if c.detail.contains('→') => CompletionItemKind::FUNCTION,
                    CandidateKind::Name => CompletionItemKind::VARIABLE,
                }),
                filter_text: (!c.word.is_empty()).then(|| c.word.to_string()),
                detail: Some(c.detail),
                label: c.text,
                ..CompletionItem::default()
            })
            .collect(),
    )
}

/// The stretches the client may fold.
fn folding(documents: &Documents, uri: &Uri) -> Option<Vec<FoldingRange>> {
    let text = &documents.get(uri.as_str())?.text;
    let spans = editor::folding(text).into_iter();
    Some(
        spans
            .map(|span| range(text, span))
            .filter(|r| r.end.line > r.start.line)
            .map(|r| FoldingRange {
                start_line: r.start.line,
                end_line: r.end.line,
                ..FoldingRange::default()
            })
            .collect(),
    )
}

/// The declarations matching `query` in every workspace folder, and in the
/// Project of every open document that lies outside them.
// The protocol's type still has a deprecated field that must be given.
#[allow(deprecated)]
fn workspace_symbols(
    documents: &Documents,
    folders: &[PathBuf],
    query: &str,
) -> Vec<SymbolInformation> {
    let open = documents.buffers();
    let mut roots = folders.to_vec();
    roots.extend(open.keys().filter_map(|path| editor::project_of(path)));
    let found = editor::workspace_symbols(&roots, query, &open).into_iter();
    found
        .filter_map(|(file, text, symbol)| {
            Some(SymbolInformation {
                kind: symbol_kind(symbol.kind),
                location: Location::new(uri::from_path(&file)?, range(&text, symbol.name_span)),
                name: symbol.name,
                tags: None,
                deprecated: None,
                container_name: None,
            })
        })
        .collect()
}

/// The protocol's kind for an outline entry.
fn symbol_kind(kind: editor::SymbolKind) -> SymbolKind {
    use editor::SymbolKind as Kind;
    match kind {
        Kind::Function => SymbolKind::FUNCTION,
        Kind::Value => SymbolKind::VARIABLE,
        Kind::Type => SymbolKind::ENUM,
        Kind::Constructor => SymbolKind::ENUM_MEMBER,
        Kind::Interface => SymbolKind::INTERFACE,
        Kind::Implementation => SymbolKind::CLASS,
        Kind::Method => SymbolKind::METHOD,
    }
}

/// One outline entry in the protocol's shape.
// The protocol's type still has a deprecated field that must be given.
#[allow(deprecated)]
fn document_symbol(text: &str, symbol: &Symbol) -> DocumentSymbol {
    DocumentSymbol {
        name: symbol.name.clone(),
        detail: None,
        kind: symbol_kind(symbol.kind),
        tags: None,
        deprecated: None,
        range: range(text, symbol.span),
        selection_range: range(text, symbol.name_span),
        children: Some(
            symbol
                .children
                .iter()
                .map(|s| document_symbol(text, s))
                .collect(),
        ),
    }
}
