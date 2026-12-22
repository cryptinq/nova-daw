//! Interface snapshots and accessibility. Compared under Linux only, with the software
//! rasterizer that `egui_kittest` prefers (`docs/design-ui.md`, « Contrôle visuel »).
#![cfg(target_os = "linux")]

use std::sync::Arc;

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use nova_core::project::Project;
use nova_core::time::Ticks;
use nova_engine::plan::RenderPlan;
use nova_engine::realtime::Command;
use nova_engine::render::{Renderer, Status};
use nova_ui::app::{AudioChoice, AudioPort, DeviceCaps, DeviceStatus, Nova};

/// A device that renders in step with the test instead of in a callback.
struct StepPort {
    renderer: Renderer,
    sent: Vec<String>,
}

impl StepPort {
    fn new() -> StepPort {
        let plan = Arc::new(RenderPlan::compile(&Project::default(), 48_000));
        StepPort { renderer: Renderer::new(plan, 1024), sent: Vec::new() }
    }
}

impl AudioPort for StepPort {
    fn send(&mut self, cmd: Command) -> bool {
        self.sent.push(format!("{cmd:?}").split('(').next().unwrap_or_default().to_owned());
        match cmd {
            Command::Plan(p) => {
                self.renderer.set_plan(p);
            }
            Command::Play(t) => self.renderer.play(t),
            Command::Resume => self.renderer.resume(),
            Command::Stop => self.renderer.stop(),
            Command::Locate(t) => self.renderer.locate(t),
        }
        true
    }
    fn status(&mut self) -> Status {
        let mut buf = vec![0.0f32; 2048];
        self.renderer.process(&mut buf, 2);
        self.renderer.take_status()
    }
    fn collect(&mut self) {}
    fn device(&self) -> Option<DeviceStatus> {
        Some(DeviceStatus {
            host: "JACK".into(),
            device: "Test output".into(),
            rate: 48_000,
            channels: 2,
            buffer: None,
            frames: 1024,
            output_latency_us: 21_333,
            load: 0.04,
            dropouts: 0,
            error: None,
        })
    }
    fn hosts(&self) -> Vec<String> {
        vec!["ALSA".into(), "JACK".into()]
    }
    fn outputs(&self, _host: &str) -> Result<(Vec<String>, Option<String>), String> {
        Ok((vec!["Test output".into()], Some("Test output".into())))
    }
    fn caps(&self, _c: &AudioChoice) -> Result<DeviceCaps, String> {
        Ok(DeviceCaps { rates: vec![44_100, 48_000], buffer: None })
    }
    fn apply(&mut self, _c: AudioChoice, _plan: &dyn Fn(u32) -> Arc<RenderPlan>) -> Result<(), String> {
        Ok(())
    }
    fn choice(&self) -> AudioChoice {
        AudioChoice::default()
    }
}

fn harness(scale: f32, setup: impl FnOnce(&mut Nova)) -> Harness<'static, Nova> {
    let mut nova = Nova::new(Project::default(), Box::new(StepPort::new()));
    setup(&mut nova);
    let mut h =
        Harness::builder().with_size(egui::vec2(1440.0, 160.0)).with_pixels_per_point(scale).wgpu().build_ui_state(
            |ui, nova: &mut Nova| {
                // Use the whole window, like eframe does, instead of the harness's inset frame.
                let full = ui.ctx().content_rect();
                ui.scope_builder(egui::UiBuilder::new().max_rect(full), |ui| nova.ui(ui));
            },
            nova,
        );
    h.run_steps(3);
    h
}

/// Every interactive node must carry a name.
fn assert_named(h: &Harness<'_, Nova>) {
    let interactive = [Role::Button, Role::CheckBox, Role::SpinButton, Role::ComboBox, Role::Slider, Role::TextInput];
    let mut missing = Vec::new();
    for node in h.root().children_recursive() {
        let n = node.accesskit_node();
        if interactive.contains(&n.role()) && n.label().is_none_or(|l| l.trim().is_empty()) {
            missing.push(format!("{:?} {:?}", n.role(), n.value()));
        }
    }
    assert!(missing.is_empty(), "controls without an accessible name: {missing:?}");
}

#[test]
fn control_bar() {
    let mut results = egui_kittest::SnapshotResults::new();
    for scale in [1.0, 2.0] {
        let mut h = harness(scale, |n| {
            n.history.edit("setup", |p| {
                p.metronome.on = true;
                p.loop_on = true;
            });
        });
        assert_named(&h);
        h.snapshot(format!("control_bar_x{scale}"));
        results.extend_harness(&mut h);
    }
}

#[test]
fn settings_window() {
    let mut results = egui_kittest::SnapshotResults::new();
    for scale in [1.0, 2.0] {
        let mut h = harness(scale, |n| n.view.settings_open = true);
        h.set_size(egui::vec2(1440.0, 480.0));
        h.run_steps(3);
        assert_named(&h);
        h.snapshot(format!("settings_audio_x{scale}"));
        results.extend_harness(&mut h);
    }
}

#[test]
fn space_plays_from_the_insert_marker_and_stops() {
    let mut h = harness(1.0, |n| n.view.insert = Ticks::quarters(4));
    h.key_press(egui::Key::Space);
    h.run_steps(2);
    assert!(h.state().status.playing);
    assert!(h.state().status.position >= Ticks::quarters(4));
    h.key_press(egui::Key::Space);
    h.run_steps(2);
    assert!(!h.state().status.playing);
    // Shift+Space resumes where playback stopped, not from the marker.
    let stopped_at = h.state().status.position;
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.run_steps(2);
    assert!(h.state().status.playing);
    assert!(h.state().status.position > stopped_at);
    h.key_press(egui::Key::Home);
    h.run_steps(1);
    assert_eq!(h.state().view.insert, Ticks::ZERO);
}

#[test]
fn tempo_drag_is_one_undo_step() {
    let mut h = harness(1.0, |_| {});
    let field = h.get_by_label("Tempo");
    let start = field.rect().center();
    h.drag_at(start);
    for i in 1..=10 {
        h.hover_at(egui::pos2(start.x, start.y - 4.0 * i as f32));
        h.run_steps(1);
    }
    h.drop_at(egui::pos2(start.x, start.y - 40.0));
    h.run_steps(2);
    // Ten steps of 4 px, less the drag threshold.
    let bpm = h.state().project().tempo.bpm;
    assert!((128.0..=130.0).contains(&bpm), "{bpm}");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(h.state().project().tempo.bpm, 120.0);
    assert!(!h.state().history.can_undo());
}

#[test]
fn metronome_key_toggles_the_click() {
    let mut h = harness(1.0, |_| {});
    h.key_press(egui::Key::O);
    h.run_steps(2);
    assert!(h.state().project().metronome.on);
}
