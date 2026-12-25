//! Decides when to change power settings and guarantees they can be put back.
//! Nothing here talks to Windows, so all of it is unit tested.

use std::fmt;
use std::str::FromStr;

/// On battery, the boost stops at this charge or below.
pub const CUTOFF_PERCENT: u8 = 10;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash, PartialOrd, Ord)]
pub struct Guid(pub u128);

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let h = format!("{:032x}", self.0);
        write!(f, "{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
    }
}

impl FromStr for Guid {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let hex: String = s.trim().trim_matches(['{', '}']).split('-').collect();
        if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("bad GUID: {s}"));
        }
        u128::from_str_radix(&hex, 16).map(Guid).map_err(|e| e.to_string())
    }
}

pub const SUB_ENERGY_SAVER: Guid = Guid(0xde830923_a562_41af_a086_e3a2c6bad2da);
pub const ENERGY_SAVER_THRESHOLD: Guid = Guid(0xe69653ca_cf7f_4f05_aa73_cb833fa90ad4);

/// Groups whose on-battery values are made equal to their plugged-in values.
/// Vendor groups only exist on machines with the matching driver.
pub const MIRRORED_GROUPS: [Guid; 7] = [
    Guid(0x54533251_82be_4824_96c1_47b60b740d00), // Processor
    Guid(0x501a4d13_42af_4429_9fd1_a8218c268e20), // PCI Express link power
    Guid(0x5fb4938d_1ee8_4b0f_9a3c_5036b0ab995c), // Graphics
    Guid(0x19cbb8fa_5279_450e_9fac_8a3d5fedd0c1), // Wireless adapter
    Guid(0x44f3beca_a7c0_460e_9df2_bb8b99e0cba6), // Intel graphics
    Guid(0xc763b4ec_0e50_4b6b_9bed_2b92a6ee884e), // AMD power slider
    Guid(0xe276e160_7cb0_43c6_b20b_73f5dce39954), // Switchable graphics
];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Root {
    LocalMachine,
    CurrentUser,
}

impl Root {
    fn name(self) -> &'static str {
        match self {
            Root::LocalMachine => "HKEY_LOCAL_MACHINE",
            Root::CurrentUser => "HKEY_CURRENT_USER",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub struct RegPath {
    pub root: Root,
    pub key: String,
    pub name: String,
}

impl fmt::Display for RegPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let root = if self.root == Root::LocalMachine { "HKLM" } else { "HKCU" };
        write!(f, r"{root}\{}\{}", self.key, self.name)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RegValue {
    Number(u32),
    Text(String),
}

impl fmt::Display for RegValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegValue::Number(n) => write!(f, "{n}"),
            RegValue::Text(t) => write!(f, "\"{t}\""),
        }
    }
}

const THROTTLING_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Power\PowerThrottling";
const MULTIMEDIA_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
const GAMES_KEY: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\Tasks\Games";

/// Registry values set while the boost is on. None means the value is deleted.
fn registry_changes() -> Vec<(RegPath, Option<RegValue>)> {
    use RegValue::{Number, Text};
    use Root::{CurrentUser, LocalMachine};
    [
        // No throttling of background programs.
        (LocalMachine, THROTTLING_KEY, "PowerThrottlingOff", Some(Number(1))),
        // Keep 10% instead of 20% of the CPU back for background work.
        (LocalMachine, MULTIMEDIA_KEY, "SystemResponsiveness", Some(Number(10))),
        // Threads that games register with Windows run sooner.
        (LocalMachine, GAMES_KEY, "Priority", Some(Number(6))),
        (LocalMachine, GAMES_KEY, "Scheduling Category", Some(Text("High".into()))),
        (CurrentUser, r"Software\Microsoft\GameBar", "AutoGameModeEnabled", Some(Number(1))),
        // No recording of games in the background.
        (
            CurrentUser,
            r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
            "HistoricalCaptureEnabled",
            Some(Number(0)),
        ),
        // Leftovers of battery tweaks that delay timers. Windows has neither by default.
        (LocalMachine, r"SYSTEM\CurrentControlSet\Control\Power", "CoalescingTimerInterval", None),
        (
            LocalMachine,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
            "CoalescingTimerInterval",
            None,
        ),
    ]
    .into_iter()
    .map(|(root, key, name, value)| (RegPath { root, key: key.into(), name: name.into() }, value))
    .collect()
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

pub trait Backend {
    fn active_scheme(&self) -> Result<Guid, String>;
    fn settings(&self, scheme: Guid, group: Guid) -> Vec<Guid>;
    fn read_ac(&self, scheme: Guid, group: Guid, setting: Guid) -> Result<u32, String>;
    fn read_dc(&self, scheme: Guid, group: Guid, setting: Guid) -> Result<u32, String>;
    fn write_dc(&mut self, scheme: Guid, group: Guid, setting: Guid, v: u32) -> Result<(), String>;
    /// Makes Windows re-read the values of the active plan.
    fn activate(&mut self, scheme: Guid) -> Result<(), String>;
    /// The Windows "power mode" chosen for each power source.
    fn ac_mode(&self) -> Option<Guid>;
    fn dc_mode(&self) -> Option<Guid>;
    fn set_dc_mode(&mut self, mode: Guid) -> Result<(), String>;
    /// The name Windows shows for a power setting.
    fn setting_name(&self, scheme: Guid, group: Guid, setting: Guid) -> String;
    /// None when the value does not exist. An error when it has another type,
    /// because then it could not be put back exactly.
    fn read_registry(&self, path: &RegPath) -> Result<Option<RegValue>, String>;
    /// None deletes the value.
    fn write_registry(&mut self, path: &RegPath, v: Option<&RegValue>) -> Result<(), String>;
    /// Saves a .reg file for the user and returns where it is.
    fn export(&mut self, reg_file: &str) -> Result<String, String>;
    fn log(&mut self, kind: LogKind, text: String);
    fn load_backup(&self) -> Result<Option<String>, String>;
    fn save_backup(&mut self, text: &str) -> Result<(), String>;
    fn clear_backup(&mut self) -> Result<(), String>;
}

/// One change, holding the value before it and the value after it.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Change {
    Setting { scheme: Guid, group: Guid, setting: Guid, old: u32, new: u32 },
    Mode { old: Guid, new: Guid },
    Registry { path: RegPath, old: Option<RegValue>, new: Option<RegValue> },
}

impl Change {
    /// False when the value was already what we want.
    fn matters(&self) -> bool {
        match self {
            Change::Setting { old, new, .. } => old != new,
            Change::Mode { old, new } => old != new,
            Change::Registry { old, new, .. } => old != new,
        }
    }
}

/// Keeps the name the app had at first, so backups stay readable.
const BACKUP_HEADER: &str = "unplugged-backup-2";
/// Version 1.0 of the app: separated by spaces.
const OLD_BACKUP_HEADER: &str = "unplugged-backup-1";

fn encode_value(v: &Option<RegValue>) -> String {
    match v {
        None => "absent".into(),
        Some(RegValue::Number(n)) => format!("number:{n}"),
        Some(RegValue::Text(t)) => format!("text:{t}"),
    }
}

fn decode_value(s: &str) -> Result<Option<RegValue>, String> {
    if s == "absent" {
        Ok(None)
    } else if let Some(n) = s.strip_prefix("number:") {
        n.parse().map(|n| Some(RegValue::Number(n))).map_err(|_| format!("bad number: {n}"))
    } else if let Some(t) = s.strip_prefix("text:") {
        Ok(Some(RegValue::Text(t.into())))
    } else {
        Err(format!("bad registry value: {s}"))
    }
}

/// One change per line, fields separated by tabs.
fn encode(changes: &[Change]) -> String {
    let mut out = String::from(BACKUP_HEADER);
    for c in changes {
        out.push('\n');
        out += &match c {
            Change::Setting { scheme, group, setting, old, new } => {
                format!("setting\t{scheme}\t{group}\t{setting}\t{old}\t{new}")
            }
            Change::Mode { old, new } => format!("mode\t{old}\t{new}"),
            Change::Registry { path, old, new } => format!(
                "registry\t{}\t{}\t{}\t{}\t{}",
                path.root.name(), path.key, path.name, encode_value(old), encode_value(new),
            ),
        };
    }
    out
}

fn decode(text: &str) -> Result<Vec<Change>, String> {
    let mut lines = text.split('\n');
    let separator = match lines.next() {
        Some(BACKUP_HEADER) => '\t',
        Some(OLD_BACKUP_HEADER) => ' ',
        _ => return Err("The saved settings backup is not readable.".into()),
    };
    let num = |s: &str| s.parse::<u32>().map_err(|e| e.to_string());
    let throttling = |old| Change::Registry {
        path: RegPath {
            root: Root::LocalMachine,
            key: THROTTLING_KEY.into(),
            name: "PowerThrottlingOff".into(),
        },
        old,
        new: Some(RegValue::Number(1)),
    };
    lines
        .map(|line| match line.split(separator).collect::<Vec<_>>()[..] {
            ["setting", s, g, i, old, new] => Ok(Change::Setting {
                scheme: s.parse()?,
                group: g.parse()?,
                setting: i.parse()?,
                old: num(old)?,
                new: num(new)?,
            }),
            ["mode", old, new] => Ok(Change::Mode { old: old.parse()?, new: new.parse()? }),
            ["registry", root, key, name, old, new] => Ok(Change::Registry {
                path: RegPath {
                    root: match root {
                        "HKEY_LOCAL_MACHINE" => Root::LocalMachine,
                        "HKEY_CURRENT_USER" => Root::CurrentUser,
                        _ => return Err(format!("Unknown registry root: {root}")),
                    },
                    key: key.into(),
                    name: name.into(),
                },
                old: decode_value(old)?,
                new: decode_value(new)?,
            }),
            ["throttling", "absent"] => Ok(throttling(None)),
            ["throttling", old] => Ok(throttling(Some(RegValue::Number(num(old)?)))),
            _ => Err(format!("Unknown line in the settings backup: {line}")),
        })
        .collect()
}

/// The original values as a file that Registry Editor can import. Power
/// settings belong to Windows' power service, so those are listed as commands.
fn reg_file(changes: &[Change]) -> String {
    let quote = |s: &str| s.replace('\\', r"\\").replace('"', "\\\"");
    let mut out = String::from("Windows Registry Editor Version 5.00\n\n");
    out += "; Fullcharge by lolcat: your original values from before the boost.\n";
    out += "; Open this file to put the registry values back by hand.\n";
    for c in changes {
        if let Change::Registry { path, old, .. } = c {
            out += &format!("\n[{}\\{}]\n\"{}\"=", path.root.name(), path.key, quote(&path.name));
            out += &match old {
                None => "-\n".to_string(),
                Some(RegValue::Number(n)) => format!("dword:{n:08x}\n"),
                Some(RegValue::Text(t)) => format!("\"{}\"\n", quote(t)),
            };
        }
    }
    out += "\n; Original on-battery power settings, as commands for an administrator prompt:\n";
    for c in changes.iter().filter(|c| c.matters()) {
        if let Change::Setting { scheme, group, setting, old, .. } = c {
            out += &format!("; powercfg /setdcvalueindex {scheme} {group} {setting} {old}\n");
        }
    }
    out += "; powercfg /setactive scheme_current\n";
    out
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Event {
    /// Boost ended because the battery reached the cutoff.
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
    scheme: Guid,
    ac_mode: Option<Guid>,
    matched: Matched,
}

pub struct Controller<B: Backend> {
    pub backend: B,
    active: Option<Active>,
}

/// Why the boost may not run right now, if there is a reason.
pub fn blocked(s: &Status) -> Option<String> {
    if !s.has_battery {
        return Some("No battery found. Fullcharge is only useful on a laptop.".into());
    }
    if s.plugged_in {
        return None;
    }
    match s.percent {
        None => Some("Windows can't read the battery level, so the 10% stop would not work.".into()),
        Some(p) if p <= CUTOFF_PERCENT => {
            Some(format!("Battery is at {p}%. Plug in to charge above {CUTOFF_PERCENT}% first."))
        }
        Some(_) => None,
    }
}

impl<B: Backend> Controller<B> {
    pub fn new(backend: B) -> Self {
        Self { backend, active: None }
    }

    pub fn is_on(&self) -> bool {
        self.active.is_some()
    }

    /// How many original values are saved and can be put back.
    pub fn saved(&self) -> usize {
        let text = self.backend.load_backup().ok().flatten();
        let changes = text.and_then(|t| decode(&t).ok()).unwrap_or_default();
        changes.iter().filter(|c| c.matters()).count()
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
        if let Some(why) = blocked(status) {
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
        if blocked(status).is_some() {
            if let Err(e) = self.disable() {
                return Some(Event::Failed(e));
            }
            return Some(status.percent.map_or(Event::UnknownCharge, Event::LowBattery));
        }
        // Follow the user to another power plan or power mode.
        let scheme = self.backend.active_scheme().unwrap_or(active.scheme);
        if scheme != active.scheme || self.backend.ac_mode() != active.ac_mode {
            if let Err(e) = self.disable().and_then(|_| self.apply()) {
                return Some(Event::Failed(e));
            }
        }
        None
    }

    fn plan(&mut self, scheme: Guid, ac_mode: Option<Guid>) -> Vec<Change> {
        let mut changes = Vec::new();
        // A power mode is stored like a plan and overrides the plan's values.
        let mode = ac_mode.filter(|m| *m != Guid::default() && *m != scheme);
        for scheme in [Some(scheme), mode].into_iter().flatten() {
            for group in MIRRORED_GROUPS {
                for setting in self.backend.settings(scheme, group) {
                    let ac = self.backend.read_ac(scheme, group, setting);
                    let dc = self.backend.read_dc(scheme, group, setting);
                    if let (Ok(new), Ok(old)) = (ac, dc) {
                        changes.push(Change::Setting { scheme, group, setting, old, new });
                    }
                }
            }
        }
        // Battery saver would otherwise slow things down at 20-30%.
        let (group, setting) = (SUB_ENERGY_SAVER, ENERGY_SAVER_THRESHOLD);
        if let Ok(old) = self.backend.read_dc(scheme, group, setting) {
            changes.push(Change::Setting { scheme, group, setting, old, new: 0 });
        }
        if let (Some(new), Some(old)) = (ac_mode, self.backend.dc_mode()) {
            changes.push(Change::Mode { old, new });
        }
        for (path, new) in registry_changes() {
            match self.backend.read_registry(&path) {
                // The backup is one line per change.
                Ok(Some(RegValue::Text(t))) if t.contains(['\t', '\n', '\r']) => self
                    .backend
                    .log(LogKind::Failed, format!("Skipped {path}: its value can't be backed up")),
                Ok(old) => changes.push(Change::Registry { path, old, new }),
                Err(e) => self.backend.log(LogKind::Failed, format!("Skipped {path}: {e}")),
            }
        }
        changes
    }

    fn apply(&mut self) -> Result<(), String> {
        let scheme = self.backend.active_scheme()?;
        let ac_mode = self.backend.ac_mode();
        let changes = self.plan(scheme, ac_mode);
        if !changes.iter().any(|c| matches!(c, Change::Setting { .. })) {
            return Err("Windows did not share any power settings on this PC.".into());
        }
        self.backend.log(LogKind::Info, "Turning on full performance".into());
        self.backend.save_backup(&encode(&changes))?;
        match self.backend.export(&reg_file(&changes)) {
            Ok(file) => self.backend.log(LogKind::Info, format!("Saved your originals to {file}")),
            // The protected copy above is the one that counts.
            Err(e) => self.backend.log(LogKind::Failed, format!("Could not save a .reg copy: {e}")),
        }

        for c in changes.iter().filter(|c| c.matters()) {
            let result = self.write(c, true);
            let (kind, text) = self.wording(c);
            match result {
                Ok(()) if self.in_effect(c) => self.backend.log(kind, text),
                Ok(()) => self.backend.log(LogKind::Failed, format!("Windows ignored: {text}")),
                Err(e) => self.backend.log(LogKind::Failed, format!("{text}: {e}")),
            }
        }
        let same = changes.iter().filter(|c| !c.matters()).count();
        if same > 0 {
            self.backend.log(LogKind::Info, format!("{same} more were already right"));
        }
        let activated = self.backend.activate(scheme);

        // Read everything back rather than trusting the writes.
        let done = changes.iter().filter(|c| self.in_effect(c)).count();
        let any_setting =
            changes.iter().any(|c| matches!(c, Change::Setting { .. }) && self.in_effect(c));
        if let Some(e) = match activated {
            Err(e) => Some(e),
            Ok(()) if !any_setting => Some("Windows refused every change to the power settings.".into()),
            Ok(()) => None,
        } {
            self.backend.log(LogKind::Failed, e.clone());
            self.restore()?;
            return Err(e);
        }
        self.backend.log(LogKind::Info, format!("Done: {done} of {} in place", changes.len()));
        let matched = Matched { done, total: changes.len() };
        self.active = Some(Active { scheme, ac_mode, matched });
        Ok(())
    }

    /// Writes the new value of a change, or its original one.
    fn write(&mut self, c: &Change, new_value: bool) -> Result<(), String> {
        match c {
            Change::Setting { scheme, group, setting, old, new } => {
                self.backend.write_dc(*scheme, *group, *setting, if new_value { *new } else { *old })
            }
            Change::Mode { old, new } => self.backend.set_dc_mode(if new_value { *new } else { *old }),
            Change::Registry { path, old, new } => {
                self.backend.write_registry(path, if new_value { new } else { old }.as_ref())
            }
        }
    }

    /// How the log tells that a change was applied.
    fn wording(&self, c: &Change) -> (LogKind, String) {
        match c {
            Change::Setting { scheme, group, setting, old, new } => {
                let name = self.backend.setting_name(*scheme, *group, *setting);
                (LogKind::Changed, format!("Changed {name} on battery: {old} to {new}"))
            }
            Change::Mode { .. } => {
                (LogKind::Changed, "Changed the battery power mode to the plugged-in one".into())
            }
            Change::Registry { path, old: Some(old), new: Some(new) } => {
                (LogKind::Changed, format!("Changed {path}: {old} to {new}"))
            }
            Change::Registry { path, new: Some(new), .. } => {
                (LogKind::Created, format!("Created {path} = {new}"))
            }
            Change::Registry { path, .. } => (LogKind::Deleted, format!("Deleted {path}")),
        }
    }

    /// The name and original value of a change, for the restore log.
    fn original(&self, c: &Change) -> String {
        match c {
            Change::Setting { scheme, group, setting, old, .. } => {
                format!("{} on battery: {old}", self.backend.setting_name(*scheme, *group, *setting))
            }
            Change::Mode { .. } => "the battery power mode".into(),
            Change::Registry { path, old: Some(old), .. } => format!("{path}: {old}"),
            Change::Registry { path, .. } => format!("{path}: removed again"),
        }
    }

    fn in_effect(&self, c: &Change) -> bool {
        match c {
            Change::Setting { scheme, group, setting, new, .. } => {
                self.backend.read_dc(*scheme, *group, *setting) == Ok(*new)
            }
            Change::Mode { new, .. } => self.backend.dc_mode() == Some(*new),
            Change::Registry { path, new, .. } => self.backend.read_registry(path).as_ref() == Ok(new),
        }
    }

    /// Puts back every value that is still the one we wrote. A value changed
    /// since then was changed by the user, so it stays. The backup is only
    /// deleted once everything is back.
    fn restore(&mut self) -> Result<(), String> {
        let Some(text) = self.backend.load_backup()? else { return Ok(()) };
        let changes = decode(&text)?;
        self.backend.log(LogKind::Info, "Putting your original settings back".into());
        let mut first_error = None;
        let mut restored = 0;
        for c in changes.iter().filter(|c| c.matters()) {
            let text = self.original(c);
            if !self.in_effect(c) {
                self.backend.log(LogKind::Info, format!("Left as it is now, {text}"));
                continue;
            }
            match self.write(c, false) {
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
        if let Err(e) = self.backend.active_scheme().and_then(|s| self.backend.activate(s)) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const PLAN: Guid = Guid(1);
    const OTHER_PLAN: Guid = Guid(2);
    const MODE: Guid = Guid(3);
    const CPU: Guid = MIRRORED_GROUPS[0];

    type Key = (Guid, Guid, Guid);

    #[derive(Clone, Default, PartialEq, Debug)]
    struct Fake {
        scheme: Guid,
        ac: BTreeMap<Key, u32>,
        dc: BTreeMap<Key, u32>,
        ac_mode: Option<Guid>,
        dc_mode: Option<Guid>,
        registry: BTreeMap<RegPath, RegValue>,
        backup: Option<String>,
        deny_writes: bool,
        deny_backup: bool,
        activations: usize,
    }

    impl Backend for Fake {
        fn active_scheme(&self) -> Result<Guid, String> { Ok(self.scheme) }
        fn settings(&self, s: Guid, g: Guid) -> Vec<Guid> {
            self.ac.keys().filter(|k| k.0 == s && k.1 == g).map(|k| k.2).collect()
        }
        fn read_ac(&self, s: Guid, g: Guid, i: Guid) -> Result<u32, String> {
            self.ac.get(&(s, g, i)).copied().ok_or("missing".into())
        }
        fn read_dc(&self, s: Guid, g: Guid, i: Guid) -> Result<u32, String> {
            self.dc.get(&(s, g, i)).copied().ok_or("missing".into())
        }
        fn write_dc(&mut self, s: Guid, g: Guid, i: Guid, v: u32) -> Result<(), String> {
            assert!(self.backup.is_some(), "changed a setting without a backup");
            if self.deny_writes { return Err("denied".into()); }
            self.dc.insert((s, g, i), v);
            Ok(())
        }
        fn activate(&mut self, s: Guid) -> Result<(), String> {
            assert_eq!(s, self.scheme, "must not switch the user's plan");
            self.activations += 1;
            Ok(())
        }
        fn ac_mode(&self) -> Option<Guid> { self.ac_mode }
        fn dc_mode(&self) -> Option<Guid> { self.dc_mode }
        fn set_dc_mode(&mut self, m: Guid) -> Result<(), String> { self.dc_mode = Some(m); Ok(()) }
        fn setting_name(&self, _: Guid, _: Guid, i: Guid) -> String { i.to_string() }
        fn read_registry(&self, p: &RegPath) -> Result<Option<RegValue>, String> {
            Ok(self.registry.get(p).cloned())
        }
        fn write_registry(&mut self, p: &RegPath, v: Option<&RegValue>) -> Result<(), String> {
            assert!(self.backup.is_some(), "changed the registry without a backup");
            match v {
                Some(v) => self.registry.insert(p.clone(), v.clone()),
                None => self.registry.remove(p),
            };
            Ok(())
        }
        fn export(&mut self, _: &str) -> Result<String, String> { Ok("file.reg".into()) }
        fn log(&mut self, _: LogKind, _: String) {}
        fn load_backup(&self) -> Result<Option<String>, String> { Ok(self.backup.clone()) }
        fn save_backup(&mut self, t: &str) -> Result<(), String> {
            if self.deny_backup { return Err("denied".into()); }
            assert!(self.backup.is_none(), "overwrote a backup");
            self.backup = Some(t.into());
            Ok(())
        }
        fn clear_backup(&mut self) -> Result<(), String> { self.backup = None; Ok(()) }
    }

    fn laptop() -> Fake {
        let mut f = Fake { scheme: PLAN, ac_mode: Some(MODE), dc_mode: Some(Guid(0)), ..Default::default() };
        for (s, i, ac, dc) in [(PLAN, 1, 100, 50), (PLAN, 2, 7, 7), (OTHER_PLAN, 1, 90, 30), (MODE, 1, 20, 80)] {
            f.ac.insert((s, CPU, Guid(i)), ac);
            f.dc.insert((s, CPU, Guid(i)), dc);
        }
        f.dc.insert((PLAN, SUB_ENERGY_SAVER, ENERGY_SAVER_THRESHOLD), 20);
        f
    }

    fn battery(p: u8) -> Status {
        Status { has_battery: true, percent: Some(p), ..Default::default() }
    }

    fn unchanged(f: &Fake, original: &Fake) {
        assert_eq!(Fake { activations: 0, ..f.clone() }, Fake { activations: 0, ..original.clone() });
    }

    #[test]
    fn enable_matches_ac_and_disable_restores_exactly() {
        let mut c = Controller::new(laptop());
        c.enable(&battery(80)).unwrap();
        assert_eq!(c.matched(), Matched { done: 13, total: 13 });
        assert_eq!(c.backend.dc[&(PLAN, CPU, Guid(1))], 100);
        assert_eq!(c.backend.dc[&(MODE, CPU, Guid(1))], 20);
        assert_eq!(c.backend.dc[&(OTHER_PLAN, CPU, Guid(1))], 30);
        assert_eq!(c.backend.dc[&(PLAN, SUB_ENERGY_SAVER, ENERGY_SAVER_THRESHOLD)], 0);
        assert_eq!(c.backend.dc_mode, Some(MODE));
        for (path, value) in registry_changes() {
            assert_eq!(c.backend.registry.get(&path), value.as_ref());
        }
        assert_eq!(c.backend.ac, laptop().ac);
        c.disable().unwrap();
        unchanged(&c.backend, &laptop());
    }

    #[test]
    fn stops_at_exactly_ten_percent() {
        let mut c = Controller::new(laptop());
        c.enable(&battery(12)).unwrap();
        assert_eq!(c.tick(&battery(11)), None);
        assert!(c.is_on());
        assert_eq!(c.tick(&battery(10)), Some(Event::LowBattery(10)));
        assert!(!c.is_on());
        unchanged(&c.backend, &laptop());
        assert_eq!(c.tick(&battery(9)), None);
    }

    #[test]
    fn low_battery_is_fine_while_charging_but_not_after_unplugging() {
        let mut c = Controller::new(laptop());
        let charging = Status { plugged_in: true, ..battery(5) };
        c.enable(&charging).unwrap();
        assert_eq!(c.tick(&charging), None);
        assert_eq!(c.tick(&battery(5)), Some(Event::LowBattery(5)));
    }

    #[test]
    fn refuses_to_start_when_unsafe() {
        let mut c = Controller::new(laptop());
        assert!(c.enable(&battery(10)).is_err());
        assert!(c.enable(&Status { percent: None, ..battery(0) }).is_err());
        assert!(c.enable(&Status { has_battery: false, plugged_in: true, ..Default::default() }).is_err());
        unchanged(&c.backend, &laptop());
    }

    #[test]
    fn stops_if_charge_becomes_unreadable() {
        let mut c = Controller::new(laptop());
        c.enable(&battery(50)).unwrap();
        assert_eq!(c.tick(&Status { percent: None, ..battery(0) }), Some(Event::UnknownCharge));
        unchanged(&c.backend, &laptop());
    }

    #[test]
    fn recovers_after_a_crash() {
        let mut c = Controller::new(laptop());
        c.enable(&battery(50)).unwrap();
        let mut next = Controller::new(c.backend.clone());
        assert_eq!(next.recover(), Ok(true));
        unchanged(&next.backend, &laptop());
        assert_eq!(next.recover(), Ok(false));
    }

    #[test]
    fn follows_a_plan_change() {
        let mut c = Controller::new(laptop());
        c.enable(&battery(50)).unwrap();
        c.backend.scheme = OTHER_PLAN;
        assert_eq!(c.tick(&battery(50)), None);
        assert_eq!(c.backend.dc[&(PLAN, CPU, Guid(1))], 50);
        assert_eq!(c.backend.dc[&(OTHER_PLAN, CPU, Guid(1))], 90);
        c.disable().unwrap();
        unchanged(&c.backend, &Fake { scheme: OTHER_PLAN, ..laptop() });
    }

    #[test]
    fn keeps_what_the_user_changed_meanwhile() {
        let mut c = Controller::new(laptop());
        c.enable(&battery(50)).unwrap();
        c.backend.dc.insert((PLAN, CPU, Guid(1)), 65);
        c.disable().unwrap();
        assert_eq!(c.backend.dc[&(PLAN, CPU, Guid(1))], 65);
    }

    #[test]
    fn failed_restore_keeps_the_backup_for_a_retry() {
        let mut c = Controller::new(laptop());
        c.enable(&battery(50)).unwrap();
        c.backend.deny_writes = true;
        assert!(c.disable().is_err());
        assert!(c.backend.backup.is_some());
        c.backend.deny_writes = false;
        c.disable().unwrap();
        unchanged(&c.backend, &laptop());
    }

    #[test]
    fn changes_nothing_without_a_backup() {
        let mut c = Controller::new(Fake { deny_backup: true, ..laptop() });
        assert!(c.enable(&battery(50)).is_err());
        assert!(!c.is_on());
        unchanged(&c.backend, &Fake { deny_backup: true, ..laptop() });
    }

    #[test]
    fn registry_values_come_back_whether_changed_created_or_deleted() {
        let mut original = laptop();
        for (path, _) in registry_changes().into_iter().skip(1) {
            let text = path.name == "Scheduling Category";
            let value = if text { RegValue::Text("Medium".into()) } else { RegValue::Number(77) };
            original.registry.insert(path, value);
        }
        let mut c = Controller::new(original.clone());
        c.enable(&battery(50)).unwrap();
        assert!(c.saved() > 0);
        for (path, value) in registry_changes() {
            assert_eq!(c.backend.registry.get(&path), value.as_ref());
        }
        c.disable().unwrap();
        assert_eq!(c.saved(), 0);
        unchanged(&c.backend, &original);
    }

    #[test]
    fn reads_the_backup_of_version_1() {
        let text = format!("{OLD_BACKUP_HEADER}\nmode {} {}\nthrottling 0\nthrottling absent", Guid(0), MODE);
        let changes = decode(&text).unwrap();
        assert_eq!(changes.len(), 3);
        assert_eq!(decode(&encode(&changes)), Ok(changes));
    }

    #[test]
    fn reg_file_escapes_and_deletes() {
        let path = RegPath { root: Root::CurrentUser, key: r"A\B".into(), name: "n".into() };
        let text = reg_file(&[
            Change::Registry { path: path.clone(), old: None, new: Some(RegValue::Number(1)) },
            Change::Registry { path: path.clone(), old: Some(RegValue::Number(255)), new: None },
            Change::Registry { path, old: Some(RegValue::Text(r#"a\"b"#.into())), new: None },
        ]);
        for part in ["[HKEY_CURRENT_USER\\A\\B]\n\"n\"=-\n", "\"n\"=dword:000000ff\n", r#""n"="a\\\"b""#] {
            assert!(text.contains(part), "{part} not in {text}");
        }
    }

    #[test]
    fn guid_text_round_trips() {
        let text = "54533251-82be-4824-96c1-47b60b740d00";
        assert_eq!(CPU.to_string(), text);
        assert_eq!(format!("{{{}}}", text.to_uppercase()).parse(), Ok(CPU));
        assert!("nope".parse::<Guid>().is_err());
    }
}
