//! Files a project plays that are not where they were: told in the status bar, looked for,
//! then chosen by hand.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use nova_core::arrangement::AssetId;
use nova_project::folder;

use crate::app::Nova;
use crate::strings as s;
use crate::theme::{self, Theme};

type Found = HashMap<AssetId, Vec<PathBuf>>;

#[derive(Debug)]
struct Search {
    done: Receiver<Found>,
    stop: Arc<AtomicBool>,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

#[derive(Debug, Default)]
pub struct Missing {
    pub lost: Vec<AssetId>,
    pub open: bool,
    /// Several files that could be the one.
    pub found: Found,
    search: Option<Search>,
}

impl Missing {
    pub fn searching(&self) -> bool {
        self.search.is_some()
    }
}

/// What to write in the place of a sound that is not there.
pub fn text(nova: &Nova, asset: AssetId) -> &str {
    if nova.missing.lost.contains(&asset) {
        return s::OFFLINE;
    }
    nova.media.error(asset).unwrap_or(s::ANALYZING)
}

/// After a project is opened: what is lost, looked for around it.
pub fn check(nova: &mut Nova) {
    nova.missing = Missing { lost: folder::missing(nova.project()), ..Default::default() };
    if !nova.missing.lost.is_empty() {
        let home = nova.view.file.as_ref().and_then(|f| f.parent()).map(Path::to_path_buf);
        let library = nova.places.library.clone();
        search(nova, home.into_iter().chain(library).collect());
    }
}

/// Looks in folders, apart.
pub fn search(nova: &mut Nova, dirs: Vec<PathBuf>) {
    let (p, lost) = (nova.project().clone(), nova.missing.lost.clone());
    let (tx, done) = channel();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let run = move || {
        let mut found = folder::search(&p, &lost, &dirs, &|| !flag.load(Relaxed));
        // Another file of the same name would not play the same thing.
        found.retain(|id, files| {
            let Some(a) = p.assets.get(id) else { return false };
            files.retain(|f| {
                nova_io::decode::probe(f)
                    .is_ok_and(|i| (i.rate, i.channels, i.frames) == (a.rate, a.channels, a.frames))
            });
            !files.is_empty()
        });
        let _ = tx.send(found);
    };
    if std::thread::Builder::new().name("nova-search".into()).spawn(run).is_ok() {
        nova.missing.search = Some(Search { done, stop });
    }
}

/// Plays a file in the place of one that is lost, in every state of the history.
pub fn locate(nova: &mut Nova, id: AssetId, path: &Path) {
    match crate::media::probe_asset(path) {
        Ok(new) => {
            nova.history.amend(|p| {
                if let Some(a) = p.assets.get_mut(&id) {
                    a.clone_from(&new);
                }
            });
            nova.media.forget(id);
            nova.missing.lost.retain(|x| *x != id);
            nova.missing.found.remove(&id);
        }
        Err(e) => nova.view.message = e,
    }
}

/// Once per frame.
pub fn update(nova: &mut Nova, ctx: &egui::Context) {
    let Some(s) = &nova.missing.search else { return };
    match s.done.try_recv() {
        Ok(found) => {
            nova.missing.search = None;
            for (id, files) in found {
                match &files[..] {
                    [one] => locate(nova, id, &one.clone()),
                    _ => {
                        nova.missing.found.insert(id, files);
                    }
                }
            }
        }
        Err(TryRecvError::Disconnected) => nova.missing.search = None,
        Err(TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
    }
}

/// The warning of the status bar.
pub fn warning(nova: &mut Nova, ui: &mut egui::Ui) {
    if nova.missing.lost.is_empty() {
        return;
    }
    let th = Theme::current(ui.ctx());
    let text = egui::RichText::new(s::missing(nova.missing.lost.len())).font(theme::body(theme::SIZE_SMALL));
    if ui.add(egui::Button::new(text.color(th.text)).fill(th.rec)).on_hover_text(s::MISSING_TIP).clicked() {
        nova.missing.open = true;
    }
}

pub fn window(nova: &mut Nova, ctx: &egui::Context) {
    if !nova.missing.open {
        return;
    }
    let mut open = true;
    let mut chosen: Option<(AssetId, PathBuf)> = None;
    let mut look = None;
    let th = Theme::current(ctx);
    let middle = ctx.content_rect().center();
    let window = egui::Window::new(s::MISSING_FILES).open(&mut open).collapsible(false);
    window.pivot(egui::Align2::CENTER_CENTER).default_pos(middle).show(ctx, |ui| {
        ui.set_min_width(110.0 * theme::GRID);
        ui.horizontal(|ui| {
            let dir = ui.add_enabled(!nova.missing.searching(), egui::Button::new(s::SEARCH_FOLDER));
            if dir.on_hover_text(s::SEARCH_FOLDER_TIP).clicked() {
                look = rfd::FileDialog::new().pick_folder();
            }
            if nova.missing.searching() {
                ui.label(s::SEARCHING);
            }
        });
        ui.separator();
        if nova.missing.lost.is_empty() {
            ui.label(s::NOTHING_MISSING);
        }
        egui::ScrollArea::vertical().max_height(100.0 * theme::GRID).show(ui, |ui| {
            for id in &nova.missing.lost {
                let Some(a) = nova.project().assets.get(id) else { continue };
                let name = Path::new(&a.path).file_name().map(|n| n.to_string_lossy().into_owned());
                let name = name.unwrap_or_default();
                ui.horizontal(|ui| {
                    let r = ui.button(s::LOCATE);
                    let label = s::of(s::LOCATE, &name);
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, &label));
                    if r.clicked()
                        && let Some(f) = rfd::FileDialog::new()
                            .add_filter(s::AUDIO_FILES, &nova_io::decode::EXTENSIONS)
                            .set_file_name(&name)
                            .pick_file()
                    {
                        chosen = Some((*id, f));
                    }
                    if let Some(files) = nova.missing.found.get(id) {
                        let menu = s::candidates(files.len());
                        crate::widgets::menu_button(ui, &menu, &s::of(&menu, &name), 30.0 * theme::GRID, |ui| {
                            for f in files {
                                if ui.button(f.display().to_string()).clicked() {
                                    chosen = Some((*id, f.clone()));
                                    ui.close();
                                }
                            }
                        });
                    }
                    ui.label(&name).on_hover_text(&a.path);
                    if let Some(dir) = Path::new(&a.path).parent() {
                        let dir = egui::RichText::new(dir.display().to_string()).color(th.text2);
                        ui.add(egui::Label::new(dir).truncate());
                    }
                });
            }
        });
    });
    if let Some((id, f)) = chosen {
        locate(nova, id, &f);
    }
    if let Some(dir) = look {
        search(nova, vec![dir]);
    }
    nova.missing.open &= open;
}
