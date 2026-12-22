//! Frame budget of the Arrangement View during a continuous zoom (`docs/architecture.md`,
//! « Budgets »): 50 tracks × 60 clips visible, 2560 × 1440, CPU time per frame from
//! `Context::run` through GPU submission. Run with `cargo run --release -p nova-ui --example
//! zoom_bench [-- --cpu]`. With `--notes`: a clip of 10,000 notes in the note editor, zoomed,
//! scrolled, then moved with all its notes selected.

use std::time::Instant;

use egui::{Rect, pos2, vec2};
use egui_wgpu::wgpu;
use nova_core::arrangement::{Asset, TrackKind};
use nova_core::edit;
use nova_core::notes::Note;
use nova_core::project::{Project, TickRange};
use nova_core::time::Ticks;
use nova_engine::audio_data::AudioData;
use nova_engine::plan::PlanUpdate;
use nova_engine::realtime::Command;
use nova_engine::render::Status;
use nova_ui::app::{AudioChoice, AudioPort, DeviceCaps, DeviceStatus, Nova};
use nova_ui::arrange::Selection;
use nova_ui::keymap::{Action, Context};

const W: u32 = 2560;
const H: u32 = 1440;
const TRACKS: usize = 50;
const CLIPS: usize = 60;
const WARMUP: usize = 30;
const FRAMES: usize = 600;

struct NoAudio;

impl AudioPort for NoAudio {
    fn send(&mut self, _cmd: Command) -> bool {
        true
    }
    fn status(&mut self) -> Status {
        Status::default()
    }
    fn collect(&mut self) {}
    fn device(&self) -> Option<DeviceStatus> {
        None
    }
    fn hosts(&self) -> Vec<String> {
        Vec::new()
    }
    fn outputs(&self, _host: &str) -> Result<(Vec<String>, Option<String>), String> {
        Ok((Vec::new(), None))
    }
    fn inputs(&self, _host: &str) -> Result<(Vec<String>, Option<String>), String> {
        Ok((Vec::new(), None))
    }
    fn input_peak(&self, _channel: usize) -> f32 {
        0.0
    }
    fn set_recording(&mut self, _setup: &nova_io::tape::Setup, _error: i32) {}
    fn reels(&mut self) -> Vec<nova_io::tape::Reel> {
        Vec::new()
    }
    fn take_ended(&self) -> Option<i64> {
        None
    }
    fn tape_error(&mut self) -> Option<String> {
        None
    }
    fn caps(&self, _c: &AudioChoice) -> Result<DeviceCaps, String> {
        Err(String::new())
    }
    fn apply(&mut self, _c: AudioChoice, _plan: &dyn Fn(u32) -> PlanUpdate) -> Result<(), String> {
        Ok(())
    }
    fn choice(&self) -> AudioChoice {
        AudioChoice::default()
    }
    fn play(&mut self, _e: nova_engine::live::LiveEvent) -> bool {
        false
    }
    fn midi_ports(&self) -> (Vec<String>, Vec<String>) {
        Default::default()
    }
    fn midi_names(&self) -> std::sync::Arc<[String]> {
        Default::default()
    }
    fn next_logged(&mut self) -> Option<nova_engine::capture::Entry> {
        None
    }
    fn want_midi(&mut self, _w: &nova_io::midi::Wanted) {}
    fn remote(&mut self) -> Vec<(u8, nova_core::midi::Message)> {
        Vec::new()
    }
    fn sync(&mut self) -> Vec<(std::time::Instant, nova_core::sync::Sync)> {
        Vec::new()
    }
    fn feedback(&mut self, _channel: u8, _m: nova_core::midi::Message) {}
}

fn main() {
    let gpu = !std::env::args().any(|a| a == "--cpu");
    let rate = 48_000;
    // Eight 2-second sources (one bar at 120 BPM), different shapes.
    let sources: Vec<AudioData> = (0..8)
        .map(|k| {
            let f = 110.0 * (k + 1) as f32;
            let ch: Vec<f32> = (0..rate as usize * 2)
                .map(|i| {
                    let t = i as f32 / rate as f32;
                    (std::f32::consts::TAU * f * t).sin() * (-(t * (k + 1) as f32)).exp() * 0.8
                })
                .collect();
            AudioData { rate, frames: ch.len(), channels: vec![ch] }
        })
        .collect();
    let mut nova = Nova::new(Project::default(), Box::new(NoAudio));
    let mut ids = Vec::new();
    nova.history.edit("bench", |p| {
        for (k, s) in sources.iter().enumerate() {
            let a = Asset { path: format!("bench-{k}.wav"), rate, channels: 1, frames: s.frames as i64 };
            ids.push(edit::add_asset(p, a));
        }
        for t in 0..TRACKS {
            let tid = edit::add_track(p, TrackKind::Audio, None);
            for c in 0..CLIPS {
                let asset = ids[(t + c) % ids.len()];
                if let Some(pl) = edit::new_audio_placement(p, tid, asset, Ticks::quarters(4 * c as i64), "clip") {
                    edit::place(p, tid, pl);
                }
            }
        }
    });
    for (k, s) in sources.iter().enumerate() {
        nova.media.insert(ids[k], s);
    }
    let notes = std::env::args().any(|a| a == "--notes");
    let mut clip = None;
    if notes {
        nova.history.edit("bench", |p| {
            let ids: Vec<_> = p.tracks.iter().map(|t| t.id).collect();
            edit::delete_tracks(p, &ids[4..]);
            let t = edit::add_track(p, TrackKind::Midi, Some(0));
            let whole = TickRange { start: Ticks::ZERO, len: Ticks::quarters(240) };
            clip = edit::add_midi_clip(p, t, whole);
            if let Some(c) = clip {
                edit::edit_midi(p, c, |m| {
                    let step = whole.len.0 / 2_500;
                    m.put((0..10_000i64).map(|i| {
                        let key = 30 + (i % 4) as u8 * 15 + (i / 4 * 7 % 13) as u8;
                        Note::new(key, Ticks(i / 4 * step), Ticks(step * 3 / 4), 40 + (i % 80) as u8)
                    }))
                });
            }
        });
        nova.arrange.selection = Selection::Clips(clip.into_iter().collect());
        nova.clip_view.open = true;
        nova.clip_view.height = 560.0;
    }
    let track_ids: Vec<_> = nova.project().tracks.iter().map(|t| t.id).collect();
    for t in track_ids {
        nova.arrange.heights.insert(t, 25.0);
    }

    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.power_preference = wgpu::PowerPreference::HighPerformance;
    let rs = egui_kittest::wgpu::create_render_state(
        egui_wgpu::WgpuSetup::CreateNew(setup),
        egui_wgpu::RendererOptions::default(),
    );
    let info = rs.adapter.get_info();
    println!("adapter: {} ({:?}), clips on the {}", info.name, info.backend, if gpu { "GPU" } else { "CPU" });
    let ctx = egui::Context::default();
    if gpu {
        assert!(nova_ui::wave_gpu::register(&rs));
        nova_ui::wave_gpu::enable(&ctx);
    }
    let target = rs.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench target"),
        size: wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: rs.target_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [W, H], pixels_per_point: 1.0 };

    // 60 bars over the lanes width.
    let lanes_w = W as f32 - nova_ui::arrange::HEADER_WIDTH;
    let fit = lanes_w / (CLIPS as f32 * 4.0);
    nova.arrange.px_per_quarter = fit;
    let mut cpu = Vec::with_capacity(FRAMES);
    let mut split = [0.0f64; 3];
    for f in 0..WARMUP + FRAMES {
        // Continuous zoom between the fitted view and 6 % closer, anchored mid-screen.
        let z = fit * (1.0 + 0.03 * (1.0 - (f as f32 * 0.05).cos()));
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(lanes_w, H as f32));
        nova.arrange.zoom_at(rect, lanes_w / 2.0, z / nova.arrange.px_per_quarter);

        let t = Instant::now();
        if notes {
            let ed = &mut nova.notes;
            let wave = 1.0 - (f as f32 * 0.05).cos();
            ed.px_per_quarter = 9.0 * (1.0 + 0.5 * wave);
            ed.top = 30.0 + 5.0 * wave;
            if f == WARMUP + FRAMES / 2 {
                nova.view.focus = Context::Clip;
                nova.act(Action::SelectAll, 0.0);
            }
            if f > WARMUP + FRAMES / 2 {
                nova.act(if f % 2 == 0 { Action::Up } else { Action::Down }, 0.0);
            }
        }

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W as f32, H as f32))),
            time: Some(f as f64 / 60.0),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| nova.ui(ui));
        let t_ui = t.elapsed();
        let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        let t_tess = t.elapsed();
        let mut renderer = rs.renderer.write();
        for (id, deltas) in &out.textures_delta.set {
            for delta in deltas {
                renderer.update_texture(&rs.device, &rs.queue, *id, delta);
            }
        }
        let mut enc = rs.device.create_command_encoder(&Default::default());
        let mut cmds = renderer.update_buffers(&rs.device, &rs.queue, &mut enc, &prims, &screen);
        {
            let mut pass = enc
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("bench"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, &prims, &screen);
        }
        cmds.push(enc.finish());
        rs.queue.submit(cmds);
        for id in &out.textures_delta.free {
            renderer.free_texture(id);
        }
        drop(renderer);
        let elapsed = t.elapsed();
        let _ = rs.device.poll(wgpu::PollType::wait_indefinitely());
        if f >= WARMUP {
            cpu.push(elapsed.as_secs_f64() * 1e3);
            split[0] += t_ui.as_secs_f64() * 1e3;
            split[1] += (t_tess - t_ui).as_secs_f64() * 1e3;
            split[2] += (elapsed - t_tess).as_secs_f64() * 1e3;
        }
    }
    cpu.sort_by(f64::total_cmp);
    let pct = |p: f64| cpu[((cpu.len() as f64 * p) as usize).min(cpu.len() - 1)];
    println!("{FRAMES} frames {W}x{H}, {TRACKS} tracks x {CLIPS} clips");
    println!(
        "mean split: ui {:.2} ms, tessellate {:.2} ms, upload+encode+submit {:.2} ms",
        split[0] / FRAMES as f64,
        split[1] / FRAMES as f64,
        split[2] / FRAMES as f64
    );
    println!("CPU per frame: p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms", pct(0.5), pct(0.95), cpu[cpu.len() - 1]);
}
