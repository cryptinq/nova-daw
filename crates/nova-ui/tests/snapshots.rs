//! Interface snapshots and accessibility. Compared under Linux only, with the software
//! rasterizer that `egui_kittest` prefers (`docs/design-ui.md`, « Contrôle visuel »).
#![cfg(target_os = "linux")]

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use nova_core::project::Project;
use nova_core::time::Ticks;
use nova_engine::plan::{PlanUpdate, RenderPlan};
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
        let plan = PlanUpdate::fresh(RenderPlan::compile(&Project::default(), 48_000));
        StepPort { renderer: Renderer::new(plan), sent: Vec::new() }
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
            Command::Jump { at, to } => self.renderer.jump(at, to),
            Command::Slice(r) => self.renderer.set_slice(r),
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
    fn apply(&mut self, _c: AudioChoice, _plan: &dyn Fn(u32) -> PlanUpdate) -> Result<(), String> {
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
        h.set_size(egui::vec2(1440.0, 560.0));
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

/// Writes test audio: a decaying 220 Hz tone and a noise burst pattern, in the temp dir.
/// The test files, written once per run: tests run in parallel and must not read a file
/// another one is writing.
fn test_files() -> Vec<std::path::PathBuf> {
    static FILES: std::sync::OnceLock<Vec<std::path::PathBuf>> = std::sync::OnceLock::new();
    FILES.get_or_init(write_test_files).clone()
}

fn test_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("nova-ui-snapshots-{}", std::process::id()))
}

fn write_test_files() -> Vec<std::path::PathBuf> {
    use nova_engine::audio_data::AudioData;
    let dir = test_dir();
    let rate = 48_000;
    let tone = |i: usize| {
        (std::f32::consts::TAU * 220.0 * i as f32 / rate as f32).sin() * (-(i as f32) / 60_000.0).exp() * 0.8
    };
    let mut x = 7u32;
    let mut noise = move |i: usize| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        let env = if (i / 12_000).is_multiple_of(2) { 0.6 } else { 0.1 };
        (x as f32 / u32::MAX as f32 * 2.0 - 1.0) * env
    };
    let a = AudioData { rate, frames: 192_000, channels: vec![(0..192_000).map(tone).collect()] };
    let n: Vec<f32> = (0..96_000).map(&mut noise).collect();
    let b = AudioData { rate, frames: 96_000, channels: vec![n.clone(), n] };
    let pa = dir.join("tone.wav");
    let pb = dir.join("drums.wav");
    nova_io::decode::write_wav(&pa, &a).unwrap();
    nova_io::decode::write_wav(&pb, &b).unwrap();
    vec![pa, pb]
}

fn arrangement_harness(scale: f32) -> Harness<'static, Nova> {
    arrangement_harness_with(scale, true)
}

fn arrangement_harness_with(scale: f32, gpu: bool) -> Harness<'static, Nova> {
    let mut nova = Nova::new(Project::default(), Box::new(StepPort::new()));
    let files = test_files();
    nova_ui::commands::import_files(&mut nova, &files[..1], None, Ticks::ZERO);
    nova_ui::commands::import_files(&mut nova, &files[1..], None, Ticks::quarters(4));
    // A split and a fade, so both show.
    let t1 = nova.project().tracks[1].id;
    nova.history.edit("setup", |p| {
        nova_core::edit::split(p, &[t1], Ticks::quarters(6));
        let id = p.tracks[0].clips[0].id;
        nova_core::edit::set_fade(p, id, false, Ticks::quarters(2), 0.0);
    });
    nova.media.sync(nova.history.project(), 48_000);
    nova.media.wait();
    nova.arrange.px_per_quarter = 60.0;
    nova.arrange.selection = nova_ui::arrange::Selection::Clips(vec![nova.project().tracks[1].clips[1].id]);
    let rs = egui_kittest::wgpu::create_render_state(
        egui_kittest::wgpu::default_wgpu_setup(),
        egui_wgpu::RendererOptions::PREDICTABLE,
    );
    if gpu {
        assert!(nova_ui::wave_gpu::register(&rs));
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 480.0))
        .with_pixels_per_point(scale)
        .renderer(egui_kittest::wgpu::WgpuTestRenderer::from_render_state(rs))
        .build_ui_state(
            |ui, nova: &mut Nova| {
                let full = ui.ctx().content_rect();
                ui.scope_builder(egui::UiBuilder::new().max_rect(full), |ui| nova.ui(ui));
            },
            nova,
        );
    if gpu {
        nova_ui::wave_gpu::enable(&h.ctx);
    }
    h.run_steps(3);
    h
}

#[test]
fn arrangement() {
    let mut results = egui_kittest::SnapshotResults::new();
    for scale in [1.0, 2.0] {
        let mut h = arrangement_harness(scale);
        h.snapshot(format!("arrangement_x{scale}"));
        results.extend_harness(&mut h);
    }
    // The CPU fallback, for adapters without storage buffers in fragment shaders.
    let mut h = arrangement_harness_with(1.0, false);
    h.snapshot("arrangement_cpu_x1");
    results.extend_harness(&mut h);
}

#[test]
fn split_and_undo_from_the_keyboard() {
    let mut h = arrangement_harness(1.0);
    let t0 = h.state().project().tracks[0].id;
    h.state_mut().view.insert = Ticks::quarters(3);
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Range {
        range: nova_core::project::TickRange { start: Ticks::quarters(3), len: Ticks::ZERO },
        tracks: vec![t0],
    };
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::E);
    h.run_steps(2);
    assert_eq!(h.state().project().tracks[0].clips.len(), 2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(h.state().project().tracks[0].clips.len(), 1);
}

fn clip_view_harness(scale: f32) -> Harness<'static, Nova> {
    let mut h = arrangement_harness(scale);
    h.state_mut().clip_view.open = true;
    h.run_steps(3);
    h
}

#[test]
fn clip_view() {
    let mut results = egui_kittest::SnapshotResults::new();
    for scale in [1.0, 2.0] {
        let mut h = clip_view_harness(scale);
        h.snapshot(format!("clip_view_x{scale}"));
        results.extend_harness(&mut h);
    }
}

#[test]
fn clip_view_crops_and_reverses_the_played_part() {
    let mut h = clip_view_harness(1.0);
    // New files go next to the project.
    h.state_mut().view.file = Some(test_dir().join("crop").join("test.nova"));
    let clip = |h: &Harness<'static, Nova>| h.state().project().tracks[1].clips[1].clone();
    let before = clip(&h);
    let source = |h: &Harness<'static, Nova>| {
        let nova_core::arrangement::ClipContent::Audio { asset, offset } = clip(h).clip.content;
        (h.state().media.library().files[&asset].clone(), offset as usize)
    };
    let (file, offset) = source(&h);
    assert!(offset > 0);
    h.get_by_label("Crop Sample").click();
    h.run_steps(2);
    let (cropped, at) = source(&h);
    assert_eq!((at, clip(&h).start, clip(&h).len), (0, before.start, before.len));
    assert_eq!(cropped.channels[0][..], file.channels[0][offset..offset + cropped.frames]);
    h.get_by_label("Reverse").click();
    h.run_steps(2);
    let (reversed, _) = source(&h);
    assert!(reversed.channels[0].iter().eq(cropped.channels[0].iter().rev()));
    // Two undo steps bring the first file back.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(clip(&h), before);
}

/// The arrangement with a 3/4 change in the middle of bar 2, two locators and a zoomed view.
fn navigation_harness(scale: f32) -> Harness<'static, Nova> {
    let mut h = arrangement_harness(scale);
    let sig = nova_core::time::Signature::new(3, 4).unwrap();
    h.state_mut().history.edit("setup", |p| {
        nova_core::edit::set_signature(p, Ticks::quarters(6), sig);
        for (at, name) in [(2, "Verse"), (9, "Chorus")] {
            let id = nova_core::edit::add_locator(p, Ticks::quarters(at));
            p.locators.iter_mut().find(|l| l.id == id).unwrap().name = name.into();
        }
    });
    h.run_steps(2);
    h
}

#[test]
fn navigation() {
    let mut results = egui_kittest::SnapshotResults::new();
    for scale in [1.0, 2.0] {
        let mut h = navigation_harness(scale);
        h.snapshot(format!("navigation_x{scale}"));
        results.extend_harness(&mut h);
    }
}

#[test]
fn locators_from_mouse_and_keyboard() {
    let mut h = navigation_harness(1.0);
    h.get_by_label("Locator Chorus").click();
    h.run_steps(2);
    assert_eq!(h.state().view.insert, Ticks::quarters(9));
    // The selected locator answers to Rename and Delete.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::R);
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text("Bridge".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().project().locators[1].name, "Bridge");
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert_eq!(h.state().project().locators.len(), 1);
    // "Set" adds one at the insert marker.
    h.get_by_label("Set").click();
    h.run_steps(2);
    assert_eq!(h.state().project().locators[1].at, Ticks::quarters(9));
}

#[test]
fn a_locator_jump_waits_for_the_quantization() {
    let mut h = navigation_harness(1.0);
    h.state_mut().view.insert = Ticks::ZERO;
    h.key_press(egui::Key::Space);
    h.run_steps(5);
    assert!(h.state().status.playing);
    // One bar of quantization: the jump to the locator on quarter 9 happens at quarter 4.
    h.get_by_label("Locator Chorus").click();
    let mut last = Ticks::ZERO;
    for _ in 0..200 {
        h.run_steps(1);
        let now = h.state().status.position;
        if now > Ticks::quarters(8) {
            break;
        }
        last = now;
    }
    let now = h.state().status.position;
    assert!(last > Ticks::quarters(3) && last < Ticks::quarters(4), "{last:?}");
    assert!(now >= Ticks::quarters(9) && now < Ticks::quarters(10), "{now:?}");
}

#[test]
fn warped_clip_view() {
    let mut results = egui_kittest::SnapshotResults::new();
    for scale in [1.0, 2.0] {
        let mut h = clip_view_harness(scale);
        h.get_by_label("Warp").click();
        h.run_steps(2);
        h.get_by_label("Halve the clip tempo").click();
        h.run_steps(3);
        // One second at 60 BPM instead of 120: one beat instead of two.
        let c = h.state().project().tracks[1].clips[1].clone();
        assert_eq!((c.start, c.len), (Ticks::quarters(6), Ticks::quarters(1)));
        h.snapshot(format!("clip_view_warped_x{scale}"));
        results.extend_harness(&mut h);
    }
}

#[test]
fn reversing_a_warped_clip_twice_gives_the_same_sound() {
    use nova_engine::plan::RenderOptions;
    let mut h = clip_view_harness(1.0);
    h.state_mut().view.file = Some(test_dir().join("reverse").join("test.nova"));
    let render = |h: &Harness<'static, Nova>| {
        let n = h.state();
        let from = Ticks::quarters(6);
        nova_engine::offline::render_with(n.project(), n.media.library(), RenderOptions::default(), 512, from, 40_000)
    };
    h.get_by_label("Warp").click();
    h.run_steps(2);
    h.state_mut().history.edit("tempo", |p| p.tempo.bpm = 101.0);
    let before = render(&h);
    for _ in 0..2 {
        h.get_by_label("Reverse").click();
        h.run_steps(2);
    }
    let worst = before.iter().zip(&render(&h)).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    // The two ends of the region are whole frames: the rest is interpolation rounding.
    assert!(worst < 1e-3, "{worst}");
}

#[test]
fn shift_dragging_an_edge_stretches_a_warped_clip() {
    let mut h = clip_view_harness(1.0);
    h.get_by_label("Warp").click();
    h.run_steps(2);
    let clip = |h: &Harness<'static, Nova>| h.state().project().tracks[1].clips[1].clone();
    let before = clip(&h);
    let region = nova_core::edit::source_region(h.state().project(), &before);
    // The title bar has priority over the edge: press below it, on a taller view.
    h.state_mut().clip_view.open = false;
    h.run_steps(2);
    let lanes = h.state().arrange.lanes();
    let ppq = h.state().arrange.px_per_quarter;
    let x = lanes.left() + before.end().as_quarters() as f32 * ppq - 2.0;
    let y = lanes.top() + 130.0;
    h.event(egui::Event::PointerMoved(egui::pos2(x, y)));
    h.run_steps(1);
    let shift = egui::Modifiers::SHIFT;
    let button = |pressed, x: f32| egui::Event::PointerButton {
        pos: egui::pos2(x, y),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: shift,
    };
    h.event(egui::Event::ModifiersChanged(shift));
    h.event(button(true, x));
    h.run_steps(1);
    for d in [10.0, 30.0, 2.0 * ppq] {
        h.event(egui::Event::PointerMoved(egui::pos2(x + d, y)));
        h.run_steps(1);
    }
    h.event(button(false, x + 2.0 * ppq));
    h.run_steps(2);
    let after = clip(&h);
    assert_eq!((after.start, after.len), (before.start, before.len + Ticks::quarters(2)));
    assert_eq!(nova_core::edit::source_region(h.state().project(), &after), region);
}

/// Two audio tracks in a group, a third one, two returns, and the Mixer open.
fn mixer_harness(scale: f32) -> Harness<'static, Nova> {
    use nova_core::arrangement::TrackKind;
    use nova_core::edit;
    use nova_core::mixer::Pan;
    let mut h = arrangement_harness(scale);
    h.set_size(egui::vec2(1440.0, 900.0));
    let n = h.state_mut();
    n.history.edit("setup", |p| {
        let ids: Vec<_> = p.tracks.iter().map(|t| t.id).collect();
        edit::group_tracks(p, &ids);
        edit::add_track(p, TrackKind::Audio, None);
        let a = edit::add_return(p).unwrap();
        edit::add_return(p).unwrap();
        let t = edit::track_mut(p, ids[0]).unwrap();
        t.mixer.volume_db = -6.0;
        t.mixer.pan = Pan::Stereo(-0.4);
        t.mixer.sends.insert(a, -9.0);
        edit::track_mut(p, ids[1]).unwrap().mixer.pan = Pan::SPLIT;
        edit::track_mut(p, a).unwrap().pre_send = true;
    });
    let ids: Vec<_> = n.project().tracks.iter().map(|t| t.id).collect();
    n.arrange.heights.insert(ids[1], 130.0);
    n.arrange.selection = nova_ui::arrange::Selection::Tracks(vec![ids[1]]);
    n.mixer.open = true;
    n.mixer.delay = true;
    h.run_steps(3);
    h
}

fn drag(h: &mut Harness<'static, Nova>, from: egui::Pos2, to: egui::Pos2) {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.event(egui::Event::PointerMoved(from));
    h.run_steps(1);
    h.event(button(from, true));
    h.run_steps(1);
    for k in 1..=4 {
        h.event(egui::Event::PointerMoved(from + (to - from) * (k as f32 / 4.0)));
        h.run_steps(1);
    }
    h.event(button(to, false));
    h.run_steps(2);
}

#[test]
fn mixer() {
    let mut results = egui_kittest::SnapshotResults::new();
    for scale in [1.0, 2.0] {
        let mut h = mixer_harness(scale);
        h.state_mut().mixer.load = true;
        h.run_steps(2);
        assert_named(&h);
        // Faders line up whatever the kind of track.
        let tops: Vec<f32> = h
            .get_all_by_role(Role::Slider)
            .filter(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Fader")))
            .map(|n| n.rect().top())
            .collect();
        assert!(tops.len() == 7 && tops.iter().all(|t| (t - tops[0]).abs() < 0.5), "{tops:?}");
        // The measured load differs from one run to the next: not in the picture.
        h.state_mut().mixer.load = false;
        h.run_steps(2);
        h.snapshot(format!("mixer_x{scale}"));
        results.extend_harness(&mut h);
    }
}

#[test]
fn a_fader_drag_moves_the_selection_by_the_same_amount_in_one_undo_step() {
    let mut h = mixer_harness(1.0);
    let ids: Vec<_> = h.state().project().tracks.iter().map(|t| t.id).collect();
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Tracks(vec![ids[1], ids[2]]);
    h.run_steps(1);
    let volumes =
        |h: &Harness<'static, Nova>| [1, 2].map(|i: usize| h.state().project().track(ids[i]).unwrap().mixer.volume_db);
    let before = volumes(&h);
    let name = format!("Fader of {}", h.state().project().tracks[1].name);
    let at = h.get_by_label(&name).rect().center();
    drag(&mut h, at, at + egui::vec2(0.0, 30.0));
    let after = volumes(&h);
    assert!(after[0] < before[0] - 1.0, "{before:?} {after:?}");
    assert!(((after[0] - before[0]) - (after[1] - before[1])).abs() < 1e-3, "{before:?} {after:?}");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(volumes(&h), before);
}

#[test]
fn solo_is_exclusive_unless_ctrl_is_held() {
    let mut h = mixer_harness(1.0);
    // The headers and the strips carry the same controls: hide the Mixer.
    h.state_mut().mixer.open = false;
    h.run_steps(2);
    let names: Vec<String> = h.state().project().tracks.iter().map(|t| format!("Solo of {}", t.name)).collect();
    let solo =
        |h: &Harness<'static, Nova>| -> Vec<bool> { h.state().project().tracks.iter().map(|t| t.mixer.solo).collect() };
    h.get_by_label(&names[1]).click();
    h.run_steps(2);
    h.get_by_label(&names[3]).click();
    h.run_steps(2);
    assert_eq!(solo(&h), [false, false, false, true]);
    h.get_by_label(&names[2]).click_modifiers(egui::Modifiers::COMMAND);
    h.run_steps(2);
    assert_eq!(solo(&h), [false, false, true, true]);
}

#[test]
fn tracks_are_grouped_and_reordered() {
    let mut h = arrangement_harness(1.0);
    let ids: Vec<_> = h.state().project().tracks.iter().map(|t| t.id).collect();
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Tracks(ids.clone());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::G);
    h.run_steps(2);
    let p = h.state().project();
    let group = p.tracks[0].id;
    assert!(p.tracks[1..].iter().all(|t| t.parent == Some(group)));
    // The first track, dragged by its header below the other one, stays in the group.
    let lanes = h.state().arrange.lanes();
    let (x, h0) = (lanes.right() + 100.0, nova_ui::arrange::DEFAULT_TRACK_HEIGHT);
    let y = |row: f32| lanes.top() + row * h0;
    drag(&mut h, egui::pos2(x, y(1.95) - 6.0), egui::pos2(x, y(2.9)));
    let p = h.state().project();
    assert_eq!(p.tracks.iter().map(|t| t.id).collect::<Vec<_>>(), [group, ids[1], ids[0]]);
    assert!(p.tracks[1..].iter().all(|t| t.parent == Some(group)));
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Tracks(vec![group]);
    let mods = egui::Modifiers { shift: true, ..egui::Modifiers::COMMAND };
    h.key_press_modifiers(mods, egui::Key::G);
    h.run_steps(2);
    assert_eq!(h.state().project().tracks.iter().map(|t| t.id).collect::<Vec<_>>(), [ids[1], ids[0]]);
}

#[test]
fn a_route_that_loops_cannot_be_chosen() {
    let mut h = mixer_harness(1.0);
    h.state_mut().mixer.open = false;
    let (inner, outer) = (h.state().project().tracks[1].clone(), h.state().project().tracks[0].clone());
    h.run_steps(2);
    // A track inside the group cannot listen to the group.
    h.get_by_label(&format!("Input of {}", inner.name)).click();
    h.run_steps(3);
    let entry = h.get_all_by_label(&outer.name).last().unwrap().rect().center();
    h.event(egui::Event::PointerMoved(entry));
    h.run_steps(20);
    for tap in ["Pre FX", "Post FX", "Post Mixer"] {
        assert!(h.get_by_label(tap).accesskit_node().is_disabled(), "{tap}");
    }
}
