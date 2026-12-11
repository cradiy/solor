use crate::{INK, LILAC, LINE, MUTED, activation_button, label, mode_color, rule, theme_color};
use anyhow::Result;
use solor::{
    AsyncContext, Div, IntoElement, ListScrollHandle, ScrollAlignment, SharedString, Signal,
    Styled, component, div, layout::Origin, px, rgb, style::Cursor, text, uniform_list,
};
use solor_io::{DirectoryEntryKind, FileHandle, FileSystem, LocationHandle, SystemLocation};
use solor_platform::{FilePickerOptions, PickerOptions, export_file, pick_directory, pick_files};
use solor_widgets::scrollbar;
use std::{
    cell::Cell,
    ffi::OsStr,
    io::ErrorKind,
    path::{Path, PathBuf},
    rc::Rc,
};

#[cfg(test)]
#[path = "../tests/unit/files.rs"]
mod tests;

const READ_LIMIT: usize = 4 * 1024 * 1024;
const STORAGE_SAMPLE: &str = "Saved in app storage";

#[derive(Clone, Copy)]
enum StorageAction {
    Load,
    Save,
    Delete,
}

async fn storage_sample(action: StorageAction) -> Result<SharedString> {
    let data = FileSystem::current("dev.solor.gallery")?
        .location(SystemLocation::AppData)
        .await?;
    let file = data.file("files/sample.txt")?;
    let result = match action {
        StorageAction::Load => file.read().await,
        StorageAction::Save => {
            data.create_dir("files").await?;
            file.write(STORAGE_SAMPLE.as_bytes().to_vec()).await?;
            file.read().await
        }
        StorageAction::Delete => file.delete().await.map(|()| Vec::new()),
    };
    match result {
        Ok(bytes) if !bytes.is_empty() => Ok(String::from_utf8(bytes)?.into()),
        Ok(_) => Ok("No saved sample".into()),
        Err(error)
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|error| error.kind() == ErrorKind::NotFound) =>
        {
            Ok("No saved sample".into())
        }
        Err(error) => Err(error),
    }
}

async fn update_storage(
    action: StorageAction,
    status: Signal<SharedString>,
    busy: Signal<bool>,
    cx: AsyncContext,
) -> Result<()> {
    let message = match storage_sample(action).await {
        Ok(message) => message,
        Err(error) => {
            log::warn!("Gallery app storage: {error:#}");
            "App storage operation failed".into()
        }
    };
    cx.set(status, message)?;
    cx.set(busy, false)
}

fn app_storage() -> impl IntoElement {
    component(|cx| {
        let status = cx.signal(SharedString::from("Checking app storage…"));
        let busy = cx.signal(true);
        let btn_bg = mode_color(cx, rgb(0xe9ede3), "muted_surface");
        let muted = theme_color(cx, "foreground_secondary", MUTED);
        cx.spawn(move |cx| update_storage(StorageAction::Load, status, busy, cx));
        let button = move |title, action| {
            activation_button(
                div()
                    .px(px(12.))
                    .py(px(6.))
                    .rounded_md()
                    .bg(btn_bg)
                    .child(label(title, 14., 20.)),
                None,
                move |cx| {
                    if !*cx.read(busy)? {
                        cx.set(busy, true)?;
                        cx.spawn(move |cx| update_storage(action, status, busy, cx));
                    }
                    Ok(())
                },
            )
        };
        div()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(label("App storage", 17., 26.))
            .child(button("Save sample", StorageAction::Save))
            .child(button("Delete sample", StorageAction::Delete))
            .child(text(status).text_size(px(13.)).text_color(muted))
    })
}

#[derive(Clone)]
struct FileSelection {
    rows: Signal<Vec<(usize, FileRow)>>,
    export_availability: Signal<ExportAvailability>,
    summary: Signal<SharedString>,
    list: ListScrollHandle,
    revision: Rc<Cell<u64>>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum FileRow {
    Selected(FileHandle),
    Relative(PathBuf),
}

impl FileRow {
    fn name(&self) -> &OsStr {
        match self {
            Self::Selected(file) => file.name(),
            Self::Relative(path) => path.file_name().unwrap_or(path.as_os_str()),
        }
    }

    fn path(&self) -> Option<&Path> {
        match self {
            Self::Selected(file) => file.path(),
            Self::Relative(path) => Some(path),
        }
    }

    fn exported_name(&self) -> &OsStr {
        match self {
            Self::Selected(file) => file.name(),
            Self::Relative(path) => path.as_os_str(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExportAvailability {
    Empty,
    Ready,
}

impl From<ExportAvailability> for Cursor {
    fn from(value: ExportAvailability) -> Self {
        match value {
            ExportAvailability::Empty => Self::Default,
            ExportAvailability::Ready => Self::Pointer,
        }
    }
}

impl From<ExportAvailability> for f32 {
    fn from(value: ExportAvailability) -> Self {
        match value {
            ExportAvailability::Empty => 0.55,
            ExportAvailability::Ready => 1.,
        }
    }
}

impl FileSelection {
    fn advance_revision(&self) -> u64 {
        let next = self.revision.get().wrapping_add(1);
        self.revision.set(next);
        next
    }

    async fn show(&self, files: Vec<FileHandle>, cx: &AsyncContext) -> Result<()> {
        let Some(first) = files.first().cloned() else {
            return Ok(());
        };
        let rows = files
            .into_iter()
            .map(FileRow::Selected)
            .enumerate()
            .collect();
        self.show_rows(rows, first.read_limited(READ_LIMIT), cx)
            .await
    }

    async fn show_directory(
        &self,
        directory: LocationHandle,
        revision: u64,
        cx: &AsyncContext,
    ) -> Result<()> {
        let paths = directory_files(&directory).await?;
        if self.revision.get() != revision {
            return Ok(());
        }
        let first = paths.first().cloned();
        let rows = paths
            .into_iter()
            .map(FileRow::Relative)
            .enumerate()
            .collect();
        let read_first = async move {
            if let Some(path) = first {
                return directory
                    .open_file(path)
                    .await?
                    .read_limited(READ_LIMIT)
                    .await;
            }
            Ok(Vec::new())
        };
        self.show_rows(rows, read_first, cx).await
    }

    async fn show_rows(
        &self,
        rows: Vec<(usize, FileRow)>,
        read_first: impl Future<Output = Result<Vec<u8>>>,
        cx: &AsyncContext,
    ) -> Result<()> {
        let empty = rows.is_empty();
        let count = file_count(rows.len());
        let revision = self.advance_revision();
        cx.set(self.rows, rows)?;
        if empty {
            cx.set(self.export_availability, ExportAvailability::Empty)?;
            return cx.set(self.summary, count);
        }
        cx.set(self.export_availability, ExportAvailability::Ready)?;
        cx.set(
            self.summary,
            format!("{count} - Reading first file...").into(),
        )?;
        self.list.scroll_to(0, ScrollAlignment::Top);

        let result = read_first.await;
        if self.revision.get() == revision {
            let message = match result {
                Ok(bytes) => format!("{count} - Read {} bytes from first file", bytes.len()),
                Err(error)
                    if error
                        .downcast_ref::<std::io::Error>()
                        .map(std::io::Error::kind)
                        == Some(ErrorKind::FileTooLarge) =>
                {
                    format!(
                        "{count} - First file exceeds {} MiB",
                        READ_LIMIT / (1024 * 1024)
                    )
                }
                Err(error) => {
                    log::warn!("Could not read selected file: {error}");
                    format!("{count} - Could not read first file")
                }
            };
            cx.set(self.summary, message.into())?;
        }
        Ok(())
    }
}

async fn directory_files(directory: &LocationHandle) -> Result<Vec<PathBuf>> {
    let mut directories = vec![PathBuf::new()];
    let mut files = Vec::new();
    while let Some(path) = directories.pop() {
        for entry in directory.read_dir(&path).await? {
            match entry.kind {
                DirectoryEntryKind::File => files.push(path.join(entry.name)),
                DirectoryEntryKind::Directory => directories.push(path.join(entry.name)),
                DirectoryEntryKind::Symlink | DirectoryEntryKind::Other => {}
            }
        }
    }
    files.sort_unstable();
    Ok(files)
}

pub(super) fn file_drop(compact: bool) -> impl IntoElement {
    component(move |cx| {
        let selection = FileSelection {
            rows: cx.signal(Vec::new()),
            export_availability: cx.signal(ExportAvailability::Empty),
            summary: cx.signal(SharedString::from("0 files")),
            list: ListScrollHandle::new(),
            revision: Rc::new(Cell::new(0)),
        };
        let prompt = cx.signal(SharedString::from("Drop files here"));
        let drop_hover = cx.signal(false);
        let rest_surface = mode_color(cx, rgb(0xe9ede3), "surface");
        let hover_surface = mode_color(cx, LILAC, "primary_subtle");
        let surface = cx
            .derived(move |r| {
                Ok(if *r.read(drop_hover)? {
                    *r.read(hover_surface)?
                } else {
                    *r.read(rest_surface)?
                })
            })
            .expect("drop surface");
        let secondary_bg = mode_color(cx, rgb(0xe9ede3), "muted_surface");
        let primary_bg = mode_color(cx, LILAC, "primary_subtle");
        let primary_fg = theme_color(cx, "primary_foreground", INK);
        let muted = theme_color(cx, "foreground_secondary", MUTED);
        let row_line = theme_color(cx, "edge", LINE);
        let icon_fg = theme_color(cx, "foreground", INK);
        let picker_selection = selection.clone();
        let folder_selection = selection.clone();
        let drop_selection = selection.clone();
        let choosing = cx.signal(false);
        let exporting = cx.signal(false);
        let rows = selection.rows;
        let export = activation_button(
            div()
                .px(px(12.))
                .py(px(6.))
                .rounded_md()
                .bg(secondary_bg)
                .opacity(selection.export_availability)
                .child(label("Export list", 14., 20.)),
            None,
            move |cx| {
                let files = cx.read(rows)?;
                if files.is_empty() || *cx.read(exporting)? {
                    return Ok(());
                }
                let mut contents = Vec::new();
                for (_, file) in files {
                    contents.extend_from_slice(file.exported_name().to_string_lossy().as_bytes());
                    contents.push(b'\n');
                }
                cx.set(exporting, true)?;
                cx.spawn(move |cx| async move {
                    let result = export_file("solor-files.txt", contents).await;
                    cx.set(exporting, false)?;
                    result.map(drop)
                });
                Ok(())
            },
        )
        .cursor(selection.export_availability);
        let choose = activation_button(
            div()
                .px(px(12.))
                .py(px(6.))
                .rounded_md()
                .bg(primary_bg)
                .text_color(primary_fg)
                .child(label("Choose images", 14., 20.)),
            None,
            move |cx| {
                if *cx.read(choosing)? {
                    return Ok(());
                }
                cx.set(choosing, true)?;
                let selection = picker_selection.clone();
                let revision = selection.revision.get();
                cx.spawn(move |cx| async move {
                    let options = FilePickerOptions::default()
                        .title("Select images")
                        .accept_label("Select")
                        .filter("Images", ["png", "jpg", "jpeg", "webp"]);
                    let result = pick_files(options).await;
                    cx.set(choosing, false)?;
                    match result {
                        Ok(files) => selection.show(files, &cx).await?,
                        Err(error) => {
                            log::warn!("Could not open file picker: {error:#}");
                            if selection.revision.get() == revision {
                                cx.set(selection.summary, "File picker unavailable".into())?;
                            }
                        }
                    }
                    Ok(())
                });
                Ok(())
            },
        );
        let choose_folder = activation_button(
            div()
                .px(px(12.))
                .py(px(6.))
                .rounded_md()
                .bg(primary_bg)
                .text_color(primary_fg)
                .child(label("Choose folder", 14., 20.)),
            None,
            move |cx| {
                if *cx.read(choosing)? {
                    return Ok(());
                }
                cx.set(choosing, true)?;
                let selection = folder_selection.clone();
                let mut revision = selection.revision.get();
                cx.spawn(move |cx| async move {
                    let options = PickerOptions::default().title("Select a folder");
                    let result = async {
                        if let Some(directory) = pick_directory(options).await?
                            && selection.revision.get() == revision
                        {
                            revision = selection.advance_revision();
                            cx.set(selection.summary, "Reading folder...".into())?;
                            selection.show_directory(directory, revision, &cx).await?;
                        }
                        Ok::<(), anyhow::Error>(())
                    }
                    .await;
                    cx.set(choosing, false)?;
                    if let Err(error) = result {
                        log::warn!("Could not import directory: {error:#}");
                        if selection.revision.get() == revision {
                            cx.set(selection.summary, "Could not read folder".into())?;
                        }
                    }
                    Ok(())
                });
                Ok(())
            },
        );

        let target = div()
            .h(px(if compact { 120. } else { 154. }))
            .items_center()
            .justify_center()
            .gap(px(10.))
            .rounded(px(16.))
            .bg(surface)
            .child(tray_icon(icon_fg))
            .child(text(prompt).text_size(px(20.)).line_height(px(28.)))
            .on_file_drop_hover(move |over, cx| {
                cx.set(drop_hover, over)?;
                cx.set(
                    prompt,
                    if over {
                        "Release to drop"
                    } else {
                        "Drop files here"
                    }
                    .into(),
                )
            })
            .on_drop_files(move |files, cx| {
                let selection = drop_selection.clone();
                let files = files.to_vec();
                cx.spawn(move |cx| async move { selection.show(files, &cx).await });
                Ok(())
            });

        div()
            .flex_1()
            .items_stretch()
            .p(px(if compact { 14. } else { 22. }))
            .gap(px(12.))
            .child(
                div()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        label(
                            "Files",
                            if compact { 28. } else { 33. },
                            if compact { 36. } else { 44. },
                        )
                        .letter_spacing(px(-1.3)),
                    )
                    .child(
                        div()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(export)
                            .child(choose)
                            .child(choose_folder),
                    ),
            )
            .child(target)
            .child(app_storage())
            .child(
                div()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(label("Selected files", 17., 26.))
                    .child(text(selection.summary).text_size(px(13.)).text_color(muted)),
            )
            .child(rule())
            .child(
                div()
                    .flex_1()
                    .flex_row()
                    .items_stretch()
                    .child(
                        uniform_list(selection.rows, px(52.), move |(_, file)| {
                            file_row(&file, row_line, muted)
                        })
                        .scroll_handle(&selection.list)
                        .flex_1(),
                    )
                    .child(scrollbar(&selection.list).ml(px(-12.))),
            )
    })
}

fn file_count(n: usize) -> SharedString {
    format!("{n} {}", if n == 1 { "file" } else { "files" }).into()
}

fn file_row(file: &FileRow, line: Signal<solor::Rgba>, muted: Signal<solor::Rgba>) -> Div {
    let name = file.name().to_string_lossy();
    let directory = file
        .path()
        .and_then(Path::parent)
        .unwrap_or(Path::new(""))
        .to_string_lossy();
    div()
        .items_stretch()
        .justify_center()
        .pr(px(14.))
        .border_b(px(1.))
        .border_color(line)
        .child(
            text(name.into_owned())
                .text_size(px(15.))
                .line_height(px(21.))
                .truncate(),
        )
        .child(
            text(directory.into_owned())
                .text_size(px(12.))
                .line_height(px(17.))
                .text_color(muted)
                .truncate()
                .text_ellipsis_middle(),
        )
}

fn tray_icon(ink: Signal<solor::Rgba>) -> Div {
    div().size(px(30.)).paint(move |cx| {
        let color = *cx.read(ink)?;
        let point = |x, y| Origin { x: px(x), y: px(y) };
        cx.stroke_polyline([point(15., 3.), point(15., 17.)], px(2.), color)?;
        cx.stroke_polyline(
            [point(9., 12.), point(15., 18.), point(21., 12.)],
            px(2.),
            color,
        )?;
        cx.stroke_polyline(
            [
                point(4., 19.),
                point(4., 25.),
                point(26., 25.),
                point(26., 19.),
            ],
            px(2.),
            color,
        )
    })
}
