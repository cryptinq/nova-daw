//! External Sync: the transport and the tempo follow the MIDI clock of another machine.
//! Settings of the ports are in the MIDI tab.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use egui::{Sense, Ui, WidgetInfo, vec2};
use egui_phosphor::regular as icon;
use nova_core::sync::{Follower, Move, Sync};
use nova_core::time::{MAX_BPM, MIN_BPM, Ticks};
use nova_engine::realtime::Command;
use nova_io::midi::SyncOut;

use crate::app::Nova;
use crate::strings as s;
use crate::theme::{self, Theme};

/// A clock silent for this long, in seconds, is gone.
const SILENCE: f64 = 0.5;
/// Between two changes of the tempo: each makes a new plan.
const PAUSE: f64 = 0.1;
/// Further away than this, in seconds, the song jumps rather than hurries.
const FAR: f64 = 0.15;
/// Closer than this, it goes at the tempo of the clock.
const NEAR: f64 = 0.001;
/// Most that it hurries, and time to get there, in seconds.
const HURRY: f64 = 0.08;
const CATCH_UP: f64 = 0.7;

#[derive(Debug, Default)]
pub struct SyncUi {
    /// Follows the clock.
    pub on: bool,
    /// Ports with a clock to follow, and ports that follow Nova.
    pub inputs: BTreeSet<String>,
    pub outputs: BTreeMap<String, SyncOut>,
    follower: Follower,
    /// Times are counted from there.
    origin: Option<Instant>,
    /// When the last clock came, by the same count.
    heard: Option<f64>,
    now: f64,
    /// When the tempo was last changed.
    changed: f64,
    /// How far behind the song is, in seconds, smoothed.
    behind: Option<f64>,
}

impl SyncUi {
    fn seconds(&mut self, at: Instant) -> f64 {
        let from = *self.origin.get_or_insert(at);
        if at >= from { (at - from).as_secs_f64() } else { -(from - at).as_secs_f64() }
    }

    fn receives(&self) -> bool {
        self.heard.is_some_and(|t| self.now - t < SILENCE)
    }
}

/// Where the clock is in the song: it stays in the loop.
fn folded(nova: &Nova, at: Ticks) -> Ticks {
    let p = nova.project();
    let b = p.loop_brace;
    if p.loop_on && b.len > Ticks::ZERO && at >= b.end() && nova.status.position < b.end() {
        return b.start + Ticks((at - b.start).0.rem_euclid(b.len.0));
    }
    at
}

/// Once per frame, after the status of the engine was read.
pub fn update(nova: &mut Nova) {
    let heard = nova.audio.sync();
    let at = nova.status.at.unwrap_or_else(Instant::now);
    nova.sync.now = nova.sync.seconds(at);
    if nova.sync.inputs.is_empty() {
        nova.sync.on = false;
    }
    for (at, what) in heard {
        let t = nova.sync.seconds(at);
        if what == Sync::Clock {
            nova.sync.heard = Some(t);
        }
        let done = nova.sync.follower.take(t, what).filter(|_| nova.sync.on);
        match done {
            Some(Move::Play(from)) => {
                let to = folded(nova, from);
                let far = (to - nova.status.position).as_quarters() * 60.0 / nova.project().tempo.bpm_at(to);
                // A clock that goes around its loop says so each time.
                if !nova.status.playing || far.abs() > FAR {
                    nova.sync.behind = None;
                    nova.audio.send(Command::Play(to));
                }
            }
            Some(Move::Stop) => {
                nova.audio.send(Command::Stop);
            }
            None => {}
        }
    }
    let now = nova.sync.now;
    let clock = nova.sync.follower.bpm().filter(|_| nova.sync.on && nova.sync.receives());
    let last = nova.project().tempo.external;
    let Some(clock) = clock.map(|b| b.clamp(MIN_BPM, MAX_BPM)) else {
        if last.is_some() && !nova.sync.on {
            nova.history.follow_tempo(None);
        }
        return;
    };
    let mut bpm = clock;
    if nova.status.playing
        && let Some(place) = nova.sync.follower.position(now)
    {
        let mut far = folded(nova, place) - nova.status.position;
        let b = nova.project().loop_brace;
        // One of them has gone back to the start of the loop, and the other not yet.
        if nova.project().loop_on && far.0.abs() * 2 > b.len.0 && far.0.abs() < b.len.0 {
            far = Ticks(far.0 - far.0.signum() * b.len.0);
        }
        let new = far.as_quarters() * 60.0 / clock;
        let behind = nova.sync.behind.map_or(new, |b| b + 0.15 * (new - b));
        nova.sync.behind = Some(behind);
        if behind.abs() > FAR && new.abs() > FAR {
            nova.sync.behind = None;
            nova.audio.send(Command::Locate((nova.status.position + far).max(Ticks::ZERO)));
        } else if behind.abs() > NEAR {
            bpm = clock * (1.0 + (behind / CATCH_UP).clamp(-HURRY, HURRY));
        }
    }
    let off = last.map_or(f64::MAX, |l| (l / bpm - 1.0).abs());
    if off > 5e-4 && now - nova.sync.changed >= PAUSE {
        nova.sync.changed = now;
        nova.history.follow_tempo(Some(bpm));
    }
}

/// The switch, when a port gives a clock, and the two lights.
pub fn control(nova: &mut Nova, ui: &mut Ui) {
    let th = Theme::current(ui.ctx());
    let sends = nova.status.playing && !nova.sync.outputs.is_empty();
    let (some, on) = (!nova.sync.inputs.is_empty(), nova.sync.on);
    if !some && nova.sync.outputs.is_empty() {
        return;
    }
    let (r, _) = ui.allocate_exact_size(vec2(2.0 * theme::GRID, theme::CONTROL_HEIGHT), Sense::hover());
    let lights = [(nova.sync.receives(), -1.0, s::SYNC_RECEIVES), (sends, 1.0, s::SYNC_SENDS)];
    for (lit, side, name) in lights {
        let at = r.center() + vec2(0.0, side * 1.25 * theme::GRID);
        ui.painter().circle_filled(at, 0.75 * theme::GRID, if lit { th.play } else { th.line });
        let area = egui::Rect::from_center_size(at, vec2(r.width(), r.height() / 2.0));
        let r = ui.interact(area, ui.scope_id().with(name), Sense::hover());
        r.widget_info(|| WidgetInfo::selected(egui::Role::Status, true, lit, name));
        r.on_hover_text(name);
    }
    if some {
        let tip = s::EXTERNAL_SYNC_TIP;
        if crate::widgets::toggle(ui, on, icon::PLUGS_CONNECTED, s::EXTERNAL_SYNC, th.accent, tip).clicked() {
            nova.sync.on = !on;
        }
    }
}
