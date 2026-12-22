//! Installers: `cargo xtask package` (`docs/decisions/0033-installeurs.md`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

const APP: &str = "nova-app";
const NOTICES: [&str; 5] = ["license", "licence", "copying", "copyright", "notice"];

pub fn package(root: &Path, formats: &[String]) -> Result<(), String> {
    let out = root.join("target/package");
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut build = super::cargo_command();
    // Without `vst2`, which never goes into a distributed binary.
    build.args(["build", "--profile", "dist", "--locked", "-p", APP]).current_dir(root);
    // The folders of who builds do not go into the program.
    let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    let mut flags = String::new();
    for from in [root.to_string_lossy().into_owned(), home] {
        if !from.is_empty() && !from.contains(' ') {
            let _ = write!(flags, "--remap-path-prefix={from}=/build ");
        }
    }
    if cfg!(windows) {
        // The C runtime goes inside: nothing else to install.
        flags.push_str("-C target-feature=+crt-static");
    } else {
        let maps = flags.replace("--remap-path-prefix", "-ffile-prefix-map");
        build.env("CFLAGS", &maps).env("CXXFLAGS", &maps);
    }
    build.env("RUSTFLAGS", flags.trim());
    run(&mut build)?;
    let notices = out.join("THIRD-PARTY.txt");
    std::fs::write(&notices, third_party(root)?).map_err(|e| e.to_string())?;
    let config = out.join("config.json");
    std::fs::write(&config, format!("{:#}", settings(root, &out, &notices))).map_err(|e| e.to_string())?;
    let wanted = match formats {
        [] if cfg!(target_os = "macos") => "dmg".to_owned(),
        [] if cfg!(windows) => "nsis".to_owned(),
        [] => "deb,appimage".to_owned(),
        all => all.join(","),
    };
    for format in wanted.split(',') {
        let pack = || {
            let mut packager = Command::new("cargo-packager");
            run(packager.arg("--config").arg(&config).args(["--formats", format]).current_dir(root))
        };
        // The first time, the packager downloads `AppRun` and lets nobody else run it, which the
        // tool that makes the AppImage refuses.
        let done = pack().or_else(|e| if format == "appimage" && open_app_run() { pack() } else { Err(e) });
        done.map_err(|e| format!("{e}\ncargo install cargo-packager --version 0.11.8 --locked"))?;
    }
    println!("xtask package: {}", out.display());
    Ok(())
}

/// Lets everyone run the downloaded `AppRun`. False when there was nothing to change.
#[cfg(unix)]
fn open_app_run() -> bool {
    use std::os::unix::fs::PermissionsExt;
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let cache = cache.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache")));
    let Some(dir) = cache.map(|c| c.join(".cargo-packager/AppImage")) else { return false };
    let mut changed = false;
    for p in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let closed = p.metadata().is_ok_and(|m| m.permissions().mode() & 0o777 != 0o755);
        if name.starts_with("AppRun-") && closed {
            changed |= std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).is_ok();
        }
    }
    changed
}

#[cfg(not(unix))]
fn open_app_run() -> bool {
    false
}

fn run(c: &mut Command) -> Result<(), String> {
    let name = c.get_program().to_string_lossy().into_owned();
    let status = c.status().map_err(|e| format!("cannot run {name}: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("failed: {name}")) }
}

fn settings(root: &Path, out: &Path, notices: &Path) -> Value {
    let from = |p: &str| root.join("packaging").join(p).to_string_lossy().into_owned();
    let mut c = json!({
        "name": APP,
        "productName": "Nova",
        "version": env!("CARGO_PKG_VERSION"),
        "identifier": "org.nova-daw.nova",
        "description": "Digital audio workstation",
        "publisher": "Nova",
        "authors": ["The Nova authors"],
        "category": "Music",
        "licenseFile": root.join("LICENSE"),
        "outDir": out,
        "binariesDir": root.join("target/dist"),
        "binaries": [{ "path": "nova", "main": true }],
        "icons": [from("icons/*.png"), from("icons/nova.ico"), from("icons/nova.icns")],
        "resources": [
            { "src": root.join("LICENSE"), "target": "LICENSE" },
            { "src": notices, "target": "THIRD-PARTY.txt" },
        ],
        "deb": {
            "packageName": "nova-daw",
            "section": "sound",
            "desktopTemplate": from("linux/nova.desktop"),
            // The last ones are opened while running.
            "depends": [
                "libc6 (>= 2.35)", "libstdc++6", "libgcc-s1", "libasound2t64 | libasound2", "libdbus-1-3", "libxcb1",
                "libx11-6", "libx11-xcb1", "libxcursor1", "libxi6", "libxkbcommon0", "libxkbcommon-x11-0",
                "libwayland-client0", "libegl1", "libvulkan1",
            ],
            "files": { from("linux/nova-mime.xml"): "/usr/share/mime/packages/nova-daw.xml" },
        },
        "appimage": {
            "files": { from("linux/nova-mime.xml"): "/usr/share/mime/packages/nova-daw.xml" },
        },
        "macos": {
            "minimumSystemVersion": "11.0",
            "entitlements": from("macos/entitlements.plist"),
            "infoPlistPath": from("macos/Info.plist"),
            // "-" signs for this machine only: the system asks before it opens such an application.
            "signingIdentity": std::env::var("APPLE_SIGNING_IDENTITY").unwrap_or_else(|_| "-".to_owned()),
        },
        "nsis": { "installerIcon": from("icons/nova.ico"), "installMode": "currentUser" },
    });
    if cfg!(windows) {
        c["fileAssociations"] = json!([{ "extensions": ["nova"], "description": "Nova project", "role": "editor" }]);
        if let Ok(thumbprint) = std::env::var("WINDOWS_CERTIFICATE_THUMBPRINT") {
            c["windows"] = json!({ "certificateThumbprint": thumbprint, "digestAlgorithm": "sha256",
                "timestampUrl": "http://timestamp.digicert.com", "tsp": true });
        }
    }
    c
}

/// The licences of everything in the application, each text once.
fn third_party(root: &Path) -> Result<String, String> {
    let ask = |args: &[&str]| -> Result<String, String> {
        let out = super::cargo_command().args(args).current_dir(root).output().map_err(|e| e.to_string())?;
        if out.status.success() {
            String::from_utf8(out.stdout).map_err(|e| e.to_string())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).into_owned())
        }
    };
    let all: Value = serde_json::from_str(&ask(&["metadata", "--format-version", "1", "--locked"])?)
        .map_err(|e| format!("cargo metadata: {e}"))?;
    let used = ask(&["tree", "--locked", "-p", APP, "-e", "normal", "--prefix", "none", "-f", "{p}"])?;
    let used: BTreeSet<(&str, &str)> = used
        .lines()
        .filter_map(|l| {
            let mut words = l.split(' ');
            Some((words.next()?, words.next()?.strip_prefix('v')?))
        })
        .collect();
    let mut list = String::new();
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let text = |p: &Value, key: &str| p[key].as_str().unwrap_or_default().to_owned();
    for p in all["packages"].as_array().into_iter().flatten() {
        let (name, version) = (text(p, "name"), text(p, "version"));
        // Without a source: a part of Nova.
        if p["source"].is_null() || !used.contains(&(name.as_str(), version.as_str())) {
            continue;
        }
        let _ = writeln!(list, "{name} {version}: {} {}", text(p, "license"), text(p, "repository"));
        let dir = PathBuf::from(text(p, "manifest_path"));
        for t in dir.parent().map(notices_in).unwrap_or_default() {
            texts.entry(t).or_default().push(format!("{name} {version}"));
        }
    }
    let fonts = root.join("crates/nova-ui/assets/fonts/OFL.txt");
    let ofl = std::fs::read_to_string(&fonts).map_err(|e| format!("{}: {e}", fonts.display()))?;
    list.push_str("Inter, JetBrains Mono: OFL-1.1\n");
    texts.entry(ofl.trim().to_owned()).or_default().push("Inter, JetBrains Mono".to_owned());
    let mut out = format!("Nova is under the GNU General Public License, version 3 or later.\nIt contains:\n\n{list}");
    for (t, of) in &texts {
        let _ = write!(out, "\n{}\n{}\n\n{t}\n", "-".repeat(80), of.join(", "));
    }
    Ok(out)
}

/// Licence texts of a package, at its root and one level below for the code it carries.
fn notices_in(dir: &Path) -> Vec<String> {
    let named = |p: &Path| {
        let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        NOTICES.iter().any(|n| name.starts_with(n)) && !name.ends_with(".rs")
    };
    let files = |d: &Path| -> Vec<PathBuf> {
        let mut all: Vec<_> = std::fs::read_dir(d).into_iter().flatten().filter_map(|e| Some(e.ok()?.path())).collect();
        all.sort();
        all
    };
    let mut found: Vec<PathBuf> = Vec::new();
    for p in files(dir) {
        if p.is_dir() {
            found.extend(files(&p).into_iter().filter(|p| p.is_file() && (named(p) || dir_is_licences(p))));
        } else if named(&p) {
            found.push(p);
        }
    }
    found.iter().filter_map(|p| Some(std::fs::read_to_string(p).ok()?.trim().to_owned())).collect()
}

fn dir_is_licences(p: &Path) -> bool {
    p.parent().and_then(Path::file_name).is_some_and(|n| n.eq_ignore_ascii_case("licenses"))
}
