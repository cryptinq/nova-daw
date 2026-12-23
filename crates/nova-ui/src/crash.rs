//! What is left behind when Nova ends on an error: a graphical program has no terminal to say
//! it in.

use std::io::Write;
use std::path::PathBuf;

/// Reports older than this size are dropped.
const MAX: u64 = 1 << 20;

pub fn file() -> Option<PathBuf> {
    crate::plugins::settings_file("crash.log")
}

/// Adds a line to the file, with the time and the version.
pub fn report(text: &str) {
    let Some(file) = file() else { return };
    if let Some(dir) = file.parent() {
        _ = std::fs::create_dir_all(dir);
    }
    let start = std::fs::metadata(&file).is_ok_and(|m| m.len() > MAX);
    let open = std::fs::OpenOptions::new().create(true).write(true).append(!start).truncate(start).open(&file);
    let since = std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs());
    if let Ok(mut f) = open {
        _ = writeln!(f, "[{since}] Nova {}: {text}", env!("CARGO_PKG_VERSION"));
    }
}

/// From now on, a panic is written to the file as well as shown.
pub fn keep_reports() {
    let shown = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report(&format!("{info}\n{}", std::backtrace::Backtrace::force_capture()));
        shown(info);
    }));
}
