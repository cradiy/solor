use anyhow::Result;
use futures::{channel::oneshot, future::LocalBoxFuture};
use std::sync::Arc;

type Dispatch = dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync;

/// Blocking I/O dispatcher. By default it uses the process-wide Solor worker pool.
#[derive(Clone, Default)]
pub struct IoExecutor(Option<Arc<Dispatch>>);

impl IoExecutor {
    /// Uses a host dispatcher that executes work asynchronously and outlives its sessions.
    pub fn new(dispatch: impl Fn(Box<dyn FnOnce() + Send>) + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(dispatch)))
    }

    /// Run blocking work. Once dispatched, cancellation does not interrupt the operation.
    pub fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> LocalBoxFuture<'static, Result<T>> {
        let executor = self.clone();
        Box::pin(async move {
            let Some(dispatch) = executor.0 else {
                return crate::run_blocking(work).await?;
            };
            let (tx, rx) = oneshot::channel();
            dispatch(Box::new(move || {
                let _ = tx.send(work());
            }));
            rx.await
                .map_err(|_| std::io::Error::other("I/O worker stopped"))?
        })
    }

    /// Enqueue cleanup that must outlive the caller's future.
    pub fn dispatch(&self, work: impl FnOnce() + Send + 'static) {
        match &self.0 {
            Some(dispatch) => dispatch(Box::new(work)),
            None => crate::blocking::dispatch_cleanup(Box::new(work)),
        }
    }
}
