use super::WindowHandle;
use crate::{AsyncContext, Context};
use std::io;

impl WindowHandle {
    /// Reads the active page identifier from the host location.
    /// Returns `None` for a URL without a Solor route and on desktop hosts.
    pub fn current_route(&self) -> io::Result<Option<String>> {
        self.live_window()?.current_route()
    }

    /// Records a page identifier in the browser history without reloading the document.
    /// Desktop hosts leave page selection to the application.
    pub fn push_route(&self, route: &str) -> io::Result<()> {
        self.live_window()?.push_route(route)
    }

    /// Delivers host-initiated route changes, including browser Back and Forward.
    /// The callback runs as a foreground task owned by the supplied context.
    /// Read the initial route with [Self::current_route]. Calls to [Self::push_route]
    /// leave the application responsible for updating its current page.
    pub fn on_route_changed(
        &self,
        cx: &mut Context<'_>,
        mut changed: impl FnMut(&AsyncContext, Option<String>) -> anyhow::Result<()> + 'static,
    ) -> io::Result<()> {
        let window = self.live_window()?;
        let (ready, changes) = async_channel::bounded(1);
        let subscription = window.observe_route(Box::new(move || {
            let _ = ready.try_send(());
        }))?;
        if let Some(subscription) = subscription {
            let handle = self.clone();
            cx.spawn(move |cx| async move {
                let _subscription = subscription;
                while changes.recv().await.is_ok() && handle.is_open() {
                    match handle.current_route() {
                        Ok(route) => changed(&cx, route)?,
                        Err(error) => log::warn!("Could not read the current route: {error}"),
                    }
                }
                Ok(())
            });
        }
        Ok(())
    }
}
