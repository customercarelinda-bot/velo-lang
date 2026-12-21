//! Velo LSP 3.17，stdio 通道只承载 JSON-RPC 帧。
mod analysis;
mod diagnostics;
mod format;
mod intel;
mod text;
mod workspace;

use std::{
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tower::ServiceExt;
use tower_lsp::jsonrpc::Request;
use tower_lsp::{
    Client, LanguageServer, LspService, Server,
    jsonrpc::{Error, Result},
    lsp_types::*,
};
use velo_ast::Language;
use velo_lexer::{CONTEXTUAL_KEYWORDS, KEYWORDS};
use workspace::{Event, Workspace};

#[derive(Default)]
struct Settings {
    language: Language,
    formatter: Option<PathBuf>,
    debounce: Duration,
    hierarchical: bool,
    refresh_hints: bool,
}

struct Velo {
    client: Client,
    workspace: Workspace,
    settings: OnceLock<Settings>,
    refresh_generation: Arc<AtomicU64>,
}

impl Velo {
    fn settings(&self) -> &Settings {
        self.settings.get_or_init(Settings::default)
    }

    async fn update(&self, uri: Url, event: Event) {
        let settings = self.settings();
        let dependents = self
            .workspace
            .event(
                &self.client,
                settings.language,
                settings.debounce,
                uri,
                event,
            )
            .await;
        if dependents && settings.refresh_hints {
            // A workspace refresh is global. Coalesce rapid edits and watcher
            // events and never block document synchronization on a client reply.
            let delay = settings.debounce;
            let generation = self.refresh_generation.clone();
            let id = generation.fetch_add(1, Ordering::Relaxed) + 1;
            let client = self.client.clone();
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                if generation.load(Ordering::Relaxed) == id {
                    let _ = client.inlay_hint_refresh().await;
                }
            });
        }
    }

    // Some queries read include directories or compute layouts. Run them off
    // the async executor and check the document revision again before replying.
    async fn query<T: Send + 'static>(
        &self,
        params: TextDocumentPositionParams,
        completion: bool,
        operation: impl FnOnce(&analysis::Snapshot, usize) -> T + Send + 'static,
    ) -> Result<T> {
        let view = self.workspace.view(&params.text_document.uri).await?;
        let source = view.source();
        let repair = if completion {
            text::Lines::new(source)
                .byte(source, params.position)
                .filter(|&byte| analysis::member_edit(source, byte).is_some())
        } else {
            None
        };
        let snapshot = view.analyze(repair).await?;
        self.workspace.current(&view).await?;
        let at = snapshot
            .file()
            .byte(params.position)
            .ok_or_else(|| Error::invalid_params("Invalid UTF-16 position"))?;
        let answer = tokio::task::spawn_blocking(move || operation(&snapshot, at))
            .await
            .map_err(|_| Error::internal_error())?;
        self.workspace.current(&view).await?;
        Ok(answer)
    }
}

fn keyword_completions() -> Vec<CompletionItem> {
    let mut items = Vec::with_capacity(KEYWORDS.len() + CONTEXTUAL_KEYWORDS.len());
    for (words, detail) in [
        (KEYWORDS, "保留关键字"),
        (CONTEXTUAL_KEYWORDS, "上下文关键字"),
    ] {
        items.extend(words.iter().map(|&word| CompletionItem {
            label: word.into(),
            kind: Some(CompletionItemKind::KEYWORD),
            detail: Some(detail.into()),
            ..Default::default()
        }));
    }
    items
}

// 对未声明层次大纲能力的客户端返回等价的扁平符号列表。
#[allow(deprecated)]
fn flatten(
    uri: &Url,
    nodes: Vec<DocumentSymbol>,
    parent: Option<&str>,
    result: &mut Vec<SymbolInformation>,
) {
    for node in nodes {
        result.push(SymbolInformation {
            name: node.name.clone(),
            kind: node.kind,
            tags: node.tags,
            deprecated: None,
            location: Location::new(uri.clone(), node.selection_range),
            container_name: parent.map(str::to_owned),
        });
        if let Some(children) = node.children {
            flatten(uri, children, Some(&node.name), result);
        }
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for Velo {
    async fn initialize(&self, params: InitializeParams) -> Result<InitializeResult> {
        let english = params
            .locale
            .as_deref()
            .and_then(|s| s.split(['-', '_']).next())
            .is_some_and(|lang| lang.eq_ignore_ascii_case("en"));
        let options = params.initialization_options.unwrap_or_default();
        let _ = self.settings.set(Settings {
            language: if english {
                Language::English
            } else {
                Language::Chinese
            },
            formatter: options["formatterPath"]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
            debounce: Duration::from_millis(
                options["debounceMs"].as_u64().unwrap_or(150).min(5000),
            ),
            refresh_hints: params
                .capabilities
                .workspace
                .and_then(|w| w.inlay_hint)
                .and_then(|h| h.refresh_support)
                .unwrap_or(false),
            hierarchical: params
                .capabilities
                .text_document
                .and_then(|t| t.document_symbol)
                .and_then(|d| d.hierarchical_document_symbol_support)
                .unwrap_or(false),
        });
        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                position_encoding: Some(PositionEncodingKind::UTF16),
                text_document_sync: Some(
                    TextDocumentSyncOptions {
                        open_close: Some(true),
                        change: Some(TextDocumentSyncKind::INCREMENTAL),
                        save: Some(TextDocumentSyncSaveOptions::Supported(true)),
                        ..Default::default()
                    }
                    .into(),
                ),
                completion_provider: Some(CompletionOptions {
                    trigger_characters: Some(vec![
                        ".".into(),
                        "@".into(),
                        "\"".into(),
                        "<".into(),
                        "/".into(),
                        "\\".into(),
                    ]),
                    ..Default::default()
                }),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
                definition_provider: Some(OneOf::Left(true)),
                declaration_provider: Some(DeclarationCapability::Simple(true)),
                implementation_provider: Some(ImplementationProviderCapability::Simple(true)),
                inlay_hint_provider: Some(OneOf::Left(true)),
                document_symbol_provider: Some(OneOf::Left(true)),
                document_formatting_provider: Some(OneOf::Left(true)),
                ..Default::default()
            },
            server_info: Some(ServerInfo {
                name: env!("CARGO_PKG_NAME").into(),
                version: Some(env!("CARGO_PKG_VERSION").into()),
            }),
        })
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let doc = params.text_document;
        self.update(doc.uri, Event::Open(doc.version, doc.text))
            .await;
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let doc = params.text_document;
        self.update(doc.uri, Event::Change(doc.version, params.content_changes))
            .await;
    }

    async fn did_save(&self, params: DidSaveTextDocumentParams) {
        self.update(params.text_document.uri, Event::Save).await;
    }

    async fn did_change_watched_files(&self, params: DidChangeWatchedFilesParams) {
        let changed: std::collections::BTreeSet<_> = params
            .changes
            .into_iter()
            .map(|event| event.uri)
            .filter(|uri| {
                uri.path().ends_with(".vl")
                    || uri.path().ends_with(".vlh")
                    || uri.path().ends_with("/velo.toml")
            })
            .collect();
        for uri in changed {
            self.update(uri, Event::Save).await;
        }
    }

    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        self.update(params.text_document.uri, Event::Close).await;
    }

    async fn completion(&self, params: CompletionParams) -> Result<Option<CompletionResponse>> {
        let items = self
            .query(params.text_document_position, true, intel::completion)
            .await?;
        Ok(Some(CompletionResponse::Array(items)))
    }

    async fn hover(&self, params: HoverParams) -> Result<Option<Hover>> {
        self.query(params.text_document_position_params, false, intel::hover)
            .await
    }

    async fn goto_definition(
        &self,
        params: GotoDefinitionParams,
    ) -> Result<Option<GotoDefinitionResponse>> {
        let target = self
            .query(
                params.text_document_position_params,
                false,
                intel::definition,
            )
            .await?;
        Ok(target.map(GotoDefinitionResponse::Scalar))
    }

    async fn goto_declaration(
        &self,
        params: request::GotoDeclarationParams,
    ) -> Result<Option<request::GotoDeclarationResponse>> {
        let target = self
            .query(
                params.text_document_position_params,
                false,
                intel::declaration,
            )
            .await?;
        Ok(target.map(GotoDefinitionResponse::Scalar))
    }

    async fn goto_implementation(
        &self,
        params: request::GotoImplementationParams,
    ) -> Result<Option<request::GotoImplementationResponse>> {
        let target = self
            .query(
                params.text_document_position_params,
                false,
                intel::implementation,
            )
            .await?;
        Ok(target.map(GotoDefinitionResponse::Scalar))
    }

    async fn inlay_hint(&self, params: InlayHintParams) -> Result<Option<Vec<InlayHint>>> {
        if params.range.start > params.range.end {
            return Err(Error::invalid_params("Reversed inlay hint range"));
        }
        let view = self.workspace.view(&params.text_document.uri).await?;
        let snapshot = view.analyze(None).await?;
        let hints =
            tokio::task::spawn_blocking(move || intel::inlay_hints(&snapshot, params.range))
                .await
                .map_err(|_| Error::internal_error())?;
        self.workspace.current(&view).await?;
        Ok(Some(hints))
    }

    async fn document_symbol(
        &self,
        params: DocumentSymbolParams,
    ) -> Result<Option<DocumentSymbolResponse>> {
        let uri = params.text_document.uri;
        let view = self.workspace.view(&uri).await?;
        let s = view.analyze(None).await?;
        self.workspace.current(&view).await?;
        let nodes = intel::symbols(&s);
        Ok(Some(if self.settings().hierarchical {
            DocumentSymbolResponse::Nested(nodes)
        } else {
            let mut flat = vec![];
            flatten(&uri, nodes, None, &mut flat);
            DocumentSymbolResponse::Flat(flat)
        }))
    }

    async fn formatting(&self, params: DocumentFormattingParams) -> Result<Option<Vec<TextEdit>>> {
        let view = self.workspace.view(&params.text_document.uri).await?;
        let opts = self.settings();
        let edits = format::edits(
            view.source(),
            opts.formatter.as_deref(),
            opts.language,
            params.text_document.uri.path().ends_with(".vlh"),
        )
        .await?;
        self.workspace.current(&view).await?;
        Ok(Some(edits))
    }

    async fn shutdown(&self) -> Result<()> {
        self.refresh_generation.fetch_add(1, Ordering::Relaxed);
        self.workspace.stop().await;
        Ok(())
    }
}

#[tokio::main]
async fn main() {
    let (service, socket) = LspService::new(|client| Velo {
        client,
        workspace: Workspace::default(),
        settings: OnceLock::new(),
        refresh_generation: Arc::default(),
    });
    // 部分客户端对无参生命周期消息显式发送 null，而 tower-lsp 默认只接受省略 params。
    let service = service.map_request(|request: Request| {
        if matches!(request.method(), "shutdown" | "exit")
            && request.params().is_some_and(serde_json::Value::is_null)
        {
            let (method, id, _) = request.into_parts();
            let builder = Request::build(method);
            return match id {
                Some(id) => builder.id(id).finish(),
                None => builder.finish(),
            };
        }
        request
    });
    Server::new(tokio::io::stdin(), tokio::io::stdout(), socket)
        .serve(service)
        .await;
}
