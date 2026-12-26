use super::{AnyElement, Div, IntoElement, div};
use crate::{
    BackEvent, Context, SignalVec, Styled,
    style::{Display, Property},
};
use anyhow::Result;
use std::rc::Rc;

/// A nonempty stack of routes. Each push owns a distinct page, even for equal routes.
pub struct NavigationStack<R> {
    pages: SignalVec<R>,
}

impl<R> Copy for NavigationStack<R> {}
impl<R> Clone for NavigationStack<R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl Context<'_> {
    /// Creates a stack in the current scope. Own it above the pages it controls.
    pub fn navigation_stack<R: 'static>(&mut self, root: R) -> NavigationStack<R> {
        NavigationStack {
            pages: self.signal_vec([root]),
        }
    }
}

impl<R: 'static> NavigationStack<R> {
    /// Borrows the active route, including changes made before the next layout.
    pub fn current<'a>(self, cx: &'a Context<'_>) -> Result<&'a R> {
        let pages = self.pages.items(cx)?;
        cx.read(pages[pages.len() - 1])
    }

    /// Whether Back can reveal a previous page.
    pub fn can_pop(self) -> Property<bool> {
        self.pages.order.map(|pages| pages.len() > 1)
    }

    /// Opens a new page, keeping earlier pages mounted.
    pub fn push(self, route: R, cx: &mut Context<'_>) -> Result<()> {
        self.pages.push(route, cx)?;
        Ok(())
    }

    /// Replaces just the current page, including its local state.
    pub fn replace(self, route: R, cx: &mut Context<'_>) -> Result<()> {
        let len = self.pages.items(cx)?.len();
        self.pages.splice(len - 1..len, [route], cx)
    }

    /// Returns to the previous page. At the root this does nothing.
    pub fn pop(self, cx: &mut Context<'_>) -> Result<()> {
        let len = self.pages.items(cx)?.len();
        if len > 1 {
            self.pages.remove(len - 1, cx)?;
        }
        Ok(())
    }

    /// Removes all pages above the root in one update.
    pub fn pop_to_root(self, cx: &mut Context<'_>) -> Result<()> {
        let len = self.pages.items(cx)?.len();
        self.pages.splice(1..len, [], cx)
    }

    /// Builds each page once on attachment. The top page receives system Back.
    /// Give the host a viewport and use `.flex_1()` for content that fills it.
    pub fn host<E: IntoElement + 'static>(self, build: impl Fn(&R) -> E + 'static) -> Div {
        let build = Rc::new(build);
        div()
            .overflow_hidden()
            .keyed_children(self.pages, move |page| {
                let build = build.clone();
                let content = AnyElement(Box::new(move |target, cx, units| {
                    let child = build(cx.read(page)?).into_element();
                    (child.0)(target, cx, units)
                }));
                div()
                    .w_full()
                    .h_full()
                    .items_stretch()
                    .display(self.pages.order.map(move |pages| {
                        if pages.last() == Some(&page) {
                            Display::Block
                        } else {
                            Display::None
                        }
                    }))
                    .on_back(self.can_pop(), move |event, cx| {
                        if event == BackEvent::Committed {
                            self.pop(cx)?;
                        }
                        Ok(())
                    })
                    .child(content)
            })
    }
}
