//! spike-canvas app            interactive window (trackpad zoom and scroll)
//! spike-canvas bench [cpu]    headless CPU time per frame at 2560x1440 during continuous zoom
//! spike-canvas snap DIR       PNG captures at scale 1 and 2, no screen needed

use std::time::Instant;

use eframe::egui::{self, Rect, pos2, vec2};
use eframe::{egui_wgpu, wgpu};
use spike_canvas::{Arrangement, Mode, central, gpu};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("bench") => bench(if args.get(1).is_some_and(|a| a == "cpu") { Mode::CpuMesh } else { Mode::Gpu }),
        Some("snap") => snap(args.get(1).map_or("snapshots", String::as_str)),
        _ => app(),
    }
}

fn app() {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default().with_inner_size([1600.0, 1000.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Nova canvas spike",
        options,
        Box::new(|cc| {
            let mut arr = Arrangement::new(Mode::Gpu);
            arr.fit(vec2(1600.0, 1000.0));
            gpu::register(cc.wgpu_render_state.as_ref().expect("wgpu renderer"), &arr.sources);
            Ok(Box::new(App(arr)))
        }),
    )
    .expect("eframe");
}

struct App(Arrangement);
impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        central(ui, &mut self.0);
    }
}

fn bench(mode: Mode) {
    const W: u32 = 2560;
    const H: u32 = 1440;
    const WARMUP: usize = 30;
    const FRAMES: usize = 600;

    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.power_preference = wgpu::PowerPreference::HighPerformance;
    let rs = egui_kittest::wgpu::create_render_state(
        egui_wgpu::WgpuSetup::CreateNew(setup),
        egui_wgpu::RendererOptions::default(),
    );
    let info = rs.adapter.get_info();
    println!("adapter: {} ({:?}, {:?})", info.name, info.backend, info.device_type);

    let mut arr = Arrangement::new(mode);
    arr.fit(vec2(W as f32, H as f32));
    let fit = arr.pts_per_sec;
    gpu::register(&rs, &arr.sources);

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
    let ctx = egui::Context::default();
    let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [W, H], pixels_per_point: 1.0 };

    let mut cpu = Vec::with_capacity(FRAMES);
    let mut split = [0.0f64; 3];
    let mut visible = 0;
    let mut vertices = 0;
    for f in 0..WARMUP + FRAMES {
        // Continuous zoom between the fitted view and 6 % closer, anchored mid-screen.
        let target_zoom = fit * (1.0 + 0.03 * (1.0 - (f as f32 * 0.05).cos()));
        let factor = target_zoom / arr.pts_per_sec;
        arr.zoom(factor, W as f32 / 2.0);

        let t = Instant::now();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W as f32, H as f32))),
            time: Some(f as f64 / 60.0),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(spike_canvas::WINDOW))
                .show(ui, |ui| arr.ui(ui));
        });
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
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, &prims, &screen);
        }
        cmds.push(enc.finish());
        rs.queue.submit(cmds);
        drop(renderer);
        let elapsed = t.elapsed();
        // Wait for the GPU outside the measured span, so frames do not pile up.
        let _ = rs.device.poll(wgpu::PollType::wait_indefinitely());
        if f >= WARMUP {
            cpu.push(elapsed.as_secs_f64() * 1e3);
            split[0] += t_ui.as_secs_f64() * 1e3;
            split[1] += (t_tess - t_ui).as_secs_f64() * 1e3;
            split[2] += (elapsed - t_tess).as_secs_f64() * 1e3;
            visible += arr.visible_clips;
            vertices += prims
                .iter()
                .map(|p| match &p.primitive {
                    egui::epaint::Primitive::Mesh(m) => m.vertices.len(),
                    _ => 0,
                })
                .sum::<usize>();
        }
    }
    cpu.sort_by(f64::total_cmp);
    let pct = |p: f64| cpu[((cpu.len() as f64 * p) as usize).min(cpu.len() - 1)];
    println!(
        "mode {mode:?}: {FRAMES} frames {W}x{H}, {} clips visible on average, {} egui vertices per frame",
        visible / FRAMES,
        vertices / FRAMES
    );
    println!(
        "mean split: ui {:.2} ms, tessellate {:.2} ms, upload+encode+submit {:.2} ms",
        split[0] / FRAMES as f64,
        split[1] / FRAMES as f64,
        split[2] / FRAMES as f64
    );
    println!("CPU per frame: p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms", pct(0.5), pct(0.95), pct(1.0));
}

fn snap(dir: &str) {
    std::fs::create_dir_all(dir).expect("create snapshot dir");
    for scale in [1.0f32, 2.0] {
        let size = vec2(1280.0, 720.0);
        let rs = egui_kittest::wgpu::create_render_state(
            egui_kittest::wgpu::default_wgpu_setup(),
            egui_wgpu::RendererOptions::PREDICTABLE,
        );
        let mut arr = Arrangement::new(Mode::Gpu);
        gpu::register(&rs, &arr.sources);
        // Zoomed-in view: 16 tracks, about 24 seconds, so waveforms and names are readable.
        arr.pts_per_sec = size.x / 24.0;
        arr.track_h = size.y / 16.0;
        let mut harness = egui_kittest::Harness::builder()
            .with_size(size)
            .with_pixels_per_point(scale)
            .renderer(egui_kittest::wgpu::WgpuTestRenderer::from_render_state(rs))
            .build_ui_state(
                |ui, arr: &mut Arrangement| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(spike_canvas::WINDOW))
                        .show(ui, |ui| arr.ui(ui));
                },
                arr,
            );
        harness.run();
        let img = harness.render().expect("render");
        let path = format!("{dir}/arrangement_x{scale}.png");
        img.save(&path).expect("save png");
        println!("wrote {path} ({}x{})", img.width(), img.height());
    }
}
