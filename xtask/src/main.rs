//! Project automation, run as `cargo xtask <command>`.
#![forbid(unsafe_code)]

mod package;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  check    format, clippy without warnings, tests, licenses
  snap     regenerate interface snapshots and list those that changed
  package  build the installers of this system, or the formats named: deb appimage dmg nsis";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("check") => check(),
        Some("snap") => snap(),
        Some("package") => package::package(&workspace_root(), &args[1..]),
        Some("-h" | "--help") => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn check() -> Result<(), String> {
    let steps: [(&str, &[&str]); 4] = [
        ("format", &["fmt", "--all", "--check"]),
        ("clippy", &["clippy", "--workspace", "--all-targets", "--locked", "--", "-D", "warnings"]),
        ("tests", &["test", "--workspace", "--locked"]),
        ("licenses", &["deny", "--locked", "check"]),
    ];
    for (name, args) in steps {
        println!("xtask check: {name}");
        cargo(args)?;
    }
    println!("xtask check: all green");
    Ok(())
}

fn snap() -> Result<(), String> {
    let status = cargo_command()
        .args(["test", "--workspace", "--locked", "--test", "snapshots"])
        .env("UPDATE_SNAPSHOTS", "1")
        .current_dir(workspace_root())
        .status()
        .map_err(|e| format!("cannot run cargo test: {e}"))?;
    if !status.success() {
        return Err("snapshot tests failed".into());
    }
    let out = Command::new("git")
        .args(["status", "--porcelain", "--", "*.png"])
        .current_dir(workspace_root())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    let changed = String::from_utf8_lossy(&out.stdout);
    if changed.trim().is_empty() {
        println!("xtask snap: no snapshot changed");
    } else {
        println!("xtask snap: changed snapshots (open and check each one):\n{changed}");
    }
    Ok(())
}

fn cargo(args: &[&str]) -> Result<(), String> {
    let status = cargo_command()
        .args(args)
        .current_dir(workspace_root())
        .status()
        .map_err(|e| format!("cannot run cargo {}: {e}", args.join(" ")))?;
    if status.success() { Ok(()) } else { Err(format!("failed: cargo {}", args.join(" "))) }
}

/// Cargo, in its own memory-limited scope on Linux so that a heavy build cannot take the
/// terminal down with it (see `tools/contained`).
fn cargo_command() -> Command {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    if cfg!(target_os = "linux") {
        let mut command = Command::new(workspace_root().join("tools/contained"));
        command.arg(cargo);
        command
    } else {
        Command::new(cargo)
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives one level below the workspace root")
        .to_path_buf()
}
