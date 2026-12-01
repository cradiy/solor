use super::{ErrorView, LoadingView, PageRetry};
use crate::{
    AnyElement, Context, IntoElement, Styled, component, div,
    keyboard::Key,
    layout::{Origin, Size},
    px, rgb, text,
    web_pages::with_page,
};
use anyhow::{Context as _, Error, Result};
use solor_io::web::prepare_page;
use std::{any::Any, cell::Cell, rc::Rc};

pub(super) struct SplitPage {
    pub(super) name: &'static str,
    pub(super) arguments: Box<dyn Any>,
}

impl SplitPage {
    pub(super) async fn load(self) -> Result<AnyElement> {
        let entry = prepare_page(self.name).await?;
        with_page(self.name, self.arguments, entry)
    }

    pub(super) fn mount(
        self,
        cx: &mut Context<'_>,
        loading: Option<LoadingView>,
        error: Option<ErrorView>,
    ) -> AnyElement {
        let retry = PageRetry {
            loading: cx.signal(true),
            failed: cx.signal(false),
        };
        let ready = cx.signal(false);
        let arguments = Rc::new(Cell::new(Some(self.arguments)));
        let failure = Rc::new(Cell::new(None));
        let loaded = Rc::new(Cell::new(None));
        let name = self.name;
        let show_loading = {
            let failure = failure.clone();
            let loaded = loaded.clone();
            move || {
                let arguments = arguments.clone();
                let failure = failure.clone();
                let loaded = loaded.clone();
                let view = loading.as_ref().map_or_else(default_loading, |view| view());
                component(move |cx| {
                    cx.spawn(async move |cx| {
                        let (result, retry_action) = match prepare_page(name).await {
                            Ok(entry) => {
                                let result = arguments
                                    .take()
                                    .context("page arguments already used")
                                    .and_then(|arguments| with_page(name, arguments, entry));
                                (result, None)
                            }
                            Err(error) => (Err(error), Some(retry)),
                        };
                        match result {
                            Ok(element) => {
                                loaded.set(Some(element));
                                cx.set(ready, true)?;
                            }
                            Err(error) => {
                                log::warn!("Could not load page {name}: {error:#}");
                                failure.set(Some((error, retry_action)));
                                cx.set(retry.failed, true)?;
                            }
                        }
                        cx.set(retry.loading, false)
                    });
                    view
                })
            }
        };
        div()
            .flex_1()
            .items_stretch()
            .child_when(retry.loading, show_loading)
            .child_when(retry.failed, move || {
                let (failure, action) = failure.take().expect("failed page stores its error");
                match &error {
                    Some(view) => view(&failure, action),
                    None => default_error(&failure, action),
                }
            })
            .child_when(ready, move || {
                loaded.take().expect("loaded page stores its element")
            })
            .into_element()
    }
}

fn default_loading() -> AnyElement {
    div().p(px(22.0)).child(text("Loading…")).into_element()
}

fn default_error(_: &Error, retry: Option<PageRetry>) -> AnyElement {
    div()
        .p(px(22.0))
        .items_start()
        .gap(px(12.0))
        .child(text("Could not load page"))
        .when_some(retry, |view, retry| {
            view.child(
                div()
                    .px(px(14.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .bg(rgb(0x343b44))
                    .text_color(rgb(0xffffff))
                    .cursor_pointer()
                    .focus_indicator(|paint| {
                        paint.fill_rect(
                            Origin::default(),
                            Size {
                                width: paint.size.width,
                                height: px(2.0),
                            },
                            rgb(0xabc8ff),
                        )
                    })
                    .on_click(move |cx| retry.retry(cx))
                    .on_key_down(move |event, cx| {
                        if event.key == Key::Enter || event.key == Key::Space {
                            cx.prevent_default();
                            if !event.repeat {
                                retry.retry(cx)?;
                            }
                        }
                        Ok(())
                    })
                    .child(text("Retry")),
            )
        })
        .into_element()
}
