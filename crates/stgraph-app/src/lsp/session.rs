use std::{num::NonZeroUsize, path::Path, time::Duration};

use lsp_server::{Message, Notification, Request, Response};
use lsp_types::{
    CallHierarchyItem, CallHierarchyOutgoingCall, Diagnostic, Position, PublishDiagnosticsParams,
    Range, WorkspaceFolder,
};
use serde::Deserialize;
use serde_json::{Value, json};
use stgraph_core::{
    facts::{SourceRange, Symbol},
    source::{SourceRevision, SourceSnapshot, Utf16Position},
};
use thiserror::Error;
use tokio::{process::Command, time::Instant};
use tokio_util::sync::CancellationToken;
use url::Url;

use super::{
    AdmissionError, AnalyzerGeneration, ChildExit, FrameLimits, ManagedChild, ProcessError,
    RequestBook, RequestOutcome, ShutdownPolicy,
};

#[derive(Clone, Debug)]
pub struct SessionPolicy {
    pub request_timeout: Duration,
    pub readiness_timeout: Duration,
    pub diagnostics_timeout: Duration,
    pub control_timeout: Duration,
    pub initial_poll_delay: Duration,
    pub max_poll_delay: Duration,
    pub frame_limits: FrameLimits,
    pub stderr_bytes: NonZeroUsize,
    pub shutdown: ShutdownPolicy,
}

impl Default for SessionPolicy {
    fn default() -> Self {
        Self {
            request_timeout: Duration::from_secs(300),
            readiness_timeout: Duration::from_secs(5),
            diagnostics_timeout: Duration::from_secs(1),
            control_timeout: Duration::from_secs(2),
            initial_poll_delay: Duration::from_millis(50),
            max_poll_delay: Duration::from_millis(800),
            frame_limits: FrameLimits::default(),
            stderr_bytes: NonZeroUsize::new(64 * 1024).unwrap(),
            shutdown: ShutdownPolicy::default(),
        }
    }
}

#[derive(Debug, Error)]
pub enum SessionError {
    #[error(transparent)]
    Process(#[from] ProcessError),
    #[error(transparent)]
    Admission(#[from] AdmissionError),
    #[error("invalid LSP payload: {0}")]
    Json(#[from] serde_json::Error),
    #[error("indexing cancelled")]
    Cancelled,
    #[error("indexing cancelled; LSP cancellation failed: {0}")]
    CancellationCleanup(String),
    #[error("LSP {method} timed out")]
    RequestTimeout { method: String },
    #[error("LSP {method}: {code}: {message}")]
    Response {
        method: String,
        code: i32,
        message: String,
    },
    #[error("LSP document symbols did not stabilize for {uri}: {reason}")]
    NotReady { uri: String, reason: String },
    #[error("LSP diagnostics were not published for {0}")]
    DiagnosticsMissing(String),
    #[error("LSP document does not belong to this analyzer generation")]
    StaleDocument,
    #[error("the analyzer already owns an open document")]
    DocumentAlreadyOpen,
    #[error("LSP document version space exhausted; restart the analyzer")]
    VersionExhausted,
    #[error("path cannot be represented as a file URI: {0}")]
    FileUri(String),
    #[error("{operation}; analyzer shutdown failed: {cleanup}")]
    StartupCleanup {
        operation: Box<SessionError>,
        cleanup: String,
    },
}

impl SessionError {
    pub fn is_cancelled(&self) -> bool {
        match self {
            Self::Cancelled | Self::CancellationCleanup(_) => true,
            Self::StartupCleanup { operation, .. } => operation.is_cancelled(),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentTicket {
    uri: String,
    generation: AnalyzerGeneration,
    version: i32,
    source_revision: SourceRevision,
}

impl DocumentTicket {
    pub fn uri(&self) -> &str {
        &self.uri
    }

    pub fn generation(&self) -> AnalyzerGeneration {
        self.generation
    }

    pub fn version(&self) -> i32 {
        self.version
    }

    pub fn source_revision(&self) -> SourceRevision {
        self.source_revision
    }
}

#[derive(Debug)]
pub struct SymbolSnapshot {
    document: DocumentTicket,
    symbols: Vec<Symbol>,
}

impl SymbolSnapshot {
    pub fn document(&self) -> &DocumentTicket {
        &self.document
    }

    pub fn symbols(&self) -> &[Symbol] {
        &self.symbols
    }
}

#[derive(Clone, Debug)]
pub struct PublishedDiagnostics {
    document: DocumentTicket,
    version: Option<i32>,
    items: Vec<Diagnostic>,
}

impl PublishedDiagnostics {
    pub fn document(&self) -> &DocumentTicket {
        &self.document
    }

    pub fn version(&self) -> Option<i32> {
        self.version
    }

    pub fn items(&self) -> &[Diagnostic] {
        &self.items
    }

    pub fn into_items(self) -> Vec<Diagnostic> {
        self.items
    }
}

struct OpenDocument {
    ticket: DocumentTicket,
    diagnostics: Option<PublishedDiagnostics>,
}

pub struct LspSession {
    child: ManagedChild,
    book: RequestBook<()>,
    generation: AnalyzerGeneration,
    policy: SessionPolicy,
    folders: Vec<WorkspaceFolder>,
    open: Option<OpenDocument>,
    next_version: i32,
    call_hierarchy: bool,
    pull_diagnostics: bool,
    usable: bool,
}

impl LspSession {
    pub async fn start(
        root: &Path,
        executable: &Path,
        arguments: &[String],
        generation: AnalyzerGeneration,
        policy: SessionPolicy,
        cancel: &CancellationToken,
    ) -> Result<Self, SessionError> {
        check_cancel(cancel)?;
        let root_uri = Url::from_directory_path(root)
            .map_err(|()| SessionError::FileUri(root.display().to_string()))?;
        let folders = vec![WorkspaceFolder {
            uri: root_uri
                .as_str()
                .parse()
                .map_err(|_| SessionError::FileUri(root.display().to_string()))?,
            name: "st-workspace".into(),
        }];
        let mut command = Command::new(executable);
        command.args(arguments).env("RUST_BACKTRACE", "1");
        let child = ManagedChild::spawn(
            command,
            policy.frame_limits,
            policy.stderr_bytes,
            folders.clone(),
        )
        .await?;
        let mut session = Self {
            child,
            book: RequestBook::new(
                generation,
                NonZeroUsize::new(1).unwrap(),
                NonZeroUsize::new(16).unwrap(),
            ),
            generation,
            policy,
            folders,
            open: None,
            next_version: 0,
            call_hierarchy: false,
            pull_diagnostics: false,
            usable: true,
        };
        let initialized = session.initialize(root_uri.as_str(), cancel).await;
        if let Err(error) = initialized {
            return match session.shutdown().await {
                Ok(_) => Err(error),
                Err(cleanup) => Err(SessionError::StartupCleanup {
                    operation: Box::new(error),
                    cleanup: cleanup.to_string(),
                }),
            };
        }
        Ok(session)
    }

    async fn initialize(
        &mut self,
        root_uri: &str,
        cancel: &CancellationToken,
    ) -> Result<(), SessionError> {
        let response = self
            .request(
                "initialize",
                json!({
                    "processId": std::process::id(),
                    "clientInfo": {"name":"st-graph-rag-mcp","version":env!("CARGO_PKG_VERSION")},
                    "rootUri":root_uri,
                    "workspaceFolders":self.folders,
                    "capabilities": {
                        "textDocument": {
                            "documentSymbol":{"dynamicRegistration":false},
                            "publishDiagnostics":{"relatedInformation":false,"versionSupport":true},
                            "diagnostic":{"dynamicRegistration":false,"relatedDocumentSupport":false},
                            "callHierarchy":{"dynamicRegistration":false},
                            "typeHierarchy":{"dynamicRegistration":false}
                        },
                        "workspace":{"workspaceFolders":true,"diagnostic":{"refreshSupport":true}}
                    }
                }),
                Instant::now() + self.policy.request_timeout,
                cancel,
            )
            .await?;
        let capabilities = response
            .get("capabilities")
            .ok_or_else(|| SessionError::Response {
                method: "initialize".into(),
                code: -32603,
                message: "result lacks capabilities".into(),
            })?;
        self.call_hierarchy = capabilities
            .get("callHierarchyProvider")
            .is_some_and(|value| value == &Value::Bool(true) || value.is_object());
        self.pull_diagnostics = capabilities
            .get("diagnosticProvider")
            .is_some_and(Value::is_object);
        self.notify("initialized", json!({})).await
    }

    pub fn process_id(&self) -> u32 {
        self.child.process_id()
    }

    pub fn is_usable(&self) -> bool {
        self.usable
    }

    pub fn supports_call_hierarchy(&self) -> bool {
        self.call_hierarchy
    }

    pub fn pending_count(&self) -> usize {
        self.book.pending_count()
    }

    pub async fn open_document(
        &mut self,
        path: &Path,
        source: &SourceSnapshot,
        cancel: &CancellationToken,
    ) -> Result<DocumentTicket, SessionError> {
        check_cancel(cancel)?;
        if self.open.is_some() {
            return Err(SessionError::DocumentAlreadyOpen);
        }
        self.next_version = self
            .next_version
            .checked_add(1)
            .ok_or(SessionError::VersionExhausted)?;
        let ticket = DocumentTicket {
            uri: file_uri(path)?,
            generation: self.generation,
            version: self.next_version,
            source_revision: source.revision(),
        };
        self.open = Some(OpenDocument {
            ticket: ticket.clone(),
            diagnostics: None,
        });
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument":{
                "uri":ticket.uri,"languageId":"st","version":ticket.version,"text":source.text()
            }}),
        )
        .await?;
        Ok(ticket)
    }

    pub async fn stable_symbols(
        &mut self,
        document: &DocumentTicket,
        cancel: &CancellationToken,
    ) -> Result<SymbolSnapshot, SessionError> {
        self.validate_document(document)?;
        let deadline = Instant::now() + self.policy.readiness_timeout;
        let mut delay = self.policy.initial_poll_delay;
        let mut previous: Option<Vec<Symbol>> = None;
        let mut reason = "no confirmed symbol snapshot".to_owned();
        while Instant::now() < deadline {
            let result = self
                .request(
                    "textDocument/documentSymbol",
                    json!({"textDocument":{"uri":document.uri}}),
                    deadline,
                    cancel,
                )
                .await;
            match result {
                Ok(value) => {
                    let symbols = decode_symbols(value)?;
                    if symbols.is_empty()
                        && self.pull_diagnostics
                        && self
                            .open
                            .as_ref()
                            .is_some_and(|open| open.diagnostics.is_none())
                    {
                        self.diagnostics_with_deadline(document, cancel, Some(deadline))
                            .await?;
                    }
                    let ready = !symbols.is_empty()
                        || self
                            .open
                            .as_ref()
                            .is_some_and(|open| open.diagnostics.is_some());
                    if ready && previous.as_ref() == Some(&symbols) {
                        return Ok(SymbolSnapshot {
                            document: document.clone(),
                            symbols,
                        });
                    }
                    previous = ready.then_some(symbols);
                }
                Err(error) if error.is_cancelled() || !self.usable => return Err(error),
                Err(error) => {
                    reason = error.to_string();
                    previous = None;
                }
            }
            let wake = (Instant::now() + delay).min(deadline);
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(SessionError::Cancelled),
                _ = tokio::time::sleep_until(wake) => {}
            }
            delay = delay.mul_f64(1.5).min(self.policy.max_poll_delay);
        }
        self.usable = false;
        Err(SessionError::NotReady {
            uri: document.uri.clone(),
            reason,
        })
    }

    pub async fn prepare_calls(
        &mut self,
        document: &DocumentTicket,
        position: Position,
        cancel: &CancellationToken,
    ) -> Result<Vec<CallHierarchyItem>, SessionError> {
        self.validate_document(document)?;
        if !self.call_hierarchy {
            check_cancel(cancel)?;
            return Ok(Vec::new());
        }
        self.call_request(
            "textDocument/prepareCallHierarchy",
            json!({"textDocument":{"uri":document.uri},"position":position}),
            cancel,
        )
        .await
    }

    pub async fn outgoing_calls(
        &mut self,
        document: &DocumentTicket,
        item: CallHierarchyItem,
        cancel: &CancellationToken,
    ) -> Result<Vec<CallHierarchyOutgoingCall>, SessionError> {
        self.validate_document(document)?;
        self.call_request("callHierarchy/outgoingCalls", json!({"item":item}), cancel)
            .await
    }

    async fn call_request<T: serde::de::DeserializeOwned>(
        &mut self,
        method: &str,
        params: Value,
        cancel: &CancellationToken,
    ) -> Result<Vec<T>, SessionError> {
        match self
            .request(
                method,
                params,
                Instant::now() + self.policy.request_timeout,
                cancel,
            )
            .await
        {
            Ok(Value::Null) => Ok(Vec::new()),
            Ok(value) => Ok(serde_json::from_value(value)?),
            Err(SessionError::Response { code: -32601, .. }) => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    pub async fn diagnostics(
        &mut self,
        document: &DocumentTicket,
        cancel: &CancellationToken,
    ) -> Result<PublishedDiagnostics, SessionError> {
        self.diagnostics_with_deadline(document, cancel, None).await
    }

    async fn diagnostics_with_deadline(
        &mut self,
        document: &DocumentTicket,
        cancel: &CancellationToken,
        enclosing_deadline: Option<Instant>,
    ) -> Result<PublishedDiagnostics, SessionError> {
        self.validate_document(document)?;
        let budget = if self.pull_diagnostics {
            self.policy.request_timeout
        } else {
            self.policy.diagnostics_timeout
        };
        let deadline = Instant::now() + budget;
        let deadline = enclosing_deadline.map_or(deadline, |enclosing| deadline.min(enclosing));
        if self.pull_diagnostics {
            let value = self
                .request(
                    "textDocument/diagnostic",
                    json!({"textDocument":{"uri":document.uri}}),
                    deadline,
                    cancel,
                )
                .await?;
            if value.get("kind").and_then(Value::as_str) != Some("full") {
                return Err(SessionError::Response {
                    method: "textDocument/diagnostic".into(),
                    code: -32603,
                    message: "expected a full diagnostic report without a previous result ID"
                        .into(),
                });
            }
            let items = value
                .get("items")
                .cloned()
                .ok_or_else(|| SessionError::Response {
                    method: "textDocument/diagnostic".into(),
                    code: -32603,
                    message: "full diagnostic report lacks items".into(),
                })?;
            let published = PublishedDiagnostics {
                document: document.clone(),
                version: None,
                items: serde_json::from_value(items)?,
            };
            check_cancel(cancel)?;
            self.validate_document(document)?;
            self.open
                .as_mut()
                .expect("validated open document")
                .diagnostics = Some(published.clone());
            return Ok(published);
        }
        loop {
            check_cancel(cancel)?;
            if let Some(published) = self
                .open
                .as_ref()
                .and_then(|open| open.diagnostics.as_ref())
            {
                return Ok(published.clone());
            }
            let result = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(SessionError::Cancelled),
                result = self.child.receive(deadline) => result,
            };
            match result {
                Ok(Some(message)) => {
                    self.handle_message(message).await?;
                }
                Err(ProcessError::Deadline) => {
                    self.usable = false;
                    return Err(SessionError::DiagnosticsMissing(document.uri.clone()));
                }
                Ok(None) => {
                    self.usable = false;
                    return Err(ProcessError::Closed.into());
                }
                Err(error) => {
                    self.usable = false;
                    return Err(error.into());
                }
            }
        }
    }

    pub async fn close_document(&mut self, document: &DocumentTicket) -> Result<(), SessionError> {
        self.validate_document(document)?;
        self.open = None;
        self.notify(
            "textDocument/didClose",
            json!({"textDocument":{"uri":document.uri}}),
        )
        .await
    }

    pub async fn shutdown(mut self) -> Result<ChildExit, SessionError> {
        self.book.close();
        self.open = None;
        Ok(self.child.shutdown(self.policy.shutdown).await?)
    }

    fn validate_document(&self, document: &DocumentTicket) -> Result<(), SessionError> {
        if self
            .open
            .as_ref()
            .is_some_and(|open| &open.ticket == document)
            && document.generation == self.generation
        {
            Ok(())
        } else {
            Err(SessionError::StaleDocument)
        }
    }

    async fn notify(&mut self, method: &str, params: Value) -> Result<(), SessionError> {
        self.send_control(Message::Notification(Notification {
            method: method.to_owned(),
            params,
        }))
        .await
    }

    async fn send_control(&mut self, message: Message) -> Result<(), SessionError> {
        if let Err(error) = self
            .child
            .send(message, Instant::now() + self.policy.control_timeout)
            .await
        {
            self.usable = false;
            return Err(error.into());
        }
        Ok(())
    }

    async fn request(
        &mut self,
        method: &str,
        params: Value,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Result<Value, SessionError> {
        check_cancel(cancel)?;
        let (key, request) = self
            .book
            .register(method.to_owned(), params, deadline.into_std(), ())
            .map_err(|error| error.reason)?;
        if let Err(error) = self.send_control(Message::Request(request)).await {
            self.book.cancel(&key);
            return Err(error);
        }
        loop {
            let received = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    if let Some(completed) = self.book.cancel(&key)
                        && let Some(notification) = completed.cancellation_notification()
                        && let Err(error) = self.send_control(Message::Notification(notification)).await
                    {
                        return Err(SessionError::CancellationCleanup(error.to_string()));
                    }
                    return Err(SessionError::Cancelled);
                }
                received = self.child.receive(deadline) => received,
            };
            match received {
                Ok(Some(message)) => {
                    let completed = match self.handle_message(message).await {
                        Ok(completed) => completed,
                        Err(error) => {
                            self.book.cancel(&key);
                            self.usable = false;
                            return Err(error);
                        }
                    };
                    if let Some(outcome) = completed {
                        return match outcome {
                            RequestOutcome::Reply(Ok(value)) => Ok(value),
                            RequestOutcome::Reply(Err(error)) => Err(SessionError::Response {
                                method: method.to_owned(),
                                code: error.code,
                                message: error.message,
                            }),
                            RequestOutcome::TimedOut => {
                                self.usable = false;
                                Err(SessionError::RequestTimeout {
                                    method: method.to_owned(),
                                })
                            }
                            RequestOutcome::Cancelled => Err(SessionError::Cancelled),
                            RequestOutcome::Closed => Err(ProcessError::Closed.into()),
                        };
                    }
                }
                Err(ProcessError::Deadline) => {
                    self.usable = false;
                    for completed in self.book.expire(std::time::Instant::now()) {
                        if let Some(notification) = completed.cancellation_notification() {
                            self.send_control(Message::Notification(notification))
                                .await?;
                        }
                    }
                    return Err(SessionError::RequestTimeout {
                        method: method.to_owned(),
                    });
                }
                Ok(None) => {
                    self.book.cancel(&key);
                    self.usable = false;
                    return Err(ProcessError::Closed.into());
                }
                Err(error) => {
                    self.book.cancel(&key);
                    self.usable = false;
                    return Err(error.into());
                }
            }
        }
    }

    async fn handle_message(
        &mut self,
        message: Message,
    ) -> Result<Option<RequestOutcome>, SessionError> {
        match message {
            Message::Response(response) => {
                if let Some(completed) =
                    self.book
                        .complete(self.generation, response, std::time::Instant::now())
                {
                    if let Some(notification) = completed.cancellation_notification() {
                        self.send_control(Message::Notification(notification))
                            .await?;
                    }
                    return Ok(Some(completed.outcome));
                }
            }
            Message::Request(request) => self.respond(request).await?,
            Message::Notification(notification)
                if notification.method == "textDocument/publishDiagnostics" =>
            {
                let published: PublishDiagnosticsParams =
                    serde_json::from_value(notification.params)?;
                if let Some(open) = self.open.as_mut()
                    && published.uri.as_str() == open.ticket.uri
                    && published
                        .version
                        .is_none_or(|version| version == open.ticket.version)
                {
                    open.diagnostics = Some(PublishedDiagnostics {
                        document: open.ticket.clone(),
                        version: published.version,
                        items: published.diagnostics,
                    });
                }
            }
            Message::Notification(_) => {}
        }
        Ok(None)
    }

    async fn respond(&mut self, request: Request) -> Result<(), SessionError> {
        self.book
            .accept_incoming(self.generation, request.id.clone())?;
        let response = if request.method == "workspace/workspaceFolders" {
            Response {
                id: request.id.clone(),
                response_result: Ok(json!(self.folders)),
            }
        } else if request.method == "workspace/diagnostic/refresh" {
            if let Some(open) = &mut self.open {
                open.diagnostics = None;
            }
            Response {
                id: request.id.clone(),
                response_result: Ok(Value::Null),
            }
        } else {
            Response::new_err(
                request.id.clone(),
                -32601,
                format!("unsupported server request: {}", request.method),
            )
        };
        let result = self.send_control(Message::Response(response)).await;
        self.book.finish_incoming(self.generation, &request.id);
        result
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireSymbol {
    name: String,
    kind: u32,
    range: Option<Range>,
    selection_range: Option<Range>,
    location: Option<lsp_types::Location>,
    detail: Option<String>,
    container_name: Option<String>,
    #[serde(default)]
    children: Vec<WireSymbol>,
}

fn decode_symbols(value: Value) -> Result<Vec<Symbol>, SessionError> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let symbols: Vec<WireSymbol> = serde_json::from_value(value)?;
    Ok(symbols.into_iter().map(convert_symbol).collect())
}

fn convert_symbol(symbol: WireSymbol) -> Symbol {
    Symbol {
        name: symbol.name,
        kind: symbol.kind,
        range: symbol.range.map(source_range),
        selection_range: symbol.selection_range.map(source_range),
        location_range: symbol.location.map(|location| source_range(location.range)),
        detail: symbol.detail,
        container_name: symbol.container_name,
        children: symbol.children.into_iter().map(convert_symbol).collect(),
    }
}

pub fn source_range(range: Range) -> SourceRange {
    SourceRange {
        start: Utf16Position {
            line: range.start.line,
            character: range.start.character,
        },
        end: Utf16Position {
            line: range.end.line,
            character: range.end.character,
        },
    }
}

pub fn file_uri(path: &Path) -> Result<String, SessionError> {
    Url::from_file_path(path)
        .map(String::from)
        .map_err(|()| SessionError::FileUri(path.display().to_string()))
}

fn check_cancel(cancel: &CancellationToken) -> Result<(), SessionError> {
    if cancel.is_cancelled() {
        Err(SessionError::Cancelled)
    } else {
        Ok(())
    }
}
