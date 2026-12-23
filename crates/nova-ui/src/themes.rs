//! Themes made by the user, and those of Ableton Live (`.ask`), one JSON file each.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use egui::Color32;
use serde::{Deserialize, Serialize};

use crate::app::Nova;
use crate::ask;
use crate::prefs::Look;
use crate::strings as s;
use crate::theme::{self, Theme, contrast, mix, readable};

/// A theme of Live is 12 KB.
const MAX_FILE: u64 = 1 << 20;
const EXTENSIONS: [&str; 2] = ["ask", "json"];

macro_rules! colours {
    ($($field:ident $label:expr;)*) => {
        /// Each colour that can be chosen: its name in the file, and in the settings.
        const COLOURS: &[(&str, &str, fn(&mut Theme) -> &mut Color32)] =
            &[$((stringify!($field), $label, |t| &mut t.$field)),*];
    };
}

colours! {
    window s::COLOUR_WINDOW;
    panel s::COLOUR_PANEL;
    lane s::COLOUR_LANE;
    raised s::COLOUR_RAISED;
    control s::COLOUR_CONTROL;
    hover s::COLOUR_HOVER;
    line s::COLOUR_LINE;
    text s::COLOUR_TEXT;
    text2 s::COLOUR_TEXT2;
    text3 s::COLOUR_TEXT3;
    accent s::COLOUR_ACCENT;
    on_accent s::COLOUR_ON_ACCENT;
    play s::COLOUR_PLAY;
    rec s::COLOUR_REC;
    solo s::COLOUR_SOLO;
    automation s::COLOUR_AUTOMATION;
    modulation s::COLOUR_MODULATION;
    meter s::COLOUR_METER;
    meter_hot s::COLOUR_METER_HOT;
    meter_clip s::COLOUR_METER_CLIP;
}

#[derive(Debug, Serialize, Deserialize)]
struct File {
    colors: BTreeMap<String, String>,
}

/// The themes of the user, by name.
#[derive(Debug, Default)]
pub struct Themes {
    dir: Option<PathBuf>,
    pub list: BTreeMap<String, Theme>,
    /// Changed, not written yet.
    dirty: Option<String>,
    /// The new name of the one that is shown, while it is typed.
    name: Option<String>,
}

impl Themes {
    pub fn from_disk() -> Themes {
        crate::plugins::settings_file("themes").map(Themes::read).unwrap_or_default()
    }

    /// Those of a folder. A file that is not a theme is left alone.
    pub fn read(dir: PathBuf) -> Themes {
        let mut list = BTreeMap::new();
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let f = f.path();
            if f.extension().is_some_and(|e| e == "json")
                && let (Some(name), Ok(t)) = (f.file_stem(), parse(&f))
            {
                list.insert(name.to_string_lossy().into_owned(), t);
            }
        }
        Themes { dir: Some(dir), list, ..Default::default() }
    }

    fn file(&self, name: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(format!("{name}.json")))
    }

    fn write(&self, name: &str) -> std::io::Result<()> {
        let (Some(file), Some(t)) = (self.file(name), self.list.get(name)) else { return Ok(()) };
        crate::plugins::write_settings(&file, &to_file(*t))
    }

    /// A name that is free, and that a file can have.
    fn free(&self, name: &str) -> String {
        let name = nova_io::decode::file_name(name.trim());
        let name = if name.is_empty() { s::NEW_THEME_NAME.to_owned() } else { name };
        let taken = |n: &String| self.list.contains_key(n);
        std::iter::once(name.clone()).chain((2..).map(|i| format!("{name} {i}"))).find(|n| !taken(n)).unwrap_or(name)
    }
}

fn hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// `#rrggbb`, or `#rrggbbaa` whose alpha is left out.
fn colour(text: &str) -> Option<Color32> {
    let h = text.trim().strip_prefix('#').filter(|h| h.is_ascii() && matches!(h.len(), 6 | 8))?;
    let v = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some(Color32::from_rgb(v(0)?, v(2)?, v(4)?))
}

fn to_file(mut t: Theme) -> File {
    File { colors: COLOURS.iter().map(|(key, _, get)| ((*key).to_owned(), hex(*get(&mut t)))).collect() }
}

/// Light or dark, after its lanes; the rest follows.
fn settle(mut t: Theme) -> Theme {
    t.lift = if t.is_light() { Theme::LIGHT.lift } else { Theme::DARK.lift };
    t
}

/// A theme file, of Nova or of Live.
pub fn parse(file: &Path) -> Result<Theme, String> {
    let error = |e: String| format!("{}: {e}", file.display());
    if std::fs::metadata(file).map_err(|e| error(e.to_string()))?.len() > MAX_FILE {
        return Err(error(s::NOT_A_THEME.to_owned()));
    }
    let text = std::fs::read_to_string(file).map_err(|e| error(e.to_string()))?;
    let theme = if text.trim_start_matches('\u{feff}').trim_start().starts_with('<') {
        from_live(&text)
    } else {
        serde_json::from_str::<File>(&text).ok().and_then(|f| from_file(&f))
    };
    theme.ok_or_else(|| error(s::NOT_A_THEME.to_owned()))
}

fn from_file(f: &File) -> Option<Theme> {
    let given = |key: &str| f.colors.get(key).and_then(|c| colour(c));
    let mut t = Theme::DARK;
    t.lane = given("lane")?;
    // What the file leaves out comes from the closest of the two themes of Nova.
    let mut t = if t.is_light() { Theme::LIGHT } else { Theme::DARK };
    for (key, _, get) in COLOURS {
        if let Some(c) = given(key) {
            *get(&mut t) = c;
        }
    }
    Some(settle(t))
}

/// Every colour of a theme of Live, by its path below the root. Live 10 writes a colour as four
/// numbers, Live 11 and 12 as `#rrggbb`.
fn live_colours(xml: &str) -> Option<HashMap<String, Color32>> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(xml);
    let (mut path, mut texts) = (Vec::<String>::new(), HashMap::<String, String>::new());
    loop {
        let event = reader.read_event().ok()?;
        match &event {
            Event::Eof => break,
            Event::End(_) => _ = path.pop(),
            Event::Start(e) | Event::Empty(e) => {
                path.push(String::from_utf8_lossy(e.name().as_ref()).into_owned());
                if path.len() > 2
                    && let Ok(Some(v)) = e.try_get_attribute("Value")
                {
                    texts.insert(path[2..].join("/"), String::from_utf8_lossy(&v.value).into_owned());
                }
                if matches!(event, Event::Empty(_)) {
                    path.pop();
                }
            }
            _ => {}
        }
    }
    let mut found: HashMap<String, Color32> = HashMap::new();
    for (key, text) in &texts {
        if let Some(c) = colour(text) {
            found.insert(key.clone(), c);
        } else if let Some(name) = key.strip_suffix("/R") {
            let part = |p: &str| texts.get(&format!("{name}/{p}"))?.parse::<u8>().ok();
            if let (Some(r), Some(g), Some(b)) = (part("R"), part("G"), part("B")) {
                found.insert(name.to_owned(), Color32::from_rgb(r, g, b));
            }
        }
    }
    Some(found)
}

/// The colours of Live that have the same role here. Nova writes smaller text on more
/// backgrounds: what could not be read is made lighter or darker.
fn from_live(xml: &str) -> Option<Theme> {
    let live = live_colours(xml)?;
    let get = |keys: &[&str]| keys.iter().find_map(|k| live.get(*k).copied());
    let panel = get(&["SurfaceBackground"])?;
    let text = get(&["ControlForeground"])?;
    let mut t = Theme { panel, ..Theme::DARK };
    t.lane = get(&["SurfaceArea"]).filter(|c| contrast(*c, text) >= 4.5).unwrap_or(panel);
    if t.is_light() {
        t = Theme { panel, lane: t.lane, ..Theme::LIGHT };
    }
    t.window = get(&["Desktop"]).unwrap_or(panel);
    t.raised = get(&["DetailViewBackground"]).unwrap_or(panel);
    t.control = get(&["ControlBackground"]).unwrap_or(panel);
    let backs = [t.lane, t.panel, t.raised, t.control, t.window];
    t.text = readable(text, &backs, 4.5);
    t.text2 = readable(mix(t.text, panel, 0.2), &backs, 4.0);
    t.text3 = readable(get(&["TextDisabled"]).unwrap_or(t.text2), &backs, 3.0);
    t.hover = mix(t.control, t.text, 0.15);
    t.line = get(&["ControlContrastFrame", "SurfaceHighlight"]).unwrap_or(t.line);
    let mark = |keys: &[&str], or: Color32| readable(get(keys).unwrap_or(or), &backs, 3.0);
    t.accent = mark(&["ChosenDefault"], t.accent);
    t.play = mark(&["ChosenPlay"], t.play);
    t.rec = mark(&["ChosenRecord"], t.rec);
    t.solo = mark(&["ChosenPreListen"], t.solo);
    t.automation = mark(&["AutomationColor"], t.automation);
    t.modulation = mark(&["Modulation", "ChosenAlternative"], t.modulation);
    t.on_accent = readable(t.on_accent, &[t.accent], 4.5);
    t.meter = get(&["StandardVuMeter/Minimum"]).unwrap_or(t.meter);
    t.meter_hot = get(&["StandardVuMeter/BelowZeroDecibel1"]).unwrap_or(t.meter_hot);
    t.meter_clip = get(&["StandardVuMeter/Maximum"]).unwrap_or(t.meter_clip);
    Some(settle(t))
}

/// Takes a theme file in the list, and wears it.
pub fn import(nova: &mut Nova, file: &Path) {
    match parse(file) {
        Ok(t) => add(nova, &file.file_stem().unwrap_or_default().to_string_lossy(), t),
        Err(e) => nova.view.message = e,
    }
}

fn add(nova: &mut Nova, name: &str, t: Theme) {
    let name = nova.themes.free(name);
    nova.themes.list.insert(name.clone(), t);
    save(nova, &name);
    nova.view.display.look = Look::Custom(name);
}

fn save(nova: &mut Nova, name: &str) {
    if let Err(e) = nova.themes.write(name) {
        nova.view.message = s::settings_not_saved(&e.to_string());
    }
}

fn delete(nova: &mut Nova, name: &str) {
    if let Some(file) = nova.themes.file(name).filter(|f| f.exists())
        && let Err(e) = std::fs::remove_file(&file)
    {
        nova.view.message = format!("{}: {e}", file.display());
        return;
    }
    let light = nova.themes.list.remove(name).is_some_and(|t| t.is_light());
    nova.themes.dirty = None;
    nova.view.display.look = if light { Look::Light } else { Look::Dark };
}

fn rename(nova: &mut Nova, old: &str, new: &str) {
    if new.trim().is_empty() || new.trim() == old {
        return;
    }
    let Some(t) = nova.themes.list.get(old).copied() else { return };
    let gone = nova.themes.file(old);
    add(nova, new, t);
    // The new file first: a theme is never without one.
    if let Look::Custom(name) = &nova.view.display.look
        && nova.themes.file(name).is_none_or(|f| f.exists())
    {
        nova.themes.list.remove(old);
        gone.map(std::fs::remove_file);
    }
}

/// Buttons below the list of themes, and the colours of the one that is worn when it is the
/// user's.
pub fn editor(nova: &mut Nova, ui: &mut egui::Ui) {
    let worn = Theme::current(ui.ctx());
    ui.horizontal(|ui| {
        if ui.button(s::NEW_THEME).on_hover_text(s::NEW_THEME_TIP).clicked() {
            add(nova, s::NEW_THEME_NAME, worn);
        }
        if ui.button(s::IMPORT_THEME).on_hover_text(s::IMPORT_THEME_TIP).clicked() {
            let dialog = rfd::AsyncFileDialog::new().add_filter(s::THEME_FILES, &EXTENSIONS);
            ask::path(nova, ask::Kind::Open, dialog, |nova, file| import(nova, &file));
        }
    });
    let Look::Custom(name) = nova.view.display.look.clone() else { return };
    let Some(mut t) = nova.themes.list.get(&name).copied() else { return };
    ui.add_space(2.0 * theme::GRID);
    let mut typed = nova.themes.name.take().unwrap_or_else(|| name.clone());
    let (mut renamed, mut gone) = (false, false);
    ui.horizontal(|ui| {
        let label = ui.label(s::THEME_NAME).id;
        let field = ui.add(egui::TextEdit::singleline(&mut typed).desired_width(50.0 * theme::GRID));
        let field = field.labelled_by(label);
        renamed = field.lost_focus();
        if field.has_focus() {
            nova.themes.name = Some(typed.clone());
        }
        gone = ui.button(s::DELETE_THEME).clicked();
    });
    let mut changed = false;
    egui::Grid::new("theme-colours").num_columns(4).spacing([4.0 * theme::GRID, theme::GRID]).show(ui, |ui| {
        for (i, (_, label, get)) in COLOURS.iter().enumerate() {
            let c = get(&mut t);
            let mut rgb = [c.r(), c.g(), c.b()];
            let title = ui.label(*label).id;
            let r = ui.color_edit_button_srgb(&mut rgb).labelled_by(title);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ColorWell, true, *label));
            if rgb != [c.r(), c.g(), c.b()] {
                *c = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                changed = true;
            }
            if i % 2 == 1 {
                ui.end_row();
            }
        }
    });
    if gone {
        nova.themes.name = None;
        return ask::question(nova, s::DELETE_THEME_ASK, &[s::DELETE_THEME, s::CANCEL], move |nova, answer| {
            if answer == 0 {
                delete(nova, &name);
            }
        });
    }
    if changed {
        nova.themes.list.insert(name.clone(), settle(t));
        nova.themes.dirty = Some(name.clone());
    }
    // Once per drag in the colour picker, not at each move.
    if !ui.input(|i| i.pointer.any_down())
        && let Some(n) = nova.themes.dirty.take()
    {
        save(nova, &n);
    }
    if renamed {
        rename(nova, &name, &typed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live12(back: &str, area: &str, text: &str) -> String {
        format!(
            r##"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5"><Theme>
  <ControlForeground Value="{text}" /><SurfaceBackground Value="{back}" /><SurfaceArea Value="{area}" />
  <ChosenDefault Value="#ffad56" /><ScrollbarInnerTrack Value="#00000000" /><ClipBlendFactor Value="0.75" />
  <StandardVuMeter><Minimum Value="#00f758" /><Maximum Value="#ff0a0a" /></StandardVuMeter>
  <OrangeVuMeter><Minimum Value="#123456" /></OrangeVuMeter>
</Theme></Ableton>"##
        )
    }

    #[test]
    fn themes_of_live_are_read_in_both_forms() {
        let t = from_live(&live12("#363636", "#242424", "#b5b5b5")).unwrap();
        assert_eq!((hex(t.panel), hex(t.lane), hex(t.accent)), ("#363636".into(), "#242424".into(), "#ffad56".into()));
        assert_eq!((hex(t.meter), hex(t.meter_clip)), ("#00f758".into(), "#ff0a0a".into()));
        assert!(!t.is_light());

        let rgb = |name: &str, c: [u8; 3]| {
            let [r, g, b] = c;
            format!(r#"<{name}><R Value="{r}"/><G Value="{g}"/><B Value="{b}"/><Alpha Value="255"/></{name}>"#)
        };
        let old = format!(
            "<Ableton><SkinManager>{}{}{}</SkinManager></Ableton>",
            rgb("ControlForeground", [248, 248, 242]),
            rgb("SurfaceBackground", [40, 42, 54]),
            rgb("ChosenDefault", [189, 147, 249])
        );
        let t = from_live(&old).unwrap();
        assert_eq!((hex(t.panel), hex(t.accent)), ("#282a36".into(), "#bd93f9".into()));
        for bad in
            ["", "<", "<a>", "<Ableton><Theme></Theme></Ableton>", "<Ableton><Theme><SurfaceBackground Value=\"x\"/>"]
        {
            assert!(from_live(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_theme_of_live_can_be_read_once_here() {
        for (back, area, text) in [
            ("#363636", "#242424", "#b5b5b5"),
            ("#a5a5a5", "#6e6e6e", "#121212"),
            ("#808080", "#808080", "#808080"),
            ("#ffffff", "#ffffff", "#ffff00"),
        ] {
            let t = from_live(&live12(back, area, text)).unwrap();
            for b in [t.lane, t.panel, t.raised, t.control, t.window] {
                for (c, least) in [(t.text, 4.5), (t.text2, 4.0), (t.text3, 3.0), (t.accent, 3.0)] {
                    assert!(contrast(c, b) >= least, "{back}: {c:?} on {b:?}: {}", contrast(c, b));
                }
            }
            assert!(contrast(t.on_accent, t.accent) >= 4.5);
        }
    }

    #[test]
    fn a_theme_comes_back_from_its_file() {
        for t in [Theme::DARK, Theme::LIGHT] {
            assert_eq!(from_file(&to_file(t)), Some(t));
        }
        // Without its lanes there is nothing to go by.
        assert!(from_file(&File { colors: BTreeMap::new() }).is_none());
        let only = BTreeMap::from([("lane".to_owned(), "#ffffff".to_owned())]);
        assert_eq!(from_file(&File { colors: only }).unwrap().panel, Theme::LIGHT.panel);
    }
}
