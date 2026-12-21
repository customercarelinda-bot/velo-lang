//! 文档事件只更新内存快照，把解析和语义分析放到阻塞线程池。
//! 每个文档版本共享一个惰性分析结果，编辑、关闭或依赖变化均使旧结果失效。
use crate::{
    analysis::{Inputs, Snapshot, source_path},
    diagnostics, text,
};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{
    sync::{Mutex, OnceCell},
    task::JoinHandle,
};
use tower_lsp::{
    Client,
    jsonrpc::{Error, Result},
    lsp_types::*,
};
use velo_ast::Language;

type Revision = Arc<OnceCell<Arc<Snapshot>>>;

struct Document {
    version: i32,
    text: Arc<String>,
    revision: Revision,
    job: Option<JoinHandle<()>>,
}

impl Drop for Document {
    fn drop(&mut self) {
        if let Some(task) = self.job.take() {
            task.abort();
        }
    }
}

#[derive(Clone)]
pub struct Workspace {
    docs: Arc<Mutex<HashMap<Url, Document>>>,
    db: velo_db::VeloDb,
}

impl Default for Workspace {
    fn default() -> Self {
        Self {
            docs: Default::default(),
            db: velo_db::VeloDb::editor(),
        }
    }
}

pub struct View {
    inputs: Inputs,
    revision: Revision,
}

impl View {
    pub fn source(&self) -> &str {
        &self.inputs.open[&self.inputs.uri]
    }

    pub async fn analyze(&self, completion: Option<usize>) -> Result<Arc<Snapshot>> {
        let build = || async {
            let inputs = self.inputs.clone();
            tokio::task::spawn_blocking(move || Arc::new(inputs.build(completion)))
                .await
                .map_err(|_| Error::internal_error())
        };
        if completion.is_some() {
            // 容错补全使用独立的临时树，不会吞掉编辑器应当显示的语法错误。
            build().await
        } else {
            self.revision.get_or_try_init(build).await.cloned()
        }
    }
}

pub enum Event {
    Open(i32, String),
    Change(i32, Vec<TextDocumentContentChangeEvent>),
    Save,
    Close,
}

impl Workspace {
    pub async fn view(&self, uri: &Url) -> Result<View> {
        let docs = self.docs.lock().await;
        let revision = docs
            .get(uri)
            .ok_or_else(|| Error::invalid_params("Document is not open"))?
            .revision
            .clone();
        let inputs = Inputs {
            uri: uri.clone(),
            open: docs
                .iter()
                .map(|(uri, d)| (uri.clone(), d.text.clone()))
                .collect(),
            cache: self.db.clone(),
        };
        Ok(View { inputs, revision })
    }

    pub async fn current(&self, view: &View) -> Result<()> {
        if self
            .docs
            .lock()
            .await
            .get(&view.inputs.uri)
            .is_some_and(|d| Arc::ptr_eq(&d.revision, &view.revision))
        {
            Ok(())
        } else {
            Err(Error::content_modified())
        }
    }

    /// Report whether another open document was invalidated. The editor already
    /// refreshes hints in the document being edited, but not in its importers.
    pub async fn event(
        &self,
        client: &Client,
        language: Language,
        debounce: Duration,
        uri: Url,
        event: Event,
    ) -> bool {
        let mut docs = self.docs.lock().await;
        let header_list_changed =
            matches!(event, Event::Open(..) | Event::Close) && uri.path().ends_with(".vlh");
        let delay = if matches!(event, Event::Change(..)) {
            debounce
        } else {
            Duration::ZERO
        };
        match event {
            Event::Open(version, text) => {
                docs.insert(
                    uri.clone(),
                    Document {
                        version,
                        text: Arc::new(text),
                        revision: Revision::default(),
                        job: None,
                    },
                );
            }
            Event::Change(version, edits) => {
                let Some(doc) = docs.get_mut(&uri) else {
                    return false;
                };
                if version <= doc.version {
                    return false;
                }
                let Some(new_text) = text::apply(&doc.text, edits) else {
                    drop(docs);
                    client
                        .log_message(
                            MessageType::WARNING,
                            format!("Ignored invalid UTF-16 edit in {uri}"),
                        )
                        .await;
                    return false;
                };
                doc.version = version;
                doc.text = Arc::new(new_text);
            }
            Event::Close => {
                docs.remove(&uri);
                self.db.forget(&source_path(&uri));
                client.publish_diagnostics(uri.clone(), vec![], None).await;
            }
            Event::Save => {}
        }
        let mut dependents = false;
        for (key, doc) in docs.iter_mut() {
            if *key != uri
                && doc.revision.get().is_some_and(|s| {
                    !s.depends_on(&uri) && !(header_list_changed && s.offers_header(&uri))
                })
            {
                continue;
            }
            dependents |= *key != uri;
            if let Some(job) = doc.job.take() {
                job.abort();
            }
            doc.revision = Revision::default();
            let revision = doc.revision.clone();
            let key = key.clone();
            let workspace = self.clone();
            let client = client.clone();
            doc.job = Some(tokio::spawn(async move {
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                let Ok(view) = workspace.view(&key).await else {
                    return;
                };
                if !Arc::ptr_eq(&revision, &view.revision) {
                    return;
                }
                let Ok(snapshot) = view.analyze(None).await else {
                    return;
                };
                let errors = diagnostics::collect(&snapshot, language);
                // 同一把锁串行化最终版本检查及通知入队，关闭后绝不重发旧诊断。
                let docs = workspace.docs.lock().await;
                if let Some(doc) = docs
                    .get(&key)
                    .filter(|d| Arc::ptr_eq(&d.revision, &revision))
                {
                    client
                        .publish_diagnostics(key, errors, Some(doc.version))
                        .await;
                }
            }));
        }
        dependents
    }

    pub async fn stop(&self) {
        self.docs.lock().await.clear();
    }
}
