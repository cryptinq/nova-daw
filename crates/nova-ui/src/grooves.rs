//! The groove pool, below the browser, and the groove of the clips that are selected
//! (`docs/spec/05-midi.md`, « Grooves »).

use egui::{Label, Rect, RichText, Sense, Ui, pos2, vec2};
use egui_phosphor::regular as icon;
use nova_core::arrangement::{Placement, PlacementId, TrackKind};
use nova_core::edit;
use nova_core::groove::{self, BASES, Groove, GrooveId, Hit, MAX_AMOUNT};
use nova_core::project::{Project, TickRange};
use nova_core::time::Ticks;
use nova_library::{Kind, Place};

use crate::app::Nova;
use crate::arrange::Selection;
use crate::browser::Naming;
use crate::keymap::Context;
use crate::load::Load;
use crate::strings as s;
use crate::theme::{self, Theme};
use crate::widgets::{self, NumField};

const HEADER: f32 = theme::CONTROL_HEIGHT + 5.0 * theme::GRID;
const ROW: f32 = 2.0 * theme::CONTROL_HEIGHT + 2.0 * theme::GRID;
/// Rows seen at least, at most.
const ROWS: (usize, usize) = (2, 5);
/// How long after its start a sound is as loud as it gets.
const ATTACK_SECONDS: f64 = 0.05;

/// What a groove of the browser takes the place of.
#[derive(Debug, Clone, PartialEq)]
pub struct Swap {
    pub groove: Option<GrooveId>,
    pub clips: Vec<PlacementId>,
}

#[derive(Debug, Clone, Default)]
pub struct GroovesUi {
    pub open: bool,
    pub swap: Option<Swap>,
    /// Where the pool was drawn: clips can be dropped there.
    pub area: Option<Rect>,
}

/// Grid, its name, and how late every other line is, in percent of two.
const SWINGS: [(u8, &str, [u8; 6]); 3] = [
    (1, "1/8", [54, 58, 62, 66, 70, 74]),
    (3, "1/16", [54, 58, 62, 66, 70, 74]),
    (5, "1/32", [54, 58, 62, 66, 70, 74]),
];

/// Those that come with the program: straight, and swings.
pub fn own() -> Vec<(String, Groove)> {
    let straight = Groove::swing(s::STRAIGHT, 3, 50.0);
    let swings = SWINGS.iter().flat_map(|(base, name, shares)| {
        shares.iter().map(move |x| Groove::swing(&s::swing(name, *x), *base, f64::from(*x)))
    });
    std::iter::once(straight).chain(swings).map(|g| (format!("groove:{}", g.name), g)).collect()
}

pub fn toggle(nova: &mut Nova) {
    // Closed browser: it opens with the pool.
    let shown = nova.grooves.open && nova.browser.open;
    nova.grooves.open = !shown;
    nova.browser.open |= !shown;
}

/// Loads a groove from the browser: in the pool, or in place of the one that is swapped.
pub fn load(nova: &mut Nova, g: &Groove) {
    let Some(mut swap) = nova.grooves.swap.take() else {
        nova.history.edit(s::UNDO_ADD_GROOVE, |p| {
            groove::add(p, g);
        });
        nova.grooves.open = true;
        return;
    };
    nova.history.edit(s::UNDO_SWAP_GROOVE, |p| match swap.groove {
        Some(id) => {
            if let Some(there) = p.grooves.iter_mut().find(|o| o.id == id) {
                *there = Groove { id, ..g.clone() };
            }
        }
        None => {
            let id = groove::add(p, g);
            give(p, &swap.clips, Some(id));
            swap.groove = Some(id);
        }
    });
    nova.grooves.swap = Some(swap);
}

fn give(p: &mut Project, clips: &[PlacementId], g: Option<GrooveId>) {
    let ids: Vec<PlacementId> =
        clips.iter().copied().filter(|id| edit::find(p, *id).is_some_and(|(_, c)| groove::takes(&c.clip))).collect();
    edit::update_clips(p, &ids, |c, _| c.groove = g);
}

/// A groove over the arrangement: on a clip it is given, on a MIDI track it becomes a clip.
pub fn drop(nova: &mut Nova, ui: &Ui, g: &Groove, pos: egui::Pos2, released: bool) -> Result<(), String> {
    let Some((Some(lane), at)) = crate::arrange::spot_at(nova, pos) else { return Ok(()) };
    let t = nova.arrange.t_of(nova.arrange.lanes(), pos.x);
    let p = nova.project();
    let Some((track, clips)) = p.lane(lane) else { return Ok(()) };
    let clip = clips.iter().find(|c| c.start <= t && c.end() > t).cloned();
    let midi = track.kind == TrackKind::Midi && track.frozen.is_none();
    if !released {
        if let (true, Some(r)) = (clip.is_some() || midi, crate::arrange::lane_rect(nova, lane)) {
            let x = |t: Ticks| nova.arrange.x_of(nova.arrange.lanes(), t);
            let (a, b) = clip.map_or((at, at + g.len), |c| (c.start, c.end()));
            let r = Rect::from_min_max(pos2(x(a), r.top()), pos2(x(b), r.bottom())).intersect(nova.arrange.lanes());
            let line = egui::Stroke::new(2.0, Theme::current(ui.ctx()).accent);
            ui.painter().rect_stroke(r, 0.0, line, egui::StrokeKind::Inside);
        }
        return Ok(());
    }
    if let Some(c) = clip {
        if !groove::takes(&c.clip) {
            return Err(s::GROOVE_NEEDS_WARP.to_owned());
        }
        nova.history.edit(s::UNDO_APPLY_GROOVE, |p| {
            let id = groove::add(p, g);
            give(p, &[c.id], Some(id));
        });
    } else if midi {
        let mut new = None;
        nova.history.edit(s::UNDO_ADD_CLIP, |p| {
            new = edit::add_midi_clip(p, lane, TickRange { start: at, len: g.len });
            if let Some(id) = new {
                edit::update_clips(p, &[id], |c, _| c.name.clone_from(&g.name));
                edit::edit_midi(p, id, |m| m.put(groove::notes(g)));
            }
        });
        nova.arrange.selection = Selection::Clips(new.into_iter().collect());
    }
    Ok(())
}

/// Where sounds start in the file of a clip, with those the user changed.
fn sounds(nova: &Nova, c: &Placement) -> Vec<i64> {
    let found = c.clip.audio().and_then(|(a, _)| nova.media.analysis(a));
    found.map_or(Vec::new(), |a| a.transients.clone())
}

/// Takes the timing and the accents of a clip.
pub fn extract(nova: &mut Nova, id: PlacementId) {
    let p = nova.project();
    let Some((_, c)) = edit::find(p, id) else { return };
    let (len, hits) = match c.clip.audio() {
        None => groove::hits_of(c),
        Some((asset, _)) => {
            let starts = sounds(nova, c);
            let starts = c.clip.warp.as_ref().map_or(starts.clone(), |w| w.transients.apply(&starts));
            let brace = c.clip.warp.as_ref().filter(|w| w.looped).map(|w| w.brace);
            let from = c.clip.warp.as_ref().map_or(Ticks::ZERO, |w| w.start);
            let r = groove::played(brace, from, c.len);
            let time = |f: i64| match &c.clip.warp {
                Some(w) => w.map.time_at(f as f64) - r.start,
                None => edit::tick_of_frame(p, c, f as f64) - c.start,
            };
            let data = nova.media.library().files.get(&asset);
            let k = p.assets.get(&asset).zip(data).map_or(1.0, |(a, d)| f64::from(d.rate) / f64::from(a.rate.max(1)));
            let level = |f: i64| {
                let Some(d) = data else { return 0.0 };
                let a = ((f as f64 * k) as usize).min(d.frames);
                let b = (a + (ATTACK_SECONDS * f64::from(d.rate)) as usize).min(d.frames);
                d.channels.iter().flat_map(|c| &c[a..b]).fold(0.0f32, |m, x| m.max(x.abs()))
            };
            let all: Vec<(Ticks, f32)> = starts
                .into_iter()
                .map(|f| (time(f), f))
                .filter(|(t, _)| *t >= Ticks::ZERO && *t < r.len)
                .map(|(t, f)| (t, level(f)))
                .collect();
            let top = all.iter().map(|x| x.1).fold(1e-6, f32::max);
            let hit = |(at, v): (Ticks, f32)| Hit { at, velocity: (v / top * 127.0).round().clamp(1.0, 127.0) as u8 };
            (r.len, all.into_iter().map(hit).collect())
        }
    };
    let name = if c.clip.name.is_empty() { s::GROOVE.to_owned() } else { c.clip.name.clone() };
    match groove::extracted(&name, len, hits) {
        Some(g) => {
            nova.history.edit(s::EXTRACT_GROOVE, |p| {
                groove::add(p, &g);
            });
            (nova.grooves.open, nova.browser.open) = (true, true);
        }
        None => nova.view.message = s::NOTHING_TO_EXTRACT.to_owned(),
    }
}

fn hot_swap(nova: &mut Nova, swap: Swap) {
    if nova.grooves.swap.as_ref() == Some(&swap) {
        nova.grooves.swap = None;
        return;
    }
    nova.grooves.swap = Some(swap);
    let b = &mut nova.browser;
    (b.open, b.swap) = (true, None);
    b.go(Place::Kinds(vec![Kind::Groove]));
    nova.view.focus = Context::Browser;
}

fn commit(nova: &mut Nova, clips: &[Placement]) {
    let all: Vec<(PlacementId, Vec<i64>)> = clips.iter().map(|c| (c.id, sounds(nova, c))).collect();
    nova.history.edit(s::UNDO_COMMIT_GROOVE, |p| {
        for (id, sounds) in &all {
            groove::commit(p, *id, sounds);
        }
    });
}

/// In the Clip View: which groove, another one from the browser, and its writing in the clip.
pub fn clip_row(nova: &mut Nova, ui: &mut Ui, clips: &[Placement]) {
    let clips: Vec<Placement> = clips.iter().filter(|c| groove::takes(&c.clip)).cloned().collect();
    let Some(first) = clips.first() else { return };
    let th = Theme::current(ui.ctx());
    let ids: Vec<PlacementId> = clips.iter().map(|c| c.id).collect();
    let now = first.clip.groove.and_then(|g| groove::find(nova.project(), g)).cloned();
    let same = clips.iter().all(|c| c.clip.groove == first.clip.groove);
    ui.horizontal(|ui| {
        crate::clip_view::row_label(ui, s::GROOVE);
        let text = match &now {
            _ if !same => s::SEVERAL,
            Some(g) => &g.name,
            None => s::NONE,
        };
        let mut chosen = None;
        widgets::menu_button(ui, text, s::CLIP_GROOVE, 27.0 * theme::GRID, |ui| {
            if ui.radio(same && now.is_none(), s::NONE).clicked() {
                chosen = Some(None);
            }
            for g in &nova.project().grooves {
                if ui.radio(same && first.clip.groove == Some(g.id), &g.name).clicked() {
                    chosen = Some(Some(g.id));
                }
            }
            ui.separator();
            if ui.button(s::OPEN_GROOVE_POOL).clicked() {
                (nova.grooves.open, nova.browser.open) = (true, true);
                ui.close();
            }
            if chosen.is_some() {
                ui.close();
            }
        });
        if let Some(g) = chosen {
            nova.history.edit(s::UNDO_APPLY_GROOVE, |p| give(p, &ids, g));
        }
        let swap = Swap { groove: now.as_ref().filter(|_| same).map(|g| g.id), clips: ids.clone() };
        let on = nova.grooves.swap.as_ref() == Some(&swap);
        let name = s::HOT_SWAP_GROOVE;
        if widgets::icon_button(ui, icon::ARROWS_CLOCKWISE, name, on.then_some(th.accent), name).clicked() {
            hot_swap(nova, swap);
        }
        let some = clips.iter().any(|c| c.clip.groove.is_some());
        let button = egui::Button::new(RichText::new(s::COMMIT).font(theme::body(theme::SIZE_SMALL)));
        if ui.add_enabled(some, button).on_hover_text(s::COMMIT_TIP).clicked() {
            commit(nova, &clips);
        }
    });
}

/// A drag of a number is one step of the history.
fn numeric(nova: &mut Nova, out: &widgets::NumOutput, what: &'static str, f: impl FnOnce(&mut Project, f64)) {
    if out.began {
        nova.history.begin_gesture(what);
    }
    if let Some(v) = out.value {
        nova.history.edit(what, |p| f(p, v));
    }
    if out.ended {
        nova.history.end_gesture();
    }
}

fn amount(nova: &mut Nova, ui: &mut Ui, name: &str) {
    let v = nova.project().groove_amount;
    let field = NumField::new(name, f64::from(v), 0.0, f64::from(MAX_AMOUNT)).default_value(100.0).chars(5);
    let out = field.text(format!("{v} %")).show(ui);
    numeric(nova, &out, s::GROOVE_AMOUNT, |p, v| p.groove_amount = v as u8);
}

/// In the control bar, once a clip has a groove.
pub fn control(nova: &mut Nova, ui: &mut Ui) {
    if groove::is_used(nova.project()) {
        amount(nova, ui, s::GROOVE_AMOUNT_BAR);
    }
}

pub fn height(nova: &Nova) -> f32 {
    HEADER + nova.project().grooves.len().clamp(ROWS.0, ROWS.1) as f32 * ROW
}

pub fn pool(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let area = ui.max_rect();
    nova.grooves.area = Some(area);
    ui.painter().hline(area.x_range(), area.top(), egui::Stroke::new(1.0, th.line));
    ui.add_space(theme::GRID);
    ui.horizontal(|ui| {
        ui.label(RichText::new(s::GROOVE_POOL).color(th.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::icon_button(ui, icon::X, s::CLOSE_GROOVE_POOL, None, s::CLOSE_GROOVE_POOL).clicked() {
                nova.grooves.open = false;
            }
            amount(nova, ui, s::GROOVE_AMOUNT);
            ui.label(RichText::new(s::AMOUNT).font(theme::body(theme::SIZE_SMALL)).color(th.text3));
        });
    });
    let all = nova.project().grooves.clone();
    if all.is_empty() {
        ui.label(RichText::new(s::GROOVE_POOL_EMPTY).font(theme::body(theme::SIZE_SMALL)).color(th.text3));
    }
    egui::ScrollArea::vertical().id_salt("groove-pool").auto_shrink([false, false]).show(ui, |ui| {
        for g in &all {
            one(nova, ui, g);
        }
    });
    // A clip that is over it gives its groove.
    let over = nova.arrange.is_moving_clips() && ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| area.contains(p));
    if over {
        ui.painter().rect_stroke(area, 0.0, egui::Stroke::new(2.0, th.accent), egui::StrokeKind::Inside);
    }
}

fn one(nova: &mut Nova, ui: &mut Ui, g: &Groove) {
    let th = Theme::current(ui.ctx());
    let used = groove::users(nova.project(), g.id) > 0;
    let name = |what: &str| s::of(what, &g.name);
    ui.push_id(g.id.0, |ui| {
        ui.horizontal(|ui| {
            let buttons = 2.0 * (theme::CONTROL_HEIGHT + 2.0 * theme::GRID);
            let color = if used { th.text } else { th.text3 };
            let size = vec2(ui.available_width() - buttons, theme::CONTROL_HEIGHT);
            let label = Label::new(RichText::new(&g.name).color(color)).truncate().sense(Sense::click_and_drag());
            let r = ui.allocate_ui(size, |ui| {
                ui.set_min_size(size);
                ui.add(label)
            });
            let r = r.inner.on_hover_text(if used { s::GROOVE_TIP } else { s::UNUSED_GROOVE_TIP });
            if r.drag_started() {
                nova.browser.drag = Some(Load::Groove(Box::new(g.clone())));
                nova.browser.drag_name.clone_from(&g.name);
            }
            r.context_menu(|ui| {
                if ui.button(s::DELETE).clicked() {
                    nova.history.edit(s::UNDO_DELETE_GROOVE, |p| {
                        let clips: Vec<PlacementId> =
                            groove::clips(p).filter(|c| c.clip.groove == Some(g.id)).map(|c| c.id).collect();
                        edit::update_clips(p, &clips, |c, _| c.groove = None);
                        p.grooves.retain(|o| o.id != g.id);
                    });
                    ui.close();
                }
            });
            let swap = Swap { groove: Some(g.id), clips: Vec::new() };
            let on = nova.grooves.swap.as_ref().is_some_and(|s| s.groove == Some(g.id));
            let lit = on.then_some(th.accent);
            if widgets::icon_button(ui, icon::ARROWS_CLOCKWISE, &name(s::HOT_SWAP), lit, s::HOT_SWAP_GROOVE).clicked() {
                if on {
                    nova.grooves.swap = None;
                } else {
                    hot_swap(nova, swap);
                }
            }
            ui.add_enabled_ui(nova.places.library.is_some(), |ui| {
                let save = widgets::icon_button(ui, icon::FLOPPY_DISK, &name(s::SAVE_GROOVE), None, s::SAVE_TO_LIBRARY);
                if save.clicked() {
                    nova.browser.naming = Some(Naming::Groove(g.id, g.name.clone()));
                }
            });
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::GRID / 2.0;
            let base = BASES[usize::from(g.base).min(BASES.len() - 1)].0;
            widgets::menu_button(ui, base, &name(s::BASE), 10.0 * theme::GRID, |ui| {
                for (i, (text, _)) in BASES.iter().enumerate() {
                    if ui.radio(i == usize::from(g.base), *text).clicked() {
                        nova.history.edit(s::UNDO_GROOVE, |p| set(p, g.id, |g| g.base = i as u8));
                        ui.close();
                    }
                }
            });
            type Set = fn(&mut Groove, i32);
            type Field = (&'static str, &'static str, i32, (i32, i32), i32, Set);
            let fields: [Field; 4] = [
                (s::GROOVE_QUANTIZE, "Q", g.quantize.into(), (0, 100), 0, |g, v| g.quantize = v as u8),
                (s::TIMING, "T", g.timing.into(), (0, 100), 100, |g, v| g.timing = v as u8),
                (s::GROOVE_RANDOM, "R", g.random.into(), (0, 100), 0, |g, v| g.random = v as u8),
                (s::GROOVE_VELOCITY, "V", g.velocity.into(), (-100, 100), 0, |g, v| g.velocity = v as i8),
            ];
            for (what, short, v, (lo, hi), rest, write) in fields {
                let label = RichText::new(short).font(theme::body(theme::SIZE_SMALL)).color(th.text3);
                ui.label(label).on_hover_text(what);
                let label = name(what);
                let field = NumField::new(&label, f64::from(v), f64::from(lo), f64::from(hi));
                let out = field.default_value(f64::from(rest)).chars(4).text(v.to_string()).show(ui);
                numeric(nova, &out, s::UNDO_GROOVE, |p, v| set(p, g.id, |g| write(g, v as i32)));
            }
        });
        ui.add_space(theme::GRID);
    });
}

fn set(p: &mut Project, id: GrooveId, f: impl FnOnce(&mut Groove)) {
    if let Some(g) = p.grooves.iter_mut().find(|g| g.id == id) {
        f(g);
    }
}
