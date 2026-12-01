use super::{ExportAvailability, FileHandle, FileSelection, Result};
use solor::{SharedString, Ui};
use std::{
    path::Path,
    sync::{Arc, mpsc},
    task::{Wake, Waker},
    time::Duration,
};

struct WakeHost(mpsc::Sender<()>);

impl Wake for WakeHost {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }
}

#[test]
fn the_latest_selection_keeps_its_rows_and_read_result() -> Result<()> {
    let mut ui = Ui::new();
    let selection = FileSelection {
        rows: ui.context().signal(Vec::new()),
        export_availability: ui.context().signal(ExportAvailability::Empty),
        summary: ui.context().signal(SharedString::from("0 files")),
        list: Default::default(),
        revision: Default::default(),
    };
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).to_owned();
    let file = directory.join("Cargo.toml");
    let size = file.metadata()?.len();
    let (notify, wakes) = mpsc::channel();
    let waker = Waker::from(Arc::new(WakeHost(notify)));
    let (done, completed) = mpsc::channel();
    for path in [directory, file.clone()] {
        let selection = selection.clone();
        let done = done.clone();
        ui.context().spawn(async move |cx| {
            selection
                .show(vec![FileHandle::from_path(path)], &cx)
                .await?;
            done.send(())?;
            Ok(())
        });
    }

    let mut finished = 0;
    while finished < 2 {
        ui.poll_tasks(&waker)?;
        finished += completed.try_iter().count();
        if finished < 2 {
            wakes.recv_timeout(Duration::from_secs(5))?;
        }
    }
    let cx = ui.context();
    let rows = cx.read(selection.rows)?;
    assert!(*cx.read(selection.export_availability)? == ExportAvailability::Ready);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1.path(), Some(file.as_path()));
    assert_eq!(
        cx.read(selection.summary)?.as_ref(),
        format!("1 file - Read {size} bytes from first file"),
    );
    Ok(())
}
