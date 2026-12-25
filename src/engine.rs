//! What the window knows about the boost. The work itself happens elsewhere:
//! on a thread in Windows, in a separate process with admin rights on Linux.

use crate::core::{Event, LogKind, Matched, Status};
use std::sync::{Arc, Mutex, MutexGuard};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::Engine;
#[cfg(windows)]
pub use windows::Engine;

/// Lines kept for the window. The log file has all of them.
const LOG_LINES: usize = 500;

#[derive(Clone, PartialEq, Default)]
pub struct Snapshot {
    pub status: Status,
    pub on: bool,
    pub busy: bool,
    pub matched: Matched,
    pub plan: Option<String>,
    pub notice: Option<Notice>,
    /// Original values that can be put back.
    pub saved: usize,
    pub log: Arc<Vec<LogLine>>,
    /// Lines from the window that still have to go into the log.
    notes: Vec<String>,
}

#[derive(Clone, PartialEq)]
pub struct Notice {
    pub text: String,
    pub error: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct LogLine {
    pub time: String,
    pub kind: LogKind,
    pub text: String,
}

pub fn add_line(lines: &mut Arc<Vec<LogLine>>, line: LogLine) {
    let lines = Arc::make_mut(lines);
    if lines.len() >= LOG_LINES {
        lines.drain(..LOG_LINES / 5);
    }
    lines.push(line);
}

fn lock(m: &Mutex<Snapshot>) -> MutexGuard<'_, Snapshot> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What to tell the user when the boost ended by itself, and whether that is
/// an error.
pub fn describe(event: Event) -> (String, bool) {
    match event {
        Event::LowBattery(p) => {
            let hint = if p <= 20 { " Plug in soon." } else { "" };
            (format!("Stopped at {p}% battery. Your normal settings are back.{hint}"), false)
        }
        Event::UnknownCharge => (
            "Stopped because the battery level can't be read. Your normal settings are back.".into(),
            false,
        ),
        Event::Failed(e) => (format!("Stopped. {e}"), true),
    }
}
