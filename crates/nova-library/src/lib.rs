//! Index of the files the browser shows (`docs/spec/11-navigateur-projets-export.md`): kept in
//! SQLite, in step with the folders, searched in memory. All of the work is done on a thread.
#![forbid(unsafe_code)]

mod index;
pub mod item;
pub mod tags;

pub use index::{Classify, Folder, Index, Probe, Snapshot};
pub use item::{Item, Kind, Place, Query, search};
