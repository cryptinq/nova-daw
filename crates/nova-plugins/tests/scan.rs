//! Plug-ins that crash, hang or are not plug-ins, examined the way the application does.
//! They are compiled here.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    if let Some(code) = nova_plugins::catalog::run_probe() {
        return code;
    }
    if cfg!(target_os = "linux") {
        faulty_plugins_are_set_aside();
    }
    ExitCode::SUCCESS
}

fn faulty_plugins_are_set_aside() {
    use nova_core::plugin::PluginFormat;
    use nova_plugins::catalog::{Catalog, Failure, Scan, probe};
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    let dir = std::env::temp_dir().join(format!("nova-scan-test-{}", std::process::id()));
    let crash = bundle(&dir, "crash", "std::process::abort()");
    let hang = bundle(&dir.join("elsewhere"), "hang", "loop { std::thread::sleep(std::time::Duration::from_secs(1)) }");
    let empty = bundle(&dir, "empty", "true");
    std::fs::write(dir.join("text.vst3"), "not a library").unwrap();

    assert_eq!(probe(PluginFormat::Vst3, &hang, Duration::from_millis(1_500)), Err(Failure::Timeout));
    std::fs::remove_dir_all(dir.join("elsewhere")).unwrap();

    let what = Scan { folders: vec![(PluginFormat::Vst3, dir.clone())], retry: vec![] };
    let found = Catalog::default().scan(&what, &AtomicBool::new(false), &|_, _, _| {});
    let why = |p: &Path| found.failures().find(|(q, _)| *q == p).map(|(_, f)| f.clone());
    assert_eq!(why(&crash), Some(Failure::Crash));
    assert!(matches!(why(&empty), Some(Failure::Error(_))), "{:?}", why(&empty));
    assert!(matches!(why(&dir.join("text.vst3")), Some(Failure::Error(_))));
    assert_eq!(found.failures().count(), 3);
    std::fs::remove_dir_all(&dir).unwrap();
    println!("faulty plug-ins are set aside: ok");
}

/// A bundle whose entry point runs `body`, and that has no factory.
fn bundle(dir: &Path, name: &str, body: &str) -> PathBuf {
    let bundle = dir.join(format!("{name}.vst3"));
    let inside = bundle.join(format!("Contents/{}-linux", std::env::consts::ARCH));
    std::fs::create_dir_all(&inside).unwrap();
    let source = dir.join(format!("{name}.rs"));
    let entry = "#[unsafe(no_mangle)]\npub extern \"C\" fn ModuleEntry(_: *mut std::ffi::c_void) -> bool";
    let exit = "#[unsafe(no_mangle)]\npub extern \"C\" fn ModuleExit() -> bool { true }";
    std::fs::write(&source, format!("{entry} {{ {body} }}\n{exit}\n")).unwrap();
    let out = inside.join(format!("{name}.so"));
    let done = std::process::Command::new("rustc")
        .args(["--edition", "2024", "--crate-type", "cdylib", "-o"])
        .args([&out, &source])
        .status()
        .unwrap();
    assert!(done.success());
    bundle
}
