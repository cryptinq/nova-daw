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

/// A device that renders in step with the test instead of in a callback. What it plays comes
/// back to its input one block later.
struct StepPort {
    renderer: Renderer,
    cue: nova_engine::cue::Cue,
    sent: Vec<String>,
    log: std::collections::VecDeque<nova_engine::capture::Entry>,
    tape: rtrb::Consumer<nova_engine::capture::Packet>,
    writer: nova_io::tape::Writer,
    dir: std::path::PathBuf,
    played: Vec<f32>,
    /// Its own time: 1024 samples per frame.
    blocks: u32,
}

type Messages = std::cell::RefCell<Vec<(u8, nova_core::midi::Message)>>;

thread_local! {
    /// What a controller sends, and what it is told.
    static HEARD: Messages = const { std::cell::RefCell::new(Vec::new()) };
    /// A clock, in seconds since the port was made.
    static CLOCK: std::cell::RefCell<Vec<(f64, nova_core::sync::Sync)>> = const { std::cell::RefCell::new(Vec::new()) };
    static TOLD: Messages = const { std::cell::RefCell::new(Vec::new()) };
}

/// When the time of the test ports starts.
fn epoch() -> std::time::Instant {
    static AT: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *AT.get_or_init(std::time::Instant::now)
}

impl Drop for StepPort {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl StepPort {
    fn new() -> StepPort {
        let plan = PlanUpdate::fresh(RenderPlan::compile(&Project::default(), 48_000));
        let mut renderer = Renderer::new(plan);
        let (tx, tape) = rtrb::RingBuffer::new(4_096);
        renderer.set_tape(tx);
        renderer.input_lag = 1_024;
        // A folder per device: tests run side by side.
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        StepPort {
            renderer,
            cue: nova_engine::cue::Cue::new(48_000),
            sent: Vec::new(),
            log: Default::default(),
            tape,
            writer: nova_io::tape::Writer::new(48_000),
            dir: std::env::temp_dir().join(format!("nova-ui-test-{}-{n}", std::process::id())),
            played: vec![0.0; 2_048],
            blocks: 0,
        }
    }
}

impl AudioPort for StepPort {
    fn send(&mut self, cmd: Command) -> bool {
        self.sent.push(format!("{cmd:?}").split('(').next().unwrap_or_default().to_owned());
        match cmd {
            Command::Listen(l) => _ = self.cue.listen(l),
            Command::Hush => _ = self.cue.stop(),
            Command::CueGain(g) => self.cue.set_gain(g),
            cmd => _ = cmd.run(&mut self.renderer),
        }
        true
    }
    fn status(&mut self) -> Status {
        let mut buf = vec![0.0f32; 2048];
        self.cue.prepare(&self.renderer);
        self.renderer.process_duplex(&self.played, 2, &mut buf, 2);
        self.cue.add(&mut buf, 2);
        self.played = buf;
        while let Ok(p) = self.tape.pop() {
            self.writer.push(&p);
        }
        self.renderer.drain_log(|e| {
            self.log.push_back(e);
            true
        });
        self.blocks += 1;
        let at = Some(epoch() + std::time::Duration::from_secs_f64(f64::from(self.blocks) * 1_024.0 / 48_000.0));
        Status { cue: self.cue.position(), at, ..self.renderer.take_status() }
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
            input: Some(nova_ui::app::InputStatus {
                device: "Test input".into(),
                channels: 2,
                frames: 1024,
                latency_us: 21_333,
                round_trip: 1_024,
            }),
            input_error: None,
            error: None,
        })
    }
    fn hosts(&self) -> Vec<String> {
        vec!["ALSA".into(), "JACK".into()]
    }
    fn outputs(&self, _host: &str) -> Result<(Vec<String>, Option<String>), String> {
        Ok((vec!["Test output".into()], Some("Test output".into())))
    }
    fn inputs(&self, _host: &str) -> Result<(Vec<String>, Option<String>), String> {
        Ok((vec!["Test input".into()], Some("Test input".into())))
    }
    fn input_peak(&self, channel: usize) -> f32 {
        self.renderer.input_peaks().take(channel)
    }
    fn set_recording(&mut self, setup: &nova_io::tape::Setup, _error: i32) {
        self.writer.setup = setup.clone();
        self.writer.setup.dir = self.dir.clone();
    }
    fn reels(&mut self) -> Vec<nova_io::tape::Reel> {
        self.writer.reels()
    }
    fn take_ended(&self) -> Option<i64> {
        self.writer.ended()
    }
    fn tape_error(&mut self) -> Option<String> {
        self.writer.take_error()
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
    fn play(&mut self, e: nova_engine::live::LiveEvent) -> bool {
        self.renderer.play_live(0, e);
        true
    }
    fn midi_ports(&self) -> (Vec<String>, Vec<String>) {
        (vec!["Stage keys".into(), "Pads".into()], vec!["Drum machine".into()])
    }
    fn midi_names(&self) -> std::sync::Arc<[String]> {
        ["Stage keys".into(), "Pads".into(), "Drum machine".into()].into()
    }
    fn next_logged(&mut self) -> Option<nova_engine::capture::Entry> {
        self.log.pop_front()
    }
    fn want_midi(&mut self, _w: &nova_io::midi::Wanted) {}
    fn remote(&mut self) -> Vec<(u8, nova_core::midi::Message)> {
        HEARD.take()
    }
    fn sync(&mut self) -> Vec<(std::time::Instant, nova_core::sync::Sync)> {
        CLOCK.take().into_iter().map(|(t, s)| (epoch() + std::time::Duration::from_secs_f64(t), s)).collect()
    }
    fn feedback(&mut self, channel: u8, m: nova_core::midi::Message) {
        TOLD.with_borrow_mut(|t| t.push((channel, m)));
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

/// Kick, snare and hats on the eighths, `lead` seconds of silence before.
fn write_beat(name: &str, bpm: f64, bars: usize, lead: f64) -> std::path::PathBuf {
    let rate = 48_000.0;
    let eighth = rate * 30.0 / bpm;
    let first = lead * rate;
    let mut x = vec![0.0f32; (first + eighth * 8.0 * bars as f64).round() as usize];
    let mut seed = 1u32;
    for i in 0..bars * 8 {
        let at = (first + i as f64 * eighth) as usize;
        for (n, v) in x[at..].iter_mut().take(9_600).enumerate() {
            let t = n as f64 / rate;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = f64::from(seed) / f64::from(u32::MAX) * 2.0 - 1.0;
            *v += match i % 4 {
                0 => (std::f64::consts::TAU * 55.0 * t).cos() * (-t * 20.0).exp() * 0.8,
                2 => noise * (-t * 25.0).exp() * 0.5,
                _ => noise * (-t * 80.0).exp() * 0.12,
            } as f32;
        }
    }
    let path = test_dir().join(name);
    let data = nova_engine::audio_data::AudioData { rate: 48_000, frames: x.len(), channels: vec![x] };
    nova_io::decode::write_wav(&path, &data).unwrap();
    path
}

#[test]
fn imported_files_are_warped_as_the_settings_say() {
    use nova_engine::auto_warp::ShortSamples;
    let mut nova = Nova::new(Project::default(), Box::new(StepPort::new()));
    let short = write_beat("loop93.wav", 93.0, 2, 0.0);
    let long = write_beat("song100.wav", 100.0, 16, 3.0);
    let files = [short, long, test_files()[0].clone()];
    nova_ui::commands::import_files(&mut nova, &files, None, Ticks::ZERO);
    nova.media.sync(nova.history.project(), 48_000);
    nova.media.wait();
    nova_ui::commands::warp_imports(&mut nova);
    let clip = |nova: &Nova, i: usize| nova.project().tracks[i].clips[0].clone();
    let (a, b, c) = (clip(&nova, 0), clip(&nova, 1), clip(&nova, 2));
    let w = a.clip.warp.as_ref().unwrap();
    assert!(w.looped && a.len == Ticks::quarters(8), "{a:?}");
    assert!((w.map.bpm(48_000) - 93.0).abs() < 0.01);
    let w = b.clip.warp.as_ref().unwrap();
    assert!(!w.looped && (w.map.bpm(48_000) - 100.0).abs() < 0.02, "{}", w.map.bpm(48_000));
    // It starts one bar before the music, which is 3 seconds in the file.
    assert!((w.map.frame_at(Ticks::ZERO) - 144_000.0).abs() < 240.0, "{:?}", w.map.markers());
    assert!(c.clip.warp.is_none(), "a lone sound");
    assert!(nova.history.undo() && nova.project().tracks.is_empty() && !nova.history.can_undo());

    nova.view.import.short = ShortSamples::UnwarpedOneShot;
    nova.view.import.long = false;
    nova_ui::commands::import_files(&mut nova, &files, None, Ticks::ZERO);
    nova.media.sync(nova.history.project(), 48_000);
    nova.media.wait();
    nova_ui::commands::warp_imports(&mut nova);
    assert!((0..3).all(|i| clip(&nova, i).clip.warp.is_none()));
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
        let (asset, offset) = clip(h).clip.audio().unwrap();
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
fn warp_markers_are_edited_in_the_sample_editor() {
    use egui::{Key, Modifiers, PointerButton};
    let mut h = clip_view_harness(1.0);
    h.get_by_label("Warp").click();
    h.run_steps(3);
    // The part shown is the second half of the file: noise from 2 to 2.5 quarters and from 3
    // to 3.5, 12 000 frames to the half quarter.
    let at = |h: &Harness<'static, Nova>, quarters: f64, upper: bool| {
        let v = &h.state().clip_view;
        let y = if upper { v.wave.top() + 5.0 } else { v.wave.bottom() - 10.0 };
        egui::pos2(v.x_of_time(Ticks::from_quarters(quarters)), y)
    };
    let markers = |h: &Harness<'static, Nova>| -> Vec<(i64, f64)> {
        let w = h.state().project().tracks[1].clips[1].clip.warp.clone().unwrap();
        w.map.markers().iter().map(|m| (m.frame, m.at.as_quarters())).collect()
    };
    let press = |h: &mut Harness<'static, Nova>, pos, pressed, modifiers| {
        h.event_modifiers(egui::Event::PointerMoved(pos), modifiers);
        let button = PointerButton::Primary;
        h.event_modifiers(egui::Event::PointerButton { pos, button, pressed, modifiers }, modifiers);
        h.run_steps(1);
    };
    // Without a move in between: held too long, a press is a drag.
    let click = |h: &mut Harness<'static, Nova>, pos, m| {
        for pressed in [true, false] {
            let button = PointerButton::Primary;
            h.event_modifiers(egui::Event::PointerButton { pos, button, pressed, modifiers: m }, m);
        }
        h.run_steps(2);
    };
    let drag = |h: &mut Harness<'static, Nova>, a: egui::Pos2, b: egui::Pos2, m: Modifiers| {
        press(h, a, true, m);
        for k in 1..=4 {
            h.event_modifiers(egui::Event::PointerMoved(a + (b - a) * (k as f32 / 4.0)), m);
            h.run_steps(1);
        }
        press(h, b, false, m);
        h.run_steps(30);
    };
    let none = Modifiers::NONE;
    let start = markers(&h);
    assert_eq!(start, [(0, 0.0), (96_000, 4.0)]);
    // On a transient, a double-click makes the marker that was proposed.
    let near = at(&h, 3.0, true) + egui::vec2(2.0, 0.0);
    h.run_steps(30);
    double_click(&mut h, near);
    h.run_steps(30);
    assert_eq!(markers(&h), [(0, 0.0), (72_000, 3.0), (96_000, 4.0)]);
    // Dragged a sixteenth later, on the grid; the rest of the clip stays.
    let (a, b) = (at(&h, 3.0, true), at(&h, 3.27, true));
    drag(&mut h, a, b, none);
    assert_eq!(markers(&h), [(0, 0.0), (72_000, 3.25), (96_000, 4.0)]);
    // With Shift, the sound under it moves.
    let (a, b) = (at(&h, 3.25, true), at(&h, 3.35, true));
    drag(&mut h, a, b, Modifiers::SHIFT);
    let slid = markers(&h)[1];
    assert!(slid.0 < 72_000 && slid.0 > 68_000 && slid.1 == 3.25, "{slid:?}");
    h.state_mut().history.undo();
    // Several move together with the arrows.
    let (first, second) = (at(&h, 3.25, true), at(&h, 4.0, true));
    click(&mut h, first, none);
    h.run_steps(30);
    click(&mut h, second, Modifiers::COMMAND);
    h.run_steps(2);
    assert_eq!(h.state().clip_view.picks, [72_000, 96_000]);
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    let moved = markers(&h);
    let step = moved[1].1 - 3.25;
    assert!(step > 0.0 && moved[2].1 == 4.0 + step, "{moved:?}");
    h.snapshot("sample_editor_markers");
    h.state_mut().history.undo();
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    // Every sound of a selection.
    let (a, b) = (at(&h, 2.05, false), at(&h, 3.9, false));
    drag(&mut h, a, b, none);
    assert!(h.state().clip_view.range.is_some());
    h.key_press_modifiers(Modifiers::COMMAND, Key::I);
    h.run_steps(2);
    assert!(markers(&h).len() > 3, "{:?}", markers(&h));
    h.key_press(Key::Delete);
    h.run_steps(2);
    // The one that was there and among them went too.
    assert_eq!(markers(&h), start);
    // The menu, on the last sound.
    let pos = at(&h, 3.0, true);
    for pressed in [true, false] {
        h.event(egui::Event::PointerMoved(pos));
        h.event(egui::Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers: none });
        h.run_steps(2);
    }
    h.run_steps(5);
    h.snapshot("sample_editor_menu");
    h.get_by_label("Set 1.1.1 Here").click();
    h.run_steps(3);
    assert_eq!(markers(&h), [(0, -3.0), (96_000, 1.0)]);
    let c = h.state().project().tracks[1].clips[1].clone();
    assert_eq!(nova_core::edit::frame_at(h.state().project(), &c, c.start), 48_000.0);
}

#[test]
fn audio_is_quantized_and_leads_the_tempo() {
    use egui::{Key, Modifiers};
    let mut h = clip_view_harness(1.0);
    h.get_by_label("Warp").click();
    h.run_steps(3);
    let id = h.state().project().tracks[1].clips[1].id;
    let clip = |h: &Harness<'static, Nova>| h.state().project().tracks[1].clips[1].clip.clone();
    let markers = |h: &Harness<'static, Nova>| -> Vec<(i64, f64)> {
        let c = clip(h);
        c.warp.as_ref().unwrap().map.markers().iter().map(|m| (m.frame, m.at.as_quarters())).collect()
    };
    // The sounds of the file come a little late.
    let late = nova_core::warp::WarpMap::constant(96_000, 48_000, 120.0);
    let late = late.shifted(Ticks::beat(64));
    h.state_mut().history.edit("late", |p| nova_core::edit::set_markers(p, id, late));
    h.run_steps(2);
    let first = markers(&h);
    let pos = h.state().clip_view.wave.center();
    h.event(egui::Event::PointerMoved(pos));
    for pressed in [true, false] {
        let modifiers = Modifiers::NONE;
        h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers });
    }
    h.run_steps(30);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::U);
    h.run_steps(3);
    h.get_by_label("Quantize To").click();
    h.run_steps(3);
    h.get_by_label("1/4").click();
    h.run_steps(3);
    h.key_press_modifiers(Modifiers::COMMAND, Key::U);
    h.run_steps(3);
    let now = markers(&h);
    assert_ne!(now, first);
    for f in [24_000, 48_000, 72_000] {
        let m = now.iter().find(|m| (m.0 - f).abs() <= 48).unwrap_or_else(|| panic!("{f}: {now:?}"));
        assert_eq!(m.1, f as f64 / 24_000.0, "{now:?}");
    }
    h.snapshot("clip_view_quantize_audio");
    h.state_mut().history.undo();
    // Its transposition is modulated.
    h.get_by_label("Show Envelopes").click();
    h.run_steps(3);
    let points = [(2.0, 0.5), (2.5, 0.75), (3.0, 0.5), (4.0, 0.25)];
    let points = points.map(|(q, v)| nova_core::automation::Point::new(Ticks::from_quarters(q), v)).to_vec();
    h.state_mut().history.edit("bend", |p| {
        nova_core::edit::update_clips(p, &[id], |c, _| {
            let envelope = nova_core::automation::Envelope::new(points.clone(), false);
            let e = nova_core::clip_envelope::ClipEnvelope { envelope, window: None };
            c.envelopes.all.insert(nova_core::clip_envelope::ClipParam::Transpose, e);
        });
    });
    h.run_steps(2);
    h.get_by_label("Control of the envelope").click();
    h.run_steps(3);
    h.get_by_label("Transposition").click();
    h.run_steps(5);
    h.snapshot("clip_envelope_transposition");
    // The song follows a clip at 96 BPM where it plays.
    h.state_mut().history.edit("tempo", |p| nova_core::edit::set_clip_bpm(p, id, 96.0));
    h.run_steps(2);
    h.get_by_label("Lead").click();
    h.run_steps(3);
    let at = h.state().project().tracks[1].clips[1].start;
    let bpm = |h: &Harness<'static, Nova>, t| (h.state().project().tempo.bpm_at(t) * 1e6).round() / 1e6;
    assert_eq!((bpm(&h, at + Ticks::beat(8)), bpm(&h, Ticks::ZERO)), (96.0, 120.0));
    h.state_mut().automation.on = true;
    h.run_steps(5);
    h.snapshot("clip_view_lead");
    h.state_mut().history.edit("own", nova_core::lead::unfollow);
    h.run_steps(2);
    assert!(!clip(&h).warp.as_ref().unwrap().lead);
    assert_eq!(bpm(&h, at + Ticks::beat(8)), 96.0);
}

#[test]
fn a_warped_clip_loops_in_any_mode() {
    let mut h = clip_view_harness(1.0);
    h.get_by_label("Warp").click();
    h.run_steps(2);
    let c = |h: &Harness<'static, Nova>| h.state().project().tracks[1].clips[1].clone();
    let len = c(&h).len;
    h.get_by_label("Repeat the loop over the length of the clip").click();
    h.run_steps(2);
    let id = c(&h).id;
    h.state_mut().history.edit("resize", |p| {
        nova_core::edit::resize(p, id, nova_core::edit::Edge::End, Ticks::quarters(16), Ticks(1));
    });
    assert_eq!(c(&h).len, Ticks::quarters(10), "it was {len:?}");
    for mode in ["Tones", "Texture", "Re-Pitch", "Complex", "Complex Pro", "Beats"] {
        h.get_by_label("Warp mode").click();
        h.run_steps(3);
        h.get_by_label(mode).click();
        h.run_steps(3);
        if mode == "Complex Pro" {
            h.snapshot("clip_view_complex_pro_x1");
        }
    }
    // Transposed by an octave with the arrow keys of the field.
    h.get_by_label("Transpose").click();
    h.run_steps(2);
    for _ in 0..3 {
        h.key_press(egui::Key::ArrowUp);
        h.run_steps(3);
    }
    let clip = c(&h).clip.clone();
    assert_eq!((clip.pitch.semitones, clip.warp.as_ref().unwrap().mode), (3, nova_core::warp::WarpMode::Beats));
    h.snapshot("clip_view_looped_x1");
    // In the arrangement, the waveform shows each repetition, the first one from its marker.
    h.state_mut().history.edit("start", |p| {
        nova_core::edit::set_loop_start(p, id, Ticks::quarters(3));
        nova_core::edit::set_clip_bpm(p, id, 90.0);
    });
    h.state_mut().clip_view.open = false;
    h.run_steps(60);
    h.snapshot("arrangement_looped_clip_x1");
}

#[test]
fn reversing_a_warped_clip_twice_gives_the_same_sound() {
    use nova_engine::plan::RenderOptions;
    let mut h = clip_view_harness(1.0);
    h.state_mut().view.file = Some(test_dir().join("reverse").join("test.nova"));
    let render = |h: &Harness<'static, Nova>| {
        let n = h.state();
        let from = Ticks::quarters(6);
        // A crossfade with the neighbour plays what is beyond the edge, which the new file lacks.
        let opts = RenderOptions { edge_fades: false, ..Default::default() };
        nova_engine::offline::render_with(n.project(), n.media.library(), opts, 512, from, 40_000)
    };
    h.get_by_label("Warp").click();
    h.run_steps(2);
    h.state_mut().history.edit("tempo", |p| {
        p.tempo.bpm = 101.0;
        // The only mode that plays the same both ways.
        let id = p.tracks[1].clips[1].id;
        let mode = nova_core::warp::WarpMode::RePitch;
        nova_core::edit::update_clips(p, &[id], |c, _| c.warp.as_mut().unwrap().mode = mode);
    });
    let before = render(&h);
    // The mode has fewer rows: the buttons moved.
    h.run_steps(2);
    for _ in 0..2 {
        h.get_by_label("Reverse").click();
        h.run_steps(2);
    }
    // At its very ends, the interpolation of the old file read the samples around.
    let worst = before.iter().zip(&render(&h)).skip(2 * 64).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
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

mod fake;

/// Two devices on the first track of the arrangement, one that hides its parameters until they
/// are chosen, and one that is not installed.
fn device_harness(scale: f32) -> (Harness<'static, Nova>, fake::Hands) {
    use nova_core::arrangement::{DeviceKind, SideChain};
    use nova_core::edit;
    use nova_core::mixer::Tap;
    use nova_core::plugin::Plugin;
    let hands = fake::Hands::default();
    let mut h = arrangement_harness(scale);
    h.set_size(egui::vec2(1440.0, 760.0));
    let n = h.state_mut();
    n.plugins.rack = fake::rack(&hands);
    n.plugins.set_catalog(fake::catalog());
    let tracks: Vec<_> = n.project().tracks.iter().map(|t| t.id).collect();
    n.history.edit("setup", |p| {
        for (i, name) in ["Color Box", "Many Knobs", "Not Installed"].into_iter().enumerate() {
            let mut plugin = Plugin::new(fake::id(name), false);
            plugin.xy = [Some(1), Some(0)];
            let d = edit::insert_device(p, tracks[0], i, DeviceKind::Plugin(Box::new(plugin))).unwrap();
            if i == 0 {
                let side = SideChain { gain_db: -3.0, ..SideChain::new(tracks[1], Tap::PostFx) };
                edit::device_mut(p, d).unwrap().sidechain = Some(side);
            }
        }
    });
    n.arrange.selection = nova_ui::arrange::Selection::Tracks(vec![tracks[0]]);
    n.device_view.open = true;
    h.run_steps(3);
    (h, hands)
}

/// The devices of Nova on the first track, as they are when they are added.
fn native_harness(scale: f32, models: &[nova_core::native::Model]) -> Harness<'static, Nova> {
    let mut h = arrangement_harness(scale);
    h.set_size(egui::vec2(1440.0, 760.0));
    let n = h.state_mut();
    let track = n.project().tracks[0].id;
    n.arrange.selection = nova_ui::arrange::Selection::Tracks(vec![track]);
    n.device_view.open = true;
    models.iter().for_each(|m| nova_ui::device_view::add_native(n, *m));
    h.run_steps(3);
    h
}

#[test]
fn native_audio_effects() {
    use nova_core::native::{Model, compressor, eq, filter, saturator};
    let mut results = egui_kittest::SnapshotResults::new();
    let sets: [(&str, &[Model]); 4] = [
        ("eq", &[Model::Eq]),
        ("dynamics", &[Model::Compressor, Model::Limiter]),
        ("color", &[Model::Filter, Model::Saturator]),
        ("space", &[Model::Delay, Model::Reverb]),
    ];
    for (name, models) in sets {
        let mut h = native_harness(1.0, models);
        h.set_size(egui::vec2(if name == "space" { 1_920.0 } else { 1_440.0 }, 760.0));
        let n = h.state_mut();
        let track = n.project().tracks[0].id;
        n.history.edit("setup", |p| {
            let ids: Vec<_> = p.track(track).unwrap().chain.iter().map(|d| d.id).collect();
            for id in ids {
                let n = nova_core::edit::device_mut(p, id).unwrap().native_mut().unwrap();
                match n.model {
                    Model::Eq => {
                        n.set(eq::band(0, 0, eq::KIND), eq::LOW_CUT_48 as f64);
                        n.set(eq::band(0, 1, eq::GAIN), -7.0);
                        n.set(eq::band(0, 2, eq::GAIN), 9.0);
                        n.set(eq::band(0, 2, eq::Q), 3.0);
                        n.set(eq::band(0, 3, eq::GAIN), 4.0);
                    }
                    Model::Filter => {
                        n.set(filter::FREQ, 900.0);
                        n.set(filter::RES, 40.0);
                    }
                    Model::Saturator => n.set(saturator::DRIVE, 12.0),
                    Model::Compressor => n.set(compressor::KNEE, 12.0),
                    _ => {}
                }
            }
        });
        n.device_view.selected.clear();
        h.run_steps(3);
        assert_named(&h);
        results.add(h.try_snapshot(format!("native_{name}")));
    }
}

#[test]
fn native_midi_effects() {
    use nova_core::native::Model;
    use nova_core::native::notes::{chord, scale, velocity};
    let mut results = egui_kittest::SnapshotResults::new();
    let sets: [(&str, &[Model]); 3] = [
        ("notes_1", &[Model::Arpeggiator, Model::Pitch, Model::Random]),
        ("notes_2", &[Model::Scale, Model::Velocity, Model::NoteLength]),
        ("notes_3", &[Model::Chord]),
    ];
    for (name, models) in sets {
        let mut h = native_harness(1.0, &[]);
        let n = h.state_mut();
        n.history.edit("setup", |p| {
            nova_core::edit::add_track(p, nova_core::arrangement::TrackKind::Midi, None);
        });
        let track = n.project().tracks.iter().find(|t| t.kind == nova_core::arrangement::TrackKind::Midi).unwrap().id;
        n.arrange.selection = nova_ui::arrange::Selection::Tracks(vec![track]);
        h.run_steps(2);
        models.iter().for_each(|m| nova_ui::device_view::add_native(h.state_mut(), *m));
        let n = h.state_mut();
        n.history.edit("setup", |p| {
            let ids: Vec<_> = p.track(track).unwrap().chain.iter().map(|d| d.id).collect();
            for id in ids {
                let n = nova_core::edit::device_mut(p, id).unwrap().native_mut().unwrap();
                match n.model {
                    Model::Chord => {
                        n.set(chord::SHIFT_1, 4.0);
                        n.set(chord::SHIFT_2, 7.0);
                        n.set(chord::STRUM, 60.0);
                    }
                    Model::Scale => n.set(scale::SCALE, 2.0),
                    Model::Velocity => {
                        n.set(velocity::OUT_LOW, 40.0);
                        n.set(velocity::DRIVE, 15.0);
                        n.set(velocity::RANDOM, 12.0);
                    }
                    _ => {}
                }
            }
        });
        n.device_view.selected.clear();
        h.run_steps(3);
        assert_named(&h);
        results.add(h.try_snapshot(format!("native_{name}")));
        if name == "notes_2" {
            // A click makes the scale the user's own: the root goes nowhere, the rest stays.
            let r = h.get_by_label("Note Matrix").rect();
            let at = r.left_bottom() + egui::vec2(r.width() / 26.0, -r.width() / 26.0);
            h.hover_at(at);
            h.run_steps(1);
            h.drag_at(at);
            h.drop_at(at);
            h.run_steps(2);
            let p = h.state().project();
            let d = p.track(track).unwrap().chain.iter().find_map(|d| d.native().filter(|n| n.model == Model::Scale));
            let v: Vec<f64> = d.unwrap().values().zip(Model::Scale.specs()).map(|(v, s)| s.plain(v)).collect();
            let (root, grid) = nova_core::native::notes::grid(&v, Default::default());
            assert_eq!((root, v[scale::SCALE], grid[0], grid[3], grid[4]), (0, 0.0, None, Some(3), Some(3)));
        }
    }
}

/// A MIDI track with an instrument.
fn instrument_harness(model: nova_core::native::Model) -> (Harness<'static, Nova>, nova_core::arrangement::DeviceId) {
    let mut h = native_harness(1.0, &[]);
    h.set_size(egui::vec2(1_600.0, 760.0));
    let n = h.state_mut();
    let mut track = None;
    n.history.edit("setup", |p| {
        track = Some(nova_core::edit::add_track(p, nova_core::arrangement::TrackKind::Midi, Some(0)))
    });
    n.arrange.selection = nova_ui::arrange::Selection::Tracks(track.into_iter().collect());
    nova_ui::device_view::add_native(n, model);
    h.run_steps(3);
    let id = h.state().project().tracks[0].chain[0].id;
    (h, id)
}

#[test]
fn instruments_have_their_cards() {
    use nova_core::native::{Model, sampler, synth};
    let mut results = egui_kittest::SnapshotResults::new();
    let (mut h, id) = instrument_harness(Model::Synth);
    results.add(h.try_snapshot("synth_osc"));
    click_on(&mut h, "Mod page");
    let n = h.state_mut();
    let place = |k: usize, v: f64| (k as u32, Model::Synth.specs()[k].place(v));
    nova_ui::device_view::set_parameters(n, id, &[place(synth::TARGET1, 6.0), place(synth::OSC1_KIND, 2.0)]);
    h.run_steps(2);
    results.add(h.try_snapshot("synth_mod"));
    for page in ["Filter", "Env", "Global"] {
        click_on(&mut h, &format!("{page} page"));
        results.add(h.try_snapshot(format!("synth_{}", page.to_lowercase())));
    }
    assert_named(&h);

    let (mut h, id) = instrument_harness(Model::Sampler);
    results.add(h.try_snapshot("sampler_empty"));
    let file = test_files()[0].clone();
    nova_ui::sampler_view::load(h.state_mut(), id, &file).unwrap();
    let n = h.state_mut();
    n.media.sync(n.history.project(), 48_000);
    n.media.wait();
    let place = |k: usize, v: f64| (k as u32, Model::Sampler.specs()[k].place(v));
    nova_ui::device_view::set_parameters(
        n,
        id,
        &[place(sampler::LOOP, 1.0), place(sampler::LOOP_LENGTH, 40.0), place(sampler::LOOP_FADE, 30.0)],
    );
    h.run_steps(3);
    results.add(h.try_snapshot("sampler_classic"));
    let sample = |h: &Harness<'static, Nova>| {
        let d = nova_core::edit::find_device(h.state().project(), id).unwrap().1.native().unwrap().clone();
        (d.sample.clone().unwrap(), d)
    };
    // The end, by its line.
    let r = h.get_by_label("Sample").rect();
    let from = egui::pos2(r.right() - 2.0, r.center().y);
    drag_from(&mut h, from, egui::pos2(r.center().x, r.center().y));
    let length = sampler::LENGTH as u32;
    let v = sample(&h).1.value(length).unwrap();
    assert!((v - 0.5).abs() < 0.02, "{v}");
    assert_eq!(h.state().history.undo_label(), Some("Change Sample"));
    // Slices: found, then one by hand.
    click_on(&mut h, "Slicing Mode");
    let place = |k: usize, v: f64| (k as u32, Model::Sampler.specs()[k].place(v));
    nova_ui::device_view::set_parameters(h.state_mut(), id, &[place(sampler::SLICE_BY, 2.0)]);
    h.run_steps(30);
    let at = egui::pos2(r.left() + r.width() * 0.3, r.center().y);
    double_click(&mut h, at);
    assert_eq!(sample(&h).0.cuts.len(), 1);
    results.add(h.try_snapshot("sampler_slicing"));
    assert_named(&h);
    for page in ["Amp", "LFO"] {
        click_on(&mut h, &format!("{page} page"));
        results.add(h.try_snapshot(format!("sampler_{}", page.to_lowercase())));
    }
}

/// A MIDI track with a Drum Rack, its first pads filled.
fn drum_harness() -> (Harness<'static, Nova>, nova_core::arrangement::DeviceId) {
    use nova_core::rack::{Rack, RackKind};
    let (mut h, _) = instrument_harness(nova_core::native::Model::Synth);
    h.set_size(egui::vec2(1_900.0, 800.0));
    let n = h.state_mut();
    let t = n.project().tracks[0].id;
    let mut rack = None;
    n.history.edit("setup", |p| {
        nova_core::edit::track_mut(p, t).unwrap().chain.clear();
        let kind = nova_core::arrangement::DeviceKind::Rack(Box::new(Rack::new(RackKind::Drum)));
        rack = nova_core::edit::insert_device(p, t, 0, kind);
    });
    let rack = rack.unwrap();
    n.device_view.height = 250.0;
    nova_ui::pads_view::drop_files(n, rack, 36, &test_files(), false);
    n.media.sync(n.history.project(), 48_000);
    n.media.wait();
    n.view.focus = nova_ui::keymap::Context::Device;
    h.run_steps(3);
    (h, rack)
}

#[test]
fn drum_racks_have_pads() {
    let mut results = egui_kittest::SnapshotResults::new();
    let (mut h, rack) = drum_harness();
    let n = test_files().len();
    let notes = |h: &Harness<'static, Nova>| the_rack(h, rack).chains.iter().map(|c| c.receive).collect::<Vec<_>>();
    assert_eq!(notes(&h), (0..n as u8).map(|k| Some(36 + k)).collect::<Vec<_>>());
    results.add(h.try_snapshot("drum_rack"));
    assert_named(&h);
    // A pad dropped on another one: they are swapped. With Alt, layered.
    let at = |h: &Harness<'static, Nova>, name: &str| {
        let r = h.get_by_label(name).rect();
        egui::pos2(r.center().x, r.top() + 8.0)
    };
    let (a, b) = (at(&h, "Pad C1 tone"), at(&h, "Pad E1"));
    drag_from(&mut h, a, b);
    assert_eq!(notes(&h)[0], Some(40));
    assert_eq!(h.state().history.undo_label(), Some("Swap Pads"));
    // Mute, then the rack and back with D.
    click_on(&mut h, "Mute of Pad E1 tone");
    assert!(!the_rack(&h, rack).chains[0].on);
    h.key_press(egui::Key::D);
    h.run_steps(2);
    assert_eq!(h.state().device_view.selected, [rack]);
    h.key_press(egui::Key::D);
    h.run_steps(2);
    assert_eq!(h.state().device_view.racks.chains, [the_rack(&h, rack).chains[0].id]);
    // Returns, and what each chain plays.
    click_on(&mut h, "Create Return Chain");
    assert_eq!(the_rack(&h, rack).returns.len(), 1);
    click_on(&mut h, "Show the sends to the return chains of Drum Rack");
    results.add(h.try_snapshot("drum_sends"));
    click_on(&mut h, "Show what each chain receives and plays of Drum Rack");
    results.add(h.try_snapshot("drum_notes"));
    assert_named(&h);
    // Other pads.
    h.key_press(egui::Key::ArrowUp);
    h.run_steps(2);
    assert!(h.query_by_label("Pad C1").is_none() && h.query_by_label("Pad E2").is_some());
}

#[test]
fn a_clip_is_sliced_to_a_drum_rack() {
    let mut results = egui_kittest::SnapshotResults::new();
    let mut h = arrangement_harness(1.0);
    h.set_size(egui::vec2(1_900.0, 800.0));
    let n = h.state_mut();
    let id = n.project().tracks[0].clips[0].id;
    n.arrange.selection = nova_ui::arrange::Selection::Clips(vec![id]);
    assert_eq!(nova_ui::slicing::target(n), Some(id));
    nova_ui::slicing::ask(n, id);
    h.run_steps(3);
    click_on(&mut h, "Slicing");
    click_on(&mut h, "1/4");
    results.add(h.try_snapshot("slicing"));
    let before = h.state().project().tracks.len();
    click_on(&mut h, "Slice");
    h.run_steps(3);
    let p = h.state().project();
    assert_eq!(p.tracks.len(), before + 1);
    let r = p.tracks[1].chain[0].rack().unwrap();
    assert!(r.chains.len() > 1 && p.tracks[1].clips.len() == 1);
    let clip = p.tracks[1].clips[0].id;
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Clips(vec![clip]);
    h.state_mut().device_view.open = true;
    h.state_mut().clip_view.open = true;
    h.run_steps(4);
    results.add(h.try_snapshot("sliced"));
    assert_named(&h);
}

/// Press, move, release.
fn drag_from(h: &mut Harness<'static, Nova>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.run_steps(1);
    h.drag_at(from);
    h.run_steps(1);
    h.hover_at(from + (to - from) / 2.0);
    h.run_steps(1);
    h.hover_at(to);
    h.run_steps(1);
    h.drop_at(to);
    h.run_steps(2);
}

/// An audio rack of two chains: a delay and an equalizer, then a filter.
fn rack_harness() -> (Harness<'static, Nova>, nova_core::arrangement::DeviceId) {
    use nova_core::native::Model;
    let mut h = native_harness(1.0, &[Model::Delay, Model::Utility]);
    h.set_size(egui::vec2(2_200.0, 760.0));
    let n = h.state_mut();
    let ids: Vec<_> = n.project().tracks[0].chain.iter().map(|d| d.id).collect();
    n.device_view.selected = ids;
    n.view.focus = nova_ui::keymap::Context::Device;
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::G);
    h.run_steps(3);
    let rack = h.state().project().tracks[0].chain[0].id;
    assert_eq!(h.state().project().tracks[0].chain.len(), 1);
    (h, rack)
}

fn the_rack<'a>(h: &'a Harness<'static, Nova>, id: nova_core::arrangement::DeviceId) -> &'a nova_core::rack::Rack {
    nova_core::edit::find_device(h.state().project(), id).unwrap().1.rack().unwrap()
}

fn click_on(h: &mut Harness<'static, Nova>, name: &str) {
    h.get_by_label(name).click();
    h.run_steps(2);
}

/// By its name: the rest of its row is the mixer.
fn click_chain(h: &mut Harness<'static, Nova>, name: &str) {
    let at = h.get_by_label(name).rect().left_center() + egui::vec2(40.0, 0.0);
    h.hover_at(at);
    h.drag_at(at);
    h.drop_at(at);
    h.run_steps(4);
}

#[test]
fn a_rack_groups_devices_and_its_macros_move_them() {
    use nova_core::native::{Model, delay};
    let mut results = egui_kittest::SnapshotResults::new();
    let (mut h, rack) = rack_harness();
    click_on(&mut h, "Create Chain of Audio Effect Rack");
    assert_eq!(the_rack(&h, rack).chains.len(), 2);
    // The new chain is shown and selected: devices go there.
    nova_ui::device_view::add_native(h.state_mut(), Model::Filter);
    h.run_steps(2);
    assert_eq!(the_rack(&h, rack).chains[1].devices.len(), 1);
    click_chain(&mut h, "Chain Delay");
    // The feedback of the delay on the first macro.
    click_on(&mut h, "Map of Audio Effect Rack");
    click_on(&mut h, "Pick Feedback");
    click_on(&mut h, "Map to Macro 1");
    let r = the_rack(&h, rack);
    let device = r.chains[0].devices[0].id;
    let which = nova_core::automation::ParamId::Device(device, delay::FEEDBACK as u32);
    assert_eq!((r.maps.len(), r.maps[0].target), (1, which));
    // The macro takes the place of the feedback: 50 % of a range that ends at 95 %.
    assert!((r.macros[0].value - 0.5 / 0.95).abs() < 1e-9);
    results.add(h.try_snapshot("rack_mapping"));
    click_on(&mut h, "Map of Audio Effect Rack");
    let at = h.get_by_label("Macro 1: Feedback").rect().center();
    h.hover_at(at);
    h.run_steps(1);
    h.drag_at(at);
    h.run_steps(1);
    h.hover_at(at + egui::vec2(30.0, 0.0));
    h.run_steps(1);
    h.drop_at(at + egui::vec2(30.0, 0.0));
    h.run_steps(2);
    let r = the_rack(&h, rack);
    let v = r.macros[0].value;
    assert!(v > 0.6 && r.chains[0].devices[0].native().unwrap().value(delay::FEEDBACK as u32) == Some(v), "{v}");
    assert_eq!(h.state().history.undo_label(), Some("Change Macro"));
    // A variation brings it back.
    click_on(&mut h, "Show or hide the macro variations of Audio Effect Rack");
    click_on(&mut h, "New Variation");
    let n = h.state_mut();
    nova_ui::device_view::set_parameters(n, rack, &[(0, 0.1)]);
    h.run_steps(2);
    results.add(h.try_snapshot("rack"));
    assert_named(&h);
    click_on(&mut h, "Launch Variation 1");
    assert_eq!(the_rack(&h, rack).macros[0].value, v);
    // Two chains stay together; one can leave.
    h.state_mut().device_view.selected = vec![rack];
    let n = h.state_mut();
    n.view.focus = nova_ui::keymap::Context::Device;
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::G);
    h.run_steps(2);
    assert_eq!(h.state().project().tracks[0].chain.len(), 1);
    click_chain(&mut h, "Chain Filter");
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert_eq!(the_rack(&h, rack).chains.len(), 1);
    h.state_mut().device_view.selected = vec![rack];
    h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::G);
    h.run_steps(2);
    assert_eq!(h.state().project().tracks[0].chain.len(), 2);
}

#[test]
fn chains_have_zones_and_are_dragged() {
    use nova_core::native::Model;
    let mut results = egui_kittest::SnapshotResults::new();
    let (mut h, rack) = rack_harness();
    click_on(&mut h, "Create Chain of Audio Effect Rack");
    nova_ui::device_view::add_native(h.state_mut(), Model::Filter);
    h.run_steps(2);
    let drag = |h: &mut Harness<'static, Nova>, from: egui::Pos2, to: egui::Pos2| {
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        h.hover_at(from + (to - from) / 2.0);
        h.run_steps(1);
        h.hover_at(to);
        h.run_steps(1);
        h.drop_at(to);
        h.run_steps(2);
    };
    // The first chain below the second.
    let (a, b) = (h.get_by_label("Chain Delay").rect(), h.get_by_label("Chain Filter").rect());
    let at = |r: egui::Rect| r.left_center() + egui::vec2(40.0, 0.0);
    drag(&mut h, at(a), at(b) + egui::vec2(0.0, 8.0));
    let first = |h: &Harness<'static, Nova>| the_rack(h, rack).chains[0].devices[0].native().unwrap().model;
    assert_eq!(first(&h), Model::Filter);
    click_on(&mut h, "Show the chain select zones of Audio Effect Rack");
    let zone = h.get_by_label("Chain Select Zone of Filter").rect();
    // Its high end, from 0 to 64.
    let x = |v: f32| zone.left() + zone.width() * v / 128.0;
    drag(&mut h, egui::pos2(x(1.0) + 1.0, zone.bottom() - 2.0), egui::pos2(x(65.0) + 1.0, zone.bottom() - 2.0));
    let z = the_rack(&h, rack).chains[0].select;
    assert_eq!((z.lo, z.hi), (0, 64));
    drag(&mut h, egui::pos2(x(65.0) - 1.0, zone.top() + 2.0), egui::pos2(x(45.0) - 1.0, zone.top() + 2.0));
    assert_eq!(the_rack(&h, rack).chains[0].select.fade_hi, 20);
    assert_eq!(h.state().history.undo_label(), Some("Change Zone"));
    let ruler = h.get_by_label("Chain Selector").rect();
    drag(&mut h, egui::pos2(x(2.0), ruler.center().y), egui::pos2(x(32.5), ruler.center().y));
    assert_eq!((the_rack(&h, rack).selector * 127.0).round(), 32.0);
    results.add(h.try_snapshot("rack_zones"));
    // A device onto the other chain.
    click_chain(&mut h, "Chain Delay");
    let from = h.get_by_label("Utility").rect().center();
    let to = at(h.get_by_label("Chain Filter").rect());
    drag(&mut h, from, to);
    assert_eq!(the_rack(&h, rack).chains.iter().map(|c| c.devices.len()).collect::<Vec<_>>(), [2, 1]);
}

#[test]
fn the_eq_is_shaped_with_its_handles() {
    use nova_core::native::{Model, eq};
    let mut h = native_harness(1.0, &[Model::Eq]);
    let value = |h: &Harness<'static, Nova>, k: usize| {
        let n = h.state().project().tracks[0].chain[0].native().unwrap();
        n.model.specs()[k].plain(n.value(k as u32).unwrap())
    };
    let (freq, gain, q) = (eq::band(0, 1, eq::FREQ), eq::band(0, 1, eq::GAIN), eq::band(0, 1, eq::Q));
    let at = h.get_by_label("Handle 2").rect().center();
    let drag = |h: &mut Harness<'static, Nova>, from: egui::Pos2, by: egui::Vec2| {
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        h.hover_at(from + by);
        h.run_steps(1);
        h.drop_at(from + by);
        h.run_steps(2);
    };
    drag(&mut h, at, egui::vec2(40.0, -30.0));
    let (f, g) = (value(&h, freq), value(&h, gain));
    assert!(f > 400.0 && f < 700.0 && g > 5.0, "{f} {g}");
    assert!((value(&h, q) - Model::Eq.specs()[q].default).abs() < 1e-9);
    // One step to take back.
    h.state_mut().history.undo();
    assert!((value(&h, freq) - 250.0).abs() < 1e-6 && value(&h, gain).abs() < 1e-6);
    // Heard alone while it is held; nothing of that is left behind.
    h.run_steps(2);
    h.get_by_label("Audition Mode").click();
    h.run_steps(2);
    let steps = h.state().history.undo_label();
    h.hover_at(at);
    h.run_steps(1);
    h.drag_at(at);
    h.run_steps(2);
    assert_eq!(value(&h, eq::LISTEN), 2.0);
    h.drop_at(at);
    h.run_steps(2);
    assert_eq!(value(&h, eq::LISTEN), 0.0);
    assert_eq!(h.state().history.undo_label(), steps);
    // Its button turns it off.
    h.get_by_label("Band 2").click();
    h.run_steps(2);
    assert_eq!(value(&h, eq::band(0, 1, eq::ON)), 0.0);
    assert!(h.query_by_label("Handle 2").is_none());
}

#[test]
fn native_utility() {
    use nova_core::native::Model;
    let mut results = egui_kittest::SnapshotResults::new();
    for scale in [1.0, 2.0] {
        let mut h = native_harness(scale, &[Model::Utility]);
        assert_named(&h);
        results.add(h.try_snapshot(format!("native_utility_{}", scale as u32)));
    }
    let mut h = native_harness(1.0, &[Model::Utility]);
    let value = |h: &Harness<'static, Nova>, k: usize| {
        let n = h.state().project().tracks[0].chain[0].native().unwrap();
        n.model.specs()[k].plain(n.value(k as u32).unwrap())
    };
    use nova_core::native::utility;
    h.get_by_label("Phase L").click();
    h.run_steps(2);
    assert_eq!(value(&h, utility::PHASE_L), 1.0);
    h.get_by_label("Channels").click();
    h.run_steps(2);
    h.get_by_label("Swap").click();
    h.run_steps(2);
    assert_eq!(value(&h, utility::MODE), 3.0);
    h.state_mut().history.undo();
    assert_eq!(value(&h, utility::MODE), 2.0);
}

fn chain(h: &Harness<'static, Nova>, track: usize) -> Vec<String> {
    let t = &h.state().project().tracks[track];
    t.chain.iter().map(|d| d.plugin().unwrap().id.name.clone()).collect()
}

fn gain_of(h: &Harness<'static, Nova>) -> f64 {
    let id = h.state().project().tracks[0].chain[0].id;
    h.state().plugins.rack.get(id).unwrap().value(0)
}

#[test]
fn device_view() {
    let mut results = egui_kittest::SnapshotResults::new();
    for scale in [1.0, 2.0] {
        let (mut h, _) = device_harness(scale);
        let first = h.state().project().tracks[0].chain[0].id;
        h.state_mut().device_view.selected = vec![first];
        h.run_steps(2);
        assert_named(&h);
        h.snapshot(format!("device_view_x{scale}"));
        results.extend_harness(&mut h);
    }
}

#[test]
fn a_gesture_in_the_plugin_window_is_one_undo_step() {
    use nova_plugins::instance::Gesture;
    let (mut h, hands) = device_harness(1.0);
    let send = |g| hands.borrow_mut().push(("Color Box".to_owned(), g));
    send(Gesture::Begin(0));
    for v in [0.8, 0.6, 0.4] {
        send(Gesture::Value(0, v));
        h.run_steps(1);
    }
    send(Gesture::End(0));
    h.run_steps(2);
    assert_eq!(gain_of(&h), 0.4);
    let value = |h: &Harness<'static, Nova>| {
        h.state().project().tracks[0].chain[0].plugin().unwrap().now.values.get(&0).copied()
    };
    assert_eq!(value(&h), Some(0.4));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!((value(&h), gain_of(&h)), (None, 1.0));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run_steps(2);
    assert_eq!((value(&h), gain_of(&h)), (Some(0.4), 0.4));
    // A plug-in that does not say when a move ends: half a second without a value ends it.
    for v in [0.5, 0.7] {
        send(Gesture::Value(0, v));
        h.run_steps(1);
    }
    h.run_steps(40);
    send(Gesture::Value(0, 0.9));
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(gain_of(&h), 0.7);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(gain_of(&h), 0.4);
}

#[test]
fn a_parameter_bar_reaches_the_plugin_and_the_sound() {
    let (mut h, _) = device_harness(1.0);
    let r = h.get_by_role_and_label(egui::accesskit::Role::Slider, "Gain").rect();
    drag(&mut h, r.center(), r.center() - egui::vec2(60.0, 0.0));
    let after = gain_of(&h);
    assert!((after - 0.5).abs() < 0.03, "{after}");
    assert_eq!(h.state().history.undo_label(), Some("Change Parameter"));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(gain_of(&h), 1.0);
}

#[test]
fn devices_are_moved_copied_and_deleted() {
    let (mut h, _) = device_harness(1.0);
    let title = |h: &Harness<'static, Nova>, name: &str| {
        let r = h.get_all_by_label(name).next().unwrap().rect();
        egui::pos2(r.left() + 60.0, r.center().y)
    };
    let (a, b) = (title(&h, "Color Box"), title(&h, "Many Knobs"));
    drag(&mut h, b, a - egui::vec2(40.0, 0.0));
    assert_eq!(chain(&h, 0), ["Many Knobs", "Color Box", "Not Installed"]);
    // Onto the header of the second track.
    let header = h.get_by_label(&format!("Solo of {}", h.state().project().tracks[1].name)).rect().center();
    let at = title(&h, "Many Knobs");
    drag(&mut h, at, header);
    assert_eq!(
        (chain(&h, 0), chain(&h, 1)),
        (vec!["Color Box".into(), "Not Installed".into()], vec!["Many Knobs".to_owned()])
    );
    // The one with a side-chain from the second track cannot go there.
    let at = title(&h, "Color Box");
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    h.get_all_by_label("Color Box").next().unwrap().click();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::D);
    h.run_steps(2);
    assert_eq!(chain(&h, 0), ["Color Box", "Color Box", "Not Installed"]);
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert_eq!(chain(&h, 0), ["Color Box", "Not Installed"]);
}

#[test]
fn moved_controls_join_the_panel_while_configuring() {
    use nova_plugins::instance::Gesture;
    let (mut h, hands) = device_harness(1.0);
    h.get_by_label("Configure of Many Knobs").click();
    h.run_steps(2);
    for k in [150, 7, 150] {
        hands.borrow_mut().push(("Many Knobs".to_owned(), Gesture::Value(k, 0.3)));
        h.run_steps(2);
    }
    let panel = |h: &Harness<'static, Nova>| h.state().project().tracks[0].chain[1].plugin().unwrap().panel.clone();
    assert_eq!(panel(&h), Some(vec![150, 7]));
    h.get_by_label("Parameter 150").click();
    h.run_steps(2);
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert_eq!(panel(&h), Some(vec![7]));
    assert_eq!(chain(&h, 0).len(), 3);
}

#[test]
fn compare_switches_between_two_settings() {
    let (mut h, _) = device_harness(1.0);
    let id = h.state().project().tracks[0].chain[0].id;
    let set = |h: &mut Harness<'static, Nova>, v| {
        nova_ui::device_view::set_parameters(h.state_mut(), id, &[(0, v)]);
        h.run_steps(2);
    };
    let swap = |h: &mut Harness<'static, Nova>| {
        h.get_by_label("A/B of Color Box").click();
        h.run_steps(3);
    };
    set(&mut h, 0.8);
    swap(&mut h);
    set(&mut h, 0.2);
    swap(&mut h);
    assert_eq!(gain_of(&h), 0.8);
    swap(&mut h);
    assert_eq!(gain_of(&h), 0.2);
}

#[test]
fn a_saved_project_keeps_the_state_of_its_plugins() {
    let (mut h, hands) = device_harness(1.0);
    let id = h.state().project().tracks[0].chain[0].id;
    let missing = h.state().project().tracks[0].chain[2].clone();
    nova_ui::device_view::set_parameters(h.state_mut(), id, &[(0, 0.35)]);
    h.run_steps(2);
    let path = test_dir().join(format!("states-{}.nova", std::process::id()));
    nova_ui::files::save_to(h.state_mut(), &path);
    let mut again = arrangement_harness(1.0);
    again.state_mut().plugins.rack = fake::rack(&hands);
    again.state_mut().plugins.set_catalog(fake::catalog());
    nova_ui::files::open(again.state_mut(), &path);
    again.run_steps(3);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(gain_of(&again), 0.35);
    assert_eq!(again.state().project().tracks[0].chain[2], missing);
}

#[test]
fn duplicating_a_track_copies_its_devices() {
    let (mut h, _) = device_harness(1.0);
    let id = h.state().project().tracks[0].chain[0].id;
    nova_ui::device_view::set_parameters(h.state_mut(), id, &[(0, 0.35)]);
    h.state_mut().view.focus = nova_ui::keymap::Context::Arrangement;
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::D);
    h.run_steps(3);
    assert_eq!(chain(&h, 1), chain(&h, 0));
    let copy = h.state().project().tracks[1].chain[0].id;
    assert_ne!(copy, id);
    assert_eq!(h.state().plugins.rack.get(copy).unwrap().value(0), 0.35);
}

#[test]
fn an_effect_is_added_from_the_search_field() {
    let (mut h, _) = device_harness(1.0);
    let ids: Vec<_> = h.state().project().tracks.iter().map(|t| t.id).collect();
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Tracks(vec![ids[1]]);
    h.run_steps(2);
    h.get_by_label("Add Device").click();
    h.run_steps(3);
    // Instruments are not offered on an audio track.
    assert!(h.query_by_label("Test Synth").is_none());
    h.event(egui::Event::Text("color".into()));
    h.run_steps(2);
    assert!(h.query_by_label("Many Knobs").is_none());
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert_eq!(chain(&h, 1), ["Color Box"]);
    let new = h.state().project().tracks[1].chain[0].id;
    assert!(h.state().plugins.window_open(new));
}

#[test]
fn plugin_settings() {
    let mut results = egui_kittest::SnapshotResults::new();
    for scale in [1.0, 2.0] {
        let mut h = harness(scale, |n| {
            n.view.settings_open = true;
            n.view.settings_tab = nova_ui::settings::Tab::Plugins;
            let mut c = fake::catalog();
            c.insert("/nowhere/Broken.vst3".into(), Err(nova_plugins::catalog::Failure::Crash));
            n.plugins.set_catalog(c);
        });
        h.set_size(egui::vec2(1440.0, 560.0));
        h.run_steps(3);
        assert_named(&h);
        h.snapshot(format!("settings_plugins_x{scale}"));
        results.extend_harness(&mut h);
    }
}

/// The harness takes a quarter of a second per event: too slow for a double-click as set.
fn double_click(h: &mut Harness<'static, Nova>, at: egui::Pos2) {
    h.ctx.options_mut(|o| o.input_options.max_double_click_delay = 2.0);
    for _ in 0..2 {
        h.drag_at(at);
        h.drop_at(at);
    }
    h.run_steps(3);
}

/// A MIDI track with a looped clip of a few notes, stretched to twice its loop, and an empty one.
fn midi_harness(scale: f32) -> Harness<'static, Nova> {
    use nova_core::arrangement::TrackKind;
    use nova_core::notes::Note;
    use nova_core::project::TickRange;
    let mut h = arrangement_harness(scale);
    h.state_mut().history.edit("setup", |p| {
        let t = nova_core::edit::add_track(p, TrackKind::Midi, Some(1));
        let q = Ticks::quarters;
        let c = nova_core::edit::add_midi_clip(p, t, TickRange { start: q(0), len: q(4) }).unwrap();
        nova_core::edit::update_clips(p, &[c], |c, _| c.name = "Bass line".into());
        nova_core::edit::edit_midi(p, c, |m| {
            let s = Ticks::beat(16);
            m.put([(36, 0, 3), (36, 4, 2), (43, 6, 2), (48, 8, 4), (46, 12, 1), (43, 13, 3)].map(|(k, at, len)| {
                Note { on: k != 46, ..Note::new(k, Ticks(s.0 * at), Ticks(s.0 * len), (30 + at * 7) as u8) }
            }));
        });
        nova_core::edit::resize(p, c, nova_core::edit::Edge::End, q(10), Ticks(1));
        nova_core::edit::add_midi_clip(p, t, TickRange { start: q(12), len: q(4) });
    });
    let c = h.state().project().tracks[1].clips[0].id;
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Clips(vec![c]);
    h.state_mut().clip_view.open = true;
    h.set_size(egui::vec2(1280.0, 720.0));
    h.run_steps(3);
    h
}

#[test]
fn midi_clips() {
    let mut results = egui_kittest::SnapshotResults::new();
    for scale in [1.0, 2.0] {
        let mut h = midi_harness(scale);
        assert_named(&h);
        h.snapshot(format!("midi_clips_x{scale}"));
        results.extend_harness(&mut h);
    }
}

#[test]
fn midi_tracks_and_clips_are_made_from_the_keyboard_and_the_mouse() {
    use nova_core::arrangement::TrackKind;
    let mut h = harness(1.0, |_| {});
    h.set_size(egui::vec2(1440.0, 700.0));
    h.run_steps(2);
    let cmd_shift = egui::Modifiers { shift: true, ..egui::Modifiers::COMMAND };
    h.key_press_modifiers(cmd_shift, egui::Key::T);
    h.run_steps(2);
    assert_eq!(h.state().project().tracks[0].kind, TrackKind::Midi);
    h.key_press_modifiers(cmd_shift, egui::Key::M);
    h.run_steps(2);
    let clips = |h: &Harness<'static, Nova>| -> Vec<(Ticks, Ticks)> {
        h.state().project().tracks[0].clips.iter().map(|c| (c.start, c.len)).collect()
    };
    assert_eq!(clips(&h), [(Ticks::ZERO, Ticks::quarters(4))]);
    // Double-click in the empty lane: one bar from there.
    let lanes = h.state().arrange.lanes();
    let x = lanes.left() + h.state().arrange.px_per_quarter * 6.0;
    let at = egui::pos2(x + 1.0, lanes.top() + 40.0);
    double_click(&mut h, at);
    assert_eq!(clips(&h)[1], (Ticks::quarters(6), Ticks::quarters(4)));
    // Consolidated, the two become one that writes its notes out.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::J);
    h.run_steps(2);
    assert_eq!(clips(&h), [(Ticks::ZERO, Ticks::quarters(10))]);
}

#[test]
fn note_editor() {
    use nova_ui::note_tools::Tab;
    let mut results = egui_kittest::SnapshotResults::new();
    for (tab, name) in [(Tab::Notes, "notes"), (Tab::Quantize, "quantize"), (Tab::Find, "find")] {
        let mut h = midi_harness(1.0);
        let c = h.state().project().tracks[1].clips[0].id;
        h.state_mut().history.edit("setup", |p| {
            nova_core::edit::edit_midi(p, c, |m| {
                m.scale = nova_core::scale::Scale { on: true, root: 0, kind: 1 };
                let ids = m.all();
                m.update(&ids[1..3], |n| (n.probability, n.deviation) = (60, -20));
            });
        });
        let n = h.state_mut();
        n.clip_view.height = 420.0;
        n.notes.tools.tab = tab;
        n.notes.lanes[1].0 = true;
        n.view.focus = nova_ui::keymap::Context::Clip;
        h.run_steps(2);
        h.key_press(egui::Key::X);
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.run_steps(2);
        assert_named(&h);
        h.snapshot(format!("note_editor_{name}"));
        results.extend_harness(&mut h);
    }
}

type NoteShape = (u8, f64, f64);

fn note_shapes(h: &Harness<'static, Nova>) -> Vec<NoteShape> {
    let m = h.state().project().tracks[1].clips[0].clip.midi().unwrap().clone();
    let s = Ticks::beat(16).as_quarters();
    m.notes.iter().map(|n| (n.key, n.start.as_quarters() / s, n.len.as_quarters() / s)).collect()
}

/// Middle of a sixteenth on a key, in the note editor.
fn note_pos(h: &Harness<'static, Nova>, key: u8, sixteenth: f64) -> egui::Pos2 {
    let ed = &h.state().notes;
    let row = ed.rows.iter().position(|k| *k == key).unwrap() as f32;
    let y = ed.area.top() + (row + 0.5 - ed.top) * ed.key_height;
    egui::pos2(ed.x_of(Ticks((Ticks::beat(16).0 as f64 * sixteenth) as i64)), y)
}

fn note_harness() -> Harness<'static, Nova> {
    let mut h = midi_harness(1.0);
    let n = h.state_mut();
    n.clip_view.height = 420.0;
    n.notes.grid = nova_ui::grid::Grid { adaptive: false, level: 7, ..Default::default() };
    n.view.focus = nova_ui::keymap::Context::Clip;
    h.run_steps(3);
    h
}

#[test]
fn notes_are_added_moved_resized_and_deleted_with_the_mouse() {
    let mut h = note_harness();
    let before = note_shapes(&h);
    let at = note_pos(&h, 40, 1.5);
    double_click(&mut h, at);
    assert!(note_shapes(&h).contains(&(40, 1.0, 1.0)));
    // From its middle, one step right and two keys up, in one undo step.
    let (from, to) = (note_pos(&h, 40, 1.5), note_pos(&h, 42, 2.5));
    drag(&mut h, from, to);
    assert!(note_shapes(&h).contains(&(42, 2.0, 1.0)), "{:?}", note_shapes(&h));
    // By its right edge.
    let (from, to) = (note_pos(&h, 42, 2.97), note_pos(&h, 42, 4.02));
    drag(&mut h, from, to);
    assert!(note_shapes(&h).contains(&(42, 2.0, 2.0)), "{:?}", note_shapes(&h));
    for _ in 0..2 {
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        h.run_steps(2);
    }
    assert!(note_shapes(&h).contains(&(40, 1.0, 1.0)));
    let at = note_pos(&h, 40, 1.5);
    double_click(&mut h, at);
    assert_eq!(note_shapes(&h), before);
}

#[test]
fn a_time_selection_takes_the_notes_inside_it() {
    let mut h = note_harness();
    // Over keys 36 to 44, from the start to the eighth sixteenth.
    let (from, to) = (note_pos(&h, 45, 0.0), note_pos(&h, 35, 8.0));
    drag(&mut h, from, to);
    assert_eq!(h.state().notes.picks.len(), 3);
    h.key_press(egui::Key::ArrowUp);
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::ArrowRight);
    h.run_steps(1);
    let keys: Vec<_> = note_shapes(&h).iter().take(3).map(|n| (n.0, n.2)).collect();
    assert_eq!(keys, [(37, 4.0), (37, 3.0), (44, 3.0)]);
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert_eq!(note_shapes(&h).len(), 3);
}

#[test]
fn draw_mode_adds_a_note_per_step_and_the_lane_sets_velocities() {
    let mut h = note_harness();
    h.key_press(egui::Key::B);
    h.run_steps(1);
    let (from, to) = (note_pos(&h, 41, 0.5), note_pos(&h, 41, 3.5));
    drag(&mut h, from, to);
    let drawn: Vec<_> = note_shapes(&h).into_iter().filter(|n| n.0 == 41).collect();
    assert_eq!(drawn, [0.0, 1.0, 2.0, 3.0].map(|t| (41, t, 1.0)));
    let lane = h.get_by_label("Velocity").rect();
    let x = |h: &Harness<'static, Nova>, t: f64| note_pos(h, 41, t).x;
    let (a, b) = (x(&h, -0.2), x(&h, 3.2));
    drag(&mut h, egui::pos2(a, lane.bottom() - 2.0), egui::pos2(b, lane.top() + 2.0));
    let m = h.state().project().tracks[1].clips[0].clip.midi().unwrap().clone();
    let v: Vec<u8> = m.notes.iter().filter(|n| n.key == 41).map(|n| n.velocity).collect();
    assert!(v.windows(2).all(|w| w[0] < w[1]) && v[0] < 30 && v[3] > 100, "{v:?}");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(1);
    assert_eq!(note_shapes(&h).len(), 6);
}

#[test]
fn stretch_handles_cross_and_quantize_repairs() {
    let mut h = note_harness();
    let before = note_shapes(&h);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(2);
    let y = h.state().notes.area.top() - 5.0;
    let x = |h: &Harness<'static, Nova>, t: f64| egui::pos2(note_pos(h, 40, t).x, y);
    let (from, to) = (x(&h, 16.0), x(&h, 8.0));
    drag(&mut h, from, to);
    let half: Vec<NoteShape> = before.iter().map(|n| (n.0, n.1 / 2.0, n.2 / 2.0)).collect();
    assert_eq!(note_shapes(&h), half);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::U);
    h.run_steps(2);
    assert!(note_shapes(&h).iter().all(|n| n.1.fract() == 0.0));
}

#[test]
fn several_clips_are_edited_together_unless_focused() {
    let mut h = note_harness();
    let ids: Vec<_> = h.state().project().tracks[1].clips.iter().map(|c| c.id).collect();
    h.state_mut().history.edit("setup", |p| {
        nova_core::edit::edit_midi(p, ids[1], |m| {
            m.put([nova_core::notes::Note::new(60, Ticks::ZERO, Ticks::beat(16), 100)])
        });
    });
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Clips(ids.clone());
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(1);
    assert_eq!(h.state().notes.picks.len(), 7);
    h.key_press(egui::Key::N);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(1);
    assert!(h.state().notes.picks.iter().all(|p| p.0 == ids[0]) && h.state().notes.picks.len() == 6);
    assert_named(&h);
}

/// A MIDI track with the probe instrument, armed; what is held is what sounds.
fn playable() -> Harness<'static, Nova> {
    use nova_core::arrangement::{DeviceKind, Probe};
    let mut h = note_harness();
    let t = h.state().project().tracks[1].id;
    h.state_mut().history.edit("setup", |p| {
        nova_core::edit::insert_device(p, t, 0, DeviceKind::Probe(Probe::Keys));
        nova_core::edit::track_mut(p, t).unwrap().mixer.arm = true;
    });
    h.run_steps(3);
    h
}

/// Notes the probe holds: its right channel, in hundredths.
fn sounding(h: &mut Harness<'static, Nova>) -> i32 {
    h.run_steps(2);
    let t = h.state().project().tracks[1].id;
    (h.state().mixer.meter(t).rms[1].max(0.0) * 100.0).ceil() as i32
}

fn key_event(key: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers }
}

#[test]
fn the_computer_keyboard_plays_the_armed_track() {
    let none = egui::Modifiers::NONE;
    let mut h = playable();
    h.event(key_event(egui::Key::A, true, none));
    assert_eq!(sounding(&mut h), 0);
    h.event(key_event(egui::Key::A, false, none));
    h.key_press(egui::Key::M);
    h.run_steps(1);
    assert!(h.state().live.keyboard);
    for k in [egui::Key::A, egui::Key::E, egui::Key::G] {
        h.event(key_event(k, true, none));
    }
    assert!(sounding(&mut h) > 0);
    // The metronome is on `O`, which plays here; with Shift it is a shortcut again.
    h.event(key_event(egui::Key::O, true, none));
    h.event(key_event(egui::Key::O, false, none));
    h.run_steps(1);
    assert!(!h.state().project().metronome.on);
    h.event(key_event(egui::Key::O, true, egui::Modifiers::SHIFT));
    h.run_steps(1);
    assert!(h.state().project().metronome.on);
    // Turned off with keys down: they end.
    h.key_press(egui::Key::M);
    // The level falls slowly.
    h.run_steps(200);
    assert!(!h.state().live.keyboard);
    let t = h.state().project().tracks[1].id;
    assert!(h.state().mixer.meter(t).rms[1] < 1e-3);
}

#[test]
fn preview_plays_the_keys_of_the_editor_while_the_button_is_down() {
    let mut h = playable();
    let t = h.state().project().tracks[1].id;
    h.state_mut().history.edit("setup", |p| nova_core::edit::track_mut(p, t).unwrap().mixer.arm = false);
    h.get_by_label("Preview").click();
    h.run_steps(2);
    assert!(h.state().notes.preview);
    let at = egui::pos2(h.state().notes.area.left() - 20.0, note_pos(&h, 40, 0.0).y);
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.event(egui::Event::PointerMoved(at));
    h.run_steps(1);
    h.event(button(true));
    assert!(sounding(&mut h) > 0);
    h.event(button(false));
    // The level falls slowly.
    h.run_steps(200);
    assert!(h.state().mixer.meter(t).rms[1] < 1e-3);
}

#[test]
fn a_track_listens_to_the_notes_a_plugin_makes() {
    use nova_core::arrangement::DeviceKind;
    use nova_core::edit::{add_track, insert_device};
    use nova_core::mixer::MidiSource;
    use nova_core::plugin::{Plugin, PluginFormat, PluginId};
    let mut h = midi_harness(1.0);
    let t = h.state().project().tracks[1].id;
    let mut from = [t; 2];
    h.state_mut().history.edit("setup", |p| {
        for (from, format) in from.iter_mut().zip([PluginFormat::Vst3, PluginFormat::Vst2]) {
            let id = PluginId { format, uid: "a".into(), name: format!("Arp {}", format.name()), vendor: "V".into() };
            *from = add_track(p, nova_core::arrangement::TrackKind::Midi, None);
            insert_device(p, *from, 0, DeviceKind::Plugin(Box::new(Plugin::new(id, true)))).unwrap();
        }
    });
    h.state_mut().mixer.open = true;
    h.run_steps(3);
    let name = |h: &Harness<'_, Nova>, id| h.state().project().track(id).unwrap().name.clone();
    let label = format!("Input of {}", name(&h, t));
    h.get_by_label(&label).click();
    h.run_steps(3);
    // A VST2 plug-in is not listened to: it is not offered.
    assert!(h.query_by_label(&format!("{} · Arp VST2", name(&h, from[1]))).is_none());
    h.snapshot("midi_from_plugin");
    let entry = format!("{} · Arp VST3", name(&h, from[0]));
    h.get_by_label(&entry).click();
    h.run_steps(3);
    assert_eq!(h.state().project().track(t).unwrap().midi.input, MidiSource::Plugin(from[0]));
    h.state_mut().history.undo();
    assert_ne!(h.state().project().track(t).unwrap().midi.input, MidiSource::Plugin(from[0]));
}

#[test]
fn midi_routing_and_settings() {
    use nova_core::mixer::{MidiSource, MidiTarget};
    let mut results = egui_kittest::SnapshotResults::new();
    let mut h = midi_harness(1.0);
    let t = h.state().project().tracks[1].id;
    h.state_mut().history.edit("setup", |p| {
        let m = &mut nova_core::edit::track_mut(p, t).unwrap().midi;
        (m.input, m.channel) = (MidiSource::Port("Stage keys".into()), Some(2));
        m.output = MidiTarget::Port { name: "Drum machine".into(), channel: 9 };
    });
    h.state_mut().mixer.open = true;
    h.run_steps(3);
    assert_named(&h);
    h.snapshot("midi_routing");
    results.extend_harness(&mut h);
    h.state_mut().mixer.open = false;
    h.state_mut().view.settings_open = true;
    h.state_mut().view.settings_tab = nova_ui::settings::Tab::Midi;
    h.run_steps(3);
    h.get_by_label("Track of Pads").click();
    h.run_steps(2);
    assert_eq!(h.state().live.inputs.get("Pads"), Some(&false));
    h.get_by_label("Remote of Pads").click();
    h.run_steps(2);
    assert!(h.state().remote.inputs.contains("Pads"));
    h.get_by_label("Sync of Drum machine").click();
    h.run_steps(2);
    h.get_by_label("MIDI Clock Type, Pattern of Drum machine").click();
    h.run_steps(2);
    assert!(h.state().sync.outputs["Drum machine"].pattern);
    assert_named(&h);
    h.snapshot("settings_midi");
    h.state_mut().view.settings_tab = nova_ui::settings::Tab::Record;
    // The folder shown must be the same everywhere.
    h.state_mut().view.file = Some("/music/Song/Song.nova".into());
    h.run_steps(3);
    h.snapshot("settings_record");
    results.extend_harness(&mut h);
}

/// Runs until the song is past `quarters`, on this pass of the loop.
fn play_until(h: &mut Harness<'static, Nova>, quarters: f64) {
    let at = |h: &Harness<'static, Nova>| h.state().status.position.as_quarters();
    for _ in 0..2_000 {
        if h.state().status.count_in.is_none() && at(h) >= quarters && at(h) < quarters + 0.5 {
            return;
        }
        h.run_steps(1);
    }
    panic!("the song never reached {quarters}");
}

fn press(h: &mut Harness<'static, Nova>, key: egui::Key, down: bool) {
    h.event(key_event(key, down, egui::Modifiers::NONE));
    h.run_steps(1);
}

/// Keys, starts and lengths in quarter notes, rounded to hundredths, of a clip of the MIDI
/// track.
fn recorded(h: &Harness<'static, Nova>, clip: usize) -> Vec<(u8, f64, f64)> {
    let c = &h.state().project().tracks[1].clips[clip];
    let r = |t: Ticks| (t.as_quarters() * 100.0).round() / 100.0;
    c.clip.midi().unwrap().notes.iter().map(|n| (n.key, r(n.start), r(n.len))).collect()
}

#[test]
fn a_take_in_a_loop_with_overdub_quantization_and_undo() {
    use egui::Key;
    use nova_core::project::{CountIn, RecordQuantization, TickRange};
    let mut results = egui_kittest::SnapshotResults::new();
    let mut h = playable();
    let q = Ticks::quarters;
    h.state_mut().history.edit("setup", |p| {
        (p.loop_on, p.loop_brace) = (true, TickRange { start: q(12), len: q(4) });
        p.metronome.count_in = CountIn::Bars(1);
        p.record_quantization = RecordQuantization::Straight(4);
        p.overdub = true;
    });
    h.state_mut().view.insert = q(12);
    h.state_mut().live.keyboard = true;
    h.key_press(Key::F9);
    h.run_steps(2);
    let st = h.state().status;
    assert!(st.recording && st.count_in.is_some());
    h.snapshot("count_in");
    results.extend_harness(&mut h);
    // C3 on the second beat, E3 held from the third, and on the next pass G3 on the first.
    play_until(&mut h, 13.05);
    press(&mut h, Key::A, true);
    play_until(&mut h, 13.6);
    press(&mut h, Key::A, false);
    play_until(&mut h, 14.05);
    press(&mut h, Key::D, true);
    play_until(&mut h, 14.8);
    h.snapshot("recording");
    results.extend_harness(&mut h);
    press(&mut h, Key::D, false);
    // Nothing is in the document until the end.
    assert!(!h.state().history.can_redo());
    assert!(recorded(&h, 1).is_empty());
    play_until(&mut h, 12.05);
    press(&mut h, Key::G, true);
    // The first pass is heard under the second.
    play_until(&mut h, 12.6);
    press(&mut h, Key::G, false);
    play_until(&mut h, 13.3);
    assert!(h.state().mixer.meter(h.state().project().tracks[1].id).rms[1] > 0.0);
    h.key_press(Key::Space);
    h.run_steps(4);
    assert!(!h.state().status.recording && !h.state().status.playing);
    let notes = recorded(&h, 1);
    let places: Vec<_> = notes.iter().map(|n| (n.0, n.1)).collect();
    assert_eq!(places, [(67, 0.0), (60, 1.0), (64, 2.0)], "{notes:?}");
    assert_eq!(h.state().project().tracks[1].clips.len(), 2);
    // Undone alone, the quantization leaves the take.
    let label = |h: &Harness<'static, Nova>| h.state().history.undo_label();
    assert_eq!(label(&h), Some("Record Quantization"));
    h.state_mut().history.undo();
    let notes = recorded(&h, 1);
    assert_eq!(notes.len(), 3);
    assert!(notes.iter().all(|n| n.1.fract() > 0.02), "{notes:?}");
    assert_eq!(label(&h), Some("Record"));
    h.state_mut().history.undo();
    assert!(recorded(&h, 1).is_empty());
}

#[test]
fn recording_waits_for_play_and_can_stop_while_the_song_goes_on() {
    use egui::Key;
    let mut h = playable();
    h.state_mut().view.insert = Ticks::quarters(4);
    h.state_mut().live.keyboard = true;
    h.key_press_modifiers(egui::Modifiers::SHIFT, Key::F9);
    h.run_steps(3);
    assert!(h.state().status.recording && !h.state().status.playing);
    h.key_press(Key::Space);
    play_until(&mut h, 5.0);
    press(&mut h, Key::A, true);
    play_until(&mut h, 6.0);
    h.key_press(Key::F9);
    h.run_steps(3);
    assert!(h.state().status.playing && !h.state().status.recording);
    // The take cuts the clip it lands on, and a held note ends with it.
    let clips = &h.state().project().tracks[1].clips;
    let new = clips.iter().find(|c| c.start == Ticks::quarters(4)).unwrap();
    let note = new.clip.midi().unwrap().notes[0];
    assert_eq!((clips.len(), note.key, note.end()), (4, 60, new.len));
}

#[test]
fn step_recording_adds_lengthens_and_deletes_held_notes() {
    use egui::Key;
    let mut h = playable();
    let n = h.state_mut();
    (n.live.keyboard, n.notes.preview) = (true, true);
    let c = n.project().tracks[1].clips[0].id;
    n.history.edit("setup", |p| {
        nova_core::edit::edit_midi(p, c, |m| *m = nova_core::notes::Midi { notes: Default::default(), ..m.clone() });
    });
    h.run_steps(2);
    let step = h.state().notes.step(&h.state().project().meter).as_quarters();
    press(&mut h, Key::A, true);
    press(&mut h, Key::ArrowRight, true);
    press(&mut h, Key::D, true);
    press(&mut h, Key::ArrowRight, true);
    let r = |v: f64| (v * 100.0).round() / 100.0;
    assert_eq!(recorded(&h, 0), [(60, 0.0, r(2.0 * step)), (64, r(step), r(step))]);
    assert_eq!(h.state().notes.cursor.as_quarters(), 2.0 * step);
    press(&mut h, Key::A, false);
    press(&mut h, Key::ArrowLeft, true);
    assert_eq!(recorded(&h, 0), [(60, 0.0, r(2.0 * step))]);
    assert_eq!(h.state().notes.cursor.as_quarters(), step);
    // Nothing held: the arrow moves.
    press(&mut h, Key::D, false);
    press(&mut h, Key::ArrowRight, true);
    assert_eq!(recorded(&h, 0).len(), 1);
}

#[test]
fn capture_midi_finds_the_tempo_of_an_empty_song() {
    use egui::Key;
    use nova_core::arrangement::{DeviceKind, Probe, TrackKind};
    let mut h = harness(1.0, |n| {
        n.history.edit("setup", |p| {
            let t = nova_core::edit::add_track(p, TrackKind::Midi, None);
            nova_core::edit::insert_device(p, t, 0, DeviceKind::Probe(Probe::Keys));
            nova_core::edit::track_mut(p, t).unwrap().mixer.arm = true;
        });
        n.live.keyboard = true;
    });
    h.run_steps(3);
    let capture = |h: &mut Harness<'static, Nova>| {
        h.key_press_modifiers(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::C);
        h.run_steps(3);
    };
    capture(&mut h);
    assert!(h.state().project().tracks[0].clips.is_empty());
    // One bar of quarter notes at 100 BPM, ended on the first beat of the next.
    let start = h.state().status.clock;
    for beat in 0..5 {
        while h.state().status.clock < start + beat * 28_800 {
            h.run_steps(1);
        }
        press(&mut h, Key::A, true);
        h.run_steps(5);
        press(&mut h, Key::A, false);
    }
    capture(&mut h);
    let p = h.state().project();
    let clip = &p.tracks[0].clips[0];
    assert!((p.tempo.bpm - 100.0).abs() < 1.5, "{}", p.tempo.bpm);
    assert_eq!((clip.start, clip.len), (Ticks::ZERO, Ticks::quarters(4)));
    let starts: Vec<f64> = clip.clip.midi().unwrap().notes.iter().map(|n| n.start.as_quarters()).collect();
    assert!(starts.iter().enumerate().all(|(i, s)| (s - i as f64).abs() < 0.08), "{starts:?}");
    assert!(h.state().status.playing);
    // While it plays, more notes go into the same clip, and the tempo stays.
    let bpm = p.tempo.bpm;
    press(&mut h, Key::H, true);
    h.run_steps(3);
    press(&mut h, Key::H, false);
    capture(&mut h);
    let p = h.state().project();
    let keys: Vec<u8> = p.tracks[0].clips[0].clip.midi().unwrap().notes.iter().map(|n| n.key).collect();
    assert_eq!((p.tracks[0].clips.len(), p.tempo.bpm), (1, bpm));
    assert_eq!(keys.iter().filter(|k| **k == 69).count(), 1, "{keys:?}");
}

#[test]
fn a_midi_clip_goes_to_a_file_and_back() {
    let mut h = playable();
    let dir = std::env::temp_dir().join(format!("nova-midi-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Bass.MID");
    let n = h.state_mut();
    n.history.edit("setup", |p| p.tempo.bpm = 97.0);
    let clip = n.project().tracks[1].clips[0].clone();
    nova_ui::files::export_midi(n, clip.id, &path);
    n.history.edit("setup", |p| p.tempo.bpm = 120.0);
    let tracks = n.project().tracks.len();
    // On an audio track: a MIDI track is added.
    nova_ui::files::import_midi(n, &path, Some(0), Ticks::quarters(4), || false).unwrap();
    assert_eq!((n.project().tracks.len(), n.project().tempo.bpm), (tracks + 1, 120.0));
    let id = nova_ui::files::midi_clip(n).unwrap();
    let (_, new) = nova_core::edit::find(n.project(), id).unwrap();
    assert_eq!((new.start, new.clip.name.as_str()), (Ticks::quarters(4), "Bass line"));
    let mut played = nova_core::notes::Midi::new(clip.len);
    played.write(Ticks::ZERO, clip.clip.midi().unwrap(), clip.len);
    let of = |m: &nova_core::notes::Midi| {
        m.notes.iter().filter(|n| n.on).map(|n| (n.key, n.start, n.len, n.velocity)).collect::<Vec<_>>()
    };
    assert_eq!(of(&played), of(new.clip.midi().unwrap()));
    n.history.undo();
    assert_eq!(n.project().tracks.len(), tracks);
    // The tempo is only asked for when it would change, and it is undone with the rest.
    nova_ui::files::import_midi(n, &path, None, Ticks::ZERO, || true).unwrap();
    assert_eq!(n.project().tempo.bpm, 97.0);
    nova_ui::files::import_midi(n, &path, None, Ticks::ZERO, || panic!("nothing to ask")).unwrap();
    std::fs::write(&path, b"not music").unwrap();
    assert!(nova_ui::files::import_midi(n, &path, None, Ticks::ZERO, || true).is_err());
    h.run_steps(3);
    std::fs::remove_dir_all(&dir).unwrap();
}

// Automation.

use nova_core::automation::{self, Envelope, ParamId, Point};

/// The arrangement in Automation Mode: a volume envelope on the first track.
fn automation_harness(scale: f32) -> Harness<'static, Nova> {
    let mut h = arrangement_harness(scale);
    h.set_size(egui::vec2(1280.0, 560.0));
    let n = h.state_mut();
    n.automation.on = true;
    n.arrange.selection = nova_ui::arrange::Selection::None;
    let tracks: Vec<_> = n.project().tracks.iter().map(|t| t.id).collect();
    let q = Ticks::quarters;
    n.history.edit("setup", |p| {
        let mut bent = Point::new(q(4), 0.2);
        bent.curve = 4.0;
        let points = vec![Point::new(q(0), 0.7), Point::new(q(2), 0.7), bent, Point::new(q(8), 0.9)];
        automation::set_envelope(p, tracks[0], ParamId::Volume, Envelope::new(points, false));
    });
    for t in tracks {
        n.arrange.heights.insert(t, 120.0);
    }
    h.run_steps(3);
    h
}

fn points(h: &Harness<'static, Nova>, id: ParamId) -> Vec<(f64, f64)> {
    let t = &h.state().project().tracks[0];
    t.automation.get(&id).map_or(vec![], |e| e.points.iter().map(|p| (p.at.as_quarters(), p.value)).collect())
}

/// On screen: a time and a value on the envelope at a row.
fn on_lane(h: &Harness<'static, Nova>, row: usize, quarters: f64, value: f64) -> egui::Pos2 {
    let n = h.state();
    let r = n.automation.rows[row];
    let x = r.rect.left() + ((quarters - n.arrange.scroll) * n.arrange.px_per_quarter as f64) as f32;
    egui::pos2(x, r.y(value))
}

fn click(h: &mut Harness<'static, Nova>, at: egui::Pos2) {
    // Far enough in time from the last one not to be a double-click.
    h.run_steps(30);
    h.drag_at(at);
    h.run_steps(1);
    h.drop_at(at);
    h.run_steps(2);
}

#[test]
fn automation_mode() {
    let mut results = egui_kittest::SnapshotResults::new();
    for scale in [1.0, 2.0] {
        let mut h = automation_harness(scale);
        let n = h.state_mut();
        let t = n.project().tracks[0].id;
        n.automation.add_lane(t, ParamId::Pan);
        n.automation.set_main(nova_core::project::MAIN, Some(ParamId::Tempo));
        n.arrange.heights.insert(nova_core::project::MAIN, 96.0);
        let range = nova_core::project::TickRange { start: Ticks::quarters(3), len: Ticks::quarters(4) };
        n.arrange.selection = nova_ui::arrange::Selection::Range { range, tracks: vec![t] };
        h.run_steps(2);
        let over = on_lane(&h, 0, 5.0, 0.5);
        h.hover_at(over);
        h.run_steps(2);
        assert_named(&h);
        h.snapshot(format!("automation_x{scale}"));
        results.extend_harness(&mut h);
    }
}

#[test]
fn points_are_added_moved_bent_and_deleted_with_the_mouse() {
    let mut h = automation_harness(1.0);
    let volume = ParamId::Volume;
    // On the line: a point where it passes.
    let at = on_lane(&h, 0, 1.0, 0.7);
    click(&mut h, at);
    assert_eq!(points(&h, volume)[1], (1.0, 0.7));
    // A point again: it goes.
    click(&mut h, at);
    assert_eq!(points(&h, volume).len(), 4);
    // Dragged, on the grid.
    let (a, b) = (on_lane(&h, 0, 2.0, 0.7), on_lane(&h, 0, 3.02, 0.4));
    drag(&mut h, a, b);
    let p = points(&h, volume)[1];
    assert!(p.0 == 3.0 && (p.1 - 0.4).abs() < 0.02, "{p:?}");
    // A segment goes up with both its ends.
    let (a, b) = (on_lane(&h, 0, 10.0, 0.9), on_lane(&h, 0, 10.0, 0.6));
    drag(&mut h, a, b);
    let last = points(&h, volume)[3];
    assert!(last.0 == 8.0 && (last.1 - 0.6).abs() < 0.02, "{last:?}");
    // Every one of them can be undone.
    for _ in 0..4 {
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        h.run_steps(1);
    }
    assert_eq!(points(&h, volume), [(0.0, 0.7), (2.0, 0.7), (4.0, 0.2), (8.0, 0.9)]);
    // Off the line, twice.
    let at = on_lane(&h, 0, 10.0, 0.3);
    double_click(&mut h, at);
    let p = points(&h, volume)[4];
    assert!(p.0 == 10.0 && (p.1 - 0.3).abs() < 0.02, "{p:?}");
}

#[test]
fn a_time_selection_moves_and_stretches_a_part_of_an_envelope() {
    let mut h = automation_harness(1.0);
    let t = h.state().project().tracks[0].id;
    let q = Ticks::quarters;
    let select = |h: &mut Harness<'static, Nova>, a, b| {
        let range = nova_core::project::TickRange::new(q(a), q(b));
        h.state_mut().arrange.selection = nova_ui::arrange::Selection::Range { range, tracks: vec![t] };
        h.run_steps(1);
    };
    let value = |h: &Harness<'static, Nova>, at: f64| {
        h.state().project().tracks[0].automation[&ParamId::Volume].value_at(Ticks::from_quarters(at))
    };
    select(&mut h, 9, 11);
    let (a, b) = (on_lane(&h, 0, 10.0, 0.9), on_lane(&h, 0, 10.0, 0.5));
    drag(&mut h, a, b);
    let v = [8.9, 9.1, 10.9, 11.1].map(|t| (value(&h, t) * 10.0).round() / 10.0);
    assert_eq!(v, [0.9, 0.5, 0.5, 0.9]);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    // The handle on the right: half as long.
    select(&mut h, 0, 4);
    let (a, b) = (on_lane(&h, 0, 4.0, 0.5), on_lane(&h, 0, 2.0, 0.5));
    drag(&mut h, a, b);
    let p = points(&h, ParamId::Volume);
    assert!(p.iter().any(|p| p.0 == 1.0 && p.1 == 0.7), "{p:?}");
    assert_eq!(h.state().arrange.selection.span(h.state().project()).unwrap().0.len, q(2));
}

#[test]
fn drawing_makes_steps_and_commands_act_on_lanes() {
    use nova_ui::arrange::Selection;
    let mut h = automation_harness(1.0);
    let t = h.state().project().tracks[0].id;
    let n = h.state_mut();
    n.automation.add_lane(t, ParamId::Pan);
    n.arrange.grid = nova_ui::grid::Grid { adaptive: false, level: 5, ..Default::default() };
    h.run_steps(2);
    let of = h.state().automation.rows[1].of;
    assert!(matches!(of, nova_ui::automation_lane::Of::Track(_, ParamId::Pan)));
    h.key_press(egui::Key::B);
    h.run_steps(2);
    let (a, b) = (on_lane(&h, 1, 1.5, 0.9), on_lane(&h, 1, 2.5, 0.9));
    drag(&mut h, a, b);
    let pan = |h: &Harness<'static, Nova>, at: f64| {
        let e = &h.state().project().tracks[0].automation[&ParamId::Pan];
        (e.value_at(Ticks::from_quarters(at)) * 10.0).round() / 10.0
    };
    assert_eq!([0.5, 1.5, 2.5, 3.5].map(|t| pan(&h, t)), [0.5, 0.9, 0.9, 0.5]);
    h.key_press(egui::Key::B);
    h.run_steps(2);
    assert!(!h.state().notes.draw);
    // Selected in the lane, copied and pasted; clips are left alone.
    let clips = h.state().project().tracks[0].clips.clone();
    let (a, b) = (on_lane(&h, 1, 0.98, 0.1), on_lane(&h, 1, 3.02, 0.1));
    drag(&mut h, a, b);
    let Selection::Envelope { range, lanes } = h.state().arrange.selection.clone() else { panic!() };
    assert_eq!((range.start, range.len, lanes), (Ticks::quarters(1), Ticks::quarters(2), vec![(t, ParamId::Pan)]));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::D);
    h.run_steps(2);
    assert_eq!([2.5, 3.5, 4.5, 5.5].map(|t| pan(&h, t)), [0.9, 0.9, 0.9, 0.5]);
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert_eq!([2.5, 3.5, 4.5, 5.5].map(|t| pan(&h, t)), [0.9, 0.8, 0.6, 0.5]);
    assert_eq!(h.state().project().tracks[0].clips, clips);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Backspace);
    h.run_steps(2);
    assert!(points(&h, ParamId::Pan).is_empty() && !points(&h, ParamId::Volume).is_empty());
}

#[test]
fn a_moved_control_leaves_its_automation_until_it_is_enabled_again() {
    let mut h = automation_harness(1.0);
    let id = h.state().project().tracks[0].id;
    let before = h.state().project().clone();
    let name = nova_ui::strings::of(nova_ui::strings::VOLUME, &h.state().project().tracks[0].name);
    let field = h.get_by_label(&name).rect().center();
    drag(&mut h, field, field - egui::vec2(0.0, 24.0));
    assert!(automation::is_suspended(h.state().project(), id, ParamId::Volume));
    assert_eq!(points(&h, ParamId::Volume).len(), 4);
    let r = h.get_by_label("Re-Enable Automation").rect().center();
    click(&mut h, r);
    assert!(!automation::any_suspended(h.state().project()));
    assert_eq!(h.state().project().tracks[0].automation, before.tracks[0].automation);
}

#[test]
fn moves_are_recorded_and_the_old_automation_comes_back() {
    let mut h = automation_harness(1.0);
    let n = h.state_mut();
    n.automation.arm = true;
    n.view.insert = Ticks::quarters(9);
    let name = nova_ui::strings::of(nova_ui::strings::VOLUME, &n.project().tracks[0].name.clone());
    let doc = n.project().tracks[0].mixer.volume_db;
    h.run_steps(1);
    h.key_press(egui::Key::F9);
    h.run_steps(10);
    assert!(h.state().status.recording && h.state().status.playing);
    let from = h.state().status.position;
    let field = h.get_by_label(&name).rect().center();
    h.drag_at(field);
    for i in 1..=30 {
        h.hover_at(field + egui::vec2(0.0, 4.0 * i as f32));
        h.run_steps(1);
    }
    // Heard while it is held, before anything is written.
    assert_eq!(h.state().automation.held().len(), 1);
    assert_eq!(points(&h, ParamId::Volume).len(), 4);
    let to = h.state().status.position;
    h.drop_at(field + egui::vec2(0.0, 120.0));
    h.run_steps(5);
    h.key_press(egui::Key::Space);
    h.run_steps(5);
    let track = &h.state().project().tracks[0];
    let e = &track.automation[&ParamId::Volume];
    assert!(to > from && !automation::any_suspended(h.state().project()));
    assert_eq!(track.mixer.volume_db, doc);
    assert_eq!((e.value_at(from - Ticks(1)), e.value_at(to + Ticks::quarters(1))), (0.9, 0.9));
    assert!(e.value_at(to - Ticks(1_000)) < 0.8, "{:?}", e.points);
    assert!(e.points.len() < 20, "{:?}", e.points.len());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert_eq!(points(&h, ParamId::Volume).len(), 4);
}

#[test]
fn parameters_of_plugins_are_automated_from_their_menu_and_their_window() {
    let (mut h, hands) = device_harness(1.0);
    let (track, d) = (h.state().project().tracks[0].id, h.state().project().tracks[0].chain[0].id);
    let gain = ParamId::Device(d, 0);
    nova_ui::automation::show_automation(h.state_mut(), track, gain, false);
    h.state_mut().history.edit("setup", |p| {
        let line = vec![Point::new(Ticks::ZERO, 0.25), Point::new(Ticks::quarters(8), 0.75)];
        automation::set_envelope(p, track, gain, Envelope::new(line, false));
    });
    h.state_mut().view.insert = Ticks::quarters(4);
    h.run_steps(3);
    h.snapshot("automation_device_x1");
    // Moved in the panel: out of its automation, and the plug-in follows.
    let bar = h.get_by_role_and_label(Role::Slider, "Gain").rect().center();
    drag(&mut h, bar, bar - egui::vec2(24.0, 0.0));
    assert!(automation::is_suspended(h.state().project(), track, gain));
    let left = gain_of(&h);
    assert!((0.2..0.4).contains(&left), "{left}");
    nova_ui::automation::re_enable(h.state_mut(), None);
    h.run_steps(2);
    // In its own window, while recording: the move is written.
    h.state_mut().automation.arm = true;
    h.key_press(egui::Key::F9);
    h.run_steps(6);
    use nova_plugins::instance::Gesture;
    let send = |g| hands.borrow_mut().push(("Color Box".to_owned(), g));
    send(Gesture::Begin(0));
    send(Gesture::Value(0, 0.05));
    h.run_steps(8);
    let (at, now) = (h.state().status.position, gain_of(&h));
    assert!((now - 0.05).abs() < 1e-6, "{now}");
    send(Gesture::End(0));
    h.run_steps(3);
    h.key_press(egui::Key::Space);
    h.run_steps(3);
    let e = &h.state().project().tracks[0].automation[&gain];
    let back = e.value_at(at + Ticks::quarters(1));
    assert!((e.value_at(at - Ticks(1_000)) - 0.05).abs() < 0.01 && back > 0.4, "{:?}", e.points);
    // Values are typed the way they are written.
    let n = h.state();
    let read = |id, text| nova_ui::automation::parse(n, n.project(), id, text);
    let text = |id, v| nova_ui::automation::text(n, n.project(), id, v);
    assert_eq!(text(ParamId::Volume, read(ParamId::Volume, "-6 dB").unwrap()), "-6.0 dB");
    assert_eq!(text(ParamId::Pan, read(ParamId::Pan, "25L").unwrap()), "25L");
    assert_eq!(read(ParamId::TrackOn, "off"), Some(0.0));
    assert!((read(gain, "30").unwrap() - 0.3).abs() < 1e-3);
    assert_eq!(read(ParamId::Volume, "loud"), None);
}

#[test]
fn the_menu_of_an_envelope_types_values_and_inserts_shapes() {
    let mut h = automation_harness(1.0);
    let t = h.state().project().tracks[0].id;
    let range = nova_core::project::TickRange::new(Ticks::quarters(9), Ticks::quarters(11));
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Range { range, tracks: vec![t] };
    h.run_steps(2);
    let secondary = |h: &mut Harness<'static, Nova>, pos| {
        h.event(egui::Event::PointerMoved(pos));
        for pressed in [true, false] {
            let modifiers = egui::Modifiers::NONE;
            h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers });
            h.run_steps(1);
        }
        h.run_steps(2);
    };
    let at = on_lane(&h, 0, 10.0, 0.4);
    secondary(&mut h, at);
    h.snapshot("automation_menu_x1");
    h.get_by_label_contains("Insert Shape").click();
    h.run_steps(3);
    h.get_by_label("Triangle").click();
    h.run_steps(3);
    let e = h.state().project().tracks[0].automation[&ParamId::Volume].clone();
    assert_eq!([9.0, 10.0, 11.0, 12.0].map(|x| e.value_at(Ticks::from_quarters(x))), [0.0, 1.0, 0.9, 0.9]);
    // On a point: its value, typed.
    h.key_press(egui::Key::Escape);
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::None;
    h.run_steps(3);
    let at = on_lane(&h, 0, 2.0, 0.7);
    secondary(&mut h, at);
    let field = h.get_by_role_and_label(Role::TextInput, "Envelope value");
    field.focus();
    field.type_text("x");
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text("-12 dB".into()));
    h.run_steps(1);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let v = h.state().project().tracks[0].automation[&ParamId::Volume].points[1].value;
    let n = h.state();
    assert_eq!(nova_ui::automation::text(n, n.project(), ParamId::Volume, v), "-12.0 dB");
}

/// On screen: a time and a value on the envelope of the Clip View.
fn on_clip(h: &Harness<'static, Nova>, quarters: f64, value: f64) -> egui::Pos2 {
    use nova_ui::automation_lane::Of;
    let n = h.state();
    let r = *n.automation.rows.iter().rev().find(|r| matches!(r.of, Of::Clip(..))).unwrap();
    let Of::Clip(id, _) = r.of else { unreachable!() };
    let ax = nova_ui::clip_envelope::axis(n, r.rect, id);
    egui::pos2(ax.x_of(Ticks::from_quarters(quarters)), r.y(value))
}

#[test]
fn midi_clips_have_envelopes_for_controllers() {
    use nova_core::clip_envelope::ClipParam;
    let mut h = midi_harness(1.0);
    h.get_by_label("Show Envelopes").click();
    h.run_steps(3);
    let of = |h: &Harness<'static, Nova>, id: ClipParam| -> Vec<(f64, f64)> {
        let c = &h.state().project().tracks[1].clips[0].clip;
        let round = |v: f64| (v * 100.0).round() / 100.0;
        c.envelopes
            .get(id)
            .map_or(vec![], |e| e.envelope.points.iter().map(|p| (round(p.at.as_quarters()), round(p.value))).collect())
    };
    // Nothing yet: a dashed line at the centre of the bend.
    let at = on_clip(&h, 1.0, 0.9);
    // Long after the click on the tab, or this would be a triple click.
    h.run_steps(30);
    double_click(&mut h, at);
    h.ctx.options_mut(|o| o.input_options.max_double_click_delay = 0.3);
    h.run_steps(10);
    let bend = of(&h, ClipParam::Bend);
    assert_eq!((bend[0], bend[1].0), ((0.0, 0.5), 1.0), "{bend:?}");
    assert!((bend[1].1 - 0.9).abs() < 0.02);
    let (a, b) = (on_clip(&h, 1.0, bend[1].1), on_clip(&h, 2.0, 0.2));
    drag(&mut h, a, b);
    let bend = of(&h, ClipParam::Bend);
    assert!(bend[1].0 == 2.0 && (bend[1].1 - 0.2).abs() < 0.02, "{bend:?}");
    // The modulation wheel, chosen in the menu, drawn in steps.
    h.get_by_label("Control of the envelope").click();
    h.run_steps(3);
    h.get_by_label("1 Modulation").click();
    h.run_steps(3);
    h.state_mut().notes.draw = true;
    let (a, b) = (on_clip(&h, 0.1, 0.1), on_clip(&h, 1.9, 0.8));
    drag(&mut h, a, b);
    h.state_mut().notes.draw = false;
    h.run_steps(2);
    assert!(of(&h, ClipParam::Control(1)).len() > 6);
    // Unlinked, with a loop of half a bar: the brace on screen is the one of the envelope.
    h.get_by_label("Unlink envelope from clip").click();
    h.run_steps(3);
    let window = |h: &Harness<'static, Nova>| {
        let c = &h.state().project().tracks[1].clips[0].clip;
        (c.envelopes.get(ClipParam::Control(1)).unwrap().window, c.midi().unwrap().window)
    };
    let (own, clip) = window(&h);
    assert_eq!(own, Some(clip));
    let brace = |h: &Harness<'static, Nova>, q: i64| {
        let n = &h.state().notes;
        egui::pos2(n.x_of(Ticks::quarters(q)) - 1.0, n.area.top() - 3.0 * nova_ui::theme::GRID)
    };
    let (a, b) = (brace(&h, 4), brace(&h, 2));
    drag(&mut h, a, b);
    let (own, now) = window(&h);
    assert_eq!((own.unwrap().brace.len, now), (Ticks::quarters(2), clip));
    let at = on_clip(&h, 1.0, 0.5);
    h.hover_at(at);
    h.run_steps(2);
    h.snapshot("clip_envelopes_midi_x1");
    // Selected and cleared with the keyboard.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run_steps(2);
    h.key_press(egui::Key::Delete);
    h.run_steps(2);
    assert!(of(&h, ClipParam::Control(1)).is_empty() && !of(&h, ClipParam::Bend).is_empty());
    let notes = h.state().project().tracks[1].clips[0].clip.midi().unwrap().notes.len();
    assert_eq!(notes, 6);
}

#[test]
fn audio_clips_have_envelopes_over_their_wave() {
    use nova_core::clip_envelope::ClipParam;
    let mut h = arrangement_harness(1.0);
    let c = h.state().project().tracks[0].clips[0].id;
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Clips(vec![c]);
    h.state_mut().clip_view.open = true;
    h.set_size(egui::vec2(1280.0, 720.0));
    h.run_steps(3);
    h.get_by_label("Show Envelopes").click();
    h.run_steps(3);
    // The line at 100 % goes down, whole.
    let (a, b) = (on_clip(&h, 2.0, 1.0), on_clip(&h, 2.0, 0.6));
    drag(&mut h, a, b);
    let points = |h: &Harness<'static, Nova>| -> Vec<(f64, f64)> {
        let c = &h.state().project().tracks[0].clips[0].clip;
        let e = c.envelopes.get(ClipParam::Gain).map(|e| e.envelope.clone()).unwrap_or_default();
        e.points.iter().map(|p| (p.at.as_quarters(), p.value)).collect()
    };
    let p = points(&h);
    assert!(p.len() == 1 && (p[0].1 - 0.6).abs() < 0.02, "{p:?}");
    let at = on_clip(&h, 4.0, p[0].1);
    click(&mut h, at);
    let (a, b) = (on_clip(&h, 4.0, p[0].1), on_clip(&h, 6.0, 0.1));
    drag(&mut h, a, b);
    let p = points(&h);
    assert!(p.len() == 2 && p[1].0 == 6.0, "{p:?}");
    h.snapshot("clip_envelopes_audio_x1");
}

#[test]
fn audio_is_recorded_where_it_was_heard() {
    use egui::Key;
    use nova_core::arrangement::ClipContent;
    use nova_core::mixer::Input;
    let mut h = arrangement_harness(1.0);
    h.set_size(egui::vec2(1280.0, 720.0));
    let new = {
        let mut id = None;
        h.state_mut().history.edit("setup", |p| {
            let t = nova_core::edit::add_track(p, nova_core::arrangement::TrackKind::Audio, None);
            nova_core::edit::track_mut(p, t).unwrap().routing.input = Input::External { first: 0, stereo: true };
            id = Some(t);
        });
        id.unwrap()
    };
    h.state_mut().view.insert = Ticks::quarters(4);
    h.run_steps(3);
    let name = h.state().project().track(new).unwrap().name.clone();
    h.get_by_label(&format!("Arm of {name}")).click();
    h.run_steps(2);
    h.key_press(Key::F9);
    play_until(&mut h, 6.0);
    // Drawn as it is written; the document waits for the end.
    h.snapshot("recording_audio_x1");
    assert!(h.state().project().track(new).unwrap().clips.is_empty());
    play_until(&mut h, 7.0);
    h.key_press(Key::F9);
    h.run_steps(6);
    assert!(h.state().status.playing && !h.state().status.recording);
    h.key_press(Key::Space);
    h.run_steps(3);
    h.state_mut().media.wait();
    let n = h.state();
    let p = n.project();
    let clips = &p.track(new).unwrap().clips;
    assert_eq!((clips.len(), clips[0].start), (1, Ticks::quarters(4)));
    assert!(clips[0].len > Ticks::quarters(3) && clips[0].clip.warp.is_some());
    let ClipContent::Audio { asset, offset } = clips[0].clip.content else { panic!("an audio clip") };
    let a = &p.assets[&asset];
    assert!(a.path.contains(&name) && std::path::Path::new(&a.path).exists());
    // What the song played, on the same samples.
    let take = nova_io::decode::decode(std::path::Path::new(&a.path)).unwrap();
    let mut alone = p.clone();
    nova_core::edit::track_mut(&mut alone, new).unwrap().active = false;
    let (library, options) = (n.media.library(), n.render_options());
    let song = nova_engine::offline::render_with(&alone, library, options, 512, Ticks::quarters(4), 48_000);
    let worst = (4_800..48_000).map(|i| (take.channels[0][offset as usize + i] - song[2 * i].clamp(-1.0, 1.0)).abs());
    let worst = worst.fold(0.0, f32::max);
    assert!(worst < 1e-3, "{worst}");
}

/// Four passes of one bar over a loop, on a third track that hears the song.
fn four_takes() -> (Harness<'static, Nova>, nova_core::arrangement::TrackId) {
    use egui::Key;
    use nova_core::mixer::Input;
    let mut h = arrangement_harness(1.0);
    h.set_size(egui::vec2(1280.0, 720.0));
    let mut id = None;
    h.state_mut().history.edit("setup", |p| {
        let t = nova_core::edit::add_track(p, nova_core::arrangement::TrackKind::Audio, None);
        nova_core::edit::track_mut(p, t).unwrap().routing.input = Input::External { first: 0, stereo: true };
        nova_core::edit::track_mut(p, t).unwrap().mixer.arm = true;
        p.loop_on = true;
        p.loop_brace = nova_core::project::TickRange::new(Ticks::quarters(4), Ticks::quarters(8));
        id = Some(t);
    });
    let t = id.unwrap();
    h.state_mut().view.insert = Ticks::quarters(4);
    h.run_steps(3);
    h.key_press(Key::F9);
    let mut passes = 0;
    let mut last = 0.0;
    for _ in 0..4_000 {
        h.run_steps(1);
        let q = h.state().status.position.as_quarters();
        passes += i32::from(q < last && h.state().status.recording);
        last = q;
        if passes == 3 && q > 7.5 {
            break;
        }
    }
    assert_eq!(passes, 3);
    h.key_press(Key::F9);
    h.run_steps(6);
    h.key_press(Key::Space);
    h.run_steps(3);
    h.state_mut().media.wait();
    h.run_steps(3);
    (h, t)
}

fn chord(h: &mut Harness<'static, Nova>, m: egui::Modifiers, key: egui::Key) {
    h.key_press_modifiers(m, key);
    h.run_steps(3);
}

/// Name and beats of the clips of the main lane.
fn main_lane(h: &Harness<'static, Nova>, t: nova_core::arrangement::TrackId) -> Vec<(String, f64, f64)> {
    let clips = &h.state().project().track(t).unwrap().clips;
    let beat = |t: Ticks| (t.as_quarters() * 100.0).round() / 100.0;
    let name = |c: &nova_core::arrangement::Placement| c.clip.name.clone();
    clips.iter().map(|c| (name(c), beat(c.start), beat(c.end()))).collect()
}

#[test]
fn four_loop_passes_make_four_take_lanes_to_comp() {
    use egui::{Key, Modifiers};
    let (mut h, t) = four_takes();
    let track = |h: &Harness<'static, Nova>| h.state().project().track(t).unwrap().as_ref().clone();
    let takes = track(&h);
    assert_eq!(takes.lanes.len(), 4);
    assert!(takes.lanes.iter().all(|l| l.clips.len() == 1 && l.clips[0].start == Ticks::quarters(4)));
    assert!(takes.lanes[..3].iter().all(|l| l.clips[0].len == Ticks::quarters(4)));
    // One undo step for the whole take.
    let lanes: Vec<_> = takes.lanes.iter().map(|l| l.id).collect();

    // Shown by the shortcut, on the selected track.
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Tracks(vec![t]);
    chord(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::U);
    h.get_by_label("Audition Take Lane of Take 1");
    let y = |h: &Harness<'static, Nova>, k: usize| {
        h.get_by_label(&format!("Audition Take Lane of Take {}", k + 1)).rect().center().y
    };
    let x = |q: f32| q * 60.0;

    // A stretch of the second take, then Enter.
    let y1 = y(&h, 1) + 12.0;
    let drag = |h: &mut Harness<'static, Nova>, from: egui::Pos2, to: egui::Pos2| {
        h.event(egui::Event::PointerMoved(from));
        h.run_steps(2);
        h.drag_at(from);
        h.run_steps(2);
        h.event(egui::Event::PointerMoved(from + (to - from) / 2.0));
        h.run_steps(2);
        h.event(egui::Event::PointerMoved(to));
        h.run_steps(2);
        h.drop_at(to);
        h.run_steps(3);
    };
    drag(&mut h, egui::pos2(x(5.0), y1), egui::pos2(x(6.0), y1));
    chord(&mut h, Modifiers::NONE, Key::Enter);
    let from = |h: &Harness<'static, Nova>, q: f64| {
        let used = nova_core::comp::used(h.state().project(), t);
        let at = Ticks((q * nova_core::time::PPQ as f64) as i64);
        used.iter()
            .find(|u| u.range.start <= at && at < u.range.end())
            .map(|u| lanes.iter().position(|l| *l == u.lane).unwrap())
    };
    assert_eq!((from(&h, 4.5), from(&h, 5.5), from(&h, 6.5)), (Some(3), Some(1), Some(3)), "{:?}", main_lane(&h, t));

    // Painted from the first take, in Draw Mode.
    chord(&mut h, Modifiers::NONE, Key::B);
    let y0 = y(&h, 0) + 12.0;
    drag(&mut h, egui::pos2(x(6.0), y0), egui::pos2(x(7.0), y0));
    chord(&mut h, Modifiers::NONE, Key::B);
    assert_eq!((from(&h, 5.5), from(&h, 6.5)), (Some(1), Some(0)));

    // The split between the second and the first take, half a beat later.
    drag(&mut h, egui::pos2(x(6.0), y1), egui::pos2(x(6.5), y1));
    assert_eq!((from(&h, 6.25), from(&h, 6.75)), (Some(1), Some(0)));
    h.event(egui::Event::PointerMoved(egui::pos2(900.0, 30.0)));
    // The meters fall back first.
    h.run_steps(60);
    h.snapshot("take_lanes_x1");

    // The next take on the main lane.
    let range = nova_core::project::TickRange::new(Ticks::quarters(5), Ticks::quarters(6));
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Range { range, tracks: vec![t] };
    chord(&mut h, Modifiers::COMMAND, Key::ArrowDown);
    assert_eq!(from(&h, 5.5), Some(2));

    // Hearing a take, and its header's commands.
    h.get_by_label("Audition Take Lane of Take 1").click();
    h.run_steps(3);
    assert_eq!(track(&h).audition, Some(lanes[0]));
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Takes(vec![lanes[0]]);
    chord(&mut h, Modifiers::COMMAND, Key::D);
    assert_eq!(track(&h).lanes.len(), 5);
    chord(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(track(&h).lanes.len(), 4);
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Tracks(vec![t]);
    chord(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::T);
    assert_eq!(track(&h).lanes.last().unwrap().name, "Take 5");
    // Left goes back to the main lane and hides them.
    chord(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert!(h.query_by_label("Audition Take Lane of Take 1").is_none());
}

#[test]
fn the_song_is_exported() {
    let mut results = egui_kittest::SnapshotResults::new();
    let mut h = arrangement_harness(1.0);
    h.set_size(egui::vec2(1_900.0, 800.0));
    h.run_steps(2);
    click_on(&mut h, "File");
    results.add(h.try_snapshot("file_menu"));
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::None;
    h.state_mut().act(nova_ui::keymap::Action::Export, 0.0);
    h.run_steps(2);
    click_on(&mut h, "Render as Loop");
    assert_named(&h);
    results.add(h.try_snapshot("export"));
    let ask = h.state().export.ask.clone().unwrap();
    assert_eq!(ask.range.len, h.state().project().content_end());
    let dir = std::env::temp_dir().join(format!("nova-ui-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let n = h.state_mut();
    n.export.settings.as_loop = false;
    let source = nova_io::export::Source::Tracks(vec![n.project().tracks[0].id]);
    nova_ui::export::start(n, nova_ui::export::Ask { source, ..ask }, dir.join("Song.wav"));
    assert!(n.work.is_some());
    let start = std::time::Instant::now();
    while h.state().work.is_some() {
        assert!(start.elapsed().as_secs() < 60);
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.step();
    }
    h.run_steps(2);
    let done = h.state().export.done.clone().unwrap_or_else(|| panic!("{}", h.state().view.message));
    assert!(done[0].path.exists() && done[0].lufs.is_finite());
    results.add(h.try_snapshot("exported"));
    click_on(&mut h, "Close");
    assert!(h.state().export.done.is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Steps until nothing is being done apart.
fn finish(h: &mut Harness<'static, Nova>) {
    let start = std::time::Instant::now();
    let mut idle = 0;
    // What ends may start something else.
    while idle < 3 {
        assert!(start.elapsed().as_secs() < 60);
        h.step();
        let n = h.state();
        let busy = n.work.is_some() || n.missing.searching() || n.media.busy() > 0 || n.browser.busy();
        idle = if busy { 0 } else { idle + 1 };
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn a_project_has_its_folder_and_finds_its_files_again() {
    let mut results = egui_kittest::SnapshotResults::new();
    let dir = test_dir().join("folder");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = arrangement_harness(1.0);
    h.set_size(egui::vec2(1_600.0, 800.0));
    // Something made before the first save.
    let data = nova_engine::audio_data::AudioData { rate: 48_000, frames: 4_800, channels: vec![vec![0.5; 4_800]] };
    let n = h.state_mut();
    let name = format!("Made {}", std::process::id());
    let made = nova_ui::commands::write_processed(n, "Reverse", &name, &data).unwrap();
    let early = std::path::PathBuf::from(&made.path);
    let track = n.project().tracks[0].id;
    n.history.edit("Test", |p| {
        nova_core::edit::import_audio(p, track, made.clone(), Ticks::quarters(12), "made");
    });
    let file = nova_project::folder::place(&dir.join("Song.nova"));
    assert_eq!(file, dir.join("Song Project/Song.nova"));
    nova_ui::files::save_to(n, &file);
    let home = file.parent().unwrap().to_path_buf();
    let kept = home.join("Samples/Processed/Reverse").join(early.file_name().unwrap());
    assert!(kept.is_file() && !early.exists(), "{}", n.view.message);
    assert!(!n.is_dirty());
    // Undone and saved, then redone: its place is known in every state.
    n.history.undo();
    n.history.redo();
    assert_eq!(nova_project::folder::missing(n.project()), []);

    n.act(nova_ui::keymap::Action::CollectAll, 0.0);
    finish(&mut h);
    // The picture has no path of this machine.
    h.state_mut().view.message.clear();
    h.run_steps(2);
    assert_named(&h);
    results.add(h.try_snapshot("collect"));
    click_on(&mut h, "OK");
    finish(&mut h);
    assert_eq!(nova_project::folder::external(h.state().project(), &home), []);
    assert!(home.join("Backup").read_dir().unwrap().count() == 1);

    // Moved, it plays; another project open meanwhile leaves none of its sounds.
    let moved = dir.join("Elsewhere");
    std::fs::rename(&home, &moved).unwrap();
    let sounds = |h: &Harness<'static, Nova>| {
        let mut v: Vec<_> = h.state().media.library().files.iter().map(|(id, f)| (*id, f.frames)).collect();
        v.sort();
        v
    };
    let before = sounds(&h);
    nova_ui::files::start(h.state_mut());
    let track = nova_core::arrangement::TrackKind::Audio;
    h.state_mut().history.edit("Test", |p| {
        let t = nova_core::edit::add_track(p, track, None);
        let asset = nova_core::arrangement::Asset { path: kept_in(&moved, &kept, &home), ..made.clone() };
        nova_core::edit::import_audio(p, t, asset, Ticks::ZERO, "other");
    });
    h.run_steps(2);
    finish(&mut h);
    assert_eq!(sounds(&h).iter().map(|s| s.1).collect::<Vec<_>>(), [4_800]);
    nova_ui::files::open(h.state_mut(), &moved.join("Song.nova"));
    h.run_steps(2);
    finish(&mut h);
    assert_eq!(h.state().missing.lost, []);
    assert_eq!(sounds(&h), before);

    // Two are gone: one is still in the folder, the other is found where the user says.
    let imported = moved.join("Samples/Imported");
    let mut files: Vec<_> = imported.read_dir().unwrap().map(|f| f.unwrap().path()).collect();
    files.sort();
    std::fs::rename(&files[0], moved.join(files[0].file_name().unwrap())).unwrap();
    let away = dir.join("away");
    std::fs::create_dir_all(&away).unwrap();
    std::fs::rename(&files[1], away.join(files[1].file_name().unwrap())).unwrap();
    nova_ui::files::open(h.state_mut(), &moved.join("Song.nova"));
    assert_eq!(h.state().missing.lost.len(), 2);
    h.run_steps(2);
    finish(&mut h);
    assert_eq!(h.state().missing.lost.len(), 1);
    // The picture has no path of this machine, nor a window as wide as one.
    let id = h.state().missing.lost[0];
    let real = h.state().project().assets[&id].path.clone();
    let shown = |h: &mut Harness<'static, Nova>, path: &str| {
        h.state_mut().history.amend(|p| p.assets.get_mut(&id).unwrap().path = path.to_owned());
        h.run_steps(2);
    };
    shown(&mut h, "/music/Song Project/Samples/Imported/drums.wav");
    click_on(&mut h, "1 media file is missing");
    assert_named(&h);
    results.add(h.try_snapshot("missing_files"));
    shown(&mut h, &real);
    nova_ui::missing::search(h.state_mut(), vec![away]);
    finish(&mut h);
    assert_eq!(h.state().missing.lost, []);
    assert_eq!(sounds(&h), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The same file once its folder is moved.
fn kept_in(moved: &std::path::Path, file: &std::path::Path, home: &std::path::Path) -> String {
    moved.join(file.strip_prefix(home).unwrap()).to_string_lossy().into_owned()
}

#[test]
fn a_template_starts_new_projects() {
    let dir = test_dir().join("library");
    let mut h = arrangement_harness(1.0);
    let n = h.state_mut();
    n.places.library = Some(dir.clone());
    let tracks = n.project().tracks.len();
    nova_ui::places::save_template(n, Some("Two: tracks"));
    nova_ui::files::start(n);
    assert_eq!(n.project().tracks.len(), 0);
    let all = n.places.all_templates();
    assert_eq!(all[0].0, "Two_ tracks");
    nova_ui::files::new_from(n, &all[0].1);
    assert_eq!((n.project().tracks.len(), &n.view.file, n.is_dirty()), (tracks, &None, false));
    nova_ui::places::save_template(n, None);
    nova_ui::files::start(n);
    assert_eq!(n.project().tracks.len(), tracks);
    assert_eq!(n.places.all_templates().len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tracks_freeze_and_bounce() {
    use nova_core::arrangement::TrackKind;
    use nova_core::edit;
    use nova_core::native::{Model, Native};
    use nova_core::project::TickRange;
    use nova_ui::arrange::Selection;
    let mut results = egui_kittest::SnapshotResults::new();
    let dir = test_dir().join("frozen");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (mut h, _) = instrument_harness(Model::Synth);
    let n = h.state_mut();
    n.view.file = Some(dir.join("song.nova"));
    n.clip_view.open = false;
    n.device_view.open = true;
    let (t, audio) = (n.project().tracks[0].id, n.project().tracks[1].id);
    let window = |start: i64, len: i64| TickRange { start: Ticks::quarters(start), len: Ticks::quarters(len) };
    n.history.edit("setup", |p| {
        let r = nova_core::arrangement::DeviceKind::Native(Box::new(Native::new(Model::Reverb)));
        edit::insert_device(p, t, 1, r).unwrap();
        edit::clear(p, t, window(0, 100));
        for at in [0, 6] {
            let mut m = nova_core::notes::Midi::new(Ticks::quarters(2));
            m.put([nova_core::notes::Note::new(60, Ticks::ZERO, Ticks::quarters(2), 100)]);
            edit::place_midi(p, t, window(at, 2), m, "Chords".to_owned());
        }
    });
    n.arrange.selection = Selection::Tracks(vec![t]);
    n.view.focus = nova_ui::keymap::Context::Arrangement;
    h.run_steps(3);
    let before = h.state().project().tracks.clone();
    let press = |h: &mut Harness<'static, Nova>, m: egui::Modifiers, k: egui::Key| {
        h.key_press_modifiers(m, k);
        h.step();
        finish(h);
    };
    use egui::{Key, Modifiers};
    let all = Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT;
    press(&mut h, all, Key::F);
    let p = h.state().project().clone();
    assert!(p.tracks[0].frozen.is_some(), "{}", h.state().view.message);
    // Each clip has its tail.
    assert_eq!(p.tracks[0].clips.len(), 4);
    assert_eq!(std::fs::read_dir(dir.join("Samples/Processed/Freeze")).unwrap().count(), 1);
    h.run_steps(3);
    results.add(h.try_snapshot("frozen"));
    assert_named(&h);
    // Its devices and notes do not change.
    let device = p.tracks[0].chain[0].id;
    h.state_mut().history.edit("no", |p| edit::delete_devices(p, &[device]));
    assert_eq!(h.state().project().tracks[0].chain.len(), 2);
    press(&mut h, all, Key::F);
    assert_eq!(h.state().project().tracks, before);

    // One clip on a new track; it is silent where it was.
    let clip = h.state().project().tracks[0].clips[1].id;
    h.state_mut().arrange.selection = Selection::Clips(vec![clip]);
    press(&mut h, Modifiers::COMMAND, Key::B);
    let p = h.state().project().clone();
    assert_eq!(p.tracks.len(), before.len() + 1);
    assert!(!edit::find(&p, clip).unwrap().1.clip.active);
    assert_eq!(p.tracks[1].name, format!("{} (Bounce)", p.tracks[0].name));
    assert_eq!(p.tracks[1].clips.len(), 1);
    assert_eq!(p.tracks[1].clips[0].start, Ticks::quarters(6));
    // Two beats of the time.
    h.state_mut().arrange.selection = Selection::Range { range: window(1, 2), tracks: vec![t] };
    press(&mut h, Modifiers::COMMAND, Key::B);
    let p = h.state().project().clone();
    assert_eq!(p.tracks[0].clips.iter().map(|c| c.clip.active).collect::<Vec<_>>(), [true, false, false]);
    assert_eq!((p.tracks[1].clips[0].start, p.tracks[1].clips[0].len), (Ticks::quarters(1), Ticks::quarters(2)));
    // The note that began before is heard.
    let asset = p.tracks[1].clips[0].clip.audio().unwrap().0;
    let first = &h.state().media.library().files[&asset].channels[0][..4_800];
    assert!(first.iter().any(|v| v.abs() > 0.01));

    // What was copied, as sound on the audio track.
    h.state_mut().arrange.selection = Selection::Range { range: window(0, 1), tracks: vec![t] };
    h.key_press_modifiers(Modifiers::COMMAND, Key::C);
    h.step();
    h.state_mut().arrange.selection = Selection::Range { range: window(20, 0), tracks: vec![audio] };
    h.state_mut().view.insert = Ticks::quarters(20);
    press(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::V);
    let there = h.state().project().track(audio).unwrap().clips.last().unwrap().clone();
    assert_eq!((there.start, there.clip.name.as_str()), (Ticks::quarters(20), "Chords (Bounce)"));
    assert!(there.clip.audio().is_some() && there.len > Ticks::quarters(1));

    // The whole track becomes audio, from its menu.
    h.state_mut().arrange.selection = Selection::Tracks(vec![t]);
    nova_ui::commands::run(h.state_mut(), nova_ui::keymap::Action::BounceInPlace);
    finish(&mut h);
    let p = h.state().project().clone();
    let flat = p.track(t).unwrap();
    assert!(flat.kind == TrackKind::Audio && flat.chain.is_empty() && flat.frozen.is_none());
    // Out of sight: it blinks.
    h.state_mut().view.insert = Ticks::quarters(400);
    h.run_steps(3);
    results.add(h.try_snapshot("bounced"));
    h.state_mut().history.undo();
    assert_eq!(h.state().project().track(t).unwrap().kind, TrackKind::Midi);
}

/// The browser on a User Library of its own, with sounds, a preset, a clip and a project.
fn browser_harness(name: &str) -> (Harness<'static, Nova>, std::path::PathBuf) {
    use nova_core::native::Model;
    let dir = test_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    let lib = dir.join("User Library");
    let files = test_files();
    for (k, f) in ["Drums/Kick 01.wav", "Drums/Snare Dirty.wav", "Bass Loop.wav", "Vocal Hit.wav"].iter().enumerate() {
        let to = lib.join("Samples").join(f);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(&files[k % 2], to).unwrap();
    }
    let mut h = native_harness(1.0, &[Model::Delay]);
    h.set_size(egui::vec2(1440.0, 760.0));
    let n = h.state_mut();
    n.browser = nova_ui::browser::Browser::in_memory();
    n.browser.open = true;
    n.browser.prefs.preview = false;
    n.places.library = Some(lib.clone());
    // Out of the way: it blinks.
    n.view.insert = Ticks::quarters(4_000);
    nova_project::save(n.project(), &lib.join("Other Song.nova")).unwrap();
    finish(&mut h);
    (h, lib)
}

fn row_names(h: &Harness<'static, Nova>) -> Vec<String> {
    h.state().browser.rows.iter().map(|r| r.node.name()).collect()
}

fn double_row(h: &mut Harness<'static, Nova>, name: &str) {
    let at = h.get_by_role_and_label(Role::TreeItem, name).rect().center();
    double_click(h, at);
}

fn row_center(h: &Harness<'static, Nova>, name: &str) -> egui::Pos2 {
    h.get_by_role_and_label(Role::TreeItem, name).rect().center()
}

#[test]
fn the_browser_finds_and_loads() {
    use nova_core::arrangement::TrackKind;
    use nova_core::native::Model;
    let mut results = egui_kittest::SnapshotResults::new();
    let (mut h, lib) = browser_harness("browser");
    click_on(&mut h, "Browse User Library");
    assert_eq!(row_names(&h), ["Samples", "Other Song"]);
    // Unfolded with the keyboard.
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(1);
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(2);
    assert_eq!(row_names(&h), ["Samples", "Drums", "Bass Loop", "Vocal Hit", "Other Song"]);
    double_row(&mut h, "Drums");
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(2);
    let song = h.get_by_role_and_label(Role::TreeItem, "Other Song").rect();
    h.hover_at(song.left_center() + egui::vec2(6.0, 0.0));
    h.drag_at(song.left_center() + egui::vec2(6.0, 0.0));
    h.drop_at(song.left_center() + egui::vec2(6.0, 0.0));
    finish(&mut h);
    assert_eq!(h.state().browser.rows.len(), 9, "{:?}", row_names(&h));
    for pressed in [true, false] {
        h.event(key_event(egui::Key::Num3, pressed, egui::Modifiers::NONE));
    }
    finish(&mut h);
    let kick = |h: &Harness<'static, Nova>| h.state().browser.picked()[0].item().unwrap().colors;
    assert_eq!(kick(&h), 1 << 2);
    assert_named(&h);
    results.add(h.try_snapshot("browser_folders"));

    // Looked for from anywhere, with a tag.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    h.run_steps(2);
    h.event(egui::Event::Text("dr".into()));
    h.run_steps(2);
    assert_eq!(row_names(&h), ["Drum Rack", "Kick 01", "Snare Dirty"]);
    click_on(&mut h, "Filters");
    click_on(&mut h, "Filter Kick");
    assert_eq!(row_names(&h), ["Kick 01"]);
    click_on(&mut h, "Filter Snare");
    assert_eq!(row_names(&h), ["Kick 01", "Snare Dirty"]);
    results.add(h.try_snapshot("browser_search"));
    click_on(&mut h, "Previous Search");
    assert_eq!(row_names(&h), ["Kick 01"]);
    click_on(&mut h, "Next Search");
    assert_eq!(row_names(&h).len(), 2);

    // A sound on the lanes: a clip where it is dropped. Below the tracks: on a new one.
    let tracks = h.state().project().tracks.len();
    let clips = |h: &Harness<'static, Nova>| h.state().project().tracks.iter().map(|t| t.clips.len()).sum::<usize>();
    let before = clips(&h);
    let lanes = h.state().arrange.lanes();
    let from = row_center(&h, "Kick 01");
    drag_from(&mut h, from, lanes.left_top() + egui::vec2(700.0, 30.0));
    assert_eq!((clips(&h), h.state().project().tracks.len()), (before + 1, tracks));
    drag_from(&mut h, from, lanes.left_bottom() + egui::vec2(100.0, -20.0));
    assert_eq!((clips(&h), h.state().project().tracks.len()), (before + 2, tracks + 1));
    finish(&mut h);

    // Instruments make a track of their own when they have to; a sound goes in the sampler.
    click_on(&mut h, "Browse Instruments");
    double_row(&mut h, "Synth");
    let t = h.state().project().tracks.last().unwrap().clone();
    assert_eq!((t.kind, t.chain[0].native().unwrap().model), (TrackKind::Midi, Model::Synth));
    h.state_mut().history.undo();
    assert_eq!(h.state().project().tracks.len(), tracks + 1, "one step");
    h.state_mut().history.redo();
    double_row(&mut h, "Sampler");
    click_on(&mut h, "Browse Samples");
    double_row(&mut h, "Bass Loop");
    let t = h.state().project().tracks.last().unwrap().clone();
    let models: Vec<_> = t.chain.iter().map(|d| d.native().unwrap().model).collect();
    let sample = |p: &Project| {
        let t = p.tracks.last().unwrap();
        let a = t.chain.iter().find_map(|d| d.native()?.sample.as_ref().map(|s| s.asset))?;
        Some(p.assets[&a].path.clone())
    };
    assert_eq!(sample(h.state().project()), Some(lib.join("Samples/Bass Loop.wav").to_string_lossy().into_owned()));
    assert!(models.contains(&Model::Sampler), "{models:?}");

    // An effect goes on the track it is dropped on.
    click_on(&mut h, "Browse Audio Effects");
    let first = h.state().project().tracks[1].id;
    let (from, lane) = (row_center(&h, "Reverb"), h.state().arrange.lanes());
    let y = lane.top() + h.state().arrange.track_height(h.state().project().tracks[0].id) + 20.0;
    drag_from(&mut h, from, egui::pos2(lane.left() + 50.0, y));
    let t = h.state().project().track(first).unwrap().clone();
    assert_eq!(t.chain.last().and_then(|d| d.native()).map(|n| n.model), Some(Model::Reverb));
    drop(h);
    results.unwrap();
}

#[test]
fn presets_clips_and_other_songs_come_from_the_browser() {
    use nova_core::native::Model;
    let mut results = egui_kittest::SnapshotResults::new();
    let (mut h, lib) = browser_harness("presets");
    let n = h.state_mut();
    let delay = n.project().tracks[0].chain[0].id;
    n.history.edit("set", |p| {
        nova_core::edit::device_mut(p, delay).unwrap().native_mut().unwrap().set(0, 0.0);
    });
    let set = n.project().tracks[0].chain[0].kind.clone();
    nova_ui::browser::keep(n, &nova_ui::browser::Naming::Preset(delay, "Slap".into()));
    let clip = n.project().tracks[1].clips[0].clone();
    nova_ui::browser::keep(n, &nova_ui::browser::Naming::Clip(clip.id, "Noise".into()));
    assert!(lib.join("Presets/Delay/Slap.novapreset").is_file(), "{}", n.view.message);
    // Written while the folders are followed.
    h.state_mut().view.message.clear();
    let start = std::time::Instant::now();
    while h.state().browser.snapshot().items.len() < 7 {
        assert!(start.elapsed().as_secs() < 20);
        finish(&mut h);
    }

    // In place of a device: its presets are shown, and are loaded one after the other.
    let n = h.state_mut();
    n.history.edit("reset", |p| {
        let d = nova_core::edit::device_mut(p, delay).unwrap();
        d.kind = nova_core::arrangement::DeviceKind::Native(Box::new(nova_core::native::Native::new(Model::Delay)));
    });
    n.device_view.selected = vec![delay];
    n.view.focus = nova_ui::keymap::Context::Device;
    h.key_press(egui::Key::Q);
    h.run_steps(3);
    assert_eq!(h.state().browser.swap, Some(delay));
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(2);
    results.add(h.try_snapshot("browser_swap"));
    h.key_press(egui::Key::Enter);
    h.run_steps(2);
    assert_eq!(
        (h.state().project().tracks[0].chain[0].id, &h.state().project().tracks[0].chain[0].kind),
        (delay, &set)
    );
    double_row(&mut h, "Reverb");
    let there = h.state().project().tracks[0].chain[0].clone();
    assert_eq!((there.native().unwrap().model, h.state().browser.swap), (Model::Reverb, Some(there.id)));
    h.key_press(egui::Key::Escape);
    h.run_steps(1);
    assert_eq!(h.state().browser.swap, None);

    // The clip, then a track of the other song.
    click_on(&mut h, "Browse Clips");
    let lanes = h.state().arrange.lanes();
    let y = lanes.top() + h.state().arrange.track_height(h.state().project().tracks[0].id) + 30.0;
    let from = row_center(&h, "Noise");
    drag_from(&mut h, from, egui::pos2(lanes.left() + 600.0, y));
    let new = h.state().project().tracks[1].clips.last().unwrap().clone();
    assert_eq!((&new.clip.content, new.len), (&clip.clip.content, clip.len));
    click_on(&mut h, "Browse User Library");
    let tracks = h.state().project().tracks.len();
    let from = row_center(&h, "Other Song");
    drag_from(&mut h, from, lanes.left_bottom() + egui::vec2(100.0, -20.0));
    assert_eq!(h.state().project().tracks.len(), 2 * tracks);
    let files = h.state().project().assets.len();
    assert_eq!(files, 2, "the same files");
    drop(h);
    results.unwrap();
}

#[test]
fn sounds_are_heard_before_they_are_loaded() {
    let mut results = egui_kittest::SnapshotResults::new();
    let (mut h, _) = browser_harness("preview");
    click_on(&mut h, "Browse Samples");
    click_on(&mut h, "Preview Items");
    let at = row_center(&h, "Bass Loop");
    h.hover_at(at);
    h.drag_at(at);
    h.drop_at(at);
    finish(&mut h);
    let v = h.state().browser.preview.shown.clone().unwrap();
    assert_eq!((v.name.as_str(), v.seconds), ("Bass Loop", 4.0));
    // It is heard for its four seconds, then no more.
    let blocks = (0..200).take_while(|_| {
        h.step();
        h.state().status.cue.is_some()
    });
    let n = blocks.count();
    assert!((165..=188).contains(&n), "{n}");
    h.state_mut().browser.tagging = true;
    h.run_steps(3);
    click_on(&mut h, "Tag Bright");
    finish(&mut h);
    let tags = h.state().browser.snapshot().items.iter().find(|i| i.name == "Bass Loop").unwrap().tags.clone();
    assert_eq!(tags, ["Character/Bright", "Sounds/Bass", "Type/Loop"]);
    assert_named(&h);
    results.add(h.try_snapshot("browser_preview"));
    drop(h);
    results.unwrap();
}

#[test]
fn plugins_are_sorted_by_maker_and_sounds_keep_their_settings() {
    let mut results = egui_kittest::SnapshotResults::new();
    let (mut h, lib) = browser_harness("plugins");
    h.state_mut().plugins.set_catalog(fake::catalog());
    click_on(&mut h, "Browse Plug-Ins");
    let groups = row_names(&h);
    assert!(groups.contains(&"Effects".to_owned()), "{groups:?}");
    double_row(&mut h, "Effects");
    let makers = row_names(&h);
    let maker = makers[makers.iter().position(|n| n == "Effects").unwrap() + 1].clone();
    double_row(&mut h, &maker);
    click_on(&mut h, "Filters");
    results.add(h.try_snapshot("browser_plugins"));
    click_on(&mut h, "Filters");

    // A search that is kept.
    h.state_mut().browser.go(nova_library::Place::All);
    h.state_mut().browser.type_text("kick".into());
    nova_ui::browser::keep(h.state_mut(), &nova_ui::browser::Naming::Label("My Kicks".into()));
    finish(&mut h);
    click_on(&mut h, "Browse Samples");
    click_on(&mut h, "Browse My Kicks");
    assert_eq!(row_names(&h), ["Kick 01"]);

    // The settings of a clip come back with its file.
    let file = lib.join("Samples/Vocal Hit.wav");
    let n = h.state_mut();
    nova_ui::commands::import_files(n, std::slice::from_ref(&file), None, Ticks::ZERO);
    let id = n.project().tracks.last().unwrap().clips[0].id;
    n.history.edit("set", |p| {
        nova_core::edit::update_clips(p, &[id], |c, _| c.gain_db = -7.0);
    });
    nova_ui::browser::save_default_clip(n, id);
    nova_ui::commands::import_files(n, std::slice::from_ref(&file), None, Ticks::quarters(4));
    let new = n.project().tracks.last().unwrap().clips[0].clone();
    assert_eq!((new.clip.gain_db, new.start, new.id == id), (-7.0, Ticks::quarters(4), false));
    finish(&mut h);
    assert!(!h.state().browser.snapshot().items.iter().any(|i| i.name.contains(".wav")), "not a clip of its own");
    drop(h);
    results.unwrap();
}

/// Run by hand: `cargo test --release -p nova-ui --test snapshots -- --ignored --nocapture fifty`.
#[test]
#[ignore = "a measure"]
fn fifty_thousand_files_do_not_hold_the_window() {
    let (mut h, lib) = browser_harness("many");
    for k in 0..50_000 {
        let dir = lib.join(format!("Samples/Pack {}", k / 250));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{} {k}.wav", ["Kick", "Snare Loop", "Bass"][k % 3])), []).unwrap();
    }
    h.state_mut().browser.go(nova_library::Place::All);
    let start = std::time::Instant::now();
    let mut worst = std::time::Duration::ZERO;
    while h.state().browser.snapshot().items.len() < 50_000 || h.state().browser.busy() {
        let frame = std::time::Instant::now();
        h.step();
        worst = worst.max(frame.elapsed());
        assert!(start.elapsed().as_secs() < 120);
    }
    println!("indexed in {:?}, longest frame {worst:?}", start.elapsed());
    for text in ["k", "kick 12", "#loop snare", "nothing"] {
        h.state_mut().browser.type_text(text.into());
        let frame = std::time::Instant::now();
        h.step();
        println!("{text:?}: {} in {:?}", h.state().browser.rows.len(), frame.elapsed());
    }
}

#[test]
fn settings_are_kept_and_dress_the_window() {
    use nova_ui::prefs::{Look, Prefs};
    let mut results = egui_kittest::SnapshotResults::new();
    let dir = test_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("settings.json");
    let mut h = harness(1.0, |n| {
        Prefs::default().install_in(n, file.clone());
        n.view.settings_open = true;
        n.view.settings_tab = nova_ui::settings::Tab::Display;
    });
    h.set_size(egui::vec2(1440.0, 560.0));
    h.run_steps(3);
    assert!(!file.exists(), "nothing changed yet");
    assert_named(&h);
    results.add(h.try_snapshot("settings_display"));

    let n = h.state_mut();
    n.view.display.look = Look::Light;
    n.view.driver_error = 1.5;
    n.mixer.exclusive_arm = false;
    n.view.import.long = false;
    n.view.bits = nova_io::tape::Bits::Float32;
    h.run_steps(3);
    results.add(h.try_snapshot("settings_display_light"));
    // The interface grows by steps of a tenth, to the double.
    h.event(key_event(egui::Key::Plus, true, egui::Modifiers::COMMAND));
    h.run_steps(3);
    assert_eq!((h.state().view.display.scale, h.ctx.zoom_factor()), (1.1, 1.1));

    let mut next = harness(1.0, |n| Prefs::read(&file).install_in(n, file.clone()));
    next.run_steps(2);
    let n = next.state();
    assert_eq!((&n.view.display.look, n.view.display.scale, n.view.driver_error), (&Look::Light, 1.1, 1.5));
    assert_eq!((n.mixer.exclusive_arm, n.mixer.exclusive_solo, n.view.import.long), (false, true, false));
    assert_eq!(n.view.bits, nova_io::tape::Bits::Float32);
    // A file of another version, or a broken one, does not stop Nova.
    std::fs::write(&file, r#"{"driver_error": 2.0, "later": true}"#).unwrap();
    let harness_of = |file: &std::path::Path| harness(1.0, |n| Prefs::read(file).install_in(n, file.to_owned()));
    assert_eq!(harness_of(&file).state().view.driver_error, 2.0);
    std::fs::write(&file, "{").unwrap();
    assert_eq!(harness_of(&file).state().view.driver_error, 0.0);
    drop(h);
    results.unwrap();
}

/// The same views in the light theme.
#[test]
fn light_theme() {
    let mut results = egui_kittest::SnapshotResults::new();
    let mut show = |mut h: Harness<'static, Nova>, name: &str| {
        h.state_mut().view.display.look = nova_ui::prefs::Look::Light;
        h.run_steps(3);
        results.add(h.try_snapshot(name));
    };
    show(arrangement_harness(1.0), "light_arrangement");
    show(mixer_harness(1.0), "light_mixer");
    show(note_harness(), "light_notes");
    show(clip_view_harness(1.0), "light_sample");
    show(automation_harness(1.0), "light_automation");
    show(instrument_harness(nova_core::native::Model::Synth).0, "light_synth");
    show(rack_harness().0, "light_rack");
    show(browser_harness("light").0, "light_browser");
    results.unwrap();
}

fn type_key(h: &mut Harness<'_, Nova>, key: egui::Key, mods: egui::Modifiers) {
    h.event(key_event(key, true, mods));
    h.event(key_event(key, false, mods));
    h.run_steps(3);
}

#[test]
fn the_palette_finds_and_runs_any_command() {
    let mut results = egui_kittest::SnapshotResults::new();
    let shift = egui::Modifiers { shift: true, ..egui::Modifiers::COMMAND };
    let mut h = arrangement_harness(1.0);
    type_key(&mut h, egui::Key::P, shift);
    assert!(h.state().view.palette.is_some());
    h.event(egui::Event::Text("track insert".into()));
    h.run_steps(3);
    assert_named(&h);
    results.add(h.try_snapshot("palette"));
    let tracks = h.state().project().tracks.len();
    type_key(&mut h, egui::Key::ArrowDown, egui::Modifiers::NONE);
    type_key(&mut h, egui::Key::Enter, egui::Modifiers::NONE);
    assert!(h.state().view.palette.is_none());
    assert_eq!(h.state().project().tracks.len(), tracks + 1);
    assert!(
        h.state().project().tracks.iter().any(|t| t.kind == nova_core::arrangement::TrackKind::Midi),
        "the second one"
    );
    // Letters typed there are no shortcuts, and Escape closes it.
    type_key(&mut h, egui::Key::P, shift);
    type_key(&mut h, egui::Key::O, egui::Modifiers::NONE);
    assert!(!h.state().project().metronome.on);
    type_key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.state().view.palette.is_none());
    // A command of another view goes there.
    let list = nova_ui::palette::matching(nova_ui::keymap::Context::Arrangement, "fold to scale");
    assert_eq!(list, [(nova_ui::keymap::Action::FoldScale, nova_ui::keymap::Context::Clip)]);
    drop(h);
    results.unwrap();
}

#[test]
fn shortcuts_are_changed_in_the_settings() {
    let mut results = egui_kittest::SnapshotResults::new();
    let mut h = harness(1.0, |n| {
        n.view.settings_open = true;
        n.view.settings_tab = nova_ui::settings::Tab::Shortcuts;
    });
    h.set_size(egui::vec2(1440.0, 640.0));
    h.run_steps(3);
    h.get_by_label("Find a command").focus();
    h.run_steps(2);
    h.event(egui::Event::Text("metronome".into()));
    h.run_steps(3);
    click_on(&mut h, "Metronome, Everywhere");
    type_key(&mut h, egui::Key::S, egui::Modifiers::NONE);
    let n = h.state();
    assert_eq!(n.keymap.shortcut(nova_ui::keymap::Action::Metronome).as_deref(), Some("S"));
    assert_eq!(n.keymap.shortcut(nova_ui::keymap::Action::Solo), None, "it had the key");
    assert_named(&h);
    results.add(h.try_snapshot("settings_shortcuts"));
    type_key(&mut h, egui::Key::S, egui::Modifiers::NONE);
    assert!(h.state().project().metronome.on);
    click_on(&mut h, "Reset All");
    assert!(h.state().keymap.changes().is_empty());
    drop(h);
    results.unwrap();
}

#[test]
fn the_clip_view_takes_the_window_and_the_info_view_explains_it() {
    let mut results = egui_kittest::SnapshotResults::new();
    let mut h = note_harness();
    let alt = egui::Modifiers { alt: true, ..egui::Modifiers::COMMAND };
    h.state_mut().view.info = true;
    h.run_steps(2);
    h.hover_at(egui::pos2(800.0, 600.0));
    h.run_steps(3);
    results.add(h.try_snapshot("info_view"));
    type_key(&mut h, egui::Key::E, alt);
    assert!(h.state().clip_view.full);
    h.run_steps(3);
    results.add(h.try_snapshot("clip_view_full"));
    type_key(&mut h, egui::Key::E, alt);
    assert!(h.state().clip_view.open && !h.state().clip_view.full);
    drop(h);
    results.unwrap();
}

#[test]
fn text_fields_ask_the_window_for_the_clipboard() {
    let mut h = harness(1.0, |n| {
        n.view.settings_open = true;
        n.view.settings_tab = nova_ui::settings::Tab::Shortcuts;
    });
    h.set_size(egui::vec2(1440.0, 640.0));
    h.run_steps(2);
    let asked = |h: &Harness<'_, Nova>| {
        let v = h.output().viewport_output.values().flat_map(|v| v.commands.clone());
        v.filter(|c| matches!(c, egui::ViewportCommand::RequestPaste)).count()
    };
    h.event(key_event(egui::Key::V, true, egui::Modifiers::COMMAND));
    h.step();
    assert_eq!(asked(&h), 0, "not a text field");
    h.get_by_label("Find a command").focus();
    h.run_steps(2);
    h.event(key_event(egui::Key::V, true, egui::Modifiers::COMMAND));
    h.step();
    assert_eq!(asked(&h), 1);
}

#[test]
fn tracks_are_copied_and_pasted() {
    let mut h = arrangement_harness(1.0);
    let (first, second) = (h.state().project().tracks[0].id, h.state().project().tracks[1].id);
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Tracks(vec![first]);
    type_key(&mut h, egui::Key::C, egui::Modifiers::COMMAND);
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Tracks(vec![second]);
    type_key(&mut h, egui::Key::V, egui::Modifiers::COMMAND);
    let p = h.state().project();
    let ids: Vec<_> = p.tracks.iter().map(|t| t.id).collect();
    assert_eq!((ids.len(), ids[0], ids[1]), (3, first, second));
    let (a, b) = (&p.tracks[0], &p.tracks[2]);
    assert_eq!((&a.name, a.clips.len()), (&b.name, b.clips.len()));
    assert_ne!(a.clips[0].id, b.clips[0].id);
    // Cut, then put back after the first.
    type_key(&mut h, egui::Key::X, egui::Modifiers::COMMAND);
    assert_eq!(h.state().project().tracks.len(), 2);
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Tracks(vec![first]);
    type_key(&mut h, egui::Key::V, egui::Modifiers::COMMAND);
    let p = h.state().project();
    assert_eq!((p.tracks.len(), p.tracks[2].id), (3, second));
}

#[test]
fn a_controller_and_keys_move_controls() {
    use nova_core::midi::Message;
    use nova_core::remote::{Button, By, To};
    let mut results = egui_kittest::SnapshotResults::new();
    let cc = |controller, value| (2, Message::Control { controller, value });
    let hear = |h: &mut Harness<'_, Nova>, list: &[(u8, Message)]| {
        for m in list {
            HEARD.with_borrow_mut(|q| q.push(*m));
            h.run_steps(1);
        }
    };
    let mut h = arrangement_harness(1.0);
    h.set_size(egui::vec2(1440.0, 640.0));
    h.state_mut().remote.outputs.insert("Desk".into());
    h.state_mut().remote.inputs.insert("Desk".into());
    let track = h.state().project().tracks[0].id;
    let volume = To::Param(track, nova_core::automation::ParamId::Volume);
    type_key(&mut h, egui::Key::M, egui::Modifiers::COMMAND);
    assert!(h.state().remote.mode.is_some());
    let before = h.state().project().tracks[0].mixer.volume_db;
    click_on(&mut h, "Pick Track Volume, tone | Mixer");
    assert_eq!(h.state().remote.picked, Some(volume));
    hear(&mut h, &[cc(7, 10), cc(7, 12)]);
    assert_eq!(h.state().project().tracks[0].mixer.volume_db, before, "nothing moves while it is mapped");
    assert_eq!(h.state().project().remote[0].by, By::Control(2, 7));
    h.state_mut().remote.picked = Some(To::Button(Button::Loop));
    let on = |key| (0, Message::On { key, velocity: 90 });
    let off = |key| (0, Message::Off { key, velocity: 0 });
    hear(&mut h, &[on(40), off(40)]);
    // An encoder turned slowly to the left is known by what it repeats.
    h.state_mut().remote.picked = Some(To::Param(track, nova_core::automation::ParamId::Pan));
    hear(&mut h, &[cc(20, 127), cc(20, 127), cc(20, 127)]);
    assert_eq!(h.state().project().remote[2].how, nova_core::remote::How::TwosComplement);
    h.hover_at(egui::pos2(700.0, 400.0));
    h.run_steps(3);
    assert_named(&h);
    results.add(h.try_snapshot("midi_map"));
    type_key(&mut h, egui::Key::M, egui::Modifiers::COMMAND);

    TOLD.take();
    let undo = h.state().project().clone();
    hear(&mut h, &[cc(7, 100), cc(7, 110), cc(7, 0)]);
    assert_eq!(h.state().project().tracks[0].mixer.volume_db, nova_core::mixer::MIN_DB);
    assert_eq!(TOLD.take().last(), Some(&cc(7, 0)), "its light follows");
    // Moves that follow each other are one step.
    h.run_steps(60);
    h.state_mut().history.undo();
    assert_eq!(h.state().project().tracks, undo.tracks);
    let looped = h.state().project().loop_on;
    hear(&mut h, &[on(40), off(40)]);
    assert_ne!(h.state().project().loop_on, looped);

    // A key of the computer, before the shortcut it had.
    type_key(&mut h, egui::Key::K, egui::Modifiers::COMMAND);
    h.state_mut().remote.picked = Some(To::Solo(track));
    type_key(&mut h, egui::Key::O, egui::Modifiers::NONE);
    results.add(h.try_snapshot("key_map"));
    type_key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    type_key(&mut h, egui::Key::O, egui::Modifiers::NONE);
    let p = h.state().project();
    assert!(p.tracks[0].mixer.solo && !p.metronome.on);
    // Deleted with its track, back with it.
    h.state_mut().history.edit("x", |p| nova_core::edit::delete_tracks(p, &[track]));
    assert_eq!(nova_ui::remote::claimed(h.state().project()).len(), 1);
    drop(h);
    results.unwrap();
}

#[test]
fn a_controller_is_latched_while_automation_is_recorded() {
    use nova_core::automation::ParamId;
    use nova_core::remote::{By, Mapping, To};
    let mut h = arrangement_harness(1.0);
    let n = h.state_mut();
    let track = n.project().tracks[0].id;
    let to = To::Param(track, ParamId::Pan);
    n.history.edit("x", |p| p.remote.push(Mapping::new(By::Control(0, 1), to, false)));
    n.automation.arm = true;
    n.act(nova_ui::keymap::Action::Record, 0.0);
    h.run_steps(10);
    HEARD.with_borrow_mut(|q| q.push((0, nova_core::midi::Message::Control { controller: 1, value: 127 })));
    // Long after the last message, the control is still held.
    h.run_steps(60);
    assert_eq!(h.state().automation.held().len(), 1);
    h.state_mut().audio.send(nova_engine::realtime::Command::Stop);
    h.run_steps(5);
    assert!(h.state().automation.held().is_empty());
    let p = h.state().project();
    let points = &p.tracks[0].automation[&ParamId::Pan].points;
    assert!(points.iter().filter(|p| p.value == 1.0).count() >= 2, "{points:?}");
}

#[test]
fn the_song_follows_a_midi_clock() {
    use nova_core::sync::Sync;
    let mut results = egui_kittest::SnapshotResults::new();
    let mut h = arrangement_harness(1.0);
    let n = h.state_mut();
    n.history.edit("x", |p| (p.loop_on, p.tempo.bpm) = (false, 120.0));
    n.saved_revision = n.history.revision();
    n.sync.inputs.insert("Pads".into());
    n.sync.outputs.insert("Drum machine".into(), Default::default());
    h.run_steps(3);
    click_on(&mut h, "External Sync");
    assert!(h.state().sync.on);
    let time = |h: &Harness<'_, Nova>| (h.state().status.at.unwrap() - epoch()).as_secs_f64();
    let begin = time(&h);
    let step = 60.0 / 132.0 / 24.0;
    CLOCK.with_borrow_mut(|q| q.push((begin, Sync::Start)));
    let mut k = 0;
    for _ in 0..300 {
        let next = time(&h) + 1_024.0 / 48_000.0;
        while begin + f64::from(k) * step < next {
            CLOCK.with_borrow_mut(|q| q.push((begin + f64::from(k) * step, Sync::Clock)));
            k += 1;
        }
        h.run_steps(1);
    }
    let st = h.state();
    assert!(st.status.playing);
    assert_eq!(st.project().tempo.bpm, 120.0, "that of the song is kept");
    let bpm = nova_ui::automation::tempo(st);
    assert!((bpm - 132.0).abs() < 0.2, "{bpm}");
    let late = (time(&h) - begin) - st.status.position.as_quarters() * 60.0 / 132.0;
    assert!(late.abs() < 0.002, "{late} s behind the clock");
    assert!(!st.is_dirty(), "nothing to save");
    results.add(h.try_snapshot("external_sync"));
    let end = time(&h);
    CLOCK.with_borrow_mut(|q| q.push((end, Sync::Stop)));
    h.run_steps(2);
    assert!(!h.state().status.playing);
    click_on(&mut h, "External Sync");
    h.run_steps(2);
    assert_eq!(nova_ui::automation::tempo(h.state()), 120.0);
    assert_named(&h);
    drop(h);
    results.unwrap();
}

#[test]
fn midi_tools_change_and_make_notes() {
    use nova_core::note_gen::Tool;
    let mut results = egui_kittest::SnapshotResults::new();
    let mut h = note_harness();
    let choose = |h: &mut Harness<'static, Nova>, tool: Tool| {
        click_on(h, "MIDI Tool");
        click_on(h, nova_ui::strings::midi_tool(tool));
    };
    let first = note_shapes(&h);
    click_on(&mut h, "Show Transform");
    choose(&mut h, Tool::Recombine);
    // Each setting starts from the notes there were.
    click_on(&mut h, "Mirror of Recombine");
    let mirrored = note_shapes(&h);
    assert_ne!(mirrored, first);
    click_on(&mut h, "Mirror of Recombine");
    click_on(&mut h, "Rotation Steps of Recombine");
    type_key(&mut h, egui::Key::ArrowDown, egui::Modifiers::NONE);
    assert_eq!(note_shapes(&h), first, "no rotation, no mirror");
    h.state_mut().view.focus = nova_ui::keymap::Context::Clip;
    click_on(&mut h, "Mirror of Recombine");
    click_on(&mut h, "Auto Apply");
    assert_eq!(note_shapes(&h), first, "the notes come back");
    click_on(&mut h, "Mirror of Recombine");
    click_on(&mut h, "Mirror of Recombine");
    assert_eq!(note_shapes(&h), first, "until it is applied");
    type_key(&mut h, egui::Key::Enter, egui::Modifiers::COMMAND);
    assert_ne!(note_shapes(&h), first);
    click_on(&mut h, "Auto Apply");
    choose(&mut h, Tool::Chop);
    click_on(&mut h, "Bar 2 of Chop");
    assert_named(&h);
    results.add(h.try_snapshot("midi_tool_chop"));

    let steps = h.state().history.revision();
    click_on(&mut h, "Show Generate");
    assert_eq!(h.state().history.revision(), steps, "nothing until something is set");
    choose(&mut h, Tool::Stacks);
    click_on(&mut h, "Add Chord");
    let made = note_shapes(&h).len();
    // With Alt, the keys of the editor give the root.
    let at = note_pos(&h, 45, 0.0);
    let keys = egui::pos2(h.state().notes.area.left() - 12.0, at.y);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::ALT));
    drag(&mut h, keys, keys + egui::vec2(0.0, 0.5));
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run_steps(2);
    assert!(note_shapes(&h).iter().any(|n| n.0 == 45 || n.0 == 49), "{:?}", note_shapes(&h));
    assert!(note_shapes(&h).len() <= made + 1, "in the place of the last ones");
    assert_named(&h);
    results.add(h.try_snapshot("midi_tool_stacks"));
    choose(&mut h, Tool::Shape);
    click_on(&mut h, "Density of Shape");
    type_key(&mut h, egui::Key::ArrowDown, egui::Modifiers::NONE);
    results.add(h.try_snapshot("midi_tool_shape"));
    drop(h);
    results.unwrap();
}

#[test]
fn grooves_come_from_the_browser_and_from_clips() {
    let mut results = egui_kittest::SnapshotResults::new();
    let (mut h, lib) = browser_harness("grooves");
    let q = Ticks::quarters;
    h.state_mut().history.edit("setup", |p| {
        use nova_core::arrangement::TrackKind;
        let t = nova_core::edit::add_track(p, TrackKind::Midi, None);
        let range = nova_core::project::TickRange { start: q(0), len: q(4) };
        let c = nova_core::edit::add_midi_clip(p, t, range).unwrap();
        nova_core::edit::update_clips(p, &[c], |c, _| c.name = "Hats".into());
        nova_core::edit::edit_midi(p, c, |m| {
            let s = Ticks::beat(16);
            m.put((0..16).map(|i| nova_core::notes::Note::new(42, Ticks(s.0 * i), s, 90 + (i % 2) as u8 * 20)));
        });
    });
    let track = h.state().project().tracks.last().unwrap().id;
    let clip = |h: &Harness<'static, Nova>| h.state().project().track(track).unwrap().clips[0].clone();
    let id = clip(&h).id;
    finish(&mut h);
    type_key(&mut h, egui::Key::Num6, egui::Modifiers::COMMAND | egui::Modifiers::ALT);
    assert!(h.state().grooves.open);
    click_on(&mut h, "Browse Grooves");
    finish(&mut h);
    double_row(&mut h, "Swing 1/16 58 %");
    finish(&mut h);
    assert_eq!(h.state().project().grooves.len(), 1, "in the pool");
    assert!(clip(&h).clip.groove.is_none(), "and on no clip");
    // Dragged onto the clip.
    let lane = nova_ui::arrange::lane_rect(h.state(), track).unwrap();
    let on_clip = egui::pos2(lane.left() + 20.0, lane.center().y);
    let from = row_center(&h, "Swing 1/16 66 %");
    drag_from(&mut h, from, on_clip);
    finish(&mut h);
    let given = clip(&h).clip.groove.expect("on the clip");
    assert_eq!(h.state().project().grooves[1].id, given);
    // Its settings, and those of all.
    click_on(&mut h, "Velocity of Swing 1/16 66 %");
    type_key(&mut h, egui::Key::ArrowUp, egui::Modifiers::NONE);
    assert_eq!(h.state().project().grooves[1].velocity, 1);
    click_on(&mut h, "Global Groove Amount");
    type_key(&mut h, egui::Key::ArrowUp, egui::Modifiers::NONE);
    assert_eq!(h.state().project().groove_amount, 101);
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Clips(vec![id]);
    h.state_mut().clip_view.open = true;
    h.state_mut().device_view.open = false;
    finish(&mut h);
    assert_named(&h);
    results.add(h.try_snapshot("groove_pool"));
    // Another one takes its place, in the pool and on the clip.
    click_on(&mut h, "Hot-Swap Groove");
    finish(&mut h);
    double_row(&mut h, "Swing 1/8 62 %");
    finish(&mut h);
    let g = nova_core::groove::find(h.state().project(), given).unwrap();
    assert_eq!((g.name.as_str(), clip(&h).clip.groove), ("Swing 1/8 62 %", Some(given)));
    // Written in the clip.
    let before = clip(&h).clip.midi().unwrap().notes[1].start;
    click_on(&mut h, "Commit");
    let c = clip(&h).clip;
    assert!(c.groove.is_none() && c.midi().unwrap().notes[1].start > before);
    // The clip dropped on the pool gives its own, and stays there.
    let title = egui::pos2(lane.left() + 40.0, lane.top() + 6.0);
    let pool = h.state().grooves.area.unwrap().center();
    drag_from(&mut h, title, pool);
    finish(&mut h);
    let p = h.state().project();
    assert_eq!((p.grooves.last().unwrap().name.as_str(), p.grooves.len()), ("Hats", 3));
    assert_eq!(clip(&h).start, q(0));
    // Kept in the library.
    click_on(&mut h, "Save of Hats");
    click_on(&mut h, "Save");
    finish(&mut h);
    let kept = nova_project::load(&lib.join("Grooves/Hats.novagroove")).unwrap();
    assert_eq!(kept.grooves[0].hits.len(), 16);
    drop(h);
    results.unwrap();
}

#[test]
fn linked_tracks_are_edited_together() {
    use nova_core::arrangement::{TrackId, TrackKind};
    let mut results = egui_kittest::SnapshotResults::new();
    let mut h = arrangement_harness(1.0);
    let q = Ticks::quarters;
    let mut ids: Vec<TrackId> = Vec::new();
    h.state_mut().history.edit("setup", |p| {
        let old: Vec<TrackId> = p.tracks.iter().map(|t| t.id).collect();
        nova_core::edit::delete_tracks(p, &old);
        for name in ["Kick", "Snare", "Bass"] {
            let t = nova_core::edit::add_track(p, TrackKind::Midi, None);
            nova_core::edit::track_mut(p, t).unwrap().name = name.into();
            nova_core::edit::add_midi_clip(p, t, nova_core::project::TickRange { start: q(0), len: q(4) }).unwrap();
            ids.push(t);
        }
    });
    h.run_steps(3);
    let clips = |h: &Harness<'static, Nova>| -> Vec<Vec<(i64, i64)>> {
        let one = |c: &nova_core::arrangement::Placement| (c.start.0 / q(1).0, c.len.0 / q(1).0);
        h.state().project().tracks.iter().map(|t| t.clips.iter().map(one).collect()).collect()
    };
    let menu = |h: &mut Harness<'static, Nova>, track: &str, item: &str| {
        h.get_by_label(track).click_secondary();
        h.run_steps(2);
        click_on(h, item);
    };
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::Tracks(ids[..2].to_vec());
    menu(&mut h, "Kick", "Link Tracks");
    assert_named(&h);
    let lane = nova_ui::arrange::lane_rect(h.state(), ids[0]).unwrap();
    let x = |h: &Harness<'static, Nova>, n: i64| h.state().arrange.x_of(h.state().arrange.lanes(), q(n));
    let at = |h: &Harness<'static, Nova>, n: i64, dx: f32| egui::pos2(x(h, n) + dx, lane.top() + 6.0);
    // Moved by the title of one of them.
    let (from, to) = (at(&h, 1, 0.0), at(&h, 5, 0.0));
    drag_from(&mut h, from, to);
    assert_eq!(clips(&h), [[(4, 4)], [(4, 4)], [(0, 4)]]);
    // Made shorter by its edge.
    let down = egui::vec2(0.0, 30.0);
    let (from, to) = (at(&h, 8, -2.0) + down, at(&h, 6, 0.0) + down);
    drag_from(&mut h, from, to);
    assert_eq!(clips(&h), [[(4, 2)], [(4, 2)], [(0, 4)]]);
    // Time selected on one is cut on both.
    let body = |h: &Harness<'static, Nova>, n: i64| egui::pos2(x(h, n), lane.bottom() - 6.0);
    let (from, to) = (body(&h, 5), body(&h, 6));
    drag_from(&mut h, from, to);
    type_key(&mut h, egui::Key::Delete, egui::Modifiers::NONE);
    assert_eq!(clips(&h), [[(4, 1)], [(4, 1)], [(0, 4)]]);
    h.get_by_label("Linked Tracks of Kick").hover();
    h.run_steps(3);
    results.add(h.try_snapshot("linked_tracks"));
    click_on(&mut h, "Linked Tracks of Kick");
    assert_eq!(h.state().arrange.selection.lanes(h.state().project()), ids[..2]);
    nova_ui::strip::arm(h.state_mut(), &ids[1..2], true, false);
    assert_eq!(h.state().project().tracks.iter().map(|t| t.mixer.arm).collect::<Vec<_>>(), [true, true, false]);
    menu(&mut h, "Kick", "Unlink Track(s)");
    assert!(!nova_core::links::any(h.state().project()));
    drop(h);
    results.unwrap();
}

/// Clips and notes are drawn by hand: a screen reader finds them all the same, and selects them.
#[test]
fn a_screen_reader_finds_clips_and_notes() {
    use egui::accesskit::{Action, ActionRequest, TreeId};
    let mut h = note_harness();
    assert_named(&h);
    let ask = |h: &mut Harness<'static, Nova>, start: &str| {
        let found: Vec<_> = h
            .root()
            .children_recursive()
            .filter(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(start)))
            .map(|n| (n.accesskit_node().locate().0, n.accesskit_node().label().unwrap_or_default()))
            .collect();
        assert!(!found.is_empty(), "nothing called {start}");
        let request =
            ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node: found[0].0, data: None };
        h.event(egui::Event::AccessKitActionRequest(request));
        h.run();
        found[0].1.clone()
    };
    h.state_mut().notes.picks.clear();
    h.run();
    let note = ask(&mut h, "Note C");
    assert!(note.contains(" at ") && note.contains("velocity "), "{note}");
    assert_eq!(h.state().notes.picks.len(), 1);
    h.state_mut().arrange.selection = nova_ui::arrange::Selection::None;
    h.run();
    let clip = ask(&mut h, "Clip ");
    assert!(clip.contains("track ") && clip.contains(" at ") && clip.contains("length "), "{clip}");
    assert!(matches!(&h.state().arrange.selection, nova_ui::arrange::Selection::Clips(v) if v.len() == 1));
}

/// A whole song in the window: what the drawing is judged on.
fn song_harness(size: egui::Vec2) -> Harness<'static, Nova> {
    use nova_core::arrangement::TrackKind;
    use nova_core::edit;
    use nova_core::notes::Note;
    use nova_core::project::TickRange;
    let mut h = arrangement_harness(1.0);
    let q = Ticks::quarters;
    let n = h.state_mut();
    n.history.edit("setup", |p| {
        let names = ["Tone", "Drums"];
        for (t, name) in p.all_tracks_mut().zip(names) {
            std::sync::Arc::make_mut(t).name = name.into();
        }
        // Bars where the clips are, and a figure: key and sixteenth.
        type Part = (&'static str, u8, &'static [(i64, i64)], &'static [(u8, i64, i64)]);
        let parts: [Part; 4] = [
            ("Bass", 2, &[(0, 4), (4, 4), (12, 4)], &[(36, 0, 3), (36, 4, 2), (43, 6, 2), (48, 8, 4), (43, 13, 3)]),
            ("Keys", 9, &[(2, 6), (8, 4), (12, 4)], &[(60, 0, 8), (64, 0, 8), (67, 0, 8), (59, 8, 8), (62, 8, 8)]),
            ("Lead", 19, &[(4, 4), (12, 4)], &[(72, 0, 2), (76, 2, 2), (79, 4, 3), (77, 8, 2), (74, 11, 4)]),
            ("Pad", 15, &[(0, 8), (8, 8)], &[(48, 0, 16), (55, 0, 16), (64, 0, 16)]),
        ];
        for (name, color, bars, figure) in parts {
            let t = edit::add_track(p, TrackKind::Midi, None);
            let track = edit::track_mut(p, t).unwrap();
            (track.name, track.color) = (name.into(), color);
            for &(at, len) in bars {
                let c = edit::add_midi_clip(p, t, TickRange { start: q(4 * at), len: q(4) }).unwrap();
                edit::update_clips(p, &[c], |c, _| (c.name, c.color) = (name.into(), color));
                let s = Ticks::beat(16).0;
                edit::edit_midi(p, c, |m| {
                    m.put(figure.iter().map(|(k, at, len)| Note::new(*k, Ticks(s * at), Ticks(s * len), 100)));
                });
                edit::resize(p, c, edit::Edge::End, q(4 * (at + len)), Ticks(1));
            }
        }
        let back = edit::add_return(p).unwrap();
        for (k, t) in p.tracks.clone().iter().enumerate() {
            let t = edit::track_mut(p, t.id).unwrap();
            t.mixer.volume_db = 1.5 - 1.5 * k as f32;
            t.mixer.pan = nova_core::mixer::Pan::Stereo([0.0, 0.3, 0.0, -0.4, 0.2, -0.1][k % 6]);
            t.mixer.sends.insert(back, -6.0 - 3.0 * k as f32);
        }
    });
    n.arrange.px_per_quarter = 15.0;
    let lead = n.project().tracks[4].id;
    n.arrange.selection = nova_ui::arrange::Selection::Tracks(vec![lead]);
    nova_ui::device_view::add_native(n, nova_core::native::Model::Synth);
    nova_ui::device_view::add_native(n, nova_core::native::Model::Eq);
    nova_ui::device_view::add_native(n, nova_core::native::Model::Delay);
    n.device_view.open = true;
    h.set_size(size);
    h.run_steps(3);
    h
}

#[test]
fn a_song() {
    let mut results = egui_kittest::SnapshotResults::new();
    let mut h = song_harness(egui::vec2(1_600.0, 940.0));
    h.state_mut().browser.open = true;
    h.run_steps(3);
    assert_named(&h);
    h.snapshot("song_devices");
    let n = h.state_mut();
    (n.device_view.open, n.mixer.open, n.browser.open) = (false, true, false);
    h.run_steps(3);
    h.snapshot("song_mixer");
    let n = h.state_mut();
    n.mixer.open = false;
    let clip = n.project().tracks[4].clips[0].id;
    n.arrange.selection = nova_ui::arrange::Selection::Clips(vec![clip]);
    (n.clip_view.open, n.clip_view.height) = (true, 380.0);
    h.run_steps(3);
    h.snapshot("song_notes");
    results.extend_harness(&mut h);
}

/// Questions do not hold the thread, and unsaved work is never lost without one.
#[test]
fn unsaved_changes_are_asked_about_in_the_window() {
    use nova_ui::{ask, files, strings as s};
    let mut results = egui_kittest::SnapshotResults::new();
    let dir = test_dir().join("asked");
    let mut h = harness(1.0, |_| {});
    h.set_size(egui::vec2(1440.0, 480.0));
    h.run_steps(2);
    assert!(files::may_close(h.state_mut()), "nothing to save");

    let edit = |h: &mut Harness<'static, Nova>| {
        h.state_mut().history.edit("Edit", |p| _ = nova_core::edit::add_return(p));
    };
    edit(&mut h);
    assert!(!files::may_close(h.state_mut()));
    assert_eq!(h.state().asking.text(), Some(s::SAVE_CHANGES));
    h.run_steps(3);
    assert_named(&h);
    results.add(h.try_snapshot("question"));
    // Shortcuts wait for the answer; Escape is the last one, to cancel.
    h.event(key_event(egui::Key::Escape, true, egui::Modifiers::NONE));
    h.run_steps(2);
    assert!(!h.state().asking.busy() && !h.state().view.leaving && h.state().is_dirty());

    // Save asks for a file; without one, nothing is closed.
    assert!(!files::may_close(h.state_mut()));
    ask::answer(h.state_mut(), 0);
    assert!(h.state().asking.busy());
    ask::chosen(h.state_mut(), None);
    assert!(!h.state().view.leaving && h.state().is_dirty());
    assert!(!files::may_close(h.state_mut()));
    ask::answer(h.state_mut(), 0);
    std::fs::create_dir_all(&dir).unwrap();
    ask::chosen(h.state_mut(), Some(dir.join("Kept")));
    assert!(h.state().view.leaving && !h.state().is_dirty());
    assert!(h.state().view.file.as_ref().unwrap().is_file());

    // The next song only comes once the user gave up this one.
    h.state_mut().view.leaving = false;
    edit(&mut h);
    files::new(h.state_mut());
    assert!(h.state().view.file.is_some());
    ask::answer(h.state_mut(), 1);
    assert!(h.state().view.file.is_none() && !h.state().is_dirty());
}

/// As in Live: a clip on a MIDI track, a track below the tracks.
#[test]
fn double_clicks_make_midi_tracks_and_clips() {
    use nova_core::arrangement::TrackKind;
    let mut h = harness(1.0, |_| {});
    h.set_size(egui::vec2(1440.0, 600.0));
    h.run_steps(3);
    let before = h.state().project().tracks.len();
    // Below the lanes, then below the headers.
    double_click(&mut h, egui::pos2(500.0, 350.0));
    assert_eq!(h.state().project().tracks.len(), before + 1);
    let last = h.state().project().tracks.last().unwrap().clone();
    assert_eq!((last.kind, last.clips.len()), (TrackKind::Midi, 0));
    // On the new track, which starts where the others ended.
    // Later: the clicks would add up.
    h.run_steps(12);
    double_click(&mut h, egui::pos2(500.0, 160.0));
    let p = h.state().project();
    assert_eq!((p.tracks.len(), p.tracks.last().unwrap().clips.len()), (before + 1, 1));
    h.run_steps(12);
    double_click(&mut h, egui::pos2(1300.0, 215.0));
    assert_eq!(h.state().project().tracks.last().unwrap().kind, TrackKind::Midi);
    assert_eq!(h.state().project().tracks.len(), before + 2);
}

#[test]
fn themes_are_made_and_taken_from_live() {
    use nova_ui::{prefs::Look, theme::Theme, themes};
    let mut results = egui_kittest::SnapshotResults::new();
    let dir = test_dir().join("themes-of-the-user");
    std::fs::create_dir_all(&dir).unwrap();
    let live = dir.join("Dusk.ask");
    let colour = |name: &str, c: &str| format!("<{name} Value=\"{c}\" />");
    let body: String = [
        ("SurfaceBackground", "#2b2140"),
        ("SurfaceArea", "#1c152b"),
        ("Desktop", "#120d1d"),
        ("DetailViewBackground", "#352a4e"),
        ("ControlBackground", "#43355f"),
        ("ControlForeground", "#e8dcff"),
        ("ChosenDefault", "#ffb454"),
    ]
    .map(|(n, c)| colour(n, c))
    .concat();
    std::fs::write(&live, format!("<?xml version=\"1.0\"?><Ableton><Theme>{body}</Theme></Ableton>")).unwrap();

    let kept = dir.join("themes");
    let mut h = harness(1.0, |n| {
        n.themes = themes::Themes::read(kept.clone());
        n.view.settings_open = true;
        n.view.settings_tab = nova_ui::settings::Tab::Display;
    });
    h.set_size(egui::vec2(1440.0, 760.0));
    h.run_steps(2);
    themes::import(h.state_mut(), &live);
    h.run_steps(4);
    assert_eq!(h.state().view.display.look, Look::Custom("Dusk".into()));
    assert_eq!(Theme::current(&h.ctx).panel, egui::Color32::from_rgb(0x2b, 0x21, 0x40));
    assert_named(&h);
    results.add(h.try_snapshot("theme_imported"));

    // The same name does not replace it, and a new theme starts as the one in use.
    themes::import(h.state_mut(), &live);
    assert_eq!(h.state().view.display.look, Look::Custom("Dusk 2".into()));
    click_on(&mut h, nova_ui::strings::NEW_THEME);
    h.run_steps(2);
    let names: Vec<_> = themes::Themes::read(kept.clone()).list.into_keys().collect();
    assert_eq!(names, ["Dusk", "Dusk 2", "My Theme"]);
    // Deleting asks first, then goes back to a theme of Nova.
    click_on(&mut h, nova_ui::strings::DELETE_THEME);
    nova_ui::ask::answer(h.state_mut(), 0);
    assert_eq!(h.state().view.display.look, Look::Dark);
    assert!(!kept.join("My Theme.json").exists());
    // What is not a theme changes nothing.
    std::fs::write(&live, "<html></html>").unwrap();
    themes::import(h.state_mut(), &live);
    assert_eq!(h.state().view.display.look, Look::Dark);
    assert!(h.state().view.message.contains(nova_ui::strings::NOT_A_THEME));
}

#[test]
fn splash() {
    let mut results = egui_kittest::SnapshotResults::new();
    let mut fonts = false;
    let mut h = Harness::builder().with_size(nova_ui::splash::SIZE).wgpu().build_ui(move |ui| {
        if !std::mem::replace(&mut fonts, true) {
            return nova_ui::theme::install(ui.ctx());
        }
        nova_ui::splash::show(ui, 0.6, nova_ui::strings::LOADING_LIBRARY);
    });
    h.run_steps(4);
    results.add(h.try_snapshot("splash"));
}
