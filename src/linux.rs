//! Linux: the CPU, firmware and GPU settings in /sys and the desktop's power
//! profile. Linux has one set of values instead of one per power source, so
//! the boost sets the fast ones and keeps the others for later.

use crate::core::{valid_stop, LogKind, Platform, Settings, Status, Store};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Texts that differ between systems.
pub const NAME: &str = "Linux";
pub const PLAN_LABEL: &str = "Power profile";
pub const SETTINGS_RISK: &str = "Power settings change";

const BACKUP: &str = "var/lib/fullcharge/backup";
const BACKUP_HEADER: &str = "fullcharge-linux-1";
const CPU: &str = "sys/devices/system/cpu";
const FIRMWARE_PROFILE: &str = "sys/firmware/acpi/platform_profile";
/// TLP and similar tools set their own values when the power source changes.
/// This is how long they get before the boost checks its values again.
const SETTLE: Duration = Duration::from_secs(8);

#[derive(Clone, PartialEq, Debug)]
enum Place {
    /// Files that all hold the same value, one for each group of CPU cores.
    Files(Vec<String>),
    /// The profile from the desktop's power menu.
    Profile,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Change {
    name: String,
    place: Place,
    old: String,
    new: String,
}

impl Change {
    /// Whether the value outlives a restart. Most of /sys starts afresh.
    fn survives_restart(&self) -> bool {
        match &self.place {
            Place::Profile => true,
            Place::Files(paths) => paths.iter().any(|p| p == FIRMWARE_PROFILE),
        }
    }
}

type Sink = Box<dyn FnMut(LogKind, String)>;
type Export = Box<dyn FnMut(&str) -> Result<String, String>>;

pub struct Linux {
    /// "/", or a pretend system in tests.
    root: PathBuf,
    log: Sink,
    export: Export,
    source: Option<bool>,
    check_at: Option<Instant>,
    epoch: u32,
}

impl Linux {
    pub fn new(log: Sink, export: Export) -> Self {
        Self::at(PathBuf::from("/"), log, export)
    }

    /// For looking at the backup only.
    pub fn viewer() -> Self {
        Self::new(Box::new(|_, _| {}), Box::new(|_| Err("not available".into())))
    }

    fn at(root: PathBuf, log: Sink, export: Export) -> Self {
        Self { root, log, export, source: None, check_at: None, epoch: 0 }
    }

    /// The value of a file. Files with a list mark the active entry with
    /// brackets, as in "default [performance] powersave".
    fn read(&self, path: &str) -> Option<String> {
        let text = fs::read_to_string(self.root.join(path)).ok()?;
        let value = match text.split_once('[') {
            Some((_, rest)) => rest.split_once(']')?.0,
            None => text.trim(),
        };
        // The backup has one change per line, with tabs between the fields.
        (!value.is_empty() && !value.contains(['\n', '\t'])).then(|| value.to_string())
    }

    fn write_file(&self, path: &str, value: &str) -> Result<(), String> {
        // Never create a file: these all exist, or the setting does not.
        let file = OpenOptions::new().write(true).open(self.root.join(path));
        file.and_then(|mut f| f.write_all(value.as_bytes())).map_err(|e| e.to_string())
    }

    fn offers(&self, path: &str, value: &str) -> bool {
        fs::read_to_string(self.root.join(path))
            .is_ok_and(|t| t.split(|c: char| c.is_whitespace() || c == '[' || c == ']').any(|w| w == value))
    }

    /// Sorted names in a directory that start with `prefix`.
    fn entries(&self, dir: &str, prefix: &str) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.root.join(dir))
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.starts_with(prefix))
            .collect();
        names.sort();
        names
    }

    /// The profile of power-profiles-daemon, or of a stand-in such as TuneD.
    fn profile(&self) -> Option<String> {
        if self.root != Path::new("/") {
            return None;
        }
        let out = bus(&["get-property", PROFILES[0], PROFILES[1], PROFILES[2], PROFILES[3]]).ok()?;
        // The answer looks like: s "balanced"
        out.split('"').nth(1).filter(|p| !p.is_empty()).map(str::to_string)
    }

    /// Adds a change for `path`, together with others that are the same.
    fn add(&self, changes: &mut Vec<Change>, name: &str, path: String, new: &str) {
        let Some(old) = self.read(&path) else { return };
        let same = changes.iter_mut().find(|c| c.name == name && c.old == old && c.new == new);
        if let Some(Change { place: Place::Files(paths), .. }) = same {
            paths.push(path);
            return;
        }
        let place = Place::Files(vec![path]);
        changes.push(Change { name: name.into(), place, old, new: new.into() });
    }

    /// Whether another tool replaced any of the values.
    fn drifted(&self) -> bool {
        let text = self.load_backup().ok().flatten();
        let changes = text.and_then(|t| self.decode(&t).ok()).unwrap_or_default();
        changes.iter().any(|c| Self::matters(c) && Self::is_main(c) && !self.in_effect(c))
    }
}

/// Service, object, interface and property of the power profile.
const PROFILES: [&str; 4] = [
    "net.hadess.PowerProfiles", "/net/hadess/PowerProfiles", "net.hadess.PowerProfiles", "ActiveProfile",
];

fn bus(args: &[&str]) -> Result<String, String> {
    let out = Command::new("busctl")
        .args(["--system", "--timeout=5"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().replace('\n', " "))
    }
}

fn boot_id() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().to_string()
}

impl Platform for Linux {
    type Change = Change;

    /// The order matters. Restoring goes through it backwards.
    fn plan(&mut self) -> Result<Vec<Change>, String> {
        let mut all = Vec::new();
        // First, because its service then sets some of the files below.
        if let Some(old) = self.profile() {
            let (name, new) = ("Power profile".into(), "performance".into());
            all.push(Change { name, place: Place::Profile, old, new });
        }
        let choices = format!("{FIRMWARE_PROFILE}_choices");
        let best = ["performance", "balanced-performance", "balanced"];
        let best = best.into_iter().find(|p| self.offers(&choices, p));
        // "custom" means a vendor tool is in charge, and can't be written back.
        if let (Some(best), true) = (best, self.read(FIRMWARE_PROFILE).is_some_and(|p| p != "custom")) {
            self.add(&mut all, "Firmware profile", FIRMWARE_PROFILE.into(), best);
        }
        self.add(&mut all, "Turbo disabled", format!("{CPU}/intel_pstate/no_turbo"), "0");
        self.add(&mut all, "CPU limit in percent", format!("{CPU}/intel_pstate/max_perf_pct"), "100");
        self.add(&mut all, "CPU boost", format!("{CPU}/cpufreq/boost"), "1");
        let policies = self.entries(&format!("{CPU}/cpufreq"), "policy");
        let policy = |p: &str, file: &str| format!("{CPU}/cpufreq/{p}/{file}");
        for p in &policies {
            if let Some(max) = self.read(&policy(p, "cpuinfo_max_freq")) {
                self.add(&mut all, "CPU top speed in kHz", policy(p, "scaling_max_freq"), &max);
            }
        }
        // Before the governor: with "performance" there, this one is locked.
        for p in &policies {
            if self.offers(&policy(p, "energy_performance_available_preferences"), "performance") {
                let path = policy(p, "energy_performance_preference");
                self.add(&mut all, "CPU energy preference", path, "performance");
            }
        }
        for p in &policies {
            if self.offers(&policy(p, "scaling_available_governors"), "performance") {
                self.add(&mut all, "CPU governor", policy(p, "scaling_governor"), "performance");
            }
        }
        self.add(&mut all, "PCI Express power saving", ASPM.into(), "performance");
        self.add(&mut all, "Laptop mode", "proc/sys/vm/laptop_mode".into(), "0");
        for card in self.entries("sys/class/drm", "card") {
            let path = format!("sys/class/drm/{card}/device/power_dpm_force_performance_level");
            // "auto" is already fast under load. Only lift a forced low speed.
            if !card.contains('-') && self.read(&path).as_deref() == Some("low") {
                self.add(&mut all, "AMD graphics speed", path, "auto");
            }
        }
        Ok(all)
    }

    /// Plans again when the charger comes or goes, and once more if another
    /// tool then replaced the values.
    fn context(&mut self) -> Option<String> {
        let plugged_in = status_at(&self.root).plugged_in;
        if self.source.is_some_and(|s| s != plugged_in) {
            self.epoch += 1;
            self.check_at = Some(Instant::now() + SETTLE);
        }
        self.source = Some(plugged_in);
        if self.check_at.is_some_and(|t| Instant::now() >= t) {
            self.check_at = None;
            if self.drifted() {
                self.epoch += 1;
            }
        }
        Some(self.epoch.to_string())
    }

    fn matters(c: &Change) -> bool {
        c.old != c.new
    }

    fn is_main(c: &Change) -> bool {
        match &c.place {
            Place::Profile => true,
            Place::Files(paths) => paths.iter().any(|p| p == FIRMWARE_PROFILE || p.starts_with(CPU)),
        }
    }

    fn in_effect(&self, c: &Change) -> bool {
        match &c.place {
            Place::Profile => self.profile().as_ref() == Some(&c.new),
            Place::Files(paths) => paths.iter().all(|p| self.read(p).as_ref() == Some(&c.new)),
        }
    }

    fn changed_since(&self, c: &Change) -> bool {
        match &c.place {
            Place::Profile => !self.in_effect(c),
            Place::Files(paths) => !paths.iter().any(|p| self.read(p).as_ref() == Some(&c.new)),
        }
    }

    fn write(&mut self, c: &Change, new_value: bool) -> Result<(), String> {
        let value = if new_value { &c.new } else { &c.old };
        match &c.place {
            Place::Profile => {
                bus(&["set-property", PROFILES[0], PROFILES[1], PROFILES[2], PROFILES[3], "s", value])?;
                Ok(())
            }
            Place::Files(paths) => {
                let mut result = Ok(());
                for path in paths {
                    // When restoring, skip files the user changed meanwhile.
                    if new_value || self.read(path).as_ref() == Some(&c.new) {
                        result = result.and(self.write_file(path, value));
                    }
                }
                result
            }
        }
    }

    /// The kernel uses every value as soon as it is written.
    fn commit(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn wording(&self, c: &Change) -> (LogKind, String) {
        (LogKind::Changed, format!("Changed {}: {} to {}", c.name, c.old, c.new))
    }

    fn original(&self, c: &Change) -> String {
        format!("{}: {}", c.name, c.old)
    }

    fn encode(changes: &[Change]) -> String {
        let mut out = format!("{BACKUP_HEADER}\t{}", boot_id());
        for Change { name, place, old, new } in changes {
            let place = match place {
                Place::Profile => "profile".to_string(),
                Place::Files(paths) => paths.join(","),
            };
            out += &format!("\n{name}\t{place}\t{old}\t{new}");
        }
        out
    }

    fn decode(&self, text: &str) -> Result<Vec<Change>, String> {
        let mut lines = text.lines();
        let same_boot = match lines.next().and_then(|l| l.split_once('\t')) {
            Some((BACKUP_HEADER, id)) => id == boot_id(),
            _ => return Err("The saved settings backup is not readable.".into()),
        };
        let changes = lines.map(|line| match line.split('\t').collect::<Vec<_>>()[..] {
            [name, place, old, new] => Ok(Change {
                name: name.into(),
                place: match place {
                    "profile" => Place::Profile,
                    paths => Place::Files(paths.split(',').map(str::to_string).collect()),
                },
                old: old.into(),
                new: new.into(),
            }),
            _ => Err(format!("Unknown line in the settings backup: {line}")),
        });
        let changes: Vec<Change> = changes.collect::<Result<_, _>>()?;
        // A restart already reset the rest, so there is nothing to undo.
        Ok(changes.into_iter().filter(|c| same_boot || c.survives_restart()).collect())
    }

    fn readable(changes: &[Change]) -> String {
        let quote = |s: &str| format!("'{}'", s.replace('\'', r"'\''"));
        let mut out = String::from("#!/bin/sh\n# Fullcharge by lolcat: your original settings from before the boost.\n");
        out += "# Run this file with sudo to put them back by hand.\n\n";
        for c in changes.iter().rev().filter(|c| Self::matters(c)) {
            match &c.place {
                Place::Profile => {
                    let to = PROFILES.join(" ");
                    out += &format!("busctl --system set-property {to} s {}\n", quote(&c.old));
                }
                Place::Files(paths) => {
                    for p in paths {
                        out += &format!("echo {} > {}\n", quote(&c.old), quote(&format!("/{p}")));
                    }
                }
            }
        }
        out
    }
}

const ASPM: &str = "sys/module/pcie_aspm/parameters/policy";

impl Store for Linux {
    fn load_backup(&self) -> Result<Option<String>, String> {
        match fs::read_to_string(self.root.join(BACKUP)) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("Reading the backup: {e}")),
        }
    }

    /// Written under another name first, so a power cut can't leave half of it.
    fn save_backup(&mut self, text: &str) -> Result<(), String> {
        let path = self.root.join(BACKUP);
        let new = path.with_extension("new");
        let save = || -> std::io::Result<()> {
            let dir = path.parent().unwrap_or(&self.root);
            fs::create_dir_all(dir)?;
            let mut file = File::create(&new)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            fs::rename(&new, &path)?;
            File::open(dir)?.sync_all()
        };
        save().map_err(|e| format!("Saving the backup: {e}"))
    }

    fn clear_backup(&mut self) -> Result<(), String> {
        match fs::remove_file(self.root.join(BACKUP)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Clearing the backup: {e}")),
            _ => Ok(()),
        }
    }

    fn export(&mut self, text: &str) -> Result<String, String> {
        (self.export)(text)
    }

    fn log(&mut self, kind: LogKind, text: String) {
        (self.log)(kind, text)
    }
}

pub fn status() -> Status {
    status_at(Path::new("/"))
}

fn status_at(root: &Path) -> Status {
    let dir = root.join("sys/class/power_supply");
    let (mut mains, mut online, mut discharging) = (false, false, false);
    let (mut now, mut full, mut rate) = (0.0, 0.0, 0.0);
    let mut percents = Vec::new();
    let mut batteries = 0;
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let text = |file: &str| {
            fs::read_to_string(entry.path().join(file)).map(|t| t.trim().to_string()).unwrap_or_default()
        };
        let number = |file: &str| text(file).parse::<f64>().ok();
        // Mice, keyboards and phones have batteries too.
        if text("scope") == "Device" {
            continue;
        }
        if text("type") != "Battery" {
            mains = true;
            online |= matches!(number("online"), Some(n) if n > 0.0);
            continue;
        }
        if text("present") == "0" {
            continue;
        }
        batteries += 1;
        discharging |= text("status") == "Discharging";
        percents.extend(number("capacity"));
        // Some batteries count in energy and some in charge.
        for (level, top, flow) in
            [("energy_now", "energy_full", "power_now"), ("charge_now", "charge_full", "current_now")]
        {
            if let (Some(n), Some(f)) = (number(level), number(top)) {
                now += n;
                full += f;
                rate += number(flow).unwrap_or(0.0).abs();
                break;
            }
        }
    }
    // Several batteries count by their size, a single one as it says.
    let percent = match percents[..] {
        [] if full > 0.0 => Some(now / full * 100.0),
        [] => None,
        [one] => Some(one),
        _ if full > 0.0 => Some(now / full * 100.0),
        _ => Some(percents.iter().sum::<f64>() / percents.len() as f64),
    };
    Status {
        plugged_in: if mains { online } else { !discharging },
        has_battery: batteries > 0,
        percent: percent.map(|p| p.clamp(0.0, 100.0) as u8),
        seconds_left: (discharging && rate > 0.0 && now > 0.0).then(|| (now / rate * 3600.0) as u32),
        battery_saver: false,
    }
}

/// The active profile, read without asking any service.
pub fn plan_name() -> Option<String> {
    let system = Linux::viewer();
    let name = system
        .read(FIRMWARE_PROFILE)
        .or_else(|| system.read(&format!("{CPU}/cpufreq/policy0/scaling_governor")))?;
    let name = name.replace('-', " ");
    let first = name.chars().next()?.to_uppercase();
    Some(first.chain(name.chars().skip(1)).collect())
}

pub fn maker() -> String {
    fs::read_to_string("/sys/class/dmi/id/sys_vendor").unwrap_or_default().trim().to_string()
}

pub fn user_id() -> u32 {
    // SAFETY: this call can't fail.
    unsafe { libc::geteuid() }
}

/// Local date and time, for file names and for the log.
pub fn now() -> (String, String) {
    // SAFETY: both structs are plain data and outlive the calls.
    let t = unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        let seconds = libc::time(std::ptr::null_mut());
        libc::localtime_r(&seconds, &mut t);
        t
    };
    let clock = |sep: &str| format!("{:02}{sep}{:02}{sep}{:02}", t.tm_hour, t.tm_min, t.tm_sec);
    let date = format!("{:04}{:02}{:02}", t.tm_year + 1900, t.tm_mon + 1, t.tm_mday);
    (format!("{date}-{}", clock("")), clock(":"))
}

/// Where the log and the readable copies go.
pub fn folder() -> PathBuf {
    std::env::temp_dir().join(format!("fullcharge-{}", user_id()))
}

/// Everyone can write to the temp folder, so ours has to be really ours.
fn own_folder() -> Result<PathBuf, String> {
    let dir = folder();
    let _ = fs::DirBuilder::new().mode(0o700).create(&dir);
    let info = fs::symlink_metadata(&dir).map_err(|e| e.to_string())?;
    if info.is_dir() && info.uid() == user_id() {
        Ok(dir)
    } else {
        Err(format!("{} belongs to someone else", dir.display()))
    }
}

/// Creates a new file and never opens an existing one.
pub fn new_file(name: &str, extension: &str) -> Result<(PathBuf, File), String> {
    let dir = own_folder()?;
    let stamp = now().0;
    for n in 1..100 {
        let suffix = if n == 1 { String::new() } else { format!("-{n}") };
        let path = dir.join(format!("{name}-{stamp}{suffix}.{extension}"));
        match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("too many files with the same name".into())
}

/// This user's settings, in the usual place for them.
fn settings_file() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?;
    Some(dir.join("fullcharge/settings"))
}

/// Anything missing or unreadable keeps its default.
pub fn load_settings() -> Settings {
    let text = settings_file().and_then(|p| fs::read_to_string(p).ok()).unwrap_or_default();
    parse_settings(&text)
}

fn parse_settings(text: &str) -> Settings {
    let mut s = Settings::default();
    for line in text.lines() {
        match line.split_once('=') {
            Some(("stop_at", v)) => s.stop_at = v.parse().map_or(s.stop_at, valid_stop),
            Some(("glass", v)) => s.glass = v == "true",
            _ => {}
        }
    }
    s
}

pub fn save_settings(s: Settings) -> Result<(), String> {
    let path = settings_file().ok_or("there is no home folder")?;
    let save = || -> std::io::Result<()> {
        fs::create_dir_all(path.parent().unwrap_or(&path))?;
        fs::write(&path, format!("stop_at={}\nglass={}\n", s.stop_at, s.glass))
    };
    save().map_err(|e| e.to_string())
}

/// Starts a program and cleans up after it without waiting here.
fn launch(program: &str, args: &[&str]) {
    let child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        std::thread::spawn(move || child.wait());
    }
}

/// Shows the folder in the file manager.
pub fn open_folder() {
    if let Ok(dir) = own_folder() {
        launch("xdg-open", &[&dir.to_string_lossy()]);
    }
}

pub fn message(text: &str) {
    eprintln!("{text}");
    launch("notify-send", &["--app-name=Fullcharge", "--icon=fullcharge", "Fullcharge", text]);
}

/// Whether the desktop lets apps animate.
pub fn animations_enabled() -> bool {
    let out = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .stderr(Stdio::null())
        .output();
    !out.is_ok_and(|o| o.stdout.starts_with(b"false"))
}

/// Holds a lock file until the process ends. False when it is taken.
pub fn hold_lock(path: &Path) -> bool {
    let file = OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(path);
    // Without a lock file there is nothing to tell from, so carry on.
    let Ok(file) = file else { return true };
    let free = !matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock));
    std::mem::forget(file);
    free
}

/// False when this user has another copy running.
pub fn claim_single_instance() -> bool {
    match own_folder() {
        Ok(dir) => hold_lock(&dir.join("lock")),
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Controller, Event};

    const FILES: [(&str, &str); 16] = [
        ("sys/devices/system/cpu/intel_pstate/no_turbo", "1"),
        ("sys/devices/system/cpu/cpufreq/policy0/scaling_governor", "powersave"),
        ("sys/devices/system/cpu/cpufreq/policy0/scaling_available_governors", "performance powersave"),
        ("sys/devices/system/cpu/cpufreq/policy0/cpuinfo_max_freq", "4000000"),
        ("sys/devices/system/cpu/cpufreq/policy0/scaling_max_freq", "2000000"),
        ("sys/devices/system/cpu/cpufreq/policy1/scaling_governor", "powersave"),
        ("sys/devices/system/cpu/cpufreq/policy1/scaling_available_governors", "performance powersave"),
        ("sys/devices/system/cpu/cpufreq/policy1/cpuinfo_max_freq", "3000000"),
        ("sys/devices/system/cpu/cpufreq/policy1/scaling_max_freq", "3000000"),
        ("sys/firmware/acpi/platform_profile", "low-power"),
        ("sys/firmware/acpi/platform_profile_choices", "low-power balanced performance"),
        ("sys/class/power_supply/AC/type", "Mains"),
        ("sys/class/power_supply/AC/online", "0"),
        ("sys/class/power_supply/BAT0/type", "Battery"),
        ("sys/class/power_supply/BAT0/status", "Discharging"),
        ("sys/class/power_supply/BAT0/capacity", "60"),
    ];

    /// A pretend laptop in its own folder.
    fn laptop(name: &str) -> (PathBuf, Controller<Linux>) {
        let root = std::env::temp_dir().join(format!("fullcharge-test-{}-{name}", std::process::id()));
        for (path, value) in FILES {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, value).unwrap();
        }
        let system = Linux::at(root.clone(), Box::new(|_, _| {}), Box::new(|_| Ok("copy".into())));
        (root, Controller::new(system))
    }

    fn original(root: &Path) {
        for (path, value) in FILES {
            assert_eq!(fs::read_to_string(root.join(path)).unwrap(), value, "{path}");
        }
        assert!(!root.join(BACKUP).exists());
    }

    #[test]
    fn enable_and_disable_restore_exactly() {
        let (root, mut c) = laptop("restore");
        let status = status_at(&root);
        assert_eq!((status.percent, status.plugged_in, status.has_battery), (Some(60), false, true));
        c.enable(&status).unwrap();
        let read = |p: &str| fs::read_to_string(root.join(p)).unwrap();
        assert_eq!(read(FILES[0].0), "0");
        assert_eq!(read(FILES[1].0), "performance");
        assert_eq!(read(FILES[4].0), "4000000");
        assert_eq!(read(FIRMWARE_PROFILE), "performance");
        assert_eq!(c.matched().done, c.matched().total);
        c.disable().unwrap();
        original(&root);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn settings_ignore_nonsense() {
        assert_eq!(parse_settings("stop_at=45\nglass=true"), Settings { stop_at: 45, glass: true });
        assert_eq!(parse_settings("stop_at=3\nglass=what"), Settings::default());
        assert_eq!(parse_settings("stop_at=900\nother"), Settings::default());
    }

    #[test]
    fn stops_at_ten_percent() {
        let (root, mut c) = laptop("cutoff");
        c.enable(&status_at(&root)).unwrap();
        let low = Status { percent: Some(10), ..status_at(&root) };
        assert_eq!(c.tick(&low), Some(Event::LowBattery(10)));
        original(&root);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn after_a_restart_only_lasting_settings_are_restored() {
        let (root, mut c) = laptop("reboot");
        c.enable(&status_at(&root)).unwrap();
        let backup = fs::read_to_string(root.join(BACKUP)).unwrap().replace(&boot_id(), "another-boot");
        fs::write(root.join(BACKUP), backup).unwrap();
        c.disable().unwrap();
        let read = |p: &str| fs::read_to_string(root.join(p)).unwrap();
        assert_eq!(read(FIRMWARE_PROFILE), "low-power");
        assert_eq!(read(FILES[1].0), "performance");
        fs::remove_dir_all(root).unwrap();
    }
}
