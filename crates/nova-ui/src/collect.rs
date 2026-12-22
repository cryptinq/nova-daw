//! "Collect All and Save": every file the project plays goes in its folder.

use std::path::{Path, PathBuf};

use nova_project::folder;

use crate::app::Nova;
use crate::strings as s;
use crate::theme;
use crate::work;

/// Which files are copied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Collect {
    pub elsewhere: bool,
    pub library: bool,
}

fn home(nova: &Nova) -> Option<PathBuf> {
    Some(nova.view.file.as_ref()?.parent()?.to_path_buf())
}

/// The project is saved first: its folder must exist.
pub fn ask(nova: &mut Nova) {
    if nova.view.file.is_none() {
        crate::files::save(nova, false);
    }
    if nova.view.file.is_some() {
        nova.view.collect = Some(Collect { elsewhere: true, library: true });
    }
}

type Files = Vec<nova_core::arrangement::AssetId>;

/// The files of elsewhere, then those of the User Library.
fn files(nova: &Nova) -> [Files; 2] {
    let Some(home) = home(nova) else { return Default::default() };
    let p = nova.project();
    let there = |id: &nova_core::arrangement::AssetId| Path::new(&p.assets[id].path).is_file();
    let all = folder::external(p, &home).into_iter().filter(there);
    let mine = |id: &nova_core::arrangement::AssetId| {
        nova.places.library.as_ref().is_some_and(|l| Path::new(&p.assets[id].path).starts_with(l))
    };
    let (library, elsewhere) = all.partition(mine);
    [elsewhere, library]
}

pub fn window(nova: &mut Nova, ctx: &egui::Context) {
    let Some(mut how) = nova.view.collect else { return };
    let [elsewhere, library] = files(nova);
    let size = |ids: &Files| {
        let len = |id| std::fs::metadata(&nova.project().assets[id].path).map_or(0, |m| m.len());
        s::files_of(ids.len(), ids.iter().map(len).sum())
    };
    let texts = [size(&elsewhere), size(&library)];
    let (mut go, mut close) = (false, false);
    let modal = egui::Modal::new(egui::Id::unique("collect")).show(ctx, |ui| {
        ui.set_width(100.0 * theme::GRID);
        ui.label(s::COLLECT_ALL);
        ui.separator();
        ui.label(s::COLLECT_TIP);
        for (on, name, text) in
            [(&mut how.elsewhere, s::FROM_ELSEWHERE, &texts[0]), (&mut how.library, s::FROM_LIBRARY, &texts[1])]
        {
            ui.checkbox(on, format!("{name}: {text}"));
        }
        ui.separator();
        ui.horizontal(|ui| {
            go = ui.button(s::OK).clicked();
            close = ui.button(s::CANCEL).clicked();
        });
        go |= ui.input(|i| i.key_pressed(egui::Key::Enter));
    });
    nova.view.collect = (!(go || close || modal.should_close())).then_some(how);
    if go {
        run(nova, how);
    }
}

pub fn run(nova: &mut Nova, how: Collect) {
    let (Some(home), Some(file)) = (home(nova), nova.view.file.clone()) else { return };
    let [elsewhere, library] = files(nova);
    let mut ids = if how.elsewhere { elsewhere } else { Vec::new() };
    ids.extend(if how.library { library } else { Vec::new() });
    let p = nova.project().clone();
    work::start(nova, s::COLLECTING, Default::default(), move |go| {
        let to = |_: &Path| Path::new(folder::SAMPLES).join(folder::IMPORTED);
        let new = folder::collect(&p, &ids, &home, &to, &|part| go.on(part)).map_err(|e| e.to_string())?;
        Ok(Box::new(move |nova: &mut Nova| {
            nova.history.amend(|p| folder::moved(p, &new));
            crate::files::save_to(nova, &file);
        }))
    });
}
