use super::{DeviceSize, Request, SvgAsset, Tree, render_crop};
use crate::web_worker;
use js_sys::Uint8Array;
use std::{cell::RefCell, io};
use wasm_bindgen::JsCast;

thread_local! {
    static LAST_SOURCE: RefCell<Option<Tree>> = const { RefCell::new(None) };
}

impl Request {
    pub(super) async fn run(&self) -> io::Result<Vec<u8>> {
        let raster = &self.raster;
        let [w, h] = raster.viewport;
        let [x, y] = raster.offset;
        let crop = [w, h, x, y, raster.width.into(), raster.height.into()];
        let source = raster
            .tree
            .0
            .upgrade()
            .ok_or_else(|| io::Error::other("SVG source released"))?;
        let tree = &raster.tree;
        let data = web_worker::run(&web_worker::SVG, move || {
            let reuse = LAST_SOURCE.take().as_ref() == Some(tree);
            web_worker::raster(&source.source, reuse, &crop, self.mask)
        })
        .await?;
        let pixels = data
            .dyn_into::<Uint8Array>()
            .map_err(|_| io::Error::other("SVG worker unavailable"))?;
        let channels = if self.mask { 1 } else { 4 };
        if u64::from(pixels.length())
            != u64::from(raster.width) * u64::from(raster.height) * channels
        {
            return Err(io::Error::other("invalid SVG worker raster length"));
        }
        LAST_SOURCE.set(Some(raster.tree.clone()));
        Ok(pixels.to_vec())
    }
}

/// Entry point linked into the Web worker by cargo-solor.
pub fn rasterize(bytes: &[u8], crop: &[u64], mask: bool) -> io::Result<Vec<u8>> {
    thread_local! {
        static DOCUMENT: RefCell<Option<usvg::Tree>> = const { RefCell::new(None) };
    }
    let &[w, h, x, y, width, height] = crop else {
        return Err(io::Error::other("invalid SVG crop"));
    };
    DOCUMENT.with_borrow_mut(|cached| {
        if !bytes.is_empty() {
            *cached = Some(SvgAsset::parse(bytes).map_err(io::Error::other)?);
        }
        let tree = cached
            .as_ref()
            .ok_or_else(|| io::Error::other("missing SVG document"))?;
        let size = DeviceSize {
            width: width.try_into().map_err(io::Error::other)?,
            height: height.try_into().map_err(io::Error::other)?,
        };
        render_crop(tree, [w, h], [x, y], size, mask)
    })
}
