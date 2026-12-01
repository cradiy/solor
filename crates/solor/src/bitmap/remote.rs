//! Live URL requests shared by the mounted image elements of a UI.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod native;

use crate::{Context, ImageAsset, Signal, TaskScope, Url};
use anyhow::{Result, ensure};
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::sync::Arc;
use std::{
    cell::{OnceCell, RefCell},
    collections::{HashMap, HashSet},
    rc::{Rc, Weak},
    time::Duration,
};

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);

type Images = RefCell<HashMap<Url, Weak<Request>>>;
type ImageSignal = Signal<Option<ImageAsset>>;

#[derive(Default)]
pub(crate) struct RemoteImages {
    images: OnceCell<Rc<Images>>,
}

struct Request {
    cache: Weak<Images>,
    url: Url,
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    lifetime: Arc<()>,
    scope: TaskScope,
    pixels: OnceCell<ImageAsset>,
    listeners: RefCell<HashSet<ImageSignal>>,
}

impl Request {
    fn forget(&self) {
        if let Some(cache) = self.cache.upgrade() {
            let mut cache = cache.borrow_mut();
            if cache
                .get(&self.url)
                .is_some_and(|entry| std::ptr::eq(entry.as_ptr(), self))
            {
                cache.remove(&self.url);
            }
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        self.forget();
    }
}

pub(crate) struct Subscription {
    request: Rc<Request>,
    pub(crate) signal: ImageSignal,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.request.listeners.borrow_mut().remove(&self.signal);
    }
}

impl RemoteImages {
    pub(crate) fn subscribe(&self, mut url: Url, cx: &mut Context<'_>) -> Result<Subscription> {
        ensure!(
            matches!(url.scheme(), "http" | "https"),
            "expected an HTTP or HTTPS image URL"
        );
        url.set_fragment(None);
        let images = self.images.get_or_init(Default::default);
        let existing = images.borrow().get(&url).and_then(Weak::upgrade);
        let request = existing.unwrap_or_else(|| {
            let request = Rc::new(Request {
                cache: Rc::downgrade(images),
                url: url.clone(),
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                lifetime: Arc::default(),
                scope: TaskScope::default(),
                pixels: OnceCell::new(),
                listeners: RefCell::default(),
            });
            let weak = Rc::downgrade(&request);
            images.borrow_mut().insert(url.clone(), weak.clone());
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            let lifetime = Arc::downgrade(&request.lifetime);
            cx.tasks.spawn_in(&request.scope, async move |cx| {
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                let result = cx
                    .blocking_when_ready(move || native::download(url, lifetime))
                    .await;
                #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                let result = download(url).await;
                if let Some(request) = weak.upgrade() {
                    match result {
                        Ok(asset) => {
                            for signal in request.listeners.borrow().iter().copied() {
                                cx.set(signal, Some(asset.clone()))?;
                            }
                            request.pixels.set(asset).expect("one download per request");
                        }
                        Err(error) => {
                            request.forget();
                            log::warn!("remote image load failed: {error}");
                        }
                    }
                }
                Ok(())
            });
            request
        });
        let signal = cx.signal(request.pixels.get().cloned());
        request.listeners.borrow_mut().insert(signal);
        Ok(Subscription { request, signal })
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
async fn download(url: Url) -> Result<ImageAsset> {
    let bytes = solor_io::web::fetch_bytes(
        url.as_str(),
        super::decode::ENCODED_LIMIT as usize,
        DOWNLOAD_TIMEOUT,
    )
    .await?;
    match super::web_decode::decode(&bytes).await? {
        Some(asset) => Ok(asset),
        None => ImageAsset::from_download(&bytes),
    }
}
