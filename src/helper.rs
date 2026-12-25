//! The part that runs as root on Linux. The window starts it through polkit
//! and talks to it over its input and output. It only knows three commands,
//! and it puts everything back when the window goes away for any reason.

use crate::core::{Controller, LogKind, Matched};
use crate::engine::describe;
use crate::linux::{self, Linux};
use std::io::{BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

pub const FLAG: &str = "--helper";
pub const ENABLE: &str = "enable";
pub const DISABLE: &str = "disable";
/// Followed by a space and the percentage to stop at.
pub const STOP_AT: &str = "stop-at";
/// Exit code when another copy holds the settings.
pub const TAKEN: i32 = 3;

/// From the helper to the window, one per line.
#[derive(Clone, PartialEq, Debug)]
pub enum Message {
    Log(LogKind, String),
    /// A readable copy of the originals, for the window to save.
    Copy(String),
    State { on: bool, matched: Matched, saved: usize },
    Notice { text: String, error: bool },
    /// The last command is finished.
    Done,
}

const KINDS: [(LogKind, &str); 6] = [
    (LogKind::Info, "info"),
    (LogKind::Created, "created"),
    (LogKind::Changed, "changed"),
    (LogKind::Deleted, "deleted"),
    (LogKind::Restored, "restored"),
    (LogKind::Failed, "failed"),
];

impl Message {
    pub fn encode(&self) -> String {
        let safe = |t: &str| t.replace('\\', r"\\").replace('\n', r"\n").replace('\t', r"\t");
        match self {
            Message::Log(kind, text) => {
                let kind = KINDS.iter().find(|k| k.0 == *kind).map_or("info", |k| k.1);
                format!("log\t{kind}\t{}", safe(text))
            }
            Message::Copy(text) => format!("copy\t{}", safe(text)),
            Message::State { on, matched, saved } => {
                format!("state\t{on}\t{}\t{}\t{saved}", matched.done, matched.total)
            }
            Message::Notice { text, error } => format!("notice\t{error}\t{}", safe(text)),
            Message::Done => "done".into(),
        }
    }

    pub fn decode(line: &str) -> Option<Message> {
        Some(match line.split('\t').collect::<Vec<_>>()[..] {
            ["log", kind, text] => Message::Log(KINDS.iter().find(|k| k.1 == kind)?.0, plain(text)),
            ["copy", text] => Message::Copy(plain(text)),
            ["state", on, done, total, saved] => Message::State {
                on: on.parse().ok()?,
                matched: Matched { done: done.parse().ok()?, total: total.parse().ok()? },
                saved: saved.parse().ok()?,
            },
            ["notice", error, text] => Message::Notice { text: plain(text), error: error.parse().ok()? },
            ["done"] => Message::Done,
            _ => return None,
        })
    }
}

/// Undoes the escapes of `encode`.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some(other) => other,
                None => break,
            },
            c => c,
        });
    }
    out
}

/// If the window is gone nobody reads this, which must not stop the helper.
fn send(message: &Message) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", message.encode());
    let _ = out.flush();
}

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

pub fn run() -> i32 {
    if linux::user_id() != 0 {
        eprintln!("The Fullcharge helper needs root. Start Fullcharge itself instead.");
        return 1;
    }
    // Only run programs from the system's own folders.
    std::env::set_var("PATH", "/usr/sbin:/usr/bin:/sbin:/bin");
    // SAFETY: the handler only stores to an atomic. The mask keeps the backup
    // from being writable by others.
    unsafe {
        libc::umask(0o022);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::signal(signal, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t);
        }
    }
    if !linux::hold_lock(Path::new("/run/fullcharge.lock")) {
        return TAKEN;
    }
    let log = |kind, text| send(&Message::Log(kind, text));
    let copy = |text: &str| {
        send(&Message::Copy(text.into()));
        Ok("the backup folder".to_string())
    };
    let mut controller = Controller::new(Linux::new(Box::new(log), Box::new(copy)));
    // Whatever happens in there, the settings go back afterwards.
    let _ = catch_unwind(AssertUnwindSafe(|| serve(&mut controller)));
    i32::from(controller.disable().is_err())
}

/// Works through commands until the window closes or the system shuts down.
fn serve(controller: &mut Controller<Linux>) {
    let (commands, inbox) = channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if commands.send(line).is_err() {
                break;
            }
        }
        // Dropping the sender here tells the loop that the window is gone.
    });
    let state = |c: &Controller<Linux>| Message::State { on: c.is_on(), matched: c.matched(), saved: c.saved() };
    send(&state(controller));
    let mut last_tick = Instant::now();
    while !STOP.load(Ordering::Relaxed) {
        // Short, because a signal does not end the wait.
        let command = match inbox.recv_timeout(Duration::from_millis(500)) {
            Ok(line) => line,
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                if last_tick.elapsed() >= Duration::from_secs(2) {
                    last_tick = Instant::now();
                    let before = controller.matched();
                    let event = controller.tick(&linux::status());
                    if event.is_some() || controller.matched() != before {
                        send(&state(controller));
                    }
                    if let Some(event) = event {
                        let (text, error) = describe(event);
                        send(&Message::Notice { text, error });
                    }
                }
                continue;
            }
        };
        if let Some((STOP_AT, percent)) = command.split_once(' ') {
            if let Ok(percent) = percent.parse() {
                controller.set_stop_at(percent);
            }
            continue;
        }
        let result = match command.as_str() {
            ENABLE => controller.enable(&linux::status()),
            DISABLE => controller.disable(),
            _ => continue,
        };
        send(&state(controller));
        if let Err(text) = result {
            send(&Message::Notice { text, error: true });
        }
        send(&Message::Done);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_trip() {
        for message in [
            Message::Log(LogKind::Changed, "a\tb\\n\nc".into()),
            Message::Copy("#!/bin/sh\necho 'x' > /y\n".into()),
            Message::State { on: true, matched: Matched { done: 3, total: 4 }, saved: 2 },
            Message::Notice { text: String::new(), error: true },
            Message::Done,
        ] {
            let line = message.encode();
            assert!(!line.contains('\n'));
            assert_eq!(Message::decode(&line), Some(message));
        }
        assert_eq!(Message::decode("nonsense"), None);
    }
}
