use crate::{AnyElement, Context, IntoElement, Render, Signal};
use anyhow::{Error, Result};
use std::{
    future::{Future, IntoFuture},
    pin::Pin,
};

#[cfg(all(feature = "web-split", target_arch = "wasm32", target_os = "unknown"))]
mod browser;

type LoadingView = Box<dyn Fn() -> AnyElement>;
type ErrorView = Box<dyn Fn(&Error, Option<PageRetry>) -> AnyElement>;

enum PageSource {
    Linked(Box<dyn FnOnce() -> AnyElement>),
    #[cfg(all(feature = "web-split", target_arch = "wasm32", target_os = "unknown"))]
    Split(browser::SplitPage),
}

/// A page declared with `#[solor::lazy_page]`.
///
/// Mount it as an ordinary child. A split build loads it on attachment and
/// shows loading and retry controls. A linked build mounts it immediately.
/// Await the page to obtain its element without automatic mounting.
#[must_use]
pub struct LazyPage {
    source: PageSource,
    loading: Option<LoadingView>,
    error: Option<ErrorView>,
}

impl LazyPage {
    #[doc(hidden)]
    pub fn linked(factory: impl FnOnce() -> AnyElement + 'static) -> Self {
        Self {
            source: PageSource::Linked(Box::new(factory)),
            loading: None,
            error: None,
        }
    }

    #[doc(hidden)]
    #[cfg(all(feature = "web-split", target_arch = "wasm32", target_os = "unknown"))]
    pub fn split<A: 'static>(name: &'static str, arguments: A) -> Self {
        Self {
            source: PageSource::Split(browser::SplitPage {
                name,
                arguments: Box::new(arguments),
            }),
            loading: None,
            error: None,
        }
    }

    /// Sets the content shown while the page module is loading.
    pub fn loading<E: IntoElement>(mut self, view: impl Fn() -> E + 'static) -> Self {
        self.loading = Some(Box::new(move || view().into_element()));
        self
    }

    /// Sets the content shown after a load or invocation failure.
    /// A retry is available when loading failed before the factory was called.
    pub fn on_load_error<E: IntoElement>(
        mut self,
        view: impl Fn(&Error, Option<PageRetry>) -> E + 'static,
    ) -> Self {
        self.error = Some(Box::new(move |error, retry| {
            view(error, retry).into_element()
        }));
        self
    }
}

impl Render for LazyPage {
    fn render(self, _cx: &mut Context<'_>) -> impl IntoElement {
        match self.source {
            PageSource::Linked(factory) => factory(),
            #[cfg(all(feature = "web-split", target_arch = "wasm32", target_os = "unknown"))]
            PageSource::Split(page) => page.mount(_cx, self.loading, self.error),
        }
    }
}

impl IntoFuture for LazyPage {
    type Output = Result<AnyElement>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output>>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            match self.source {
                PageSource::Linked(factory) => Ok(factory()),
                #[cfg(all(feature = "web-split", target_arch = "wasm32", target_os = "unknown"))]
                PageSource::Split(page) => page.load().await,
            }
        })
    }
}

/// Retries a mounted lazy page with its original arguments.
#[derive(Clone, Copy)]
pub struct PageRetry {
    loading: Signal<bool>,
    failed: Signal<bool>,
}

impl PageRetry {
    /// Starts another load if the page still shows a failure.
    pub fn retry(self, cx: &mut Context<'_>) -> Result<()> {
        if *cx.read(self.failed)? {
            cx.set(self.failed, false)?;
            cx.set(self.loading, true)?;
        }
        Ok(())
    }
}
