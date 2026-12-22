//! The Nova desktop application.
#![forbid(unsafe_code)]

mod audio_port;

use nova_core::project::Project;
use nova_ui::app::{AudioChoice, Nova};

struct App {
    nova: Nova,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        self.nova.ui(ui);
    }
}

fn main() -> eframe::Result {
    // Nova examines plug-ins in other processes of itself.
    if let Some(code) = nova_plugins::catalog::run_probe() {
        std::process::exit(if code == std::process::ExitCode::SUCCESS { 0 } else { 1 });
    }
    let project = match std::env::args().nth(1) {
        Some(path) => match nova_project::load(std::path::Path::new(&path)) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{path}: {e}");
                std::process::exit(1);
            }
        },
        None => Project::default(),
    };
    let audio = audio_port::LiveAudio::open(AudioChoice::default(), &Nova::plan_for(&project));
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Nova")
            .with_app_id("nova")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Nova",
        options,
        Box::new(move |cc| {
            // Clips and waveforms on the GPU when the adapter allows it, else on the CPU.
            if let Some(rs) = &cc.wgpu_render_state
                && nova_ui::wave_gpu::register(rs)
            {
                nova_ui::wave_gpu::enable(&cc.egui_ctx);
            }
            let mut nova = Nova::new(project, Box::new(audio));
            nova.plugins = nova_ui::plugins::PluginHost::from_disk();
            nova.live = nova_ui::live::Live::from_disk();
            Ok(Box::new(App { nova }))
        }),
    )
}
