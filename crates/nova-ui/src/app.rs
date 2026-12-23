//! The application view: control bar, body, status bar and the settings window.
//!
//! The view edits the document through the history; each new revision is compiled into a
//! render plan and handed to the engine. Transport commands go straight to the engine queue.

use std::sync::Arc;

use egui::{Align, Layout, Ui};
use nova_core::history::History;
use nova_core::project::Project;
use nova_core::time::Ticks;
use nova_engine::capture::Entry;
use nova_engine::live::LiveEvent;
use nova_engine::plan::{Compiler, PlanUpdate, RenderOptions, RenderPlan};
use nova_engine::realtime::Command;
use nova_engine::render::Status;
use nova_io::audio::InputDevice;
use nova_io::midi::Wanted;
use nova_io::tape::{Bits, Reel, Setup};

use crate::keymap::{Action, Context, Keymap};
use crate::theme::{self, Theme};
use crate::{control_bar, settings, strings};

/// What the interface can see and ask of the audio device.
pub trait AudioPort {
    /// Queues a command for the engine. `false` if there is no device or the queue is full.
    fn send(&mut self, cmd: Command) -> bool;
    /// Latest engine status.
    fn status(&mut self) -> Status;
    /// Frees what the engine handed back. Called once per frame.
    fn collect(&mut self);
    /// The running device, or `None` when audio is off.
    fn device(&self) -> Option<DeviceStatus>;
    fn hosts(&self) -> Vec<String>;
    /// Output devices of `host`, and the default one.
    fn outputs(&self, host: &str) -> Result<(Vec<String>, Option<String>), String>;
    /// Input devices of `host`, and the default one.
    fn inputs(&self, host: &str) -> Result<(Vec<String>, Option<String>), String>;
    /// Peak of an input channel since the last call.
    fn input_peak(&self, channel: usize) -> f32;
    /// Where takes are written, and what the declared latencies leave out, in samples.
    fn set_recording(&mut self, setup: &Setup, error: i32);
    /// Files of the last take, or of the one in progress.
    fn reels(&mut self) -> Vec<Reel>;
    /// Clock at the end of the last take whose files are complete.
    fn take_ended(&self) -> Option<i64>;
    /// What went wrong while writing, once.
    fn tape_error(&mut self) -> Option<String>;
    fn caps(&self, choice: &AudioChoice) -> Result<DeviceCaps, String>;
    /// Reopens the device. `plan` builds the render plan for the new rate. On failure the
    /// previous device is restored when possible.
    fn apply(&mut self, choice: AudioChoice, plan: &dyn Fn(u32) -> PlanUpdate) -> Result<(), String>;
    fn choice(&self) -> AudioChoice;
    /// Plays a note now.
    fn play(&mut self, e: LiveEvent) -> bool;
    /// MIDI inputs and outputs there are.
    fn midi_ports(&self) -> (Vec<String>, Vec<String>);
    /// Names of the ports, by the numbers the engine knows them by.
    fn midi_names(&self) -> Arc<[String]>;
    fn want_midi(&mut self, wanted: &Wanted);
    /// What was received for controls since the last call.
    fn remote(&mut self) -> Vec<(u8, nova_core::midi::Message)>;
    /// What the clock that is followed said since the last call.
    fn sync(&mut self) -> Vec<(std::time::Instant, nova_core::sync::Sync)>;
    /// Tells the controllers where a control is.
    fn feedback(&mut self, channel: u8, m: nova_core::midi::Message);
    /// Next entry of the log of what was played.
    fn next_logged(&mut self) -> Option<Entry>;
}

/// The user's audio choices. `None` is the system default.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AudioChoice {
    pub host: Option<String>,
    pub output: Option<String>,
    pub input: InputDevice,
    pub rate: Option<u32>,
    pub buffer: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceCaps {
    pub rates: Vec<u32>,
    pub buffer: Option<(u32, u32)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeviceStatus {
    pub host: String,
    pub device: String,
    pub rate: u32,
    pub channels: u16,
    /// Requested buffer size, `None` when the server decides.
    pub buffer: Option<u32>,
    /// Frames in the last callback.
    pub frames: u32,
    pub output_latency_us: u32,
    /// Callback time over period, 0..=1 (and above when late).
    pub load: f32,
    pub dropouts: u32,
    pub input: Option<InputStatus>,
    /// Why there is no input, when one was wanted.
    pub input_error: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct InputStatus {
    pub device: String,
    pub channels: u16,
    pub frames: u32,
    pub latency_us: u32,
    /// From the sound that comes in to the sound that goes out with it, in samples.
    pub round_trip: u32,
}

/// State of the view that is not part of the document.
#[derive(Debug, Clone)]
pub struct ViewState {
    /// Insert marker: where Space starts playback.
    pub insert: Ticks,
    pub settings_open: bool,
    pub settings: settings::Cache,
    pub settings_tab: settings::Tab,
    /// The clip about to be sliced.
    pub slicing: Option<crate::slicing::Slicing>,
    /// What "Collect All and Save" takes, while it is asked.
    pub collect: Option<crate::collect::Collect>,
    /// Name of a new template.
    pub template: Option<String>,
    /// Unsaved changes were dealt with: the window closes.
    pub leaving: bool,
    /// Title of the window.
    title: String,
    /// Recent tap times, seconds.
    pub taps: Vec<f64>,
    /// Shown in the status bar.
    pub message: String,
    /// Where the project is saved, if it is.
    pub file: Option<std::path::PathBuf>,
    /// "Create Fades on Clip Edges" (a setting, not part of the document).
    pub edge_fades: bool,
    /// "Solo in Place" (a setting).
    pub solo_in_place: bool,
    /// Delay compensation (a setting).
    pub compensation: bool,
    /// "Chase MIDI Notes" (an option): notes already started sound when playback starts.
    pub chase_notes: bool,
    /// "MIDI Envelope Auto-Reset".
    pub auto_reset: bool,
    /// Warp of new files (settings).
    pub import: nova_engine::auto_warp::Import,
    /// Imported clips that wait for the analysis of their file.
    pub to_warp: Vec<nova_core::arrangement::PlacementId>,
    /// Bit depth of the recorded files.
    pub bits: Bits,
    pub record_as: nova_io::tape::Kind,
    /// "Driver Error Compensation", in milliseconds.
    pub driver_error: f32,
    /// The Info View is shown.
    pub info: bool,
    pub palette: Option<crate::palette::Palette>,
    pub shortcuts: crate::palette::Shortcuts,
    /// How the window looks (settings).
    pub display: crate::prefs::Display,
    /// Area that receives the keyboard: the last one clicked.
    pub focus: crate::keymap::Context,
}

impl Default for ViewState {
    fn default() -> Self {
        ViewState {
            leaving: false,
            insert: Ticks::ZERO,
            settings_open: false,
            settings: settings::Cache::default(),
            slicing: None,
            collect: None,
            template: None,
            title: String::new(),
            settings_tab: Default::default(),
            taps: Vec::new(),
            message: String::new(),
            file: None,
            edge_fades: true,
            solo_in_place: false,
            compensation: true,
            chase_notes: true,
            auto_reset: true,
            import: Default::default(),
            to_warp: Vec::new(),
            bits: Bits::default(),
            record_as: Default::default(),
            driver_error: 0.0,
            display: Default::default(),
            info: false,
            palette: None,
            shortcuts: Default::default(),
            focus: crate::keymap::Context::Arrangement,
        }
    }
}

pub struct Nova {
    pub history: History,
    pub keymap: Keymap,
    pub view: ViewState,
    pub arrange: crate::arrange::ArrangeState,
    pub clip_view: crate::clip_view::ClipViewState,
    pub notes: crate::note_editor::NoteEditor,
    pub automation: crate::automation::AutomationUi,
    pub live: crate::live::Live,
    pub remote: crate::remote::RemoteUi,
    pub sync: crate::sync::SyncUi,
    pub grooves: crate::grooves::GroovesUi,
    pub links: crate::links::LinksUi,
    pub recorder: crate::record::Recorder,
    pub mixer: crate::strip::MixerView,
    pub device_view: crate::device_view::DeviceViewState,
    pub plugins: crate::plugins::PluginHost,
    pub media: crate::media::Media,
    pub export: crate::export::Export,
    pub places: crate::places::Places,
    pub browser: crate::browser::Browser,
    pub missing: crate::missing::Missing,
    /// What is being done apart: nothing else is, meanwhile.
    pub work: Option<crate::work::Work>,
    pub asking: crate::ask::Asking,
    pub themes: crate::themes::Themes,
    pub audio: Box<dyn AudioPort>,
    pub status: Status,
    pub compiler: Compiler,
    sent_options: RenderOptions,
    sent_revision: Option<u64>,
    /// Tempo of the clock that is followed.
    sent_tempo: Option<f64>,
    sent_rate: u32,
    sent_media: u64,
    sent_rack: u64,
    sent_ports: Arc<[String]>,
    sent_take: Option<u64>,
    /// Version of the controls held while they are recorded.
    sent_held: u64,
    styled: bool,
    pub(crate) kept: crate::prefs::Kept,
    /// History revision at the last save.
    pub saved_revision: u64,
}

impl std::fmt::Debug for Nova {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Nova").field("view", &self.view).finish_non_exhaustive()
    }
}

/// Around and behind a pane.
fn pane_frame(ui: &Ui) -> egui::Frame {
    let th = Theme::current(ui.ctx());
    egui::Frame::NONE.fill(th.panel).outer_margin(theme::MARGIN).corner_radius(theme::RADIUS_PANE)
}

impl Nova {
    pub fn new(project: Project, audio: Box<dyn AudioPort>) -> Nova {
        Nova {
            history: History::new(project),
            keymap: Keymap::default(),
            view: ViewState::default(),
            arrange: crate::arrange::ArrangeState::default(),
            clip_view: crate::clip_view::ClipViewState::default(),
            notes: Default::default(),
            automation: Default::default(),
            live: Default::default(),
            remote: Default::default(),
            sync: Default::default(),
            grooves: Default::default(),
            links: Default::default(),
            recorder: Default::default(),
            mixer: Default::default(),
            device_view: Default::default(),
            plugins: Default::default(),
            media: crate::media::Media::default(),
            export: Default::default(),
            places: Default::default(),
            browser: Default::default(),
            missing: Default::default(),
            work: None,
            asking: Default::default(),
            themes: Default::default(),
            audio,
            status: Status::default(),
            compiler: Compiler::default(),
            sent_options: RenderOptions::default(),
            sent_revision: None,
            sent_tempo: None,
            sent_rate: 0,
            sent_media: 0,
            sent_rack: 0,
            sent_ports: Default::default(),
            sent_take: None,
            sent_held: 0,
            styled: false,
            kept: Default::default(),
            saved_revision: 0,
        }
    }

    pub fn project(&self) -> &Project {
        self.history.project()
    }

    /// Changed since the last save.
    pub fn is_dirty(&self) -> bool {
        self.history.revision() != self.saved_revision
    }

    /// Device rate, or 48 kHz when audio is off (for plans compiled ahead of a device).
    pub fn rate(&self) -> u32 {
        self.audio.device().map_or(48_000, |d| d.rate)
    }

    pub fn plan_for(project: &Project) -> impl Fn(u32) -> PlanUpdate + '_ {
        move |rate| PlanUpdate::fresh(RenderPlan::compile(project, rate))
    }

    pub fn render_options(&self) -> RenderOptions {
        RenderOptions {
            edge_fades: self.view.edge_fades,
            solo_in_place: self.view.solo_in_place,
            compensation: self.view.compensation,
            chase_notes: self.view.chase_notes,
            auto_reset: self.view.auto_reset,
        }
    }

    /// The device was reopened with a new engine, which knows nothing of the last plans.
    pub fn engine_replaced(&mut self) {
        crate::record::engine_replaced(self);
        crate::preview::engine_replaced(self);
        self.compiler.engine_replaced();
        self.sent_revision = None;
    }

    /// Sends a new plan when the document, the settings or the device rate changed.
    fn sync_plan(&mut self) {
        crate::plugins::sync(self);
        let rate = self.rate();
        self.media.sync(self.history.project(), rate);
        self.media.poll();
        crate::commands::warp_imports(self);
        let opts = self.render_options();
        let ports = self.audio.midi_names();
        if self.sent_revision == Some(self.history.revision())
            && self.sent_rate == rate
            && self.sent_tempo == self.history.project().tempo.external
            && self.sent_media == self.media.version()
            && self.sent_rack == self.plugins.rack.version()
            && self.sent_options == opts
            && self.sent_ports == ports
            && self.sent_take == self.recorder.version()
            && self.sent_held == self.automation.version()
        {
            return;
        }
        if self.sent_media != self.media.version() || self.sent_rack != self.plugins.rack.version() {
            self.compiler.library_changed();
        }
        let mut library = self.media.library().clone();
        library.hosted = self.plugins.rack.hosted().clone();
        library.ports = ports.clone();
        let take = self.recorder.version();
        let project = self.recorder.preview().map_or(self.history.project(), |p| p);
        library.bases = self.plugins.rack.bases(project);
        let held = self.automation.held();
        let project = if held.is_empty() { project } else { &nova_core::automation::with_held(project, &held) };
        let update = self.compiler.compile(project, rate, &library, opts);
        if self.audio.send(Command::Plan(update.clone())) || self.audio.device().is_none() {
            self.compiler.sent(&update);
            self.recorder.sent(update.plan.tempo_id, &update.plan.tempo);
            self.sent_revision = Some(self.history.revision());
            self.sent_rate = rate;
            self.sent_tempo = self.history.project().tempo.external;
            self.sent_media = self.media.version();
            self.sent_rack = self.plugins.rack.version();
            self.sent_options = opts;
            self.sent_ports = ports;
            self.sent_take = take;
            self.sent_held = self.automation.version();
        }
    }

    /// The position shown in the control bar: playback position while playing, else the
    /// insert marker.
    pub fn shown_position(&self) -> Ticks {
        if self.status.playing { self.status.position } else { self.view.insert }
    }

    /// `now`: when the key was pressed, zero for a button.
    pub fn act(&mut self, action: Action, now: f64) {
        match action {
            Action::PlayStop => {
                if self.status.playing {
                    self.audio.send(Command::Stop);
                } else {
                    crate::record::play(self, self.view.insert, self.status.recording);
                }
            }
            Action::Continue => {
                let cmd = if self.status.playing { Command::Stop } else { Command::Resume };
                self.audio.send(cmd);
            }
            Action::BackToStart => self.locate(self.project().song_start),
            Action::Follow => {
                self.arrange.follow.on = !self.arrange.follow.on;
                self.arrange.follow.paused = false;
            }
            Action::GlobalQuantization(q) => {
                self.history.edit(strings::UNDO_QUANTIZATION, |p| p.quantization = q);
            }
            Action::Metronome => {
                self.history.edit(strings::UNDO_METRONOME, |p| p.metronome.on = !p.metronome.on);
            }
            Action::Undo => {
                self.view.message = match self.history.undo_label() {
                    Some(l) => strings::undo_named(l),
                    None => strings::NOTHING_TO_UNDO.to_owned(),
                };
                self.history.undo();
            }
            Action::Redo => {
                self.view.message = match self.history.redo_label() {
                    Some(l) => strings::redo_named(l),
                    None => strings::NOTHING_TO_REDO.to_owned(),
                };
                self.history.redo();
            }
            Action::Settings => {
                self.view.settings_open = !self.view.settings_open;
                self.view.settings = settings::Cache::default();
            }
            Action::New => crate::files::new(self),
            Action::Open => crate::files::open_dialog(self),
            Action::Save => crate::files::save(self, false),
            Action::SaveAs => crate::files::save(self, true),
            Action::SaveCopy => crate::files::save_copy(self),
            Action::CollectAll => crate::collect::ask(self),
            Action::SaveDefault => crate::places::save_template(self, None),
            Action::SaveTemplate => self.view.template = Some(String::new()),
            Action::Export => crate::export::ask(self),
            Action::ToggleBrowser => {
                self.browser.open = !self.browser.open;
                self.view.focus = if self.browser.open { Context::Browser } else { Context::Arrangement };
            }
            Action::FocusBrowser => (self.browser.open, self.view.focus) = (true, Context::Browser),
            Action::SearchBrowser => {
                (self.browser.open, self.browser.to_search) = (true, true);
                self.view.focus = Context::Browser;
                // A search that starts looks everywhere.
                if self.browser.query.is_open() {
                    self.browser.go(nova_library::Place::All);
                }
            }
            Action::BrowserBack | Action::BrowserForward => self.browser.step(action == Action::BrowserBack),
            Action::MidiMap => crate::remote::toggle(self, crate::remote::Mode::Midi),
            Action::KeyMap => crate::remote::toggle(self, crate::remote::Mode::Keys),
            Action::GroovePool => crate::grooves::toggle(self),
            Action::InfoView => self.view.info = !self.view.info,
            Action::CommandPalette => self.view.palette = Some(Default::default()),
            Action::FullClipView => {
                let v = &mut self.clip_view;
                v.full = !(v.full && v.open);
                v.open = true;
                self.view.focus = Context::Clip;
            }
            Action::ToggleClipView => {
                self.clip_view.open = !self.clip_view.open;
                self.view.focus = Context::Arrangement;
            }
            Action::ToggleDeviceView => {
                self.device_view.open = !self.device_view.open;
                self.view.focus = if self.device_view.open { Context::Device } else { Context::Arrangement };
            }
            Action::SwapDetail => {
                let device = !self.device_view.open;
                (self.device_view.open, self.clip_view.open) = (device, !device);
                self.view.focus = if device { Context::Device } else { Context::Clip };
            }
            Action::Record => crate::record::toggle(self, false),
            Action::RecordOther => crate::record::toggle(self, true),
            Action::CaptureMidi => crate::record::capture(self),
            Action::ComputerKeyboard => crate::live::toggle_keyboard(self),
            Action::AutomationMode | Action::DrawMode => {
                crate::automation_lane::run(self, action, Some(now).filter(|t| *t > 0.0));
            }
            Action::PluginWindows => self.plugins.toggle_all_windows(),
            Action::ToggleMixer => self.mixer.open = !self.mixer.open,
            Action::ScaleUp => self.view.display.zoom(1.0),
            Action::ScaleDown => self.view.display.zoom(-1.0),
            Action::MixerIo => self.mixer.io = !self.mixer.io,
            Action::MixerSends => self.mixer.sends = !self.mixer.sends,
            Action::MixerReturns => self.mixer.returns = !self.mixer.returns,
            other if self.view.focus == Context::Clip && crate::clip_view::run(self, other) => {}
            other if self.view.focus == Context::Device && crate::device_view::run(self, other) => {}
            other if self.view.focus == Context::Browser && crate::browser::run(self, other) => {}
            other => crate::commands::run(self, other),
        }
    }

    /// Moves the insert marker; playback, if running, jumps there too.
    pub fn locate(&mut self, to: Ticks) {
        self.view.insert = to.max(Ticks::ZERO);
        self.audio.send(Command::Locate(self.view.insert));
    }

    /// Height of the lanes area of the arrangement, for "fit height".
    pub fn arrange_height(&self) -> f32 {
        self.arrange.lanes_height()
    }

    /// The Device View and, above it, the Clip View.
    fn details(&mut self, ui: &mut Ui) {
        let pane = pane_frame(ui);
        let full = self.clip_view.open && self.clip_view.full;
        if self.device_view.open && !full {
            egui::Panel::bottom("device-view")
                .exact_size(self.device_view.height + 2.0 * theme::MARGIN)
                .resizable(false)
                .show_separator_line(false)
                .frame(pane)
                .show(ui, |ui| crate::widgets::pane(ui, |ui| crate::device_view::show(self, ui)));
        }
        if self.clip_view.open && !full {
            egui::Panel::bottom("clip-view")
                .exact_size(self.clip_view.height + 2.0 * theme::MARGIN)
                .resizable(false)
                .show_separator_line(false)
                .frame(pane)
                .show(ui, |ui| crate::widgets::pane(ui, |ui| crate::clip_view::show(self, ui)));
        }
    }

    pub fn full_screen(&self, ctx: &egui::Context) {
        let on = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!on));
    }

    /// Draws the whole window.
    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if !self.styled {
            // Fonts take effect on the next frame: draw nothing until then.
            theme::install(&ctx);
            crate::prefs::dress(self, &ctx);
            self.styled = true;
            ctx.request_repaint();
            return;
        }
        crate::prefs::dress(self, &ctx);
        let now = ctx.input(|i| i.time);
        crate::keymap::clipboard(&ctx);
        crate::palette::capture(self, &ctx);
        crate::remote::update(self, &ctx);
        crate::live::keyboard(self, &ctx);
        let actions = if self.work.is_none() && self.view.palette.is_none() && !self.asking.busy() {
            self.keymap.triggered(&ctx, self.view.focus)
        } else {
            Vec::new()
        };
        crate::links::update(self);
        for a in actions {
            if a == Action::FullScreen {
                self.full_screen(&ctx);
            } else {
                self.act(a, now);
                crate::links::follow(self);
            }
        }
        self.audio.collect();
        self.status = self.audio.status();
        crate::sync::update(self);
        crate::record::update(self);
        crate::automation::update(self);
        crate::automation::draw_key(self, &ctx);
        crate::plugins::update(self, &ctx);
        crate::missing::update(self, &ctx);
        crate::places::update(self);
        crate::browser::update(self, &ctx);
        self.title(&ctx);
        if ctx.input(|i| i.viewport().close_requested()) && !crate::files::may_close(self) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        } else if self.view.leaving {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.arrange.start_frame();
        self.automation.rows.clear();
        crate::strip::update(self, ctx.input(|i| i.stable_dt));
        let th = Theme::current(&ctx);
        let pane = pane_frame(ui);

        egui::Panel::top("control-bar")
            .exact_size(theme::CONTROL_BAR_HEIGHT)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(th.window).inner_margin(egui::Margin::symmetric(theme::GRID as i8 * 2, 0)))
            .show(ui, |ui| control_bar::show(self, ui));
        egui::Panel::bottom("status-bar")
            .exact_size(theme::STATUS_BAR_HEIGHT)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(th.window).inner_margin(egui::Margin::symmetric(theme::GRID as i8 * 2, 0)))
            .show(ui, |ui| self.status_bar(ui));
        if self.remote.mode.is_some() {
            egui::Panel::left("mappings")
                .exact_size(self.browser.width + 2.0 * theme::MARGIN)
                .resizable(false)
                .show_separator_line(false)
                .frame(pane)
                .show(ui, |ui| crate::widgets::pane(ui, |ui| crate::remote::panel(self, ui)));
        } else if self.browser.open {
            egui::Panel::left("browser")
                .exact_size(self.browser.width + 2.0 * theme::MARGIN)
                .resizable(false)
                .show_separator_line(false)
                .frame(pane)
                .show(ui, |ui| crate::widgets::pane(ui, |ui| crate::browser_view::show(self, ui)));
        }
        let full = self.clip_view.open && self.clip_view.full;
        if self.view.info && !full {
            let open = |on: bool, h: f32| if on { h } else { 0.0 };
            let (device, clip) = (&self.device_view, &self.clip_view);
            let height = open(device.open, device.height) + open(clip.open, clip.height);
            let height = height + 2.0 * theme::MARGIN * f32::from(u8::from(device.open) + u8::from(clip.open));
            egui::Panel::bottom("detail")
                .exact_size(height.max(crate::info::MIN_HEIGHT + 2.0 * theme::MARGIN))
                .resizable(false)
                .show_separator_line(false)
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    egui::Panel::left("info")
                        .exact_size(crate::info::WIDTH + 2.0 * theme::MARGIN)
                        .resizable(false)
                        .show_separator_line(false)
                        .frame(pane)
                        .show(ui, |ui| crate::widgets::pane(ui, crate::info::show));
                    self.details(ui);
                });
        } else {
            self.details(ui);
        }
        if self.mixer.open && !full {
            egui::Panel::bottom("mixer")
                .exact_size(self.mixer.height + 2.0 * theme::MARGIN)
                .resizable(false)
                .show_separator_line(false)
                .frame(pane)
                .show(ui, |ui| {
                    let rect = ui.max_rect();
                    if crate::widgets::pressed_in(ui, rect) {
                        // Track commands act on the selected strips.
                        self.view.focus = Context::Arrangement;
                    }
                    crate::widgets::pane(ui, |ui| crate::mixer_view::show(self, ui));
                });
        }
        egui::CentralPanel::default().frame(pane).show(ui, |ui| {
            let rect = ui.max_rect();
            if full {
                self.arrange.hidden();
                return crate::widgets::pane(ui, |ui| crate::clip_view::show(self, ui));
            }
            if crate::widgets::pressed_in(ui, rect) {
                self.view.focus = Context::Arrangement;
            }
            crate::widgets::pane(ui, |ui| crate::arrange::show(self, ui, rect));
        });
        crate::browser::drop(self, ui);
        crate::browser_view::ghost(self, ui);
        crate::browser_view::window(self, &ctx);
        if self.view.settings_open {
            settings::window(self, &ctx);
        }
        crate::palette::window(self, &ctx);
        crate::slicing::window(self, &ctx);
        crate::export::window(self, &ctx);
        crate::collect::window(self, &ctx);
        crate::places::window(self, &ctx);
        crate::missing::window(self, &ctx);
        crate::work::window(self, &ctx);
        crate::ask::window(self, &ctx);
        crate::live::update(self, &ctx);
        crate::prefs::update(self, &ctx);
        self.sync_plan();
        if self.status.playing || self.audio.device().is_some() || self.media.busy() > 0 || self.browser.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    /// The name of the project, in the title of the window.
    fn title(&mut self, ctx: &egui::Context) {
        let name = self.view.file.as_ref().and_then(|f| f.file_stem()).map(|n| n.to_string_lossy());
        let title = strings::window_title(name.as_deref(), self.is_dirty());
        if self.view.title != title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.view.title = title;
        }
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        let th = Theme::current(ui.ctx());
        ui.horizontal_centered(|ui| {
            let msg = match self.audio.device().and_then(|d| d.error) {
                Some(e) => strings::audio_error(&e),
                None if self.plugins.scanning().is_some_and(|(_, of)| of > 0) => {
                    let (n, of) = self.plugins.scanning().unwrap_or_default();
                    strings::scanning(n, of)
                }
                None if self.media.busy() > 0 => strings::decoding(self.media.busy()),
                None => self.view.message.clone(),
            };
            crate::missing::warning(self, ui);
            ui.label(egui::RichText::new(msg).color(th.text2).font(theme::body(theme::SIZE_SMALL)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (action, on, name, tip) in [
                    (Action::ToggleDeviceView, self.device_view.open, strings::DEVICE_VIEW, strings::DEVICE_VIEW_TIP),
                    (Action::ToggleClipView, self.clip_view.open, strings::CLIP_VIEW, strings::CLIP_VIEW_TIP),
                    (Action::ToggleMixer, self.mixer.open, strings::MIXER, strings::MIXER_TIP),
                    (Action::ToggleBrowser, self.browser.open, strings::BROWSER, strings::BROWSER_TIP),
                    (Action::InfoView, self.view.info, strings::INFO_VIEW, strings::INFO_VIEW_TIP),
                ] {
                    let tip = match self.keymap.shortcut(action) {
                        Some(k) => format!("{tip} ({k})"),
                        None => tip.to_owned(),
                    };
                    let text = egui::RichText::new(name).font(theme::body(theme::SIZE_SMALL));
                    if ui.selectable_label(on, text).on_hover_text(tip).clicked() {
                        self.act(action, 0.0);
                    }
                }
                let text = match self.audio.device() {
                    Some(d) => format!(
                        "{} · {} · {} {} · {} {}",
                        d.host,
                        d.device,
                        d.rate,
                        strings::HZ,
                        d.frames,
                        strings::SAMPLES
                    ),
                    None => strings::AUDIO_OFF.to_owned(),
                };
                ui.label(egui::RichText::new(text).color(th.text3).font(theme::mono(theme::SIZE_SMALL)));
            });
        });
    }
}
