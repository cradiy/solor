use super::AsyncContext;
use anyhow::Result;

impl AsyncContext {
    /// Runs synchronous work on a shared worker and resumes with its result.
    /// The first poll submits the closure. A full queue returns an I/O error
    /// of kind `WouldBlock`. Dropping the future releases unclaimed work.
    /// A closure already claimed by a worker can finish after its caller exits.
    pub async fn spawn_blocking<T: Send + 'static>(
        &self,
        function: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        solor_io::run_blocking(function).await?
    }

    #[cfg(all(
        feature = "network",
        not(all(target_arch = "wasm32", target_os = "unknown"))
    ))]
    pub(crate) async fn blocking_when_ready<T: Send + 'static>(
        &self,
        function: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        solor_io::run_blocking_when_ready(function).await?
    }
}
