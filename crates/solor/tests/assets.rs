//! Resource pack composition and lookup through mounted elements.
use anyhow::Result;
use solor::{AssetSource, Assets, Ui, component, div, svg};
use std::{borrow::Cow, cell::Cell, rc::Rc};

const MARK: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" width="3" height="2"><path d="M0 0h3v2Z"/></svg>"#;

struct Library(Rc<Cell<usize>>);

impl AssetSource for Library {
    fn svg(&self, _: &str) -> Result<Option<Cow<'_, [u8]>>> {
        self.0.set(self.0.get() + 1);
        Ok(Some(MARK.into()))
    }
}

struct Theme;
impl AssetSource for Theme {
    fn svg(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>> {
        match name {
            "theme/mark" => Ok(Some(MARK.into())),
            "broken" => anyhow::bail!("theme unavailable"),
            _ => Ok(None),
        }
    }
}

#[test]
fn shared_windows_resolve_live_icons_once_and_respect_pack_priority() -> Result<()> {
    let calls = Rc::new(Cell::new(0));
    let assets = Assets::from((Theme, Library(calls.clone())));
    let mut first = Ui::new().with_assets(assets.clone());
    let mut second = Ui::new().with_assets(assets);
    assert_eq!(calls.get(), 0);
    let left = first.mount(component(|_| {
        div().child(svg("theme/mark")).child(svg("/mark"))
    }))?;
    let right = second.mount(component(|_| svg("/mark")))?;
    assert_eq!(calls.get(), 1);
    let failure = second.mount(component(|_| svg("broken"))).unwrap_err();
    assert!(format!("{failure:#}").contains("theme unavailable"));
    assert_eq!(calls.get(), 1);
    first.unmount(left)?;
    second.unmount(right)?;
    second.mount(component(|_| svg("/mark")))?;
    assert_eq!(calls.get(), 2);
    Ok(())
}

#[cfg(feature = "png")]
#[test]
fn named_file_and_encoded_sources_render_the_same_pixels() -> Result<()> {
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    use solor::{Draw, Fill, ImageCache, ImageResource, Styled, image, layout::Size, px};
    use std::{fs, path::PathBuf};

    struct Photos {
        path: PathBuf,
        encoded: Vec<u8>,
    }
    impl AssetSource for Photos {
        fn image(&self, name: &str) -> Result<Option<ImageResource<'_>>> {
            Ok(match name {
                "cover" => Some(ImageResource::Path(self.path.as_path().into())),
                "/embedded" => Some(ImageResource::Bytes(self.encoded.as_slice().into())),
                _ => None,
            })
        }
    }
    let mut encoded = Vec::new();
    PngEncoder::new(&mut encoded).write_image(
        &[90, 60, 30, 255],
        1,
        1,
        ExtendedColorType::Rgba8,
    )?;
    let path = std::env::temp_dir().join(format!("solor-assets-test-{}.png", std::process::id()));
    std::io::Write::write_all(&mut fs::File::create_new(&path)?, &encoded)?;
    let mut ui = Ui::new().with_assets(Photos {
        path: path.clone(),
        encoded: encoded.clone(),
    });
    let file_path = path.clone();
    let view = ui.mount(component(move |_| {
        div()
            .items_start()
            .child(image("cover"))
            .child(image("/embedded"))
            .child(image(file_path.as_path()))
            .child(image(encoded))
    }))?;
    ui.layout(
        view,
        Size {
            width: px(10.),
            height: px(10.),
        },
    )?;
    let frame = ui.record_frame(view)?;
    let mut cache = ImageCache::default();
    let mut files = 0;
    let mut painted = 0;
    for draw in frame.draws() {
        if let Draw::Fill { fill, .. } = draw {
            files += usize::from(matches!(fill, Fill::ImageFile(_)));
            if let Fill::Image(bitmap) = cache.resolve(fill)?.as_ref() {
                assert_eq!(bitmap.asset().readback()?.pixels(), &[[90, 60, 30, 255]]);
                painted += 1;
            }
        }
    }
    fs::remove_file(path)?;
    assert_eq!((files, painted), (2, 4));
    Ok(())
}

#[cfg(feature = "png")]
#[test]
fn large_file_uses_intrinsic_dimensions_before_pixel_decode() -> Result<()> {
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    use solor::{Fill, ImageCache, ImageFile, Styled, image, layout::Size, px};
    use std::fs;
    let path = std::env::temp_dir().join(format!("solor-sparse-image-{}.png", std::process::id()));
    let fill = Fill::from(ImageFile::new(path.clone()));
    let mut file = fs::File::create_new(&path)?;
    PngEncoder::new(&mut file).write_image(&[0; 24], 3, 2, ExtendedColorType::Rgba8)?;
    file.set_len(3_u64 << 30)?;
    drop(file);
    let source = path.clone();
    let mut ui = Ui::new();
    let view = ui.mount(component(move |_| div().items_start().child(image(source))))?;
    ui.layout(
        view,
        Size {
            width: px(100.),
            height: px(100.),
        },
    )?;
    let child = ui.children(view, ui.root(view)?)?.next().unwrap();
    let size = ui.geometry(view, child).unwrap().metrics.size;
    let err = ImageCache::default().resolve(&fill).unwrap_err();
    fs::remove_file(path)?;
    assert_eq!(
        size,
        Size {
            width: px(3.),
            height: px(2.)
        }
    );
    assert!(format!("{err:#}").contains("encoded image exceeds"));
    Ok(())
}

#[test]
fn dynamic_svg_resource_name_switches_reuses_cache_and_handles_empty_or_missing() -> Result<()> {
    use solor::{Draw, SharedString, Styled, layout::Size, px};

    const SMALL: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="3" height="2"><path d="M0 0h3v2Z"/></svg>"#;
    const LARGE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="5" height="4"><path d="M0 0h5v4Z"/></svg>"#;

    struct Icons {
        loads: Rc<Cell<usize>>,
    }

    impl AssetSource for Icons {
        fn svg(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>> {
            self.loads.set(self.loads.get() + 1);
            Ok(match name {
                "icon/small" => Some(SMALL.into()),
                "icon/large" => Some(LARGE.into()),
                _ => None,
            })
        }
    }

    #[derive(Clone, PartialEq, Eq)]
    struct IconState {
        name: SharedString,
        tick: u32,
    }

    let loads = Rc::new(Cell::new(0));
    let mut ui = Ui::new().with_assets(Icons {
        loads: Rc::clone(&loads),
    });
    let icon_name = ui.context().signal("icon/small");
    let state = ui.context().signal(IconState {
        name: SharedString::from("icon/small"),
        tick: 0,
    });

    let view = ui.mount(component(move |_| {
        div()
            .items_start()
            .child(svg(icon_name))
            .child(svg(state.map(|s| s.name.clone())))
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(100.0),
            height: px(100.0),
        },
    )?;

    // Both elements reference "icon/small": Assets cache parses it once.
    assert_eq!(loads.get(), 1);
    let children: Vec<_> = ui.children(view, ui.root(view)?)?.collect();
    assert_eq!(
        ui.geometry(view, children[0]).unwrap().metrics.size,
        Size {
            width: px(3.0),
            height: px(2.0),
        }
    );
    let frame = ui.record_frame(view)?;
    let svg_sizes: Vec<Size> = frame
        .draws()
        .iter()
        .filter_map(|draw| match draw {
            Draw::Svg { size, .. } => Some(*size),
            _ => None,
        })
        .collect();
    assert_eq!(
        svg_sizes,
        [
            Size {
                width: px(3.0),
                height: px(2.0),
            },
            Size {
                width: px(3.0),
                height: px(2.0),
            },
        ]
    );

    // Unrelated field edit keeps the same cached SvgAsset and skips repaint invalidation.
    let mut repaints = Vec::new();
    ui.collect_repaints(view, &mut repaints)?;
    repaints.clear();
    ui.context().set(
        state,
        IconState {
            name: SharedString::from("icon/small"),
            tick: 1,
        },
    )?;
    ui.flush()?;
    ui.collect_repaints(view, &mut repaints)?;
    assert!(repaints.is_empty());
    assert_eq!(loads.get(), 1);

    // Switch first icon to "icon/large": size updates from 3x2 to 5x4.
    ui.context().set(icon_name, "icon/large")?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(100.0),
            height: px(100.0),
        },
    )?;
    assert_eq!(loads.get(), 2);
    assert_eq!(
        ui.geometry(view, children[0]).unwrap().metrics.size,
        Size {
            width: px(5.0),
            height: px(4.0),
        }
    );

    // Empty name and missing resource name gracefully render empty without failing flush.
    ui.context().set(icon_name, "")?;
    ui.context().set(
        state,
        IconState {
            name: SharedString::from("icon/missing"),
            tick: 2,
        },
    )?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(100.0),
            height: px(100.0),
        },
    )?;
    let frame = ui.record_frame(view)?;
    assert!(
        frame
            .draws()
            .iter()
            .all(|draw| !matches!(draw, Draw::Svg { .. }))
    );

    // Switching back to a registered icon restores rendering cleanly.
    ui.context().set(icon_name, "icon/large")?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(100.0),
            height: px(100.0),
        },
    )?;
    let frame = ui.record_frame(view)?;
    let restored: Vec<Size> = frame
        .draws()
        .iter()
        .filter_map(|draw| match draw {
            Draw::Svg { size, .. } => Some(*size),
            _ => None,
        })
        .collect();
    assert_eq!(
        restored,
        [Size {
            width: px(5.0),
            height: px(4.0),
        }]
    );
    Ok(())
}
