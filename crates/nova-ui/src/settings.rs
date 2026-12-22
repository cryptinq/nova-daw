//! The settings window, Audio tab (`docs/spec/01-fenetre.md`, « Réglages »).

use egui::Grid;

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
    caps: DeviceCaps,
    error: Option<String>,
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
        ui.label(egui::RichText::new(s::TAB_AUDIO).font(theme::body(theme::SIZE_LARGE)).color(th.text));
        ui.add_space(theme::GRID * 2.0);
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
                            apply = Some(AudioChoice {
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
                ui.label(s::DROPOUTS);
                ui.label(d.dropouts.to_string());
                ui.end_row();
            }
        });
        if let Some(e) = &nova.view.settings.error {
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
        ui.checkbox(&mut nova.view.edge_fades, s::CLIP_EDGE_FADES);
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
