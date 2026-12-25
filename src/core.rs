//! Decides when to change power settings and guarantees they can be put back.
//! Nothing here knows about an operating system, so all of it is unit tested.

/// The lowest charge at which the boost may still stop. Below it a laptop
/// could die before the settings are back.
pub const MIN_STOP: u8 = 10;

/// What the user can choose.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Settings {
    /// On battery, the boost stops at this charge or below.
    pub stop_at: u8,
    pub glass: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { stop_at: MIN_STOP, glass: false }
    }
}

pub fn valid_stop(percent: u8) -> u8 {
    percent.clamp(MIN_STOP, 100)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LogKind {
    Info,
    Created,
    Changed,
    Deleted,
    Restored,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Status {
    pub plugged_in: bool,
    pub has_battery: bool,
    /// None when Windows does not know the charge.
    pub percent: Option<u8>,
    pub seconds_left: Option<u32>,
    pub battery_saver: bool,
}

/// Where the backup and the log go.
pub trait Store {
    fn load_backup(&self) -> Result<Option<String>, String>;
    fn save_backup(&mut self, text: &str) -> Result<(), String>;
    fn clear_backup(&mut self) -> Result<(), String>;
    /// Saves a readable copy of the originals and returns where it is.
    fn export(&mut self, text: &str) -> Result<String, String>;
    fn log(&mut self, kind: LogKind, text: String);
}

/// The power settings of one operating system.
pub trait Platform: Store {
    /// One change, holding the value before it and the value after it.
    type Change;

    /// Everything to change, with the values of right now as the originals.
    fn plan(&mut self) -> Result<Vec<Self::Change>, String>;
    /// Whatever a plan depends on. A new value means planning again. None
    /// when it can't be told.
    fn context(&mut self) -> Option<String>;
    /// False when the value was already what we want.
    fn matters(change: &Self::Change) -> bool;
    /// True for changes that make a difference by themselves.
    fn is_main(change: &Self::Change) -> bool;
    /// Whether the new value is in place now.
    fn in_effect(&self, change: &Self::Change) -> bool;
    /// Whether someone else changed the value since, so it has to stay.
    fn changed_since(&self, change: &Self::Change) -> bool {
        !self.in_effect(change)
    }
    /// Writes the new value of a change, or its original one.
    fn write(&mut self, change: &Self::Change, new_value: bool) -> Result<(), String>;
    /// Makes the system use what was written.
    fn commit(&mut self) -> Result<(), String>;
    /// How the log tells that a change was applied.
    fn wording(&self, change: &Self::Change) -> (LogKind, String);
    /// The name and original value of a change, for the restore log.
    fn original(&self, change: &Self::Change) -> String;
    fn encode(changes: &[Self::Change]) -> String;
    fn decode(&self, text: &str) -> Result<Vec<Self::Change>, String>;
    /// Facts about the PC for the log, which help to explain a slow one.
    fn facts(&self) -> Vec<String> {
        Vec::new()
    }
    /// The originals as a file people can read and use by hand.
    fn readable(changes: &[Self::Change]) -> String;
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Event {
    /// Boost ended because the battery reached the chosen level.
    LowBattery(u8),
    /// Boost ended because the charge could no longer be read.
    UnknownCharge,
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Matched {
    pub done: usize,
    pub total: usize,
}

struct Active {
    context: Option<String>,
    matched: Matched,
}

pub struct Controller<P: Platform> {
    pub backend: P,
    active: Option<Active>,
    stop_at: u8,
}

/// Why the boost may not run right now, if there is a reason.
pub fn blocked(s: &Status, stop_at: u8) -> Option<String> {
    if !s.has_battery {
        return Some("No battery found. Fullcharge is only useful on a laptop.".into());
    }
    if s.plugged_in {
        return None;
    }
    match s.percent {
        None => Some("The battery level can't be read, so it could not turn off in time.".into()),
        Some(p) if p <= stop_at => Some(if stop_at > MIN_STOP {
            format!("Battery is at {p}%. Plug in, or choose less than {stop_at}% in Settings.")
        } else {
            format!("Battery is at {p}%. Plug in to charge above {stop_at}% first.")
        }),
        Some(_) => None,
    }
}

impl<P: Platform> Controller<P> {
    pub fn new(backend: P) -> Self {
        Self { backend, active: None, stop_at: MIN_STOP }
    }

    pub fn set_stop_at(&mut self, percent: u8) {
        self.stop_at = valid_stop(percent);
    }

    pub fn is_on(&self) -> bool {
        self.active.is_some()
    }

    /// How many original values are saved and can be put back.
    pub fn saved(&self) -> usize {
        let text = self.backend.load_backup().ok().flatten();
        let changes = text.and_then(|t| self.backend.decode(&t).ok()).unwrap_or_default();
        changes.iter().filter(|c| P::matters(c)).count()
    }

    pub fn matched(&self) -> Matched {
        self.active.as_ref().map(|a| a.matched).unwrap_or_default()
    }

    /// Undoes changes left by a crash or power cut. True if there were any.
    pub fn recover(&mut self) -> Result<bool, String> {
        let found = self.backend.load_backup()?.is_some();
        if found {
            self.backend.log(LogKind::Info, "Found changes from an earlier run".into());
            self.restore()?;
        }
        Ok(found)
    }

    pub fn enable(&mut self, status: &Status) -> Result<(), String> {
        if self.is_on() {
            return Ok(());
        }
        if let Some(why) = blocked(status, self.stop_at) {
            return Err(why);
        }
        // Never overwrite a backup: it holds the user's real settings.
        self.recover()?;
        self.apply()
    }

    pub fn disable(&mut self) -> Result<(), String> {
        self.active = None;
        self.restore()
    }

    /// Called on every power event and every couple of seconds.
    pub fn tick(&mut self, status: &Status) -> Option<Event> {
        let active = self.active.as_ref()?;
        if blocked(status, self.stop_at).is_some() {
            if let Err(e) = self.disable() {
                return Some(Event::Failed(e));
            }
            return Some(status.percent.map_or(Event::UnknownCharge, Event::LowBattery));
        }
        let before = active.context.clone();
        let now = self.backend.context();
        if now.is_some() && now != before {
            if let Err(e) = self.disable().and_then(|_| self.apply()) {
                return Some(Event::Failed(e));
            }
        }
        None
    }

    fn apply(&mut self) -> Result<(), String> {
        let context = self.backend.context();
        let changes = self.backend.plan()?;
        if !changes.iter().any(P::is_main) {
            return Err("This PC doesn't share any power settings that can be changed.".into());
        }
        self.backend.log(LogKind::Info, "Turning on full performance".into());
        for fact in self.backend.facts() {
            self.backend.log(LogKind::Info, fact);
        }
        self.backend.save_backup(&P::encode(&changes))?;
        match self.backend.export(&P::readable(&changes)) {
            Ok(file) => self.backend.log(LogKind::Info, format!("Saved your originals to {file}")),
            // The protected copy above is the one that counts.
            Err(e) => self.backend.log(LogKind::Failed, format!("Could not save a readable copy: {e}")),
        }

        for c in changes.iter().filter(|c| P::matters(c)) {
            let result = self.backend.write(c, true);
            let (kind, text) = self.backend.wording(c);
            match result {
                Ok(()) if self.backend.in_effect(c) => self.backend.log(kind, text),
                Ok(()) => self.backend.log(LogKind::Failed, format!("The system ignored: {text}")),
                Err(e) => self.backend.log(LogKind::Failed, format!("{text}: {e}")),
            }
        }
        let same = changes.iter().filter(|c| !P::matters(c)).count();
        if same > 0 {
            self.backend.log(LogKind::Info, format!("{same} more were already right"));
        }
        let committed = self.backend.commit();

        // Read everything back rather than trusting the writes.
        let done = changes.iter().filter(|c| self.backend.in_effect(c)).count();
        let any_main = changes.iter().any(|c| P::is_main(c) && self.backend.in_effect(c));
        if let Some(e) = match committed {
            Err(e) => Some(e),
            Ok(()) if !any_main => Some("The system refused every change to its power settings.".into()),
            Ok(()) => None,
        } {
            self.backend.log(LogKind::Failed, e.clone());
            self.restore()?;
            return Err(e);
        }
        self.backend.log(LogKind::Info, format!("Done: {done} of {} in place", changes.len()));
        self.active = Some(Active { context, matched: Matched { done, total: changes.len() } });
        Ok(())
    }

    /// Puts back every value that is still the one we wrote, last one first. A
    /// value changed since then was changed by the user, so it stays. The
    /// backup is only deleted once everything is back.
    fn restore(&mut self) -> Result<(), String> {
        let Some(text) = self.backend.load_backup()? else { return Ok(()) };
        let changes = self.backend.decode(&text)?;
        self.backend.log(LogKind::Info, "Putting your original settings back".into());
        let mut first_error = None;
        let mut restored = 0;
        for c in changes.iter().rev().filter(|c| P::matters(c)) {
            let text = self.backend.original(c);
            if self.backend.changed_since(c) {
                self.backend.log(LogKind::Info, format!("Left as it is now, {text}"));
                continue;
            }
            match self.backend.write(c, false) {
                Ok(()) => {
                    restored += 1;
                    self.backend.log(LogKind::Restored, format!("Restored {text}"));
                }
                Err(e) => {
                    self.backend.log(LogKind::Failed, format!("Could not restore {text}: {e}"));
                    first_error.get_or_insert(e);
                }
            }
        }
        if let Err(e) = self.backend.commit() {
            first_error.get_or_insert(e);
        }
        match first_error {
            Some(e) => Err(format!("Some settings could not be put back: {e}")),
            None => {
                self.backend.clear_backup()?;
                self.backend.log(LogKind::Info, format!("Done: {restored} restored"));
                Ok(())
            }
        }
    }
}
