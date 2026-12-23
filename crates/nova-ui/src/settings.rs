//! The settings window: Audio and Plug-ins (`docs/spec/01-fenetre.md`, « Réglages »).

use egui::Grid;
use nova_core::plugin::PluginFormat;
use nova_io::audio::InputDevice;
use nova_io::midi::Wanted;
use nova_io::tape::{Bits, Kind};
use nova_plugins::catalog::Failure;

use crate::app::{AudioChoice, DeviceCaps, Nova};
use crate::strings as s;
use crate::theme::{self, Theme};

/// What the window shows, read from the device when the window opens or a choice changes.
#[derive(Debug, Clone, Default)]
pub struct Cache {
    loaded: bool,
    hosts: Vec<String>,
    outputs: Vec<String>,
    default_output: Option<String>,
    inputs: Vec<String>,
    default_input: Option<String>,
    caps: DeviceCaps,
    error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    Display,
    #[default]
    Audio,
    Record,
    Midi,
    Plugins,
    Library,
    Shortcuts,
}

const BUFFER_SIZES: [u32; 8] = [32, 64, 128, 256, 512, 1024, 2048, 4096];

fn load(nova: &Nova) -> Cache {
    let choice = nova.audio.choice();
    let hosts = nova.audio.hosts();
    let host = choice.host.clone().or_else(|| nova.audio.device().map(|d| d.host)).unwrap_or_default();
    let mut c = Cache { loaded: true, hosts, ..Default::default() };
    match nova.audio.outputs(&host) {
        Ok((o, d)) => {
            c.outputs = o;
            c.default_output = d;
        }
        Err(e) => c.error = Some(e),
    }
    match nova.audio.inputs(&host) {
        Ok((i, d)) => (c.inputs, c.default_input) = (i, d),
        Err(e) => c.error = Some(e),
    }
    match nova.audio.caps(&choice) {
        Ok(caps) => c.caps = caps,
        Err(e) => c.error = Some(e),
    }
    c
}

pub fn window(nova: &mut Nova, ctx: &egui::Context) {
    if !nova.view.settings.loaded {
        nova.view.settings = load(nova);
    }
    let mut open = nova.view.settings_open;
    let mut apply: Option<AudioChoice> = None;
    egui::Window::new(s::SETTINGS).open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
        let th = Theme::current(ui.ctx());
        ui.horizontal(|ui| {
            for (tab, name) in [
                (Tab::Display, s::TAB_DISPLAY),
                (Tab::Audio, s::TAB_AUDIO),
                (Tab::Record, s::TAB_RECORD),
                (Tab::Midi, s::TAB_MIDI),
                (Tab::Plugins, s::TAB_PLUGINS),
                (Tab::Library, s::LIBRARY),
                (Tab::Shortcuts, s::TAB_SHORTCUTS),
            ] {
                let text = egui::RichText::new(name).font(theme::body(theme::SIZE_LARGE));
                if ui.selectable_label(nova.view.settings_tab == tab, text).clicked() {
                    nova.view.settings_tab = tab;
                }
            }
        });
        ui.add_space(theme::GRID * 2.0);
        if nova.view.settings_tab == Tab::Shortcuts {
            return crate::palette::tab(nova, ui);
        }
        if nova.view.settings_tab == Tab::Display {
            return display_tab(nova, ui);
        }
        if nova.view.settings_tab == Tab::Plugins {
            return plugins_tab(nova, ui);
        }
        if nova.view.settings_tab == Tab::Record {
            return record_tab(nova, ui);
        }
        if nova.view.settings_tab == Tab::Library {
            return crate::places::tab(nova, ui);
        }
        if nova.view.settings_tab == Tab::Midi {
            return midi_tab(nova, ui);
        }
        let cache = &nova.view.settings;
        let choice = nova.audio.choice();
        let dev = nova.audio.device();
        Grid::new("audio-settings").num_columns(2).spacing([theme::GRID * 4.0, theme::GRID * 2.0]).show(ui, |ui| {
            let current_host = dev.as_ref().map(|d| d.host.clone()).unwrap_or_default();
            let label = ui.label(s::DRIVER_TYPE).id;
            let combo = egui::ComboBox::from_id_salt(s::DRIVER_TYPE).selected_text(&current_host).show_ui(ui, |ui| {
                for h in &cache.hosts {
                    if ui.selectable_label(*h == current_host, h).clicked() && *h != current_host {
                        apply = Some(AudioChoice { host: Some(h.clone()), ..Default::default() });
                    }
                }
            });
            let _ = combo.response.labelled_by(label);
            ui.end_row();

            let label = ui.label(s::OUTPUT_DEVICE).id;
            let shown = choice.output.clone().unwrap_or_else(|| {
                format!("{} ({})", s::DEFAULT_DEVICE, cache.default_output.clone().unwrap_or_default())
            });
            let combo = egui::ComboBox::from_id_salt(s::OUTPUT_DEVICE)
                .selected_text(shown)
                .truncate()
                .width(theme::GRID * 64.0)
                .show_ui(ui, |ui| {
                    if ui.selectable_label(choice.output.is_none(), s::DEFAULT_DEVICE).clicked()
                        && choice.output.is_some()
                    {
                        apply = Some(AudioChoice { output: None, ..choice.clone() });
                    }
                    for o in &cache.outputs {
                        let sel = choice.output.as_ref() == Some(o);
                        if ui.selectable_label(sel, o).clicked() && !sel {
                            // The name only means something to this driver.
                            apply = Some(AudioChoice {
                                host: Some(current_host.clone()).filter(|h| !h.is_empty()),
                                output: Some(o.clone()),
                                rate: None,
                                buffer: None,
                                ..choice.clone()
                            });
                        }
                    }
                });
            let _ = combo.response.labelled_by(label);
            ui.end_row();

            let label = ui.label(s::INPUT_DEVICE).id;
            let default = cache.default_input.as_ref().map(|d| format!("{} ({d})", s::DEFAULT_DEVICE));
            let default = default.unwrap_or_else(|| s::DEFAULT_DEVICE.to_owned());
            let named = |d: &InputDevice| match d {
                InputDevice::Default => default.clone(),
                InputDevice::None => s::NONE.to_owned(),
                InputDevice::Named(n) => n.clone(),
            };
            let combo = egui::ComboBox::from_id_salt(s::INPUT_DEVICE)
                .selected_text(named(&choice.input))
                .truncate()
                .width(theme::GRID * 64.0)
                .show_ui(ui, |ui| {
                    let devices = cache.inputs.iter().cloned().map(InputDevice::Named);
                    for d in [InputDevice::Default, InputDevice::None].into_iter().chain(devices) {
                        let on = choice.input == d;
                        if ui.selectable_label(on, named(&d)).clicked() && !on {
                            let host = Some(current_host.clone()).filter(|h| !h.is_empty());
                            apply = Some(AudioChoice { host, input: d, ..choice.clone() });
                        }
                    }
                });
            let _ = combo.response.labelled_by(label);
            ui.end_row();

            let rate = dev.as_ref().map_or(0, |d| d.rate);
            let label = ui.label(s::SAMPLE_RATE).id;
            let combo = egui::ComboBox::from_id_salt(s::SAMPLE_RATE)
                .selected_text(format!("{rate} {}", s::HZ))
                .show_ui(ui, |ui| {
                    for &r in &cache.caps.rates {
                        if ui.selectable_label(r == rate, format!("{r} {}", s::HZ)).clicked() && r != rate {
                            apply = Some(AudioChoice { rate: Some(r), ..choice.clone() });
                        }
                    }
                });
            let _ = combo.response.labelled_by(label);
            ui.end_row();

            let frames = dev.as_ref().map_or(0, |d| d.frames);
            let label = ui.label(s::BUFFER_SIZE).id;
            match cache.caps.buffer {
                Some((lo, hi)) => {
                    let cur = dev.as_ref().and_then(|d| d.buffer).unwrap_or(frames);
                    let combo = egui::ComboBox::from_id_salt(s::BUFFER_SIZE)
                        .selected_text(format!("{cur} {}", s::SAMPLES))
                        .show_ui(ui, |ui| {
                            for b in BUFFER_SIZES.into_iter().filter(|b| (lo..=hi).contains(b)) {
                                if ui.selectable_label(b == cur, format!("{b} {}", s::SAMPLES)).clicked() && b != cur {
                                    apply = Some(AudioChoice { buffer: Some(b), ..choice.clone() });
                                }
                            }
                        });
                    let _ = combo.response.labelled_by(label);
                }
                None => {
                    ui.label(format!("{frames} {} ({})", s::SAMPLES, s::BUFFER_SET_BY_SERVER));
                }
            }
            ui.end_row();

            if let Some(d) = &dev {
                ui.label(s::OUTPUT_CHANNELS);
                ui.label(d.channels.to_string());
                ui.end_row();
                ui.label(s::OUTPUT_LATENCY);
                let samples = (d.output_latency_us as u64 * d.rate as u64 / 1_000_000) as u32;
                ui.label(format!("{:.2} {} ({samples} {})", d.output_latency_us as f64 / 1000.0, s::MS, s::SAMPLES));
                ui.end_row();
                let time = |samples: f64| {
                    format!("{:.2} {} ({samples:.0} {})", samples * 1e3 / d.rate as f64, s::MS, s::SAMPLES)
                };
                if let Some(i) = &d.input {
                    ui.label(s::INPUT_CHANNELS);
                    ui.label(format!("{} ({} {})", i.channels, i.frames, s::SAMPLES));
                    ui.end_row();
                    ui.label(s::INPUT_LATENCY);
                    ui.label(time(f64::from(i.latency_us) * f64::from(d.rate) / 1e6));
                    ui.end_row();
                    let label = ui.label(s::DRIVER_ERROR).id;
                    let error = egui::DragValue::new(&mut nova.view.driver_error)
                        .range(-100.0..=100.0)
                        .speed(0.05)
                        .fixed_decimals(2)
                        .suffix(format!(" {}", s::MS));
                    ui.add(error).labelled_by(label).on_hover_text(s::DRIVER_ERROR_TIP);
                    ui.end_row();
                    ui.label(s::OVERALL_LATENCY);
                    let error = f64::from(nova.view.driver_error) * f64::from(d.rate) / 1e3;
                    ui.label(time(f64::from(i.round_trip) + error));
                    ui.end_row();
                }
                ui.label(s::DROPOUTS);
                ui.label(d.dropouts.to_string());
                ui.end_row();
            }
        });
        let input = dev.as_ref().and_then(|d| d.input_error.as_ref());
        if let Some(e) = nova.view.settings.error.as_ref().or(input) {
            ui.add_space(theme::GRID * 2.0);
            ui.colored_label(th.rec, e);
        }
        ui.add_space(theme::GRID * 4.0);
        ui.label(egui::RichText::new(s::MIXER).font(theme::body(theme::SIZE_LARGE)).color(th.text));
        ui.add_space(theme::GRID * 2.0);
        ui.checkbox(&mut nova.mixer.exclusive_solo, s::EXCLUSIVE_SOLO);
        ui.checkbox(&mut nova.mixer.exclusive_arm, s::EXCLUSIVE_ARM);
        ui.checkbox(&mut nova.view.solo_in_place, s::SOLO_IN_PLACE);
        ui.checkbox(&mut nova.view.compensation, s::DELAY_COMPENSATION);
    });
    if let Some(c) = apply {
        let project = nova.project().clone();
        let result = nova.audio.apply(c, &Nova::plan_for(&project));
        nova.engine_replaced();
        nova.view.settings = load(nova);
        if let Err(e) = result {
            nova.view.settings.error = Some(e);
        }
    }
    nova.view.settings_open = open;
}

fn display_tab(nova: &mut Nova, ui: &mut egui::Ui) {
    use crate::prefs::{Look, MAX_SCALE, MIN_SCALE};
    ui.set_min_width(80.0 * theme::GRID);
    let d = &mut nova.view.display;
    let name = |l: &Look| match l {
        Look::Dark => s::THEME_DARK.to_owned(),
        Look::Light => s::THEME_LIGHT.to_owned(),
        Look::System => s::THEME_SYSTEM.to_owned(),
        Look::Custom(name) => name.clone(),
    };
    let themes: Vec<Look> = nova.themes.list.keys().cloned().map(Look::Custom).collect();
    Grid::new("display-settings").num_columns(2).spacing([theme::GRID * 4.0, theme::GRID * 2.0]).show(ui, |ui| {
        let label = ui.label(s::THEME).id;
        let combo = egui::ComboBox::from_id_salt(s::THEME).selected_text(name(&d.look)).show_ui(ui, |ui| {
            for l in Look::ALL.into_iter().chain(themes) {
                let text = name(&l);
                ui.selectable_value(&mut d.look, l, text);
            }
        });
        let _ = combo.response.labelled_by(label);
        ui.end_row();
        let label = ui.label(s::DISPLAY_SCALE).id;
        let mut percent = d.scale * 100.0;
        let slider = egui::Slider::new(&mut percent, MIN_SCALE * 100.0..=MAX_SCALE * 100.0).step_by(5.0);
        if ui.add(slider.suffix(" %")).labelled_by(label).changed() {
            d.scale = percent / 100.0;
        }
        ui.end_row();
    });
    ui.checkbox(&mut d.animate, s::ANIMATE);
    ui.checkbox(&mut d.tab_is_alt, s::TAB_IS_ALT).on_hover_text(s::TAB_IS_ALT_TIP);
    ui.add_space(theme::GRID * 4.0);
    ui.label(egui::RichText::new(s::THEMES).font(theme::strong(theme::SIZE_LARGE)));
    crate::themes::editor(nova, ui);
}

fn record_tab(nova: &mut Nova, ui: &mut egui::Ui) {
    let th = Theme::current(ui.ctx());
    ui.set_min_width(80.0 * theme::GRID);
    ui.horizontal(|ui| {
        let label = ui.label(s::FILE_TYPE).id;
        let combo = egui::ComboBox::from_id_salt(s::FILE_TYPE)
            .selected_text(s::take_type(nova.view.record_as))
            .show_ui(ui, |ui| {
                for k in Kind::ALL {
                    ui.selectable_value(&mut nova.view.record_as, k, s::take_type(k));
                }
            });
        let _ = combo.response.labelled_by(label);
    });
    ui.horizontal(|ui| {
        let label = ui.label(s::BIT_DEPTH).id;
        let combo = egui::ComboBox::from_id_salt(s::BIT_DEPTH).selected_text(s::bits(nova.view.bits.count())).show_ui(
            ui,
            |ui| {
                for b in Bits::ALL {
                    ui.selectable_value(&mut nova.view.bits, b, s::bits(b.count()));
                }
            },
        );
        let _ = combo.response.labelled_by(label);
    });
    ui.checkbox(&mut nova.recorder.starts_playback, s::START_WITH_RECORD);
    ui.checkbox(&mut nova.view.edge_fades, s::CLIP_EDGE_FADES);
    ui.add_space(theme::GRID * 4.0);
    ui.label(egui::RichText::new(s::WARP).font(theme::body(theme::SIZE_LARGE)).color(th.text));
    ui.add_space(theme::GRID * 2.0);
    let import = &mut nova.view.import;
    ui.horizontal(|ui| {
        let label = ui.label(s::SHORT_SAMPLES).id;
        let combo = egui::ComboBox::from_id_salt(s::SHORT_SAMPLES).selected_text(s::short_samples(import.short));
        let combo = combo.show_ui(ui, |ui| {
            for v in nova_engine::auto_warp::ShortSamples::ALL {
                ui.selectable_value(&mut import.short, v, s::short_samples(v));
            }
        });
        let _ = combo.response.labelled_by(label);
    });
    ui.checkbox(&mut import.long, s::LONG_SAMPLES);
    ui.horizontal(|ui| {
        let label = ui.label(s::DEFAULT_WARP_MODE).id;
        let combo = egui::ComboBox::from_id_salt(s::DEFAULT_WARP_MODE).selected_text(s::warp_mode(import.mode));
        let combo = combo.show_ui(ui, |ui| {
            for v in nova_core::warp::WarpMode::ALL {
                ui.selectable_value(&mut import.mode, v, s::warp_mode(v));
            }
        });
        let _ = combo.response.labelled_by(label);
    });
    ui.add_space(theme::GRID * 4.0);
    ui.label(egui::RichText::new(s::RECORDED_IN).color(th.text2));
    let dir = crate::commands::recorded_dir(nova).display().to_string();
    ui.add(egui::Label::new(egui::RichText::new(dir).color(th.text2)).truncate());
}

fn midi_tab(nova: &mut Nova, ui: &mut egui::Ui) {
    let th = Theme::current(ui.ctx());
    ui.set_min_width(80.0 * theme::GRID);
    let title = |ui: &mut egui::Ui, text: &str| {
        ui.label(egui::RichText::new(text).font(theme::body(theme::SIZE_LARGE)).color(th.text));
    };
    let (inputs, outputs) = nova.audio.midi_ports();
    title(ui, s::MIDI_INPUTS);
    let named = |r: egui::Response, what: &str, port: &str, on: bool| {
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, s::of(what, port)));
        r
    };
    let port = |ui: &mut egui::Ui, name: &str| {
        let width = 50.0 * theme::GRID;
        let (r, _) = ui.allocate_exact_size(egui::vec2(width, theme::CONTROL_HEIGHT), egui::Sense::hover());
        let left = egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center));
        ui.new_child(left).add(egui::Label::new(name).truncate());
    };
    for name in &inputs {
        ui.horizontal(|ui| {
            port(ui, name);
            let now = Wanted { inputs: nova.live.inputs.clone(), ..Default::default() }.input_on(name);
            let mut on = now;
            let r = ui.checkbox(&mut on, s::TRACK).on_hover_text(s::MIDI_INPUT_TIP);
            if named(r, s::TRACK, name, on).changed() {
                nova.live.inputs.insert(name.clone(), on);
            }
            let mut on = nova.remote.inputs.contains(name);
            let r = ui.checkbox(&mut on, s::REMOTE).on_hover_text(s::REMOTE_TIP);
            if named(r, s::REMOTE, name, on).changed() {
                set_in(&mut nova.remote.inputs, name, on);
            }
            let mut on = nova.sync.inputs.contains(name);
            let r = ui.checkbox(&mut on, s::SYNC).on_hover_text(s::SYNC_IN_TIP);
            if named(r, s::SYNC, name, on).changed() {
                set_in(&mut nova.sync.inputs, name, on);
            }
        });
    }
    let none = |ui: &mut egui::Ui, list: &[String]| {
        if list.is_empty() {
            ui.label(egui::RichText::new(s::MIDI_NO_PORT).color(th.text2));
        }
    };
    none(ui, &inputs);
    ui.add_space(theme::GRID * 2.0);
    title(ui, s::MIDI_OUTPUTS);
    for name in &outputs {
        ui.horizontal(|ui| {
            port(ui, name);
            let mut on = nova.remote.outputs.contains(name);
            let r = ui.checkbox(&mut on, s::REMOTE).on_hover_text(s::REMOTE_OUT_TIP);
            if named(r, s::REMOTE, name, on).changed() {
                set_in(&mut nova.remote.outputs, name, on);
            }
            let mut on = nova.sync.outputs.contains_key(name);
            let r = ui.checkbox(&mut on, s::SYNC).on_hover_text(s::SYNC_OUT_TIP);
            if named(r, s::SYNC, name, on).changed() {
                if on {
                    nova.sync.outputs.insert(name.clone(), Default::default());
                } else {
                    nova.sync.outputs.remove(name);
                }
            }
            let Some(how) = nova.sync.outputs.get_mut(name) else { return };
            for (pattern, text) in [(false, s::CLOCK_SONG), (true, s::CLOCK_PATTERN)] {
                let what = format!("{}, {text}", s::CLOCK_TYPE);
                let on = how.pattern == pattern;
                let r = crate::widgets::small_toggle(ui, on, text, &s::of(&what, name), th.accent, s::CLOCK_TYPE_TIP);
                if r.clicked() {
                    how.pattern = pattern;
                }
            }
            let ms = f64::from(how.delay) / 10.0;
            let field = crate::widgets::NumField::new(&s::of(s::CLOCK_DELAY, name), ms, -100.0, 100.0)
                .default_value(0.0)
                .chars(8)
                .text(format!("{ms:.1} ms"))
                .show(ui);
            if let Some(v) = field.value {
                how.delay = (v * 10.0).round() as i32;
            }
            field.response.on_hover_text(s::CLOCK_DELAY_TIP);
        });
    }
    none(ui, &outputs);
    ui.add_space(theme::GRID * 4.0);
    ui.horizontal(|ui| {
        let label = ui.label(s::TAKEOVER).id;
        let combo = egui::ComboBox::from_id_salt(s::TAKEOVER).selected_text(s::takeover(nova.remote.takeover));
        let combo = combo.show_ui(ui, |ui| {
            for t in nova_core::remote::Takeover::ALL {
                ui.selectable_value(&mut nova.remote.takeover, t, s::takeover(t));
            }
        });
        let _ = combo.response.labelled_by(label);
    });
    ui.checkbox(&mut nova.view.chase_notes, s::CHASE_NOTES);
    ui.checkbox(&mut nova.view.auto_reset, s::AUTO_RESET);
    ui.checkbox(&mut nova.notes.pitch_lock, s::PITCH_LOCK);
}

fn set_in(set: &mut std::collections::BTreeSet<String>, name: &str, on: bool) {
    if on {
        set.insert(name.to_owned());
    } else {
        set.remove(name);
    }
}

fn plugins_tab(nova: &mut Nova, ui: &mut egui::Ui) {
    let th = Theme::current(ui.ctx());
    let h = &mut nova.plugins;
    let before = h.prefs.clone();
    ui.set_min_width(110.0 * theme::GRID);
    ui.checkbox(&mut h.prefs.system_folders, s::SYSTEM_FOLDERS);
    let vst2 = nova_plugins::formats().contains(&PluginFormat::Vst2);
    let mut choose = None;
    let mut folders = vec![(s::VST3_FOLDER, &mut h.prefs.vst3_folder)];
    if vst2 {
        folders.push((s::VST2_FOLDER, &mut h.prefs.vst2_folder));
    }
    for (name, folder) in folders {
        ui.horizontal(|ui| {
            ui.label(name);
            if ui.button(s::CHOOSE).clicked() {
                choose = Some(name == s::VST3_FOLDER);
            }
            if let Some(dir) = folder.clone() {
                if ui.button(s::CLEAR).clicked() {
                    *folder = None;
                }
                ui.add(egui::Label::new(egui::RichText::new(dir.display().to_string()).color(th.text2)).truncate());
            }
        });
    }
    let moved = |p: &crate::plugins::Prefs| (p.system_folders, p.vst3_folder.clone(), p.vst2_folder.clone());
    if moved(&before) != moved(&h.prefs) {
        h.scan(false, None);
    }
    ui.horizontal(|ui| {
        let busy = h.scanning();
        if ui.add_enabled(busy.is_none(), egui::Button::new(s::RESCAN)).on_hover_text(s::RESCAN_TIP).clicked() {
            let all = ui.input(|i| i.modifiers.alt);
            h.scan(all, None);
        }
        ui.label(match busy {
            Some((n, of)) => s::scanning(n, of),
            None => s::plugins_found(h.catalog.entries().len()),
        });
    });
    let failures: Vec<_> = h.catalog.failures().map(|(p, f)| (p.to_path_buf(), f.clone())).collect();
    if !failures.is_empty() {
        ui.add_space(theme::GRID * 2.0);
        ui.label(egui::RichText::new(s::SET_ASIDE).font(theme::body(theme::SIZE_LARGE)).color(th.text));
        egui::ScrollArea::vertical().max_height(40.0 * theme::GRID).auto_shrink([false, true]).show(ui, |ui| {
            for (path, why) in failures {
                ui.horizontal(|ui| {
                    let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                    let retry = ui.add_enabled(h.scanning().is_none(), egui::Button::new(s::RETRY));
                    retry.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, s::of(s::RETRY, &file)));
                    if retry.clicked() {
                        h.scan(false, Some(&path));
                    }
                    let why = match &why {
                        Failure::Crash => s::SCAN_CRASHED,
                        Failure::Timeout => s::SCAN_TIMEOUT,
                        Failure::Error(e) => e,
                    };
                    let text = egui::RichText::new(format!("{file}: {why}")).color(th.text2);
                    ui.add(egui::Label::new(text).truncate()).on_hover_text(path.display().to_string());
                });
            }
        });
    }
    ui.add_space(theme::GRID * 2.0);
    ui.checkbox(&mut h.prefs.multiple_windows, s::MULTIPLE_WINDOWS);
    ui.checkbox(&mut h.prefs.hide_windows, s::HIDE_WINDOWS);
    ui.checkbox(&mut h.prefs.auto_open, s::AUTO_OPEN);
    if let Some(vst3) = choose {
        crate::ask::folder(nova, move |nova, dir| {
            let h = &mut nova.plugins;
            *(if vst3 { &mut h.prefs.vst3_folder } else { &mut h.prefs.vst2_folder }) = Some(dir);
            h.scan(false, None);
        });
    }
}
