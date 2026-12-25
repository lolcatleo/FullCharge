//! The window's side on Linux. It runs as the normal user, reads the battery
//! itself, and starts the helper when a setting has to change.

use super::{add_line, lock, LogLine, Notice, Snapshot};
use crate::core::{Controller, LogKind};
use crate::helper::{self, Message};
use crate::linux::{self, Linux};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const REFRESH: Duration = Duration::from_secs(2);

enum Event {
    SetOn(bool),
    StopAt(u8),
    Quit,
    Helper(Message),
    /// The helper closed its output, so it ended.
    HelperEnded,
}

struct Helper {
    process: Child,
    input: ChildStdin,
    /// It said something, so the user gave permission.
    ready: bool,
}

struct Worker {
    shared: Arc<Mutex<Snapshot>>,
    repaint: Box<dyn Fn() + Send>,
    events: Sender<Event>,
    helper: Option<Helper>,
    log_file: Option<File>,
    stop_at: u8,
}

/// Originals still waiting to be put back, according to the backup.
fn saved() -> usize {
    Controller::new(Linux::viewer()).saved()
}

impl Worker {
    fn update(&self, change: impl FnOnce(&mut Snapshot)) {
        let changed = {
            let mut s = lock(&self.shared);
            let before = s.clone();
            change(&mut s);
            *s != before
        };
        if changed {
            (self.repaint)();
        }
    }

    fn notify(&self, text: impl Into<String>, error: bool) {
        let notice = Notice { text: text.into(), error };
        self.update(|s| s.notice = Some(notice));
    }

    fn refresh(&mut self) {
        let notes = std::mem::take(&mut lock(&self.shared).notes);
        for note in notes {
            self.log(LogKind::Info, note);
        }
        let (status, plan) = (linux::status(), linux::plan_name());
        self.update(|s| {
            s.status = status;
            s.plan = plan;
        });
    }

    fn log(&mut self, kind: LogKind, text: String) {
        let time = linux::now().1;
        if self.log_file.is_none() {
            self.log_file = linux::new_file("log", "txt").ok().map(|(_, file)| file);
        }
        if let Some(file) = &mut self.log_file {
            let _ = writeln!(file, "{time}  {text}");
        }
        self.update(|s| add_line(&mut s.log, LogLine { time, kind, text }));
    }

    /// Starts the helper. The desktop asks for the password.
    fn start_helper(&mut self) -> Result<(), String> {
        let app = std::env::current_exe().map_err(|e| format!("Could not find the app itself: {e}"))?;
        let mut command = if linux::user_id() == 0 {
            Command::new(app)
        } else {
            let mut command = Command::new("pkexec");
            command.arg(app);
            command
        };
        let mut process = command
            .arg(helper::FLAG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| "Could not ask for permission. Install polkit (pkexec) and try again.")?;
        let (Some(input), Some(output)) = (process.stdin.take(), process.stdout.take()) else {
            return Err("Could not talk to the helper.".into());
        };
        let events = self.events.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                if let Some(message) = Message::decode(&line) {
                    if events.send(Event::Helper(message)).is_err() {
                        return;
                    }
                }
            }
            let _ = events.send(Event::HelperEnded);
        });
        self.helper = Some(Helper { process, input, ready: false });
        self.tell(&format!("{} {}", helper::STOP_AT, self.stop_at));
        Ok(())
    }

    /// If this fails the helper has ended, and says so by itself.
    fn tell(&mut self, command: &str) {
        if let Some(helper) = &mut self.helper {
            let _ = writeln!(helper.input, "{command}").and_then(|_| helper.input.flush());
        }
    }

    fn set_on(&mut self, on: bool) {
        self.update(|s| s.notice = None);
        if self.helper.is_none() {
            if let Err(e) = self.start_helper() {
                self.update(|s| s.busy = false);
                self.notify(e, true);
                return;
            }
        }
        self.tell(if on { helper::ENABLE } else { helper::DISABLE });
    }

    fn hear(&mut self, message: Message) {
        if let Some(helper) = &mut self.helper {
            helper.ready = true;
        }
        match message {
            Message::Log(kind, text) => self.log(kind, text),
            Message::Copy(text) => {
                let result = linux::new_file("original-settings", "sh")
                    .and_then(|(_, mut file)| file.write_all(text.as_bytes()).map_err(|e| e.to_string()));
                if let Err(e) = result {
                    self.log(LogKind::Failed, format!("Could not save a readable copy: {e}"));
                }
            }
            Message::State { on, matched, saved } => self.update(|s| {
                s.on = on;
                s.matched = matched;
                s.saved = saved;
            }),
            Message::Notice { text, error } => {
                // The boost ended by itself: say so even if the window is hidden.
                if !lock(&self.shared).busy {
                    linux::message(&text);
                }
                self.notify(text, error);
            }
            Message::Done => {
                self.refresh();
                self.update(|s| s.busy = false);
            }
        }
    }

    fn helper_ended(&mut self) {
        let Some(mut helper) = self.helper.take() else { return };
        let code = helper.process.wait().ok().and_then(|s| s.code());
        let text = match code {
            Some(helper::TAKEN) => "Another user already has Fullcharge running.",
            // These two are pkexec's own codes.
            Some(126 | 127) if !helper.ready => "Permission wasn't given, so nothing changed.",
            _ if !helper.ready => "The helper could not start, so nothing changed.",
            _ => "The helper stopped. Check Restore for settings that still need to go back.",
        };
        let saved = saved();
        self.update(|s| {
            s.on = false;
            s.busy = false;
            s.matched = Default::default();
            s.saved = saved;
        });
        self.notify(text, true);
    }

    fn run(mut self, inbox: Receiver<Event>) {
        self.refresh();
        let left = saved();
        if left > 0 {
            self.update(|s| s.saved = left);
            self.notify("Fullcharge was closed unexpectedly. Open Restore to put your settings back.", false);
        }
        loop {
            match inbox.recv_timeout(REFRESH) {
                Ok(Event::SetOn(on)) => self.set_on(on),
                Ok(Event::StopAt(percent)) => {
                    self.stop_at = percent;
                    self.tell(&format!("{} {percent}", helper::STOP_AT));
                }
                Ok(Event::Helper(message)) => self.hear(message),
                Ok(Event::HelperEnded) => self.helper_ended(),
                Ok(Event::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => self.refresh(),
            }
        }
        self.finish(inbox);
    }

    /// Closing its input tells the helper to restore and end. Waits for that,
    /// and keeps the last log lines.
    fn finish(&mut self, inbox: Receiver<Event>) {
        let Some(Helper { mut process, input, ready }) = self.helper.take() else { return };
        drop(input);
        if !ready {
            // Still asking for the password: withdraw the question.
            let _ = process.kill();
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match inbox.recv_timeout(left) {
                Ok(Event::Helper(message)) => self.hear(message),
                Ok(Event::HelperEnded) => {
                    if process.wait().is_ok_and(|s| !s.success()) && ready {
                        linux::message("Some settings could not be put back. Open Fullcharge and choose Restore.");
                    }
                    return;
                }
                Ok(_) => {}
                Err(_) => return,
            }
        }
    }
}

pub struct Engine {
    events: Sender<Event>,
    shared: Arc<Mutex<Snapshot>>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn start(stop_at: u8, repaint: impl Fn() + Send + 'static) -> Result<Self, String> {
        let shared = Arc::new(Mutex::new(Snapshot { status: linux::status(), ..Default::default() }));
        let (events, inbox) = channel();
        let worker = Worker {
            shared: shared.clone(),
            repaint: Box::new(repaint),
            events: events.clone(),
            helper: None,
            log_file: None,
            stop_at,
        };
        let thread = std::thread::spawn(move || worker.run(inbox));
        Ok(Self { events, shared, thread: Some(thread) })
    }

    pub fn snapshot(&self) -> Snapshot {
        lock(&self.shared).clone()
    }

    pub fn set_on(&self, on: bool) {
        lock(&self.shared).busy = true;
        if self.events.send(Event::SetOn(on)).is_err() {
            lock(&self.shared).busy = false;
        }
    }
}

impl Engine {
    /// Adds a line to the log.
    pub fn note(&self, text: String) {
        lock(&self.shared).notes.push(text);
    }

    pub fn set_stop_at(&self, percent: u8) {
        let _ = self.events.send(Event::StopAt(percent));
    }
}

impl Drop for Engine {
    /// Puts the settings back and waits until that is done.
    fn drop(&mut self) {
        let _ = self.events.send(Event::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
