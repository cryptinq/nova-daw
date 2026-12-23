<div align="center">

<img src="packaging/icons/256x256.png" width="112" alt="Nova logo">

# Nova

**A desktop digital audio workstation, written in Rust.**

Linux · macOS · Windows

[![CI](https://github.com/cryptinq/nova-daw/actions/workflows/ci.yml/badge.svg)](https://github.com/cryptinq/nova-daw/actions/workflows/ci.yml)

[Features](#features) · [Install](#install) · [Shortcuts](#shortcuts) · [Development](#development) · [Status](#status)

<img src="crates/nova-ui/tests/snapshots/song_devices.png" alt="The arrangement, with the browser on the left and the devices of a track below">

</div>

Nova is a timeline-based DAW for recording, editing, arranging and mixing audio and MIDI. It follows
the workflow of the Arrangement View of Ableton Live 12, down to the keyboard shortcuts, with an
interface and an audio engine of its own.

## Features

**Arrange and record**
- Audio and MIDI tracks, groups, up to 12 returns, linked-track editing, locators, tempo and time signature changes
- Multitrack recording, punch in and out, count-in, take lanes and comping, Capture MIDI
- Track and clip automation, with curves
- Freeze, flatten and bounce

**Audio**
- Warping with Beats, Tones, Texture, Re-Pitch, Complex and Complex Pro, with automatic tempo detection
- Slicing to a new MIDI track, audio quantization, grooves
- Imports WAV, AIFF, FLAC, MP3, AAC and Ogg; exports WAV, AIFF and FLAC

**MIDI**
- Note editor with velocity, chance and release lanes, scales, and tools that transform or generate notes
- MIDI file import and export, MIDI clock in and out, MIDI and key mapping

**Devices and plug-ins**
- Instruments: Synth, Sampler, Drum Rack
- Audio effects: 8-Band EQ, Compressor, Filter, Delay, Reverb, Saturator, Limiter, Utility
- MIDI effects: Arpeggiator, Chord, Note Length, Pitch, Random, Scale, Velocity
- Nested racks with zones, 16 macros and variations
- VST3 plug-ins, scanned in separate processes, with sidechain, multiple outputs and latency compensation

**Workspace**
- Browser with search, tags, preview and hot-swap
- Dark, light and custom themes, and import of Live themes (`.ask`)
- Command palette and editable shortcuts

<table>
  <tr>
    <td width="50%"><img src="crates/nova-ui/tests/snapshots/song_mixer.png" alt="The mixer below the arrangement"></td>
    <td width="50%"><img src="crates/nova-ui/tests/snapshots/song_notes.png" alt="The note editor below the arrangement"></td>
  </tr>
  <tr>
    <td align="center">Mixer</td>
    <td align="center">Note editor</td>
  </tr>
</table>

## Install

There are no published builds yet, so Nova has to be built from source. You need
[Rust](https://rustup.rs) (the right version is picked up from `rust-toolchain.toml`) and a C++ compiler.

On Ubuntu or Debian, install these packages first:

```sh
sudo apt install build-essential pkg-config libasound2-dev libxkbcommon-dev libwayland-dev \
    libxcb1-dev libdbus-1-dev libjack-jackd2-dev libpipewire-0.3-dev
```

Then build and run:

```sh
git clone https://github.com/cryptinq/nova-daw.git
cd nova-daw
cargo run --release -p nova-app
```

To make installers for the current system:

```sh
cargo install cargo-packager --version 0.11.8 --locked
cargo xtask package
```

They are written to `target/package`: `.deb` and AppImage on Linux, `.dmg` on macOS, `.exe` on Windows.

## Shortcuts

On macOS, use <kbd>Cmd</kbd> for <kbd>Ctrl</kbd> and <kbd>Option</kbd> for <kbd>Alt</kbd>.

| Keys | Action |
|---|---|
| <kbd>Space</kbd> | Play or stop |
| <kbd>F9</kbd> | Record |
| <kbd>Ctrl</kbd>+<kbd>T</kbd> | New audio track |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>T</kbd> | New MIDI track |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Split |
| <kbd>Ctrl</kbd>+<kbd>J</kbd> | Consolidate |
| <kbd>Ctrl</kbd>+<kbd>D</kbd> | Duplicate |
| <kbd>Ctrl</kbd>+<kbd>L</kbd> | Loop the selection |
| <kbd>A</kbd> | Show automation |
| <kbd>B</kbd> | Draw mode |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>B</kbd> | Show or hide the browser |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>M</kbd> | Show or hide the mixer |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>R</kbd> | Export |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> | Command palette, which finds every other command |

## Development

| Command | What it does |
|---|---|
| `cargo xtask check` | Formatting, Clippy, tests and dependency licences |
| `cargo xtask snap` | Regenerates the interface snapshots and lists those that changed |
| `cargo run --release -p nova-cli -- render song.nova out.wav` | Renders a project without the interface |
| `cargo run --release -p nova-cli -- plugins --smoke` | Tests the installed plug-ins |

On Linux, prefix heavy `cargo` commands with `tools/contained` to cap their memory at 8 GB.
`cargo xtask` already does it.

| Crate | Role |
|---|---|
| `nova-core` | Document, musical time, editing, history |
| `nova-dsp` | Warping, built-in devices, analysis |
| `nova-engine` | Render plan, transport, scheduling, offline rendering |
| `nova-io` | Audio and MIDI ports, decoding, recording, export |
| `nova-plugins` | Plug-in hosting and scanning |
| `nova-project` | Project files and folders |
| `nova-library` | Index behind the browser |
| `nova-ui` | Interface |
| `nova-app` | Desktop application |
| `nova-cli` | Command-line rendering and benchmarks |

The design documents are in French: [architecture](docs/architecture.md),
[expected behaviour](docs/spec), [decisions](docs/decisions) and [plan](docs/plan.md).

## Status

Nova is at version 0.1.0. Keep backups of your projects.

| System | State |
|---|---|
| Linux | Main platform. Packages tested on Ubuntu 22.04 and 24.04 |
| Windows | Tests pass, and the installer runs under Wine. The application has not been tried by hand on Windows yet |
| macOS | Tests pass. The application has not been packaged or tried by hand yet |

Session View, Max for Live, video, Ableton Link, CLAP, Audio Units, ARA and `.als` import are not supported.

## License

Nova is free software under the [GPL-3.0-or-later](LICENSE). The bundled Inter font is under the
[SIL Open Font License](crates/nova-ui/assets/fonts/OFL.txt).

Nova is an independent project, not affiliated with or endorsed by Ableton or Steinberg. Ableton and
Live are trademarks of Ableton AG. VST is a trademark of Steinberg Media Technologies GmbH.
