//! Work that takes time: a thread of its own, how far it is, a way to stop it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use nova_core::project::Project;
use nova_engine::plan::Library;
use nova_plugins::rack::Rack;

use crate::app::Nova;
use crate::strings as s;
use crate::theme;

/// What to do on the thread of the interface once the work is done.
pub type Then = Box<dyn FnOnce(&mut Nova) + Send>;

pub struct Work {
    title: &'static str,
    progress: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    done: Receiver<Result<Then, String>>,
    /// Plug-ins the work plays: those that are heard stay as they are.
    _rack: Rack,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Work").field("title", &self.title).finish_non_exhaustive()
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        // The thread still has the plug-ins: they must not end before it does.
        self.stop.store(true, Relaxed);
        while !matches!(self.done.recv(), Err(std::sync::mpsc::RecvError)) {}
    }
}

/// How the work tells how far it is, from 0 to 1. `false`: it should stop.
#[derive(Debug, Clone)]
pub struct Go {
    progress: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
}

impl Go {
    pub fn on(&self, part: f32) -> bool {
        self.progress.store(part.to_bits(), Relaxed);
        !self.stop.load(Relaxed)
    }
}

/// What is needed to render a project apart from the one that plays, at a rate: its files,
/// and plug-ins of its own. Files that are not there at this rate are left for the thread.
pub fn prepare(nova: &Nova, p: &Project, rate: u32) -> Result<(Library, Rack), String> {
    let mut rack = nova.plugins.rack.twin();
    if p.all_tracks().flat_map(|t| t.devices()).any(|d| d.plugin().is_some()) {
        rack.sync(p, &nova.plugins.catalog, rate);
        rack.configure(rate, true)?;
    }
    let media = nova.media.library();
    let mut library = if nova.media.busy() > 0 { Library::default() } else { media.clone() };
    library.hosted = rack.hosted().clone();
    library.bases = rack.bases(p);
    Ok((library, rack))
}

/// Starts the work; one at a time.
pub fn start(
    nova: &mut Nova,
    title: &'static str,
    rack: Rack,
    job: impl FnOnce(&Go) -> Result<Then, String> + Send + 'static,
) {
    if nova.work.is_some() {
        return;
    }
    let (progress, stop) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
    let go = Go { progress: progress.clone(), stop: stop.clone() };
    let (tx, done) = channel();
    let run = move || {
        let out = job(&go);
        let _ = tx.send(out);
    };
    match std::thread::Builder::new().name("nova-work".into()).spawn(run) {
        Ok(_) => nova.work = Some(Work { title, progress, stop, done, _rack: rack }),
        Err(e) => nova.view.message = e.to_string(),
    }
}

/// Once per frame.
pub fn window(nova: &mut Nova, ctx: &egui::Context) {
    let Some(w) = &nova.work else { return };
    match w.done.try_recv() {
        Err(TryRecvError::Empty) => {}
        ended => {
            let stopped = w.stop.load(Relaxed);
            nova.work = None;
            match ended {
                Ok(Ok(then)) => then(nova),
                _ if stopped => nova.view.message = s::CANCELLED.to_owned(),
                Ok(Err(e)) => nova.view.message = e,
                Err(_) => nova.view.message = s::WORK_FAILED.to_owned(),
            }
            ctx.request_repaint();
            return;
        }
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(50));
    egui::Modal::new(egui::Id::unique("work")).show(ctx, |ui| {
        ui.set_width(80.0 * theme::GRID);
        ui.label(w.title);
        let part = f32::from_bits(w.progress.load(Relaxed)).clamp(0.0, 1.0);
        let r = ui.add(egui::ProgressBar::new(part).show_percentage());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::ProgressIndicator, true, s::PROGRESS));
        if ui.button(s::CANCEL).clicked() {
            w.stop.store(true, Relaxed);
        }
    });
}
