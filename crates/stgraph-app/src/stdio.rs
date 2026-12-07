use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};

use tokio::io::AsyncWrite;
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};

pub(super) struct StopWriter<W> {
    inner: W,
    control: Arc<OutputControl>,
    cancelled: Pin<Box<WaitForCancellationFutureOwned>>,
}

struct OutputControl {
    stop: CancellationToken,
    failure: Mutex<Option<io::Error>>,
}

impl OutputControl {
    fn new(stop: CancellationToken) -> Self {
        Self {
            stop,
            failure: Mutex::new(None),
        }
    }

    fn record_failure(&self, error: &io::Error) {
        if self.stop.is_cancelled() {
            return;
        }
        self.failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| {
                io::Error::new(error.kind(), format!("MCP stdout failed: {error}"))
            });
        self.stop.cancel();
    }

    fn result(&self) -> io::Result<()> {
        self.failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .map_or(Ok(()), Err)
    }
}

impl<W> StopWriter<W> {
    fn new(inner: W, control: Arc<OutputControl>) -> Self {
        Self {
            inner,
            cancelled: Box::pin(control.stop.clone().cancelled_owned()),
            control,
        }
    }
}

impl<W: AsyncWrite + Unpin> AsyncWrite for StopWriter<W> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.cancelled.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        let result = Pin::new(&mut self.inner).poll_write(cx, bytes);
        if let Poll::Ready(Err(error)) = &result {
            self.control.record_failure(error);
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match Pin::new(&mut self.inner).poll_flush(cx) {
            Poll::Ready(result) => {
                if let Err(error) = &result {
                    self.control.record_failure(error);
                }
                Poll::Ready(result)
            }
            Poll::Pending if self.cancelled.as_mut().poll(cx).is_ready() => {
                Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()))
            }
            Poll::Pending => Poll::Pending,
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if self.cancelled.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Ok(()));
        }
        let result = Pin::new(&mut self.inner).poll_shutdown(cx);
        if let Poll::Ready(Err(error)) = &result {
            self.control.record_failure(error);
        }
        result
    }
}

#[cfg(not(windows))]
pub(super) async fn open(
    stop: CancellationToken,
) -> io::Result<(
    rmcp::transport::io::StdioReader,
    StopWriter<rmcp::transport::io::StdioWriter>,
    Owner,
)> {
    let (reader, writer) = rmcp::transport::stdio_pipes();
    let control = Arc::new(OutputControl::new(stop));
    Ok((
        reader,
        StopWriter::new(writer, control.clone()),
        Owner { control },
    ))
}

#[cfg(not(windows))]
pub(super) struct Owner {
    control: Arc<OutputControl>,
}

#[cfg(not(windows))]
impl Owner {
    pub(super) async fn shutdown(self) -> io::Result<()> {
        self.control.result()
    }
}

#[cfg(windows)]
pub(super) use windows::open;

#[cfg(windows)]
mod windows {
    use std::{
        fs::File,
        io::{self, Read, Write},
        os::windows::io::{AsHandle, AsRawHandle},
        pin::Pin,
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicU64, Ordering},
        },
        task::{Context, Poll},
        thread::{self, JoinHandle},
        time::Duration,
    };

    use futures_util::task::AtomicWaker;
    use tokio::{
        io::{AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream},
        runtime::Handle,
        time::{Instant, sleep},
    };
    use tokio_util::sync::CancellationToken;

    use super::{OutputControl, StopWriter};

    const BUFFER_BYTES: usize = 16 * 1024;
    const BRIDGE_BYTES: usize = 64 * 1024;
    const CANCEL_RETRY: Duration = Duration::from_millis(5);
    const SHUTDOWN_BUDGET: Duration = Duration::from_secs(3);

    #[derive(Default)]
    struct WriteProgress {
        written: AtomicU64,
        finished: AtomicBool,
        waker: AtomicWaker,
    }

    struct OutputCompletion(Arc<WriteProgress>);

    impl Drop for OutputCompletion {
        fn drop(&mut self) {
            self.0.finished.store(true, Ordering::Release);
            self.0.waker.wake();
        }
    }

    pub(in super::super) struct OutputWriter {
        bridge: DuplexStream,
        progress: Arc<WriteProgress>,
        accepted: u64,
    }

    impl AsyncWrite for OutputWriter {
        fn poll_write(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            bytes: &[u8],
        ) -> Poll<io::Result<usize>> {
            match Pin::new(&mut self.bridge).poll_write(cx, bytes) {
                Poll::Ready(Ok(count)) => {
                    self.accepted += count as u64;
                    Poll::Ready(Ok(count))
                }
                other => other,
            }
        }

        fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            self.progress.waker.register(cx.waker());
            if self.progress.written.load(Ordering::Acquire) >= self.accepted {
                Poll::Ready(Ok(()))
            } else if self.progress.finished.load(Ordering::Acquire) {
                Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()))
            } else {
                Poll::Pending
            }
        }

        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            std::task::ready!(self.as_mut().poll_flush(cx))?;
            Pin::new(&mut self.bridge).poll_shutdown(cx)
        }
    }

    struct Worker {
        name: &'static str,
        thread: JoinHandle<io::Result<()>>,
    }

    impl Worker {
        fn spawn(
            name: &'static str,
            task: impl FnOnce() -> io::Result<()> + Send + 'static,
        ) -> io::Result<Self> {
            Ok(Self {
                name,
                thread: thread::Builder::new().name(name.into()).spawn(task)?,
            })
        }

        fn cancel(&self) -> io::Result<()> {
            oxabl_sys::filesystem::cancel_synchronous_io(self.thread.as_raw_handle() as isize)
        }

        fn join(self) -> io::Result<()> {
            self.thread
                .join()
                .map_err(|_| io::Error::other(format!("{} worker panicked", self.name)))?
        }
    }

    pub(in super::super) struct Owner {
        stop: CancellationToken,
        output: Arc<OutputControl>,
        cleanup: Option<tokio::task::JoinHandle<io::Result<()>>>,
    }

    impl Owner {
        pub(in super::super) async fn shutdown(mut self) -> io::Result<()> {
            self.stop.cancel();
            let result = self
                .cleanup
                .take()
                .expect("stdio cleanup is owned until shutdown")
                .await
                .map_err(io::Error::other)?;
            result.and(self.output.result())
        }
    }

    impl Drop for Owner {
        fn drop(&mut self) {
            self.stop.cancel();
        }
    }

    pub(in super::super) async fn open(
        stop: CancellationToken,
    ) -> io::Result<(DuplexStream, StopWriter<OutputWriter>, Owner)> {
        let input = File::from(std::io::stdin().as_handle().try_clone_to_owned()?);
        let output = File::from(std::io::stdout().as_handle().try_clone_to_owned()?);
        let runtime = Handle::current();
        let control = Arc::new(OutputControl::new(stop.clone()));
        let (reader, input_bridge) = tokio::io::duplex(BRIDGE_BYTES);
        let (writer, output_bridge) = tokio::io::duplex(BRIDGE_BYTES);
        let progress = Arc::new(WriteProgress::default());
        let pump_progress = progress.clone();
        let input_stop = stop.clone();
        let input_runtime = runtime.clone();
        let input_thread = Worker::spawn("stgraph-stdin", move || {
            pump_input(input, input_bridge, input_runtime, input_stop)
        })?;
        let output_stop = stop.clone();
        let output_thread = match Worker::spawn("stgraph-stdout", move || {
            pump_output(output, output_bridge, runtime, output_stop, pump_progress)
        }) {
            Ok(worker) => worker,
            Err(error) => {
                stop.cancel();
                tokio::spawn(cleanup(vec![input_thread]))
                    .await
                    .map_err(io::Error::other)??;
                return Err(error);
            }
        };
        let cleanup_stop = stop.clone();
        let cleanup = tokio::spawn(async move {
            cleanup_stop.cancelled().await;
            let result = cleanup(vec![input_thread, output_thread]).await;
            if let Err(error) = &result {
                tracing::error!(%error, "Windows stdio shutdown failed");
            }
            result
        });
        Ok((
            reader,
            StopWriter::new(
                OutputWriter {
                    bridge: writer,
                    progress,
                    accepted: 0,
                },
                control.clone(),
            ),
            Owner {
                stop,
                output: control,
                cleanup: Some(cleanup),
            },
        ))
    }

    fn pump_input(
        mut input: File,
        mut bridge: DuplexStream,
        runtime: Handle,
        stop: CancellationToken,
    ) -> io::Result<()> {
        let mut bytes = [0; BUFFER_BYTES];
        while !stop.is_cancelled() {
            let count = match input.read(&mut bytes) {
                Ok(0) => return Ok(()),
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => return Ok(()),
                Err(_) if stop.is_cancelled() => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            let result = runtime.block_on(async {
                tokio::select! {
                    biased;
                    () = stop.cancelled() => Ok(()),
                    result = bridge.write_all(&bytes[..count]) => result,
                }
            });
            if let Err(error) = result {
                return if stop.is_cancelled() || error.kind() == io::ErrorKind::BrokenPipe {
                    Ok(())
                } else {
                    Err(error)
                };
            }
        }
        Ok(())
    }

    fn pump_output(
        output: File,
        bridge: DuplexStream,
        runtime: Handle,
        stop: CancellationToken,
        progress: Arc<WriteProgress>,
    ) -> io::Result<()> {
        let failed = stop.clone().drop_guard();
        let result = copy_output(output, bridge, runtime, stop, progress);
        if result.is_ok() {
            failed.disarm();
        }
        result
    }

    fn copy_output(
        mut output: File,
        mut bridge: DuplexStream,
        runtime: Handle,
        stop: CancellationToken,
        progress: Arc<WriteProgress>,
    ) -> io::Result<()> {
        let _completed = OutputCompletion(progress.clone());
        let mut bytes = [0; BUFFER_BYTES];
        while !stop.is_cancelled() {
            let count = runtime.block_on(async {
                tokio::select! {
                    biased;
                    () = stop.cancelled() => Ok(0),
                    result = bridge.read(&mut bytes) => result,
                }
            })?;
            if count == 0 {
                return Ok(());
            }
            let mut remaining = &bytes[..count];
            while !remaining.is_empty() && !stop.is_cancelled() {
                match output.write(remaining) {
                    Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                    Ok(count) => {
                        remaining = &remaining[count..];
                        progress.written.fetch_add(count as u64, Ordering::Release);
                        progress.waker.wake();
                    }
                    Err(_) if stop.is_cancelled() => return Ok(()),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(())
    }

    async fn cleanup(mut workers: Vec<Worker>) -> io::Result<()> {
        let deadline = Instant::now() + SHUTDOWN_BUDGET;
        let mut failure = None;
        while !workers.is_empty() {
            let mut index = 0;
            while index < workers.len() {
                if workers[index].thread.is_finished() {
                    if let Err(error) = workers.swap_remove(index).join() {
                        failure.get_or_insert(error);
                    }
                } else {
                    if let Err(error) = workers[index].cancel() {
                        failure.get_or_insert(error);
                    }
                    index += 1;
                }
            }
            if workers.is_empty() {
                break;
            }
            if Instant::now() >= deadline {
                let names = workers.iter().map(|worker| worker.name).collect::<Vec<_>>();
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "Windows could not cancel stdio workers within {SHUTDOWN_BUDGET:?}: {names:?}; completion is unconfirmed"
                    ),
                ));
            }
            sleep(CANCEL_RETRY).await;
        }
        failure.map_or(Ok(()), Err)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn failed_output_cancels_open_input_and_preserves_failure() {
            let (input, _input_peer) = std::io::pipe().unwrap();
            let (output_peer, output) = std::io::pipe().unwrap();
            let input = File::from(std::os::windows::io::OwnedHandle::from(input));
            let output = File::from(std::os::windows::io::OwnedHandle::from(output));
            let (_reader, input_bridge) = tokio::io::duplex(BRIDGE_BYTES);
            let (mut writer, output_bridge) = tokio::io::duplex(BRIDGE_BYTES);
            let stop = CancellationToken::new();
            let runtime = Handle::current();
            let input_stop = stop.clone();
            let input_runtime = runtime.clone();
            let input = Worker::spawn("test-stdin-failed-output", move || {
                pump_input(input, input_bridge, input_runtime, input_stop)
            })
            .unwrap();
            let output_stop = stop.clone();
            let output = Worker::spawn("test-stdout-failed", move || {
                pump_output(output, output_bridge, runtime, output_stop, Arc::default())
            })
            .unwrap();
            drop(output_peer);
            writer.write_all(b"undeliverable response").await.unwrap();
            tokio::time::timeout(Duration::from_secs(2), stop.cancelled())
                .await
                .unwrap();
            let error = cleanup(vec![input, output]).await.unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn input_pipe_eof_preserves_bytes_and_joins_cleanly() {
            let (input, mut peer) = std::io::pipe().unwrap();
            let input = File::from(std::os::windows::io::OwnedHandle::from(input));
            let (mut reader, bridge) = tokio::io::duplex(BRIDGE_BYTES);
            let stop = CancellationToken::new();
            let runtime = Handle::current();
            let input = Worker::spawn("test-stdin-eof", move || {
                pump_input(input, bridge, runtime, stop)
            })
            .unwrap();
            peer.write_all("utf8 λ Ж 😀\r\n".as_bytes()).unwrap();
            drop(peer);
            let mut observed = Vec::new();
            tokio::time::timeout(Duration::from_secs(2), reader.read_to_end(&mut observed))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(observed, "utf8 λ Ж 😀\r\n".as_bytes());
            cleanup(vec![input]).await.unwrap();
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn cancelled_pumps_join_with_both_pipe_peers_open() {
            for _ in 0..16 {
                let (input, _input_peer) = std::io::pipe().unwrap();
                let (_output_peer, output) = std::io::pipe().unwrap();
                let input = File::from(std::os::windows::io::OwnedHandle::from(input));
                let output = File::from(std::os::windows::io::OwnedHandle::from(output));
                let (_reader, input_bridge) = tokio::io::duplex(BRIDGE_BYTES);
                let (mut writer, output_bridge) = tokio::io::duplex(BRIDGE_BYTES);
                let stop = CancellationToken::new();
                let runtime = Handle::current();
                let input_stop = stop.clone();
                let input_runtime = runtime.clone();
                let input = Worker::spawn("test-stdin", move || {
                    pump_input(input, input_bridge, input_runtime, input_stop)
                })
                .unwrap();
                let output_stop = stop.clone();
                let output = Worker::spawn("test-stdout", move || {
                    pump_output(output, output_bridge, runtime, output_stop, Arc::default())
                })
                .unwrap();
                writer.write_all(&vec![1; BRIDGE_BYTES]).await.unwrap();
                stop.cancel();
                cleanup(vec![input, output]).await.unwrap();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn cancellation_wakes_writer_blocked_by_client_backpressure() {
        let (writer, _peer) = tokio::io::duplex(1);
        let stop = CancellationToken::new();
        let control = Arc::new(OutputControl::new(stop.clone()));
        let mut writer = StopWriter::new(writer, control.clone());
        writer.write_all(b"a").await.unwrap();
        let write = writer.write_all(b"b");
        tokio::pin!(write);
        assert!(futures_util::poll!(&mut write).is_pending());
        stop.cancel();
        let result = tokio::time::timeout(std::time::Duration::from_secs(1), write)
            .await
            .unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        assert!(control.result().is_ok());
    }

    #[tokio::test]
    async fn broken_output_cancels_service_and_retains_failure() {
        let (writer, peer) = tokio::io::duplex(1);
        let stop = CancellationToken::new();
        let control = Arc::new(OutputControl::new(stop.clone()));
        let mut writer = StopWriter::new(writer, control.clone());
        drop(peer);
        assert_eq!(
            writer.write_all(b"reply").await.unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
        assert!(stop.is_cancelled());
        let error = control.result().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        assert!(error.to_string().contains("MCP stdout failed"));
    }
}
