use std::{ffi::OsString, io};

pub use crate::constants::EventType;
use crate::matcher::MatchResult;

/// Coordinator events. `S` is the terminal's search-request type.
pub enum Event<S = ()> {
    ReadNew,
    ReadFin(Option<OsString>),
    SearchNew(S),
    SearchProgress(f32),
    SearchFin(MatchResult),
    Ready,
    Quit(QuitSignal),
}

impl<S> Event<S> {
    pub fn event_type(&self) -> EventType {
        match self {
            Self::ReadNew => EventType::ReadNew,
            Self::ReadFin(_) => EventType::ReadFin,
            Self::SearchNew(_) => EventType::SearchNew,
            Self::SearchProgress(_) => EventType::SearchProgress,
            Self::SearchFin(_) => EventType::SearchFin,
            Self::Ready => EventType::Ready,
            Self::Quit(_) => EventType::Quit,
        }
    }
}

impl<S> sif_util::eventbox::Event for Event<S> {
    type Key = EventType;

    fn key(&self) -> Self::Key {
        self.event_type()
    }
}

#[derive(Debug)]
pub struct QuitSignal {
    pub code: i32,
    pub err: Option<io::Error>,
}

#[derive(Debug)]
pub struct ReloadCommand {
    pub command: OsString,
    pub temp_files: Vec<std::path::PathBuf>,
    pub environ: Option<Vec<OsString>>,
    pub sync: bool,
}

impl ReloadCommand {
    pub fn cleanup(&mut self) {
        crate::functions::remove_files(&self.temp_files);
        self.temp_files.clear();
    }
}
