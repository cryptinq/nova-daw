//! What is done before the first song is shown, one step per frame, behind the splash.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{IconData, Rect, Ui, Vec2, ViewportBuilder, ViewportCommand, pos2, vec2};
use nova_core::project::Project;
use nova_ui::app::Nova;
use nova_ui::{prefs::Prefs, splash, strings as s};

use crate::audio_port::LiveAudio;

const SIZE: Vec2 = vec2(1440.0, 900.0);
const LEAST: Vec2 = vec2(960.0, 600.0);
/// Long enough to be read when everything is quick; not waited for without animations.
const SHOWN: Duration = Duration::from_millis(1_200);

const STEPS: [&str; 6] = [
    s::LOADING_SETTINGS,
    s::LOADING_AUDIO,
    s::LOADING_PLUGINS,
    s::LOADING_LIBRARY,
    s::LOADING_PROJECT,
    s::LOADING_DONE,
];

/// The window starts as the splash, and becomes the one of the song. It asks for no position: the
/// desktop puts it on the screen in use, which a program cannot always know.
pub fn window(icon: IconData) -> ViewportBuilder {
    ViewportBuilder::default()
        .with_title("Nova")
        .with_app_id("nova")
        .with_icon(icon)
        .with_decorations(false)
        .with_inner_size(splash::SIZE)
}

/// The screen the window is on, in points. Its corner is not zero when there are several.
fn screen(ctx: &eframe::egui::Context, frame: &eframe::Frame) -> Option<Rect> {
    let window = frame.winit_window()?;
    let (at, size) = (window.outer_position().ok()?, window.outer_size());
    let (x, y) = (at.x + size.width as i32 / 2, at.y + size.height as i32 / 2);
    let px = ctx.pixels_per_point();
    window
        .available_monitors()
        .map(|m| (m.position(), m.size()))
        .find(|(p, s)| (p.x..p.x + s.width as i32).contains(&x) && (p.y..p.y + s.height as i32).contains(&y))
        .map(|(p, s)| {
            let size = vec2(s.width as f32, s.height as f32) / px;
            Rect::from_min_size(pos2(p.x as f32 / px, p.y as f32 / px), size)
        })
}

pub struct Starting {
    since: Instant,
    frames: u32,
    centred: bool,
    /// Steps that are done.
    done: usize,
    /// The bar, which catches up with `done`.
    shown: f32,
    asked: Option<PathBuf>,
    prefs: Option<Prefs>,
    animate: bool,
    nova: Option<Nova>,
}

impl Starting {
    pub fn new(asked: Option<PathBuf>) -> Starting {
        Starting {
            since: Instant::now(),
            frames: 0,
            centred: false,
            done: 0,
            shown: 0.0,
            asked,
            prefs: None,
            animate: true,
            nova: None,
        }
    }

    /// The application, once it is ready.
    pub fn ui(&mut self, ui: &mut Ui, frame: &eframe::Frame) -> Option<Nova> {
        let ctx = ui.ctx().clone();
        ctx.request_repaint();
        self.frames += 1;
        if self.frames == 1 {
            // Fonts take effect on the next frame.
            nova_ui::theme::install(&ctx);
            return None;
        }
        // Once the desktop has put it somewhere.
        if !self.centred && self.frames > 2 {
            self.centred = true;
            if let Some(on) = screen(&ctx, frame) {
                let at = on.center() - splash::SIZE / 2.0;
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(at));
            }
        }
        let last = STEPS.len() - 1;
        let part = self.done as f32 / last as f32;
        let speed = ctx.input(|i| i.stable_dt).min(0.05) * 8.0;
        self.shown = if self.animate { self.shown + (part - self.shown) * speed.min(1.0) } else { part };
        splash::show(ui, self.shown, STEPS[self.done.min(last)]);
        // The step that is named has to be on the screen before it holds the thread.
        if self.done < last && self.frames.is_multiple_of(3) {
            self.step(&ctx);
            self.done += 1;
        }
        let waits = self.animate && (self.since.elapsed() < SHOWN || self.shown < 0.99);
        if self.done < last || waits {
            return None;
        }
        self.grow(&ctx, frame);
        self.nova.take()
    }

    fn step(&mut self, ctx: &eframe::egui::Context) {
        match self.done {
            0 => {
                let prefs = Prefs::from_disk();
                self.animate = prefs.animated();
                self.prefs = Some(prefs);
            }
            1 => {
                let project = Project::default();
                let choice = self.prefs.as_ref().map(|p| p.audio.clone()).unwrap_or_default();
                let audio = LiveAudio::open(choice, &Nova::plan_for(&project));
                let window = ctx.clone();
                audio.midi_wakes(Arc::new(move || window.request_repaint()));
                self.nova = Some(Nova::new(project, Box::new(audio)));
            }
            step => {
                let Some(nova) = &mut self.nova else { return };
                match step {
                    2 => {
                        if let Some(p) = self.prefs.take() {
                            p.install(nova);
                        }
                        nova.themes = nova_ui::themes::Themes::from_disk();
                        nova.plugins = nova_ui::plugins::PluginHost::from_disk();
                        nova.live = nova_ui::live::Live::from_disk();
                    }
                    3 => {
                        nova.places = nova_ui::places::Places::from_disk();
                        nova.browser = nova_ui::browser::Browser::from_disk();
                    }
                    _ => match self.asked.take() {
                        Some(path) => nova_ui::files::open(nova, &path),
                        None => nova_ui::files::start(nova),
                    },
                }
            }
        }
    }

    fn grow(&self, ctx: &eframe::egui::Context, frame: &eframe::Frame) {
        let send = |c| ctx.send_viewport_cmd(c);
        send(ViewportCommand::Decorations(true));
        send(ViewportCommand::MinInnerSize(LEAST));
        let on = screen(ctx, frame);
        // A window of Wayland knows the size of its screen, but not where it is.
        let room = on.map(|on| on.size()).or_else(|| ctx.input(|i| i.viewport().monitor_size));
        let room = room.filter(|m| m.x > 1.0 && m.y > 1.0);
        let size = room.map_or(SIZE, |m| SIZE.min(m));
        send(ViewportCommand::InnerSize(size));
        if let Some(on) = on {
            send(ViewportCommand::OuterPosition(on.center() - size / 2.0));
        }
        // It would not leave room for the panels of the desktop.
        if room.is_some_and(|m| m.x <= SIZE.x + 200.0 || m.y <= SIZE.y + 200.0) {
            send(ViewportCommand::Maximized(true));
        }
    }
}
