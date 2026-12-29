//! The message loop: receive, update documents, publish diagnostics.

use crate::analyze::diagnostics_for;
use crate::documents::{Documents, Update};
use crate::requests::{self, Outlines};
use crate::uri;
use lsp_server::{Connection, Message, Notification};
use lsp_types::notification::{Notification as _, PublishDiagnostics};
use lsp_types::{Diagnostic, PublishDiagnosticsParams, Uri};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::error::Error;
use std::path::PathBuf;

/// A failure of the server itself.
type ServerResult<T> = Result<T, Box<dyn Error>>;

/// Serves `connection` until the client asks to shut down or hangs up.
pub(crate) fn run(connection: &Connection, folders: &[PathBuf]) -> ServerResult<()> {
    let mut documents = Documents::default();
    let mut outlines = Outlines::new();
    let mut imported = Imported::default();

    while let Ok(first) = connection.receiver.recv() {
        // Edits that queued up while the last analysis ran collapse into one
        // analysis per document, on its newest text: typing faster than the
        // checker must not build an ever-growing backlog.
        let mut pending = Pending::default();
        let mut next = Some(first);
        while let Some(message) = next.take().or_else(|| connection.receiver.try_recv().ok()) {
            match message {
                Message::Request(request) => {
                    if connection.handle_shutdown(&request)? {
                        return Ok(());
                    }
                    let answer = requests::answer(&documents, folders, &mut outlines, &request);
                    connection.sender.send(Message::Response(answer))?;
                }
                Message::Notification(notification) => {
                    if let Some(update) = documents.apply(notification) {
                        pending.record(update);
                    }
                }
                Message::Response(_) => {}
            }
        }
        // Any change may be to a module another open document imports.
        // shortcut: every open document is checked again; follow the import
        // graph if that is ever felt.
        let is_stale =
            pending.refresh || !pending.analyze.is_empty() || !pending.cleared.is_empty();
        for uri in pending.cleared {
            outlines.remove(uri.as_str());
            let none = BTreeMap::new();
            imported.replace(connection, &documents, uri.as_str(), none)?;
            publish(connection, uri, Vec::new())?;
        }
        if is_stale {
            for key in documents.keys() {
                if !pending.analyze.contains(key) {
                    pending.analyze.push(key.clone());
                }
            }
        }
        for key in pending.analyze {
            publish_analysis(connection, &documents, &key, &mut outlines, &mut imported)?;
        }
    }
    Ok(())
}

/// The work one batch of messages asks for.
#[derive(Debug, Default)]
struct Pending {
    /// Documents to analyze.
    analyze: Vec<String>,
    /// Closed documents, whose diagnostics go away.
    cleared: Vec<Uri>,
    /// Whether every open document has to be checked again.
    refresh: bool,
}

impl Pending {
    /// Merges `update` in: a document is analyzed once however often it
    /// changed, and a closed one is not analyzed at all.
    fn record(&mut self, update: Update) {
        match update {
            Update::Analyze(key) => {
                if !self.analyze.contains(&key) {
                    self.analyze.push(key);
                }
            }
            Update::Clear(uri) => {
                self.analyze.retain(|key| key != uri.as_str());
                self.cleared.push(uri);
            }
            Update::Refresh => self.refresh = true,
        }
    }
}

/// The imported files each open document has put diagnostics on, so that
/// they are taken away once it no longer finds them.
#[derive(Default)]
struct Imported {
    /// Those files, by document key.
    by_document: HashMap<String, BTreeSet<PathBuf>>,
}

impl Imported {
    /// Publishes what `key` found in imports and clears what it found before.
    /// A file that is open reports its own diagnostics and is left alone.
    fn replace(
        &mut self,
        connection: &Connection,
        documents: &Documents,
        key: &str,
        found: BTreeMap<PathBuf, Vec<Diagnostic>>,
    ) -> ServerResult<()> {
        let now: BTreeSet<PathBuf> = found.keys().cloned().collect();
        let before = self
            .by_document
            .insert(key.to_string(), now.clone())
            .unwrap_or_default();
        let gone = before
            .difference(&now)
            .filter(|path| !self.by_document.values().any(|set| set.contains(*path)))
            .map(|path| (path.clone(), Vec::new()));
        for (path, diagnostics) in gone.collect::<Vec<_>>().into_iter().chain(found) {
            if documents.holds(&path) {
                continue;
            }
            if let Some(uri) = uri::from_path(&path) {
                publish(connection, uri, diagnostics)?;
            }
        }
        Ok(())
    }
}

/// Checks one document and publishes the result.
fn publish_analysis(
    connection: &Connection,
    documents: &Documents,
    key: &str,
    outlines: &mut Outlines,
    imported: &mut Imported,
) -> ServerResult<()> {
    let Some(document) = documents.get(key) else {
        return Ok(());
    };
    let Some(path) = uri::to_path(&document.uri) else {
        return Ok(());
    };
    requests::remember_outline(outlines, key, &document.text);
    let analysis = diagnostics_for(&path, &document.text, &documents.buffers());
    publish(connection, document.uri.clone(), analysis.own)?;
    imported.replace(connection, documents, key, analysis.imported)
}

/// Sends a document's diagnostics.
fn publish(connection: &Connection, uri: Uri, diagnostics: Vec<Diagnostic>) -> ServerResult<()> {
    let params = PublishDiagnosticsParams {
        uri,
        diagnostics,
        version: None,
    };
    connection
        .sender
        .send(Message::Notification(Notification::new(
            PublishDiagnostics::METHOD.to_string(),
            params,
        )))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_server::Request;
    use lsp_types::notification::{
        DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument,
    };
    use serde_json::json;
    use std::time::Duration;

    /// A `file://` URI of a buffer that is not on disk, inside a directory
    /// that is (the temp dir), so the Project root resolves.
    fn buffer_uri() -> String {
        let dir = std::env::temp_dir().join("obk-lsp-server-test-does-not-exist.obk");
        let path = dir.to_string_lossy().replace('\\', "/");
        format!(
            "file://{}{path}",
            if path.starts_with('/') { "" } else { "/" }
        )
    }

    /// A client talking to a server running on its own thread.
    struct Client {
        connection: Connection,
        server: Option<std::thread::JoinHandle<Result<(), String>>>,
    }

    impl Client {
        fn start() -> Self {
            let (server_side, connection) = Connection::memory();
            let server = std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn(move || run(&server_side, &[]).map_err(|e| e.to_string()))
                .unwrap();
            Client {
                connection,
                server: Some(server),
            }
        }

        fn notify(&self, method: &str, params: serde_json::Value) {
            self.connection
                .sender
                .send(Message::Notification(Notification::new(
                    method.to_string(),
                    params,
                )))
                .unwrap();
        }

        fn open(&self, text: &str) {
            self.notify(
                DidOpenTextDocument::METHOD,
                json!({"textDocument": {"uri": buffer_uri(), "languageId": "obfusku", "version": 1, "text": text}}),
            );
        }

        fn next_diagnostics(&self) -> PublishDiagnosticsParams {
            let message = self
                .connection
                .receiver
                .recv_timeout(Duration::from_secs(20))
                .expect("the server should have published");
            let Message::Notification(n) = message else {
                panic!("expected a notification, got {message:?}");
            };
            assert_eq!(n.method, PublishDiagnostics::METHOD);
            serde_json::from_value(n.params).unwrap()
        }

        fn shutdown(mut self) {
            self.connection
                .sender
                .send(Message::Request(Request::new(
                    1.into(),
                    "shutdown".into(),
                    json!(null),
                )))
                .unwrap();
            self.notify("exit", json!(null));
            self.server.take().unwrap().join().unwrap().unwrap();
        }
    }

    #[test]
    fn opening_a_clean_document_publishes_no_diagnostics() {
        let client = Client::start();
        client.open("x ≔ 1\n❧\n");
        let published = client.next_diagnostics();
        assert_eq!(published.uri.as_str(), buffer_uri());
        assert_eq!(published.diagnostics, [] as [lsp_types::Diagnostic; 0]);
        client.shutdown();
    }

    #[test]
    fn a_broken_edit_publishes_an_error_and_a_fix_clears_it() {
        let client = Client::start();
        client.open("x ≔ 1\n❧\n");
        client.next_diagnostics();

        client.notify(
            DidChangeTextDocument::METHOD,
            json!({"textDocument": {"uri": buffer_uri(), "version": 2},
                   "contentChanges": [{"text": "x ≔ 1 ✚ \"a\"\n❧\n"}]}),
        );
        assert_eq!(client.next_diagnostics().diagnostics.len(), 1);

        client.notify(
            DidChangeTextDocument::METHOD,
            json!({"textDocument": {"uri": buffer_uri(), "version": 3},
                   "contentChanges": [{"text": "x ≔ 1\n❧\n"}]}),
        );
        assert_eq!(
            client.next_diagnostics().diagnostics,
            [] as [lsp_types::Diagnostic; 0]
        );
        client.shutdown();
    }

    #[test]
    fn closing_a_document_clears_its_diagnostics() {
        let client = Client::start();
        client.open("x ≔ 1 ✚ \"a\"\n❧\n");
        assert_eq!(client.next_diagnostics().diagnostics.len(), 1);
        client.notify(
            DidCloseTextDocument::METHOD,
            json!({"textDocument": {"uri": buffer_uri()}}),
        );
        let cleared = client.next_diagnostics();
        assert_eq!(cleared.uri.as_str(), buffer_uri());
        assert_eq!(cleared.diagnostics, [] as [lsp_types::Diagnostic; 0]);
        client.shutdown();
    }

    #[test]
    fn a_document_with_no_file_path_is_not_analyzed() {
        let client = Client::start();
        client.notify(
            DidOpenTextDocument::METHOD,
            json!({"textDocument": {"uri": "untitled:Untitled-1", "languageId": "obfusku",
                                    "version": 1, "text": "x ≔ 1 ✚ \"a\""}}),
        );
        client.open("x ≔ 1\n❧\n");
        // The untitled buffer publishes nothing, so the first message is ours.
        assert_eq!(client.next_diagnostics().uri.as_str(), buffer_uri());
        client.shutdown();
    }

    /// Sends a request and returns the reply, skipping notifications.
    fn ask(client: &Client, method: &str, params: serde_json::Value) -> lsp_server::Response {
        client
            .connection
            .sender
            .send(Message::Request(Request::new(
                7.into(),
                method.to_string(),
                params,
            )))
            .unwrap();
        loop {
            let message = client
                .connection
                .receiver
                .recv_timeout(Duration::from_secs(30));
            if let Message::Response(response) = message.unwrap() {
                return response;
            }
        }
    }

    #[test]
    fn requests_are_answered_and_unknown_ones_refused() {
        let client = Client::start();
        client.open("λf(n: ⟁): ⟁ → n\ny ≔ f( 1 )\n❧\n");
        let doc = json!({"uri": buffer_uri()});
        let at = json!({"textDocument": doc, "position": {"line": 1, "character": 4}});

        let reply = serde_json::to_value(ask(&client, "textDocument/hover", at.clone())).unwrap();
        assert!(reply.to_string().contains("f : Int → Int"), "{reply}");
        let reply = serde_json::to_value(ask(&client, "textDocument/definition", at)).unwrap();
        assert_eq!(
            reply["result"]["range"]["start"],
            json!({"line": 0, "character": 1})
        );
        let params = json!({"textDocument": doc, "options": {"tabSize": 2, "insertSpaces": true}});
        let reply = serde_json::to_value(ask(&client, "textDocument/formatting", params)).unwrap();
        assert!(
            reply["result"][0]["newText"]
                .as_str()
                .unwrap()
                .contains("f(1)"),
            "{reply}"
        );

        // The outline outlives a half-typed line.
        client.notify(
            DidChangeTextDocument::METHOD,
            json!({"textDocument": {"uri": buffer_uri(), "version": 2},
                   "contentChanges": [{"text": "λf(n: ⟁): ⟁ → n\ny ≔\n❧\n"}]}),
        );
        let reply = ask(
            &client,
            "textDocument/documentSymbol",
            json!({"textDocument": doc}),
        );
        let reply = serde_json::to_value(reply).unwrap();
        assert_eq!(reply["result"].as_array().map(Vec::len), Some(2), "{reply}");

        let reply =
            serde_json::to_value(ask(&client, "textDocument/codeAction", json!({}))).unwrap();
        assert_eq!(reply["error"]["code"], json!(-32601));
        client.shutdown();
    }

    #[test]
    fn an_imported_modules_error_is_published_on_its_own_file() {
        let dir = std::env::temp_dir().join(format!("obk-lsp-imports-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.obk"), "one ≔⟳ 1 ✚ \"a\"\n❧\n").unwrap();
        let main = crate::uri::from_path(&dir.join("main.obk")).unwrap();

        let client = Client::start();
        client.notify(
            DidOpenTextDocument::METHOD,
            json!({"textDocument": {"uri": main.as_str(), "languageId": "obfusku",
                                    "version": 1, "text": "⟲ lib\n❧\n"}}),
        );
        assert_eq!(client.next_diagnostics().uri.as_str(), main.as_str());
        let imported = client.next_diagnostics();
        assert!(imported.uri.as_str().ends_with("lib.obk"));
        assert_eq!(imported.diagnostics[0].range.start.line, 0);

        client.notify(
            DidChangeTextDocument::METHOD,
            json!({"textDocument": {"uri": main.as_str(), "version": 2},
                   "contentChanges": [{"text": "❧\n"}]}),
        );
        client.next_diagnostics();
        let cleared = client.next_diagnostics();
        assert!(cleared.uri.as_str().ends_with("lib.obk") && cleared.diagnostics.is_empty());
        client.shutdown();
    }

    #[test]
    fn navigation_and_decoration_requests_are_answered() {
        let client = Client::start();
        client.open("λf(n: ⟁): ⟁ → n\ny ≔ f(1)\n❧\n");
        let doc = json!({"uri": buffer_uri()});
        let start = json!({"line": 0, "character": 0});
        let whole = json!({"start": start, "end": {"line": 9, "character": 0}});
        let name = json!({"line": 0, "character": 1});
        let call = |method: &str, params| {
            let reply = serde_json::to_value(ask(&client, method, params)).unwrap();
            assert!(reply.get("error").is_none(), "{method}: {reply}");
            reply["result"].clone()
        };

        let found = call(
            "textDocument/references",
            json!({"textDocument": doc, "position": name,
                   "context": {"includeDeclaration": true}}),
        );
        assert_eq!(found.as_array().map(Vec::len), Some(2), "{found}");
        let edit = call(
            "textDocument/rename",
            json!({"textDocument": doc, "position": name, "newName": "g"}),
        );
        assert_eq!(
            edit["changes"][buffer_uri()].as_array().map(Vec::len),
            Some(2)
        );
        let hints = call(
            "textDocument/inlayHint",
            json!({"textDocument": doc, "range": whole}),
        );
        assert_eq!(hints[0]["label"], json!(": Int"));
        let tokens = call(
            "textDocument/semanticTokens/full",
            json!({"textDocument": doc}),
        );
        // `f`: line 0, column 1, one unit long, a function being declared.
        assert_eq!(
            tokens["data"].as_array().unwrap()[..5],
            [0, 1, 1, 2, 1].map(|n| json!(n))
        );
        let items = call(
            "textDocument/completion",
            json!({"textDocument": doc, "position": name}),
        );
        assert!(
            items
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["filterText"] == "lambda")
        );
        call("textDocument/foldingRange", json!({"textDocument": doc}));
        call("workspace/symbol", json!({"query": "f"}));
        client.shutdown();
    }

    #[test]
    fn an_unsaved_module_is_what_its_importers_are_checked_against() {
        let dir = std::env::temp_dir().join(format!("obk-lsp-unsaved-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.obk"), "one ≔⟳ 1\n❧\n").unwrap();
        let uri = |name: &str| crate::uri::from_path(&dir.join(name)).unwrap();
        let open = |client: &Client, name: &str, text: &str| {
            client.notify(
                DidOpenTextDocument::METHOD,
                json!({"textDocument": {"uri": uri(name).as_str(), "languageId": "obfusku",
                                        "version": 1, "text": text}}),
            );
        };

        let client = Client::start();
        open(&client, "main.obk", "⟲ lib\nr ≔ two\n❧\n");
        assert_eq!(client.next_diagnostics().diagnostics.len(), 1);
        // `two` exists only in the editor.
        open(&client, "lib.obk", "one ≔⟳ 1\ntwo ≔⟳ 2\n❧\n");
        loop {
            let published = client.next_diagnostics();
            if published.uri.as_str().ends_with("main.obk") {
                assert!(published.diagnostics.is_empty(), "{published:?}");
                break;
            }
        }
        client.shutdown();
    }

    #[test]
    fn pending_analyzes_a_document_once_and_drops_closed_ones() {
        let uri: Uri = buffer_uri().parse().unwrap();
        let mut pending = Pending::default();
        pending.record(Update::Analyze(buffer_uri()));
        pending.record(Update::Analyze(buffer_uri()));
        assert_eq!(pending.analyze, [buffer_uri()]);
        pending.record(Update::Clear(uri));
        assert_eq!(pending.analyze, [] as [std::string::String; 0]);
        assert_eq!(pending.cleared.len(), 1);
    }
}
