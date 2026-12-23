//! The Nova desktop application.
#![forbid(unsafe_code)]
// No console beside the window. Debug builds keep theirs, for messages.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod audio_port;
mod start;

use nova_ui::app::Nova;

enum App {
    /// Boxed: far smaller than what it becomes.
    Starting(Box<start::Starting>),
    Running(Box<Nova>),
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, frame: &mut eframe::Frame) {
        match self {
            App::Starting(s) => {
                if let Some(nova) = s.ui(ui) {
                    *self = App::Running(Box::new(nova));
                }
            }
            App::Running(nova) => {
                nova.ui(ui);
                nova_ui::ask::open(nova, |dialog| dialog.set_parent(&*frame));
            }
        }
    }
}

/// GNOME leaves the title bar of a Wayland window to the program, and ends the program when it
/// is late to read its events. An X11 window has the title bar of the system and is left alone
/// (`docs/decisions/0036`).
#[cfg(target_os = "linux")]
fn prefers_x11() -> bool {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let gnome = set("XDG_CURRENT_DESKTOP").is_some_and(|d| d.to_string_lossy().split(':').any(|d| d == "GNOME"));
    gnome && set("DISPLAY").is_some()
}

fn options() -> eframe::NativeOptions {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../../packaging/icons/256x256.png"));
    let mut options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        // Ctrl+C, X and V are for clips and notes too: the keymap has them.
        clipboard_shortcuts: false,
        viewport: start::window(icon.unwrap_or_default()),
        centered: true,
        ..Default::default()
    };
    #[cfg(target_os = "linux")]
    if prefers_x11() {
        use winit::platform::x11::EventLoopBuilderExtX11;
        options.event_loop_builder = Some(Box::new(|b| _ = b.with_x11()));
    }
    // Only Linux has something to add.
    #[cfg(not(target_os = "linux"))]
    let _ = &mut options;
    options
}

fn main() -> eframe::Result {
    // Nova examines plug-ins in other processes of itself.
    if let Some(code) = nova_plugins::catalog::run_probe() {
        std::process::exit(if code == std::process::ExitCode::SUCCESS { 0 } else { 1 });
    }
    nova_ui::crash::keep_reports();
    let asked = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let run = eframe::run_native(
        "Nova",
        options(),
        Box::new(move |cc| {
            // Clips and waveforms on the GPU when the adapter allows it, else on the CPU.
            if let Some(rs) = &cc.wgpu_render_state
                && nova_ui::wave_gpu::register(rs)
            {
                nova_ui::wave_gpu::enable(&cc.egui_ctx);
            }
            Ok(Box::new(App::Starting(Box::new(start::Starting::new(asked)))))
        }),
    );
    if let Err(e) = &run {
        nova_ui::crash::report(&e.to_string());
    }
    run
}
