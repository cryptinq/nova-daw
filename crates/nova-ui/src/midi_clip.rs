//! MIDI clips in the Arrangement View (`docs/spec/03-arrangement.md`, `05-midi.md`): their
//! drawing, their creation and what editing commands do to them.

use std::sync::Arc;

use egui::{Color32, Mesh, Rect, pos2, vec2};
use nova_core::arrangement::{Placement, PlacementId, TrackId, TrackKind};
use nova_core::clip_envelope::joined;
use nova_core::edit;
use nova_core::groove;
use nova_core::notes::Midi;
use nova_core::project::{Project, TickRange};
use nova_core::time::Ticks;

use crate::app::Nova;
use crate::arrange::Selection;
use crate::strings as s;
use crate::theme;

/// Keys shown at least, so that one note does not fill the clip.
const MIN_KEYS: f32 = 12.0;

/// Notes of a clip as one mesh: `cr` is the whole clip, `band` the part below its title, `vis`
/// what shows of it. Notes too close to be told apart are drawn once.
pub fn notes_mesh(c: &Placement, m: &Midi, cr: Rect, band: Rect, vis: Rect, on: Color32, off: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    let (lo, hi) = m.notes.iter().fold((127u8, 0u8), |(a, b), n| (a.min(n.key), b.max(n.key)));
    if lo > hi || vis.width() <= 0.0 {
        return mesh;
    }
    let px = cr.width() as f64 / c.len.0.max(1) as f64;
    let keys = ((hi - lo) as f32 + 1.0).max(MIN_KEYS);
    let top_key = (hi as f32 + lo as f32 + keys) / 2.0;
    let area = band.shrink2(vec2(0.0, theme::GRID / 2.0));
    let h = area.height() / keys;
    let bar = (h - if h > 3.0 { 1.0 } else { 0.0 }).max(1.0);
    for (turn, p) in m.window.pieces(c.len).enumerate() {
        let x_of = |t: Ticks| cr.left() + ((p.at + (t - p.from)).0 as f64 * px) as f32;
        let end = p.from + p.len;
        let (x0, x1) = (x_of(p.from), x_of(end));
        if x1 < vis.left() {
            continue;
        }
        if x0 > vis.right() {
            break;
        }
        // A tick where the loop turns.
        if turn > 0 && x0 >= vis.left() {
            let mark = Rect::from_min_size(pos2(x0, band.top()), vec2(1.0, (2.0 * theme::GRID).min(band.height())));
            mesh.add_colored_rect(mark, on);
        }
        let mut drawn = [f32::MIN; 128];
        let first = m.notes.partition_point(|n| n.start < p.from);
        for n in m.notes[first..].iter().take_while(|n| n.start < end) {
            let (a, b) = (x_of(n.start), x_of(n.end().min(end)));
            let last = &mut drawn[n.key as usize & 127];
            if b < vis.left() || (n.on && b <= *last) {
                continue;
            }
            if a > vis.right() {
                break;
            }
            let y = area.top() + (top_key - n.key as f32 - 1.0) * h;
            // A gap shows between notes that follow each other, when there is room for it.
            let b = if b - a > 3.0 { b - 0.5 } else { b.max(a + 1.0) };
            let r = Rect::from_min_max(pos2(a.max(vis.left()), y), pos2(b.min(vis.right()), y + bar));
            mesh.add_colored_rect(r, if n.on { on } else { off });
            *last = b;
        }
    }
    mesh
}

/// `Ctrl+Shift+M`: an empty clip on each selected MIDI track, over the selected time, or one bar
/// from the insert marker.
pub fn insert(nova: &mut Nova) {
    let p = nova.project().clone();
    let (range, tracks) = match nova.arrange.selection.span(&p) {
        Some((r, t)) if !r.is_empty() => (Some(r), t),
        Some((_, t)) => (None, t),
        None => (None, nova.arrange.selection.tracks(&p)),
    };
    let tracks: Vec<TrackId> =
        tracks.into_iter().filter(|t| p.lane(*t).is_some_and(|(t, _)| t.kind == TrackKind::Midi)).collect();
    if tracks.is_empty() {
        nova.view.message = s::SELECT_MIDI_TRACK.to_owned();
        return;
    }
    let at = nova.view.insert;
    add(nova, &tracks, |t| range.unwrap_or_else(|| free_bar(&p, t, at)));
}

/// Double-click in the empty lane of a MIDI track.
pub fn insert_at(nova: &mut Nova, track: TrackId, at: Ticks) {
    let range = free_bar(nova.project(), track, at);
    add(nova, &[track], |_| range);
}

fn add(nova: &mut Nova, tracks: &[TrackId], range: impl Fn(TrackId) -> TickRange) {
    let mut ids = Vec::new();
    nova.history.edit(s::INSERT_MIDI_CLIP, |p| {
        ids = tracks.iter().filter_map(|t| edit::add_midi_clip(p, *t, range(*t))).collect();
    });
    if let Some((_, c)) = ids.first().and_then(|id| edit::find(nova.project(), *id)) {
        nova.view.insert = c.start;
        nova.arrange.selection = Selection::Clips(ids);
        nova.clip_view.open = true;
    }
}

/// One bar from `at`, up to the next clip.
fn free_bar(p: &Project, track: TrackId, at: Ticks) -> TickRange {
    let bar = p.meter.signature_at(at).bar_len();
    let next = p.lane(track).and_then(|(_, clips)| clips.iter().map(|c| c.start).find(|s| *s > at));
    TickRange::new(at, next.map_or(at + bar, |n| n.min(at + bar)))
}

/// Joins the clips of a MIDI track inside `range` into one, loops written out.
pub fn consolidate(p: &mut Project, track: TrackId, range: TickRange) -> Option<PlacementId> {
    // The parts inside the range, cut like any other edit cuts them, as they are heard.
    let mut cut = p.clone();
    let all: Vec<PlacementId> = cut.lane(track)?.1.iter().map(|c| c.id).collect();
    all.into_iter().for_each(|id| groove::commit(&mut cut, id, &[]));
    edit::split_range(&mut cut, &[track], range);
    let parts: Vec<Placement> = cut
        .lane(track)?
        .1
        .iter()
        .filter(|c| c.start >= range.start && c.end() <= range.end() && c.clip.midi().is_some())
        .cloned()
        .collect();
    let first = parts.first()?;
    let mut all = Midi::new(range.len);
    for c in parts.iter().filter(|c| c.clip.active) {
        if let Some(m) = c.clip.midi() {
            all.write(c.start - range.start, m, c.len);
        }
    }
    let envelopes = joined(&parts, range);
    edit::clear(p, track, range);
    let id = edit::add_midi_clip(p, track, range)?;
    edit::update_clips(p, &[id], |c, _| {
        c.envelopes = envelopes.clone();
        (c.name, c.color, c.gain_db) = (first.clip.name.clone(), first.clip.color, first.clip.gain_db);
    });
    edit::edit_midi(p, id, |m| *m = all);
    Some(id)
}

/// The base of a drag that slides the content of a MIDI clip, `by` later on the timeline.
pub fn slide(p: &mut Project, base: &Arc<Project>, id: PlacementId, by: Ticks) {
    *p = (**base).clone();
    edit::edit_midi(p, id, |m| m.window = m.window.moved(Ticks::ZERO - by));
}
