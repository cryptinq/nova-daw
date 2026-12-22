//! Folders the user works from: the User Library, and those added to the browser.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::app::Nova;
use crate::plugins::{settings_file, write_settings};
use crate::strings as s;
use crate::theme::{self, Theme};

const TEMPLATES: &str = "Templates";
/// The template of new projects.
const DEFAULT: &str = "Default";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Places {
    /// The User Library. `None`: nothing is kept (tests).
    pub library: Option<PathBuf>,
    pub folders: Vec<PathBuf>,
    /// Where plug-ins of this system keep their presets.
    #[serde(skip)]
    pub plugin_presets: Option<PathBuf>,
    #[serde(skip)]
    saved: Option<(PathBuf, Box<Places>)>,
}

fn default_library() -> Option<PathBuf> {
    let dirs = directories::UserDirs::new()?;
    let music = dirs.audio_dir().map_or_else(|| dirs.home_dir().join("Music"), Path::to_path_buf);
    Some(music.join("Nova").join("User Library"))
}

/// The user's folder of VST3 presets, by the VST3 documentation.
fn plugin_presets() -> Option<PathBuf> {
    let dirs = directories::UserDirs::new()?;
    let own = if cfg!(target_os = "macos") {
        dirs.home_dir().join("Library/Audio/Presets")
    } else if cfg!(target_os = "windows") {
        dirs.document_dir()?.join("VST3 Presets")
    } else {
        dirs.home_dir().join(".vst3/presets")
    };
    Some(own)
}

impl Places {
    pub fn from_disk() -> Places {
        let file = settings_file("places.json");
        let read = file.as_ref().and_then(|f| std::fs::read(f).ok());
        let mut p: Places = read.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        p.library = p.library.or_else(default_library);
        p.plugin_presets = plugin_presets().filter(|d| d.is_dir());
        p.saved = file.map(|f| (f, Box::new(p.clone())));
        p
    }

    fn templates(&self) -> Option<PathBuf> {
        Some(self.library.as_ref()?.join(TEMPLATES))
    }

    pub fn default_project(&self) -> Option<PathBuf> {
        Some(self.templates()?.join(format!("{DEFAULT}.{}", nova_project::EXTENSION)))
    }

    /// Name and file of each template but the default one.
    pub fn all_templates(&self) -> Vec<(String, PathBuf)> {
        let read = self.templates().and_then(|d| std::fs::read_dir(d).ok());
        let files = read.into_iter().flatten().filter_map(|f| Some(f.ok()?.path()));
        let mut out: Vec<_> = files
            .filter(|f| f.extension().is_some_and(|e| e == nova_project::EXTENSION))
            .filter_map(|f| Some((f.file_stem()?.to_string_lossy().into_owned(), f)))
            .filter(|(name, _)| name != DEFAULT)
            .collect();
        out.sort();
        out
    }
}

/// Once per frame: writes what changed.
pub fn update(nova: &mut Nova) {
    let p = &mut nova.places;
    let Some((file, saved)) = &p.saved else { return };
    if (&saved.library, &saved.folders) == (&p.library, &p.folders) {
        return;
    }
    let file = file.clone();
    p.saved = None;
    if let Err(e) = write_settings(&file, p) {
        nova.view.message = format!("{}: {e}", file.display());
    }
    p.saved = Some((file, Box::new(p.clone())));
}

/// Writes the project as the start of new ones.
pub fn save_template(nova: &mut Nova, name: Option<&str>) {
    let name = name.map_or(DEFAULT.to_owned(), nova_io::decode::file_name);
    let Some(dir) = nova.places.templates() else { return };
    let path = dir.join(format!("{name}.{}", nova_project::EXTENSION));
    let done = std::fs::create_dir_all(&dir).map_err(nova_project::Error::from);
    let done = done.and_then(|()| crate::files::write(nova, &path));
    nova.view.message = match done {
        Ok(()) => s::saved(&path.display().to_string()),
        Err(e) => format!("{}: {e}", path.display()),
    };
}

/// The name of a new template, while it is asked.
pub fn window(nova: &mut Nova, ctx: &egui::Context) {
    let Some(mut name) = nova.view.template.clone() else { return };
    let (mut go, mut close) = (false, false);
    let modal = egui::Modal::new(egui::Id::unique("template")).show(ctx, |ui| {
        ui.set_width(80.0 * theme::GRID);
        let label = ui.label(s::SAVE_TEMPLATE).id;
        let field = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY)).labelled_by(label);
        if name.is_empty() {
            field.request_focus();
        }
        let ok = !name.trim().is_empty();
        ui.horizontal(|ui| {
            go = ui.add_enabled(ok, egui::Button::new(s::SAVE_PROJECT)).clicked();
            close = ui.button(s::CANCEL).clicked();
        });
        go |= ok && ui.input(|i| i.key_pressed(egui::Key::Enter));
    });
    if go {
        save_template(nova, Some(name.trim()));
    }
    nova.view.template = (!(go || close || modal.should_close())).then_some(name);
}

/// The "Library" page of the settings.
pub fn tab(nova: &mut Nova, ui: &mut egui::Ui) {
    let th = Theme::current(ui.ctx());
    ui.set_min_width(80.0 * theme::GRID);
    ui.label(egui::RichText::new(s::USER_LIBRARY).font(theme::body(theme::SIZE_LARGE)).color(th.text));
    let at = nova.places.library.as_ref().map_or(String::new(), |l| l.display().to_string());
    ui.add(egui::Label::new(egui::RichText::new(at).color(th.text2)).truncate());
    if ui.button(s::CHOOSE_FOLDER).clicked()
        && let Some(dir) = rfd::FileDialog::new().pick_folder()
    {
        nova.places.library = Some(dir);
    }
}
