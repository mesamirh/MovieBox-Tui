//! The tokio runtime that executes every asynchronous FFI call.
//!
//! UniFFI polls exported futures from Kotlin coroutines. The upstream engine needs a tokio
//! context (reqwest, timers, `spawn_blocking`), so each call is spawned onto this runtime
//! and the FFI future only awaits the `JoinHandle`. When the Kotlin coroutine is cancelled
//! UniFFI drops that future, and [`AbortOnDrop`] aborts the spawned task, so cancellation
//! propagates into Rust at the next await point.
use std::future::Future;
use std::sync::OnceLock;

use crate::error::CoreError;

static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("moviebox-core")
            .enable_all()
            .build()
            .expect("failed to start the MovieBox core runtime")
    })
}

struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Runs `future` on the core runtime and waits for it without blocking the caller's thread.
///
/// A panic inside the task becomes [`CoreError::Internal`] instead of unwinding across FFI.
pub(crate) async fn run<F, T>(future: F) -> Result<T, CoreError>
where
    F: Future<Output = Result<T, CoreError>> + Send + 'static,
    T: Send + 'static,
{
    let mut task = AbortOnDrop(runtime().spawn(future));
    match (&mut task.0).await {
        Ok(result) => result,
        Err(error) if error.is_panic() => {
            log::error!("core task panicked: {error}");
            Err(CoreError::internal("Unexpected internal error."))
        }
        Err(_) => Err(CoreError::Cancelled {
            detail: "Cancelled.".to_string(),
        }),
    }
}

/// Runs short blocking work (JSON stores, file system) on the runtime's blocking pool.
pub(crate) async fn run_blocking<F, T>(work: F) -> Result<T, CoreError>
where
    F: FnOnce() -> Result<T, CoreError> + Send + 'static,
    T: Send + 'static,
{
    run(async move {
        tokio::task::spawn_blocking(work)
            .await
            .map_err(|_| CoreError::internal("Background work failed."))?
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panics_become_internal_errors() {
        let result: Result<(), CoreError> = futures::executor::block_on(run(async {
            if std::hint::black_box(true) {
                panic!("boom");
            }
            Ok(())
        }));
        assert!(matches!(result, Err(CoreError::Internal { .. })));
    }

    #[test]
    fn dropping_the_ffi_future_aborts_the_task() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let fut = run(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            let _ = tx.send(());
            Ok::<_, CoreError>(())
        });
        // Poll once so the task is spawned, then drop it like a cancelled coroutine would.
        let mut fut = Box::pin(fut);
        let waker = futures::task::noop_waker();
        let mut cx = std::task::Context::from_waker(&waker);
        assert!(fut.as_mut().poll(&mut cx).is_pending());
        drop(fut);
        // Without the abort the task would send after ~50 ms.
        assert!(
            rx.recv_timeout(std::time::Duration::from_millis(400))
                .is_err(),
            "aborted task must not complete"
        );
    }
}
