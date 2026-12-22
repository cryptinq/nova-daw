//! Linked tracks in the interface: what is selected on one is selected on all.

use nova_core::arrangement::{PlacementId, Track, TrackId};
use nova_core::links;

use crate::app::Nova;
use crate::arrange::Selection;
use crate::strings as s;
use crate::theme::{self, Theme};

/// What was selected, and the link whose sign is under the pointer.
#[derive(Debug, Clone, Default)]
pub struct LinksUi {
    seen: Selection,
    hovered: Option<u64>,
    lit: Option<u64>,
}

/// Each time something else is selected: the linked tracks follow.
pub fn follow(nova: &mut Nova) {
    if nova.arrange.selection == nova.links.seen {
        return;
    }
    let p = nova.project();
    if links::any(p) {
        let new = match (&nova.arrange.selection, &nova.links.seen) {
            // One that is taken out takes those that came with it.
            (Selection::Clips(now), Selection::Clips(was)) if now.len() < was.len() => {
                let gone: Vec<PlacementId> = was.iter().copied().filter(|c| !now.contains(c)).collect();
                let gone = links::clips(p, &gone);
                let rest: Vec<PlacementId> = now.iter().copied().filter(|c| !gone.contains(c)).collect();
                // A new selection that happens to be a part of the last one.
                let some = if rest.is_empty() || now.len() == 1 { links::clips(p, now) } else { rest };
                Some(Selection::Clips(some))
            }
            (Selection::Clips(now), _) => Some(Selection::Clips(links::clips(p, now))),
            (Selection::Range { range, tracks }, _) => {
                Some(Selection::Range { range: *range, tracks: links::all_lanes(p, tracks) })
            }
            _ => None,
        };
        if let Some(new) = new {
            nova.arrange.selection = new;
        }
    }
    nova.links.seen = nova.arrange.selection.clone();
}

/// Once per frame.
pub fn update(nova: &mut Nova) {
    follow(nova);
    nova.links.lit = nova.links.hovered.take();
}

/// Whether the header of a track is lit, with those it is linked to.
pub fn is_lit(nova: &Nova, t: &Track) -> bool {
    t.link.is_some() && t.link == nova.links.lit
}

/// The sign in the header.
pub fn sign(nova: &mut Nova, ui: &mut egui::Ui, t: &Track) {
    let Some(link) = t.link else { return };
    let th = Theme::current(ui.ctx());
    let color = if is_lit(nova, t) { th.accent } else { th.text2 };
    let glyph = egui::RichText::new(egui_phosphor::regular::LINK).font(theme::icons(12.0)).color(color);
    let r = ui.add(egui::Button::new(glyph).frame(false));
    let name = s::of(s::LINKED_TRACKS, &t.name);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    let r = r.on_hover_text(s::LINKED_TRACKS_TIP);
    if r.hovered() {
        nova.links.hovered = Some(link);
        if nova.links.lit != Some(link) {
            ui.ctx().request_repaint();
        }
    }
    if r.clicked() {
        nova.arrange.selection = Selection::Tracks(links::members(nova.project(), link));
    }
}

/// In the menu of tracks.
pub fn items(nova: &mut Nova, ui: &mut egui::Ui, t: &Track) {
    let p = nova.project();
    let ids: Vec<TrackId> = nova.arrange.selection.tracks(p);
    let all = links::with_clips(p, &ids);
    let some = all.iter().any(|t| p.track(*t).is_some_and(|t| t.link.is_some()));
    let join = ui.input(|i| i.modifiers.command) && t.link.is_some();
    if ui.add_enabled(join || all.len() > 1, egui::Button::new(s::LINK_TRACKS)).on_hover_text(s::LINK_TIP).clicked() {
        nova.history.edit(s::LINK_TRACKS, |p| links::link(p, &ids, join.then_some(t.id)));
        ui.close();
    }
    if some && ui.button(s::UNLINK_TRACKS).clicked() {
        nova.history.edit(s::UNLINK_TRACKS, |p| links::unlink(p, &ids));
        ui.close();
    }
    ui.separator();
}
