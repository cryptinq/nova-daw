//! The Nova desktop application.
#![forbid(unsafe_code)]
// No console beside the window. Debug builds keep theirs, for messages.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod audio_port;

use nova_core::project::Project;
use nova_ui::app::Nova;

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
    let asked = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let project = Project::default();
    let prefs = nova_ui::prefs::Prefs::from_disk();
    let audio = audio_port::LiveAudio::open(prefs.audio.clone(), &Nova::plan_for(&project));
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../../packaging/icons/256x256.png"));
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        // Ctrl+C, X and V are for clips and notes too: the keymap has them.
        clipboard_shortcuts: false,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Nova")
            .with_app_id("nova")
            .with_icon(icon.unwrap_or_default())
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
            let window = cc.egui_ctx.clone();
            audio.midi_wakes(std::sync::Arc::new(move || window.request_repaint()));
            let mut nova = Nova::new(project, Box::new(audio));
            prefs.install(&mut nova);
            nova.plugins = nova_ui::plugins::PluginHost::from_disk();
            nova.live = nova_ui::live::Live::from_disk();
            nova.places = nova_ui::places::Places::from_disk();
            nova.browser = nova_ui::browser::Browser::from_disk();
            match &asked {
                Some(path) => nova_ui::files::open(&mut nova, path),
                None => nova_ui::files::start(&mut nova),
            }
            Ok(Box::new(App { nova }))
        }),
    )
}
