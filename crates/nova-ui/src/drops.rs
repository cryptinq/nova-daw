//! Files that are dragged over the window, from the system or from the browser: both are
//! dropped on the same things.

use std::path::PathBuf;

use egui::Context;

#[derive(Debug, Clone, Default)]
struct Own {
    over: bool,
    files: Vec<PathBuf>,
}

fn key() -> egui::Id {
    egui::Id::unique("dragged-files")
}

/// What the browser drags in this frame, and lets go. Call before anything is drawn.
pub fn offer(ctx: &Context, over: bool, files: Vec<PathBuf>) {
    ctx.data_mut(|d| d.insert_temp(key(), Own { over, files }));
}

/// Whether files are over the window, and those that were just let go.
pub fn files(ctx: &Context) -> (bool, Vec<PathBuf>) {
    let own: Own = ctx.data(|d| d.get_temp(key())).unwrap_or_default();
    let (over, mut files) = ctx.input(|i| {
        let files = i.raw.dropped_files.iter().map(|f| f.path().to_path_buf());
        (!i.raw.hovered_files.is_empty(), files.filter(|p| !p.as_os_str().is_empty()).collect::<Vec<_>>())
    });
    files.extend(own.files);
    (over || own.over, files)
}
