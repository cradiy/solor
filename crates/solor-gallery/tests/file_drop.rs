//! Native and embedded drop recipient selection across the accepted frame.
use std::{cell::RefCell, path::PathBuf, rc::Rc};

use anyhow::Result;
use solor::{
    Styled, Ui, component, div,
    layout::{Origin, Size},
    platform::WindowHandler,
    px,
    raster::RasterScale,
};
use solor_io::FileHandle;
use solor_render_cpu::CpuWindow;

#[test]
fn a_drop_uses_the_nearest_listener_compatible_with_the_host() -> Result<()> {
    let results = Rc::new(RefCell::new(Vec::new()));
    let received = results.clone();
    let mut window = CpuWindow::mount(
        Ui::new(),
        component(move |_| {
            let paths = received.clone();
            let files = received.clone();
            div()
                .on_drop_files(move |items, _| {
                    files.borrow_mut().push(("handle", items[0].name().into()));
                    Ok(())
                })
                .child(div().size(px(20.)).on_file_drop(move |items, _| {
                    paths.borrow_mut().push(("path", items[0].clone()));
                    Ok(())
                }))
        }),
    )?;
    let position = Origin {
        x: px(5.),
        y: px(5.),
    };
    assert!(window.file_handle_drop_target(position).is_none());
    window.frame(
        Size {
            width: px(40.),
            height: px(40.),
        },
        RasterScale::ONE,
    )?;
    window.frame_submitted()?;

    let native = window.file_drop_target(position).expect("path target");
    let embedded = window
        .file_handle_drop_target(position)
        .expect("handle target");
    assert_ne!(native, embedded);
    assert!(window.drop_files(native, &[PathBuf::from("native.png")])?);
    assert!(window.drop_file_handles(embedded, &[FileHandle::from_path("web.png")])?);
    assert!(window.drop_files(embedded, &[PathBuf::from("native-handle.png")])?);
    assert_eq!(
        *results.borrow(),
        [
            ("path", PathBuf::from("native.png")),
            ("handle", PathBuf::from("web.png")),
            ("handle", PathBuf::from("native-handle.png")),
        ]
    );
    Ok(())
}
