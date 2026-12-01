use crate::AnyElement;
use anyhow::{Context, Result};
use std::{any::Any, cell::RefCell};

thread_local! {
    static CALLS: RefCell<Vec<PageCall>> = const { RefCell::new(Vec::new()) };
}

struct PageCall {
    name: &'static str,
    arguments: Option<Box<dyn Any>>,
    result: Option<Result<AnyElement>>,
}

struct PageScope;

impl Drop for PageScope {
    fn drop(&mut self) {
        drop(CALLS.with(|calls| calls.borrow_mut().pop()));
    }
}

/// Loads the page and transfers its arguments within the current Solor instance.
#[cfg(all(feature = "web-split", target_arch = "wasm32", target_os = "unknown"))]
pub async fn load_page<A: 'static>(name: &'static str, arguments: A) -> Result<AnyElement> {
    let entry = solor_io::web::prepare_page(name).await?;
    with_page(name, arguments, entry)
}

fn with_page<A: 'static>(
    name: &'static str,
    arguments: A,
    entry: impl FnOnce() -> Result<()>,
) -> Result<AnyElement> {
    CALLS.with(|calls| {
        calls.borrow_mut().push(PageCall {
            name,
            arguments: Some(Box::new(arguments)),
            result: None,
        });
    });
    let _scope = PageScope;
    entry()?;
    CALLS
        .with(|calls| {
            calls
                .borrow_mut()
                .last_mut()
                .and_then(|call| call.result.take())
        })
        .with_context(|| format!("Web page {name} returned without an element"))?
}

/// Runs the factory using the arguments of the current synchronous page call.
pub fn complete_page<A: 'static>(name: &str, factory: impl FnOnce(A) -> AnyElement) {
    let arguments = CALLS.with(|calls| {
        calls
            .borrow_mut()
            .last_mut()
            .filter(|call| call.name == name)?
            .arguments
            .take()
    });
    if let Some(arguments) = arguments {
        // A factory can call into the browser. Keep the stack unborrowed
        // while the factory runs so a reentrant call can use its own slot.
        let result = arguments
            .downcast::<A>()
            .ok()
            .with_context(|| format!("invalid arguments for Web page {name}"))
            .map(|arguments| factory(*arguments));
        CALLS.with(|calls| {
            if let Some(call) = calls
                .borrow_mut()
                .last_mut()
                .filter(|call| call.name == name)
            {
                call.result = Some(result);
            }
        });
    }
}

#[cfg(test)]
#[path = "../tests/unit/web_pages.rs"]
mod tests;
