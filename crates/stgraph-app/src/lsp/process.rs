use std::{
    collections::VecDeque,
    io,
    num::NonZeroUsize,
    process::{ExitStatus, Stdio},
    sync::Arc,
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use lsp_server::{ErrorCode, Message, Notification, Request, RequestId, Response};
use lsp_types::WorkspaceFolder;
use serde_json::Value;
use thiserror::Error;
use tokio::{
    io::AsyncReadExt,
    process::{Child, ChildStderr, ChildStdin, ChildStdout, Command},
    sync::Mutex,
    task::JoinHandle,
    time::{Instant, timeout, timeout_at},
};
use tokio_util::{
    codec::{FramedRead, FramedWrite},
    sync::CancellationToken,
};

use super::{FrameLimits, LspCodec, ProtocolError};

#[derive(Clone, Copy, Debug)]
pub struct ShutdownPolicy {
    pub protocol_timeout: Duration,
    pub exit_timeout: Duration,
    pub reap_timeout: Duration,
    pub stderr_timeout: Duration,
}

impl Default for ShutdownPolicy {
    fn default() -> Self {
        Self {
            protocol_timeout: Duration::from_secs(2),
            exit_timeout: Duration::from_secs(2),
            reap_timeout: Duration::from_secs(2),
            stderr_timeout: Duration::from_secs(1),
        }
    }
}

#[derive(Debug, Error)]
pub enum ProcessError {
    #[error("LSP process I/O: {0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error("LSP process did not expose its configured pipes")]
    MissingPipes,
    #[error("LSP operation deadline expired")]
    Deadline,
    #[error("LSP output closed before shutdown acknowledgement")]
    Closed,
    #[error("LSP shutdown response was rejected or was not null")]
    ShutdownRejected,
    #[error("LSP process exit was not confirmed after kill")]
    ReapDeadline,
    #[error("LSP stderr task did not terminate after cancellation")]
    StderrDeadline,
    #[error("LSP stderr task failed: {0}")]
    StderrTask(String),
}

#[derive(Clone, Debug)]
pub struct StderrTail {
    pub bytes: Vec<u8>,
    pub truncated: bool,
    pub complete: bool,
}

#[derive(Debug)]
pub struct ChildExit {
    pub process_id: u32,
    pub status: ExitStatus,
    pub forced: bool,
    pub shutdown_acknowledged: bool,
    pub protocol_issue: Option<String>,
    pub stderr: StderrTail,
}

pub struct ManagedChild {
    child: Child,
    process_id: u32,
    reader: FramedRead<ChildStdout, LspCodec>,
    writer: FramedWrite<ChildStdin, LspCodec>,
    stderr: StderrPump,
    workspace_folders: Vec<WorkspaceFolder>,
}

impl ManagedChild {
    pub async fn spawn(
        mut command: Command,
        limits: FrameLimits,
        stderr_bytes: NonZeroUsize,
        workspace_folders: Vec<WorkspaceFolder>,
    ) -> Result<Self, ProcessError> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let pipes = (
            child.stdin.take(),
            child.stdout.take(),
            child.stderr.take(),
            child.id(),
        );
        let (Some(stdin), Some(stdout), Some(stderr), Some(process_id)) = pipes else {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(ProcessError::MissingPipes);
        };
        Ok(Self {
            child,
            process_id,
            reader: FramedRead::new(stdout, LspCodec::new(limits)),
            writer: FramedWrite::new(stdin, LspCodec::new(limits)),
            stderr: StderrPump::start(stderr, stderr_bytes.get()),
            workspace_folders,
        })
    }

    pub fn process_id(&self) -> u32 {
        self.process_id
    }

    pub async fn send(&mut self, message: Message, deadline: Instant) -> Result<(), ProcessError> {
        timeout_at(deadline, self.writer.send(message))
            .await
            .map_err(|_| ProcessError::Deadline)??;
        Ok(())
    }

    pub async fn receive(&mut self, deadline: Instant) -> Result<Option<Message>, ProcessError> {
        timeout_at(deadline, self.reader.next())
            .await
            .map_err(|_| ProcessError::Deadline)?
            .transpose()
            .map_err(ProcessError::from)
    }

    pub async fn shutdown(mut self, policy: ShutdownPolicy) -> Result<ChildExit, ProcessError> {
        let already_exited = self.child.try_wait()?;
        let mut acknowledged = false;
        let mut protocol_issue = None;
        if already_exited.is_none() {
            match self
                .request_shutdown(Instant::now() + policy.protocol_timeout)
                .await
            {
                Ok(()) => acknowledged = true,
                Err(error) => protocol_issue = Some(error.to_string()),
            }
            let exit = Notification {
                method: "exit".to_owned(),
                params: Value::Null,
            };
            if let Err(error) = self
                .send(exit.into(), Instant::now() + policy.exit_timeout)
                .await
            {
                protocol_issue.get_or_insert_with(|| error.to_string());
            }
        }

        let Self {
            mut child,
            process_id,
            reader,
            writer,
            stderr,
            ..
        } = self;
        drop(writer);
        drop(reader);
        let mut forced = false;
        let status = match already_exited {
            Some(status) => Ok(status),
            None => match timeout(policy.exit_timeout, child.wait()).await {
                Ok(result) => result.map_err(ProcessError::from),
                Err(_) => {
                    forced = true;
                    match child.start_kill() {
                        Ok(()) => timeout(policy.reap_timeout, child.wait())
                            .await
                            .map_err(|_| ProcessError::ReapDeadline)
                            .and_then(|result| result.map_err(ProcessError::from)),
                        Err(error) => Err(ProcessError::Io(error)),
                    }
                }
            },
        };
        let stderr = stderr.finish(policy.stderr_timeout).await;
        Ok(ChildExit {
            process_id,
            status: status?,
            forced,
            shutdown_acknowledged: acknowledged,
            protocol_issue,
            stderr: stderr?,
        })
    }

    async fn request_shutdown(&mut self, deadline: Instant) -> Result<(), ProcessError> {
        let shutdown_id = RequestId::from("stgraph/shutdown".to_owned());
        self.send(
            Request {
                id: shutdown_id.clone(),
                method: "shutdown".to_owned(),
                params: Value::Null,
            }
            .into(),
            deadline,
        )
        .await?;
        loop {
            match self.receive(deadline).await? {
                Some(Message::Response(response)) if response.id == shutdown_id => {
                    return match response.response_result {
                        Ok(Value::Null) => Ok(()),
                        _ => Err(ProcessError::ShutdownRejected),
                    };
                }
                Some(Message::Request(request)) => {
                    let response = match request.method.as_str() {
                        "workspace/workspaceFolders" => Response {
                            id: request.id,
                            response_result: Ok(serde_json::to_value(&self.workspace_folders)
                                .map_err(ProtocolError::from)?),
                        },
                        _ => Response::new_err(
                            request.id,
                            ErrorCode::MethodNotFound as i32,
                            format!("Method not found: {}", request.method),
                        ),
                    };
                    self.send(response.into(), deadline).await?;
                }
                Some(Message::Response(_) | Message::Notification(_)) => {}
                None => return Err(ProcessError::Closed),
            }
        }
    }
}

struct TailBuffer {
    bytes: VecDeque<u8>,
    limit: usize,
    truncated: bool,
}

impl TailBuffer {
    fn push(&mut self, bytes: &[u8]) {
        if bytes.len() >= self.limit {
            self.truncated |= !self.bytes.is_empty() || bytes.len() > self.limit;
            self.bytes.clear();
            self.bytes.extend(&bytes[bytes.len() - self.limit..]);
        } else {
            let remove = (self.bytes.len() + bytes.len()).saturating_sub(self.limit);
            self.truncated |= remove > 0;
            self.bytes.drain(..remove);
            self.bytes.extend(bytes);
        }
    }
}

struct StderrPump {
    task: Option<JoinHandle<io::Result<()>>>,
    stop: CancellationToken,
    tail: Arc<Mutex<TailBuffer>>,
}

impl StderrPump {
    fn start(mut stderr: ChildStderr, limit: usize) -> Self {
        let tail = Arc::new(Mutex::new(TailBuffer {
            bytes: VecDeque::with_capacity(limit.min(4096)),
            limit,
            truncated: false,
        }));
        let stop = CancellationToken::new();
        let pump_stop = stop.clone();
        let pump_tail = tail.clone();
        let task = tokio::spawn(async move {
            let mut buffer = [0_u8; 8192];
            loop {
                tokio::select! {
                    biased;
                    _ = pump_stop.cancelled() => return Ok(()),
                    read = stderr.read(&mut buffer) => {
                        let length = read?;
                        if length == 0 {
                            return Ok(());
                        }
                        pump_tail.lock().await.push(&buffer[..length]);
                    }
                }
            }
        });
        Self {
            task: Some(task),
            stop,
            tail,
        }
    }

    async fn finish(mut self, deadline: Duration) -> Result<StderrTail, ProcessError> {
        let Some(mut task) = self.task.take() else {
            return Err(ProcessError::StderrTask("missing owned task".into()));
        };
        let (joined, complete) = match timeout(deadline, &mut task).await {
            Ok(result) => (result, true),
            Err(_) => {
                self.stop.cancel();
                match timeout(deadline, &mut task).await {
                    Ok(result) => (result, false),
                    Err(_) => {
                        task.abort();
                        let _ = task.await;
                        return Err(ProcessError::StderrDeadline);
                    }
                }
            }
        };
        joined.map_err(|error| ProcessError::StderrTask(error.to_string()))??;
        let tail = self.tail.lock().await;
        Ok(StderrTail {
            bytes: tail.bytes.iter().copied().collect(),
            truncated: tail.truncated,
            complete,
        })
    }
}

impl Drop for StderrPump {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
