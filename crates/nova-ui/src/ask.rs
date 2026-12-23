//! Questions, and the file dialogs of the system.
//!
//! Neither holds the thread of the interface. A window that stops reading its events is ended
//! by GNOME once the mouse has moved over it for long enough (`docs/decisions/0036`), so what
//! follows an answer is given as a closure and runs when the answer comes.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use rfd::AsyncFileDialog;

use crate::app::Nova;
use crate::strings as s;
use crate::theme;

type Chosen = Box<dyn FnOnce(&mut Nova, PathBuf)>;
type Answered = Box<dyn FnOnce(&mut Nova, usize)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Open,
    Save,
    Folder,
}

struct Dialog {
    /// Not shown yet: the application does it, it has the window.
    ask: Option<(Kind, AsyncFileDialog)>,
    answer: Option<Receiver<Option<PathBuf>>>,
    then: Chosen,
}

struct Question {
    text: &'static str,
    /// The first is the default one, the last is for Escape.
    answers: &'static [&'static str],
    then: Answered,
}

#[derive(Default)]
pub struct Asking {
    dialog: Option<Dialog>,
    question: Option<Question>,
}

impl std::fmt::Debug for Asking {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asking").field("dialog", &self.dialog.is_some()).field("question", &self.text()).finish()
    }
}

impl Asking {
    /// Nothing else is done until there is an answer.
    pub fn busy(&self) -> bool {
        self.dialog.is_some() || self.question.is_some()
    }

    /// What is asked.
    pub fn text(&self) -> Option<&'static str> {
        self.question.as_ref().map(|q| q.text)
    }
}

/// A file or a folder; `then` runs only when one is chosen.
pub fn path(nova: &mut Nova, kind: Kind, ask: AsyncFileDialog, then: impl FnOnce(&mut Nova, PathBuf) + 'static) {
    nova.asking.dialog = Some(Dialog { ask: Some((kind, ask)), answer: None, then: Box::new(then) });
}

pub fn folder(nova: &mut Nova, then: impl FnOnce(&mut Nova, PathBuf) + 'static) {
    path(nova, Kind::Folder, AsyncFileDialog::new(), then);
}

/// An audio file.
pub fn audio(nova: &mut Nova, then: impl FnOnce(&mut Nova, PathBuf) + 'static) {
    let ask = AsyncFileDialog::new().add_filter(s::AUDIO_FILES, &nova_io::decode::EXTENSIONS);
    path(nova, Kind::Open, ask, then);
}

/// `then` gets the index of the answer.
pub fn question(
    nova: &mut Nova,
    text: &'static str,
    answers: &'static [&'static str],
    then: impl FnOnce(&mut Nova, usize) + 'static,
) {
    nova.asking.question = Some(Question { text, answers, then: Box::new(then) });
}

/// Shows the dialog that waits, if any. `own` attaches it to the window.
pub fn open(nova: &mut Nova, own: impl FnOnce(AsyncFileDialog) -> AsyncFileDialog) {
    let Some(d) = &mut nova.asking.dialog else { return };
    let Some((kind, ask)) = d.ask.take() else { return };
    let ask = own(ask);
    // Made here, on the main thread, as macOS wants; waited for elsewhere.
    let wait: std::pin::Pin<Box<dyn Future<Output = Option<rfd::FileHandle>> + Send>> = match kind {
        Kind::Open => Box::pin(ask.pick_file()),
        Kind::Save => Box::pin(ask.save_file()),
        Kind::Folder => Box::pin(ask.pick_folder()),
    };
    let (tx, rx) = channel();
    d.answer = Some(rx);
    let spawned = std::thread::Builder::new().name("file dialog".into()).spawn(move || {
        // Nobody listens any more when the wait was cancelled.
        let _ = tx.send(pollster::block_on(wait).map(|f| f.path().to_path_buf()));
    });
    if let Err(e) = spawned {
        nova.asking.dialog = None;
        nova.view.message = e.to_string();
    }
}

/// Ends the dialog with this answer.
pub fn chosen(nova: &mut Nova, path: Option<PathBuf>) {
    if let (Some(d), Some(p)) = (nova.asking.dialog.take(), path) {
        (d.then)(nova, p);
    }
}

pub fn answer(nova: &mut Nova, index: usize) {
    if let Some(q) = nova.asking.question.take() {
        (q.then)(nova, index);
    }
}

pub fn window(nova: &mut Nova, ctx: &egui::Context) {
    if let Some(d) = &nova.asking.dialog {
        let got = d.answer.as_ref().map(Receiver::try_recv);
        match got {
            Some(Ok(path)) => return chosen(nova, path),
            Some(Err(TryRecvError::Disconnected)) => return chosen(nova, None),
            _ => {}
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(30));
        let mut cancel = false;
        egui::Modal::new(egui::Id::unique("file-dialog")).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(s::CHOOSING);
                cancel = ui.button(s::CANCEL).clicked();
            });
        });
        if cancel {
            nova.asking.dialog = None;
        }
        return;
    }
    let Some(q) = &nova.asking.question else { return };
    let (last, mut picked) = (q.answers.len() - 1, None);
    let modal = egui::Modal::new(egui::Id::unique("question")).show(ctx, |ui| {
        ui.set_width(90.0 * theme::GRID);
        ui.label(egui::RichText::new(q.text).font(theme::body(theme::SIZE_LARGE)));
        ui.add_space(3.0 * theme::GRID);
        ui.horizontal(|ui| {
            for (i, a) in q.answers.iter().enumerate() {
                let b = if i == 0 { crate::widgets::main_button(ui, a) } else { ui.button(*a) };
                if b.clicked() {
                    picked = Some(i);
                }
            }
        });
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) && ui.memory(|m| m.focused().is_none()) {
            picked = Some(0);
        }
    });
    if let Some(i) = picked.or(modal.should_close().then_some(last)) {
        answer(nova, i);
    }
}
