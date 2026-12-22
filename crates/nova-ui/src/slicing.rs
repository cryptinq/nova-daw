//! "Slice to New MIDI Track": what to cut an audio clip by, then the work.

use egui::Ui;
use nova_core::arrangement::PlacementId;
use nova_core::edit;
use nova_core::slice::{self, By};
use nova_core::time::Ticks;
use nova_engine::audio_data::AudioData;

use crate::app::Nova;
use crate::arrange::Selection;
use crate::commands;
use crate::strings as s;
use crate::theme;
use crate::widgets;

/// The question, while it is asked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slicing {
    clip: PlacementId,
    pub by: By,
    pub preserve: bool,
}

/// Every choice: the song's divisions, then what the clip has.
const DIVISIONS: [(Ticks, &str); 6] = [
    (Ticks::quarters(4), "1 Bar"),
    (Ticks::beat(2), "1/2"),
    (Ticks::beat(4), "1/4"),
    (Ticks::beat(8), "1/8"),
    (Ticks::beat(16), "1/16"),
    (Ticks::beat(32), "1/32"),
];

fn text(by: By) -> &'static str {
    match by {
        By::Transients => s::BY_TRANSIENT,
        By::Markers => s::BY_MARKER,
        By::Division(d) => DIVISIONS.iter().find(|x| x.0 == d).map_or("", |x| x.1),
    }
}

/// The one audio clip that is selected.
pub fn target(nova: &Nova) -> Option<PlacementId> {
    let [id] = commands::clips_in_selection(nova)[..] else { return None };
    let clip = &edit::find_on_track(nova.project(), id)?.1.clip;
    clip.audio().filter(|_| clip.frozen.is_none()).map(|_| id)
}

pub fn ask(nova: &mut Nova, clip: PlacementId) {
    nova.view.slicing = Some(Slicing { clip, by: By::Transients, preserve: true });
}

fn found(nova: &Nova, id: PlacementId, by: By) -> Vec<Ticks> {
    let p = nova.project();
    let Some((_, c)) = edit::find_on_track(p, id) else { return Vec::new() };
    let analysis = c.clip.audio().and_then(|(a, _)| nova.media.analysis(a));
    let mut sounds = analysis.map_or(Vec::new(), |a| a.transients.clone());
    if let Some(w) = &c.clip.warp {
        sounds = w.transients.apply(&sounds);
    }
    slice::cuts(p, c, by, &sounds)
}

pub fn window(nova: &mut Nova, ctx: &egui::Context) {
    let Some(mut ask) = nova.view.slicing else { return };
    let Some(warped) = edit::find_on_track(nova.project(), ask.clip).map(|(_, c)| c.clip.warp.is_some()) else {
        nova.view.slicing = None;
        return;
    };
    let n = found(nova, ask.clip, ask.by).len();
    let fits = n <= nova_core::rack::MAX_CHAINS;
    let (mut go, mut close) = (false, false);
    let modal = egui::Modal::new(egui::Id::unique("slicing")).show(ctx, |ui: &mut Ui| {
        ui.set_width(80.0 * theme::GRID);
        ui.label(s::SLICE_TO_TRACK);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(s::ONE_SLICE_PER);
            widgets::menu_button(ui, text(ask.by), s::SLICE_BY, 30.0 * theme::GRID, |ui| {
                let all = DIVISIONS.iter().map(|d| By::Division(d.0));
                for by in all.chain([By::Transients]).chain(warped.then_some(By::Markers)) {
                    if ui.selectable_label(ask.by == by, text(by)).clicked() {
                        ask.by = by;
                        ui.close();
                    }
                }
            });
        });
        ui.add_enabled(warped, egui::Checkbox::new(&mut ask.preserve, s::PRESERVE_TIMING))
            .on_hover_text(s::PRESERVE_TIMING_TIP);
        ui.label(if fits { s::slices(n) } else { s::TOO_MANY_SLICES.to_owned() });
        ui.separator();
        ui.horizontal(|ui| {
            go = ui.add_enabled(fits, egui::Button::new(s::SLICE)).clicked();
            close = ui.button(s::CANCEL).clicked();
        });
        go |= fits && ui.input(|i| i.key_pressed(egui::Key::Enter));
    });
    nova.view.slicing = (!(close || go || modal.should_close())).then_some(ask);
    if go && let Err(e) = run(nova, ask) {
        nova.view.message = e;
    }
}

/// Cuts the clip. With its warping kept, what it sounds like is written to a file first.
pub fn run(nova: &mut Nova, how: Slicing) -> Result<(), String> {
    let p = nova.project().clone();
    let Some((track, c)) = edit::find_on_track(&p, how.clip) else { return Ok(()) };
    let Some((asset, _)) = c.clip.audio() else { return Ok(()) };
    let cuts = found(nova, how.clip, how.by);
    let mut written = None;
    let slices = if how.preserve && c.clip.warp.is_some() {
        if !nova.media.library().files.contains_key(&asset) {
            return Err(s::ANALYZING.to_owned());
        }
        let rate = nova.media.library().rate;
        let frames = p.tempo.sample_at(c.start + slice::once(c), rate) - p.tempo.sample_at(c.start, rate);
        // The clip alone, without the envelopes of its devices nor its track.
        let opts = nova.render_options();
        let lib = nova.media.library();
        let sides = nova_engine::offline::render_clips(&p, track, lib, opts, c.start, frames.max(0) as usize);
        let data = AudioData { rate, frames: frames.max(0) as usize, channels: sides.into() };
        written = Some((commands::write_processed(nova, "Slice", &c.clip.name, &data)?, data));
        slice::heard(&p, c, &cuts, rate)
    } else {
        slice::raw(&p, c, &cuts)
    };
    let mut made = None;
    let mut new = asset;
    nova.history.edit(s::SLICE_TO_TRACK, |p| {
        if let Some((a, _)) = &written {
            new = edit::add_asset(p, a.clone());
        }
        made = slice::build(p, how.clip, new, &slices, s::slice);
    });
    if let Some((_, data)) = &written {
        nova.media.insert(new, data);
    }
    match made {
        Some((track, _)) => {
            nova.arrange.selection = Selection::Tracks(vec![track]);
            nova.device_view.open = true;
            Ok(())
        }
        None => Err(s::TOO_MANY_SLICES.to_owned()),
    }
}
