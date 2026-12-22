//! Undo history. Every change to the document goes through [`History::edit`].
//!
//! Steps store whole snapshots of the project: the document is small in this phase and a
//! snapshot cannot get out of step with the code that made the change. A gesture (a drag on a
//! field, for instance) merges all its changes into one step.

use crate::project::Project;

#[derive(Debug, Clone)]
struct Step {
    label: &'static str,
    before: Project,
}

#[derive(Debug, Clone, Default)]
pub struct History {
    project: Project,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Open gesture: the label and whether a step was already pushed for it.
    gesture: Option<(&'static str, bool)>,
    /// Bumped on every change, so views know when to recompile.
    revision: u64,
}

impl History {
    pub fn new(project: Project) -> History {
        History { project, ..Default::default() }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Applies `f` as one undoable step named `label`. Inside a gesture, all edits merge into
    /// the gesture's step. A change that leaves the project equal is not recorded.
    pub fn edit(&mut self, label: &'static str, f: impl FnOnce(&mut Project)) {
        let before = self.project.clone();
        f(&mut self.project);
        crate::lead::refresh(&mut self.project);
        crate::rack::refresh(&mut self.project);
        if self.project == before {
            return;
        }
        self.revision += 1;
        self.redo.clear();
        match &mut self.gesture {
            Some((_, true)) => {}
            Some((glabel, pushed)) => {
                *pushed = true;
                self.undo.push(Step { label: glabel, before });
            }
            None => self.undo.push(Step { label, before }),
        }
    }

    /// Completes past changes with what has just been computed about them, such as the warp
    /// markers of an imported file: there is nothing more to undo. `f` runs on every state.
    pub fn amend(&mut self, f: impl Fn(&mut Project)) {
        let f = |p: &mut Project| {
            f(p);
            crate::lead::refresh(p);
            crate::rack::refresh(p);
        };
        f(&mut self.project);
        self.undo.iter_mut().chain(&mut self.redo).for_each(|s| f(&mut s.before));
        self.revision += 1;
    }

    /// The song goes at the tempo of a clock, or at its own again. That is not a change of the
    /// document: nothing to undo or to save.
    pub fn follow_tempo(&mut self, bpm: Option<f64>) {
        self.project.tempo.external = bpm;
        self.undo.iter_mut().chain(&mut self.redo).for_each(|s| s.before.tempo.external = bpm);
    }

    pub fn begin_gesture(&mut self, label: &'static str) {
        self.gesture = Some((label, false));
    }

    pub fn in_gesture(&self) -> bool {
        self.gesture.is_some()
    }

    /// A gesture that comes back to where it started leaves no step.
    pub fn end_gesture(&mut self) {
        if let Some((_, true)) = self.gesture.take()
            && self.undo.last().is_some_and(|s| s.before == self.project)
        {
            self.undo.pop();
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Label of the step `undo` would revert.
    pub fn undo_label(&self) -> Option<&'static str> {
        self.undo.last().map(|s| s.label)
    }

    pub fn redo_label(&self) -> Option<&'static str> {
        self.redo.last().map(|s| s.label)
    }

    pub fn undo(&mut self) -> bool {
        self.gesture = None;
        let Some(step) = self.undo.pop() else { return false };
        let after = std::mem::replace(&mut self.project, step.before);
        self.redo.push(Step { label: step.label, before: after });
        self.revision += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        self.gesture = None;
        let Some(step) = self.redo.pop() else { return false };
        let before = std::mem::replace(&mut self.project, step.before);
        self.undo.push(Step { label: step.label, before });
        self.revision += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_round_trip() {
        let mut h = History::new(Project::default());
        h.edit("Change Tempo", |p| p.tempo.bpm = 90.0);
        h.edit("Metronome", |p| p.metronome.on = true);
        assert!(h.undo());
        assert!(!h.project().metronome.on);
        assert_eq!(h.project().tempo.bpm, 90.0);
        assert!(h.undo());
        assert_eq!(h.project().tempo.bpm, 120.0);
        assert!(!h.undo());
        assert!(h.redo());
        assert_eq!(h.project().tempo.bpm, 90.0);
        assert_eq!(h.redo_label(), Some("Metronome"));
    }

    #[test]
    fn a_gesture_is_one_step() {
        let mut h = History::new(Project::default());
        h.begin_gesture("Change Tempo");
        for bpm in [121.0, 125.0, 133.0] {
            h.edit("ignored", |p| p.tempo.bpm = bpm);
        }
        h.end_gesture();
        assert_eq!(h.undo_label(), Some("Change Tempo"));
        h.undo();
        assert_eq!(h.project().tempo.bpm, 120.0);
        assert!(!h.can_undo());
    }

    #[test]
    fn what_is_computed_later_is_in_every_state() {
        let mut h = History::new(Project::default());
        h.edit("Change Tempo", |p| p.tempo.bpm = 90.0);
        h.edit("Change Tempo", |p| p.tempo.bpm = 100.0);
        h.undo();
        h.amend(|p| {
            if p.tempo.bpm < 120.0 {
                p.metronome.on = true;
            }
        });
        assert!(h.project().metronome.on && h.redo() && h.project().metronome.on);
        assert!(h.undo() && h.undo() && !h.project().metronome.on && !h.can_undo());
    }

    #[test]
    fn no_op_edits_are_not_recorded() {
        let mut h = History::new(Project::default());
        h.edit("Change Tempo", |p| p.tempo.bpm = 120.0);
        assert!(!h.can_undo());
    }
}
