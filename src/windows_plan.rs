//! What to change on Windows: power plan values, the power mode and the
//! registry. The calls into Windows are behind a trait, so this is unit tested
//! on any system.

use crate::core::{LogKind, Platform, Store};
use std::fmt;
use std::str::FromStr;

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

/// Values that beat even the plugged-in ones, against stutter: group, setting,
/// value. Most are hidden in Windows' own settings. PCs lack some of them.
const TARGETS: [(Guid, Guid, u32); 29] = [
    // Processor: react at once, but leave room for the graphics chip, which often
    // shares one power budget with the CPU.
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0x36687f9e_e3a5_4dbf_b1dc_15eb381c6863), 15), // energy preference
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0x36687f9e_e3a5_4dbf_b1dc_15eb381c6864), 15), // the same for efficiency cores
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0xbc5038f7_23e0_4960_96da_33abaf5935ec), 100), // top speed
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0xbc5038f7_23e0_4960_96da_33abaf5935ed), 100), // top speed, efficiency cores
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0x75b0ae3f_bce0_45a7_8c89_c9611c25e100), 0), // no frequency cap
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0x75b0ae3f_bce0_45a7_8c89_c9611c25e101), 0), // no frequency cap, efficiency cores
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0xbe337238_0d82_4146_a960_4f3749d470c7), 2), // boost: aggressive
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0x45bcc044_d885_43e2_8605_ee0ec6e96b59), 100), // boost policy
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0x0cc5b647_c1df_4637_891a_dec35c318583), 100), // no parked cores
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0x0cc5b647_c1df_4637_891a_dec35c318584), 100), // no parked cores, efficiency cores
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0xea062031_0e34_4ff1_9b6d_eb1059334028), 100), // all cores allowed
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0x465e1f50_b610_473a_ab58_00d1077dc418), 2), // speed up in one step
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0x619b7505_003b_4e82_b7a6_4dd29c300971), 100), // full speed when a program needs a quick answer
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0x94d3a615_a899_4ac5_ae2b_e4d8f634367f), 1), // fan before slowdown
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0x3b04d4fd_1cc7_4f23_ab1c_d1337819c4bb), 0), // no throttle states
    (Guid(0x54533251_82be_4824_96c1_47b60b740d00), Guid(0x4e4450b3_6179_4e91_b8f1_5bb9938f81a1), 0), // no duty cycling
    // Graphics and the links to it.
    (Guid(0x501a4d13_42af_4429_9fd1_a8218c268e20), Guid(0xee12f906_d277_404b_b6da_e5fa1a576df5), 0), // PCI Express link always awake
    (Guid(0x5fb4938d_1ee8_4b0f_9a3c_5036b0ab995c), Guid(0xdd848b2a_8a5d_4451_9ae2_39cd41658f6c), 0), // no low-power graphics chip by default
    (Guid(0x44f3beca_a7c0_460e_9df2_bb8b99e0cba6), Guid(0x3619c3f2_afb2_4afc_b0e9_e7fef372de36), 2), // Intel graphics: maximum performance
    (Guid(0xc763b4ec_0e50_4b6b_9bed_2b92a6ee884e), Guid(0x7ec1751b_60ed_4588_afb5_9819d3d77d90), 3), // AMD slider: best performance
    (Guid(0xe276e160_7cb0_43c6_b20b_73f5dce39954), Guid(0xa1662ab2_9d34_4e53_ba8b_2639b9e20857), 3), // switchable graphics: maximum performance
    (Guid(0x9596fb26_9850_41fd_ac3e_f7c3c00afd4b), Guid(0x10778347_1370_4ee0_8bbd_33bdacaade49), 1), // video: prefer smooth playback
    (Guid(0x9596fb26_9850_41fd_ac3e_f7c3c00afd4b), Guid(0x34c7b99f_9a6d_4b3c_8dc7_b6693b78cef4), 0), // video: prefer quality
    // Devices that hiccup when they wake up.
    (Guid(0x19cbb8fa_5279_450e_9fac_8a3d5fedd0c1), Guid(0x12bbebe6_58d6_4636_95bb_3217ef867c1a), 0), // Wi-Fi at full power
    (Guid(0x2a737441_1930_4402_8d77_b2bebba308a3), Guid(0x48e6b7a6_50f5_4782_a5d4_53bb8f07e226), 0), // USB devices stay awake
    (Guid(0x0012ee47_9041_4b5d_9b77_535fba8b1442), Guid(0x0b2d69d7_a2a1_449c_9680_f91c70521c60), 0), // SATA link always awake
    (Guid(0x0012ee47_9041_4b5d_9b77_535fba8b1442), Guid(0x6738e2c4_e8a5_4a42_b16a_e040e769756e), 0), // disks never turn off
    // Battery saver never starts by itself.
    (Guid(0xde830923_a562_41af_a086_e3a2c6bad2da), Guid(0xe69653ca_cf7f_4f05_aa73_cb833fa90ad4), 0),
    (Guid(0xde830923_a562_41af_a086_e3a2c6bad2da), Guid(0x5c5bb349_ad29_4ee2_9d0b_2b25270f7a81), 0),
];

/// The "Best performance" power mode.
const BEST_PERFORMANCE: Guid = Guid(0xded574b5_45a0_4f42_8737_46345c09c238);

/// NVIDIA driver settings: number, value, and what the log says.
const DRIVER: [(u32, u32, &str); 3] = [
    // Battery Boost holds games at a low frame rate on battery.
    (0x1011_5c8c, 1023, "NVIDIA Battery Boost frame limit"),
    (0x1011_5c8d, 0, "NVIDIA quiet mode"),
    (0x1057_eb71, 1, "NVIDIA power management mode"),
];

/// Added only where the value does not exist yet, because one that does was put
/// there by Windows, a driver or the user. All of them wait for a restart.
fn added_after_restart(nvidia: Vec<String>, network: Vec<String>) -> Vec<(RegPath, RegValue)> {
    let mut all: Vec<(String, &str, u32)> = [
        // Timers as exact as a game asks for, even while its window is hidden.
        (r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel", "GlobalTimerResolutionRequests", 1),
        // Overlay planes off: NVIDIA's own advice against stutter and flicker.
        (r"SOFTWARE\Microsoft\Windows\Dwm", "OverlayTestMode", 5),
        // USB ports never sleep.
        (r"SYSTEM\CurrentControlSet\Services\USB", "DisableSelectiveSuspend", 1),
        // No bookkeeping of how much energy each program uses.
        (r"SYSTEM\CurrentControlSet\Control\Power", "EnergyEstimationEnabled", 0),
        (
            r"SYSTEM\CurrentControlSet\Control\Power\EnergyEstimation\TaggedEnergy",
            "DisableTaggedEnergyLogging",
            1,
        ),
    ]
    .into_iter()
    .map(|(key, name, value)| (key.to_string(), name, value))
    .collect();
    for key in nvidia {
        // Fixed top speed on battery and on the charger.
        for (name, value) in
            [("PerfLevelSrc", 0x2222), ("PowerMizerEnable", 1), ("PowerMizerLevel", 1), ("PowerMizerLevelAC", 1)]
        {
            all.push((key.clone(), name, value));
        }
    }
    // Windows may not switch network adapters off to save power.
    all.extend(network.into_iter().map(|key| (key, "PnPCapabilities", 24)));
    let path = |key, name: &str| RegPath { root: Root::LocalMachine, key, name: name.into() };
    all.into_iter().map(|(key, name, value)| (path(key, name), RegValue::Number(value))).collect()
}

/// Where Windows keeps which graphics chip a program uses.
const GPU_CHOICES: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";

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
        (
            CurrentUser,
            r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
            "AppCaptureEnabled",
            Some(Number(0)),
        ),
        (CurrentUser, r"System\GameConfigStore", "GameDVR_Enabled", Some(Number(0))),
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

/// What this needs from Windows. The tests use a pretend one.
pub trait Backend: Store {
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
    /// Programs that Windows knows to be games, by their full path.
    fn games(&self) -> Vec<String>;
    /// Registry keys of the NVIDIA graphics driver and of network adapters.
    fn nvidia_keys(&self) -> Vec<String>;
    fn network_keys(&self) -> Vec<String>;
    fn has_nvidia(&self) -> bool;
    /// None when the user never chose a value.
    fn read_driver(&self, id: u32) -> Result<Option<u32>, String>;
    fn write_driver(&mut self, id: u32, v: Option<u32>) -> Result<(), String>;
    fn describe_pc(&self) -> Vec<String> {
        Vec::new()
    }
    /// The only screen in use, its refresh rate, and the best one it has.
    fn screen(&self) -> Option<(String, u32, u32)>;
    fn refresh_rate(&self, screen: &str) -> Option<u32>;
    fn set_refresh_rate(&mut self, screen: &str, hertz: u32) -> Result<(), String>;
}

/// One change, holding the value before it and the value after it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Change {
    Setting { scheme: Guid, group: Guid, setting: Guid, old: u32, new: u32 },
    Mode { old: Guid, new: Guid },
    /// `lasting` ones only work after a restart.
    Registry { path: RegPath, old: Option<RegValue>, new: Option<RegValue>, lasting: bool },
    Driver { id: u32, old: Option<u32>, new: u32 },
    Screen { name: String, old: u32, new: u32 },
}

impl Change {
    fn lasts(&self) -> bool {
        matches!(self, Change::Registry { lasting: true, .. })
    }

    /// False when the value was already what we want.
    fn matters(&self) -> bool {
        match self {
            Change::Setting { old, new, .. } => old != new,
            Change::Mode { old, new } => old != new,
            Change::Registry { old, new, .. } => old != new,
            Change::Driver { old, new, .. } => *old != Some(*new),
            Change::Screen { old, new, .. } => old != new,
        }
    }
}

/// Keeps the name the app had at first, so backups stay readable.
const BACKUP_HEADER: &str = "unplugged-backup-2";
/// Version 1.0 of the app: separated by spaces.
const OLD_BACKUP_HEADER: &str = "unplugged-backup-1";

fn driver_name(id: u32) -> &'static str {
    DRIVER.iter().find(|d| d.0 == id).map_or("an NVIDIA setting", |d| d.2)
}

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
            Change::Registry { path, old, new, lasting } => format!(
                "{}\t{}\t{}\t{}\t{}\t{}",
                if *lasting { "lasting" } else { "registry" },
                path.root.name(), path.key, path.name, encode_value(old), encode_value(new),
            ),
            Change::Driver { id, old, new } => {
                format!("driver\t{id}\t{}\t{new}", old.map_or("absent".into(), |v| v.to_string()))
            }
            Change::Screen { name, old, new } => format!("screen\t{name}\t{old}\t{new}"),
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
        lasting: false,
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
            [kind @ ("registry" | "lasting"), root, key, name, old, new] => Ok(Change::Registry {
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
                lasting: kind == "lasting",
            }),
            ["driver", id, old, new] => Ok(Change::Driver {
                id: num(id)?,
                old: if old == "absent" { None } else { Some(num(old)?) },
                new: num(new)?,
            }),
            ["screen", name, old, new] => {
                Ok(Change::Screen { name: name.into(), old: num(old)?, new: num(new)? })
            }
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

impl<B: Backend> Platform for B {
    type Change = Change;

    fn plan(&mut self) -> Result<Vec<Change>, String> {
        let scheme = self.active_scheme()?;
        let ac_mode = self.ac_mode();
        let mut changes = Vec::new();
        // A power mode is stored like a plan and overrides the plan's values.
        let best = Some(BEST_PERFORMANCE);
        let mut schemes = vec![scheme];
        schemes.extend(ac_mode.filter(|m| *m != Guid::default() && Some(*m) != best));
        schemes.extend(best);
        schemes.dedup();
        for scheme in schemes {
            for group in MIRRORED_GROUPS {
                for setting in self.settings(scheme, group) {
                    let ac = self.read_ac(scheme, group, setting);
                    let dc = self.read_dc(scheme, group, setting);
                    if let (Ok(new), Ok(old)) = (ac, dc) {
                        changes.push(Change::Setting { scheme, group, setting, old, new });
                    }
                }
            }
            for (group, setting, value) in TARGETS {
                let key = (scheme, group, setting);
                let known = changes.iter_mut().find_map(|c| match c {
                    Change::Setting { scheme, group, setting, new, .. }
                        if (*scheme, *group, *setting) == key => Some(new),
                    _ => None,
                });
                if let Some(new) = known {
                    *new = value;
                } else if let Ok(old) = self.read_dc(scheme, group, setting) {
                    changes.push(Change::Setting { scheme, group, setting, old, new: value });
                }
            }
        }
        if let Some(old) = self.dc_mode() {
            changes.push(Change::Mode { old, new: BEST_PERFORMANCE });
        }
        for (path, new) in registry_changes() {
            match self.read_registry(&path) {
                // The backup is one line per change.
                Ok(Some(RegValue::Text(t))) if t.contains(['\t', '\n', '\r']) => self.log(LogKind::Failed, format!("Skipped {path}: its value can't be backed up")),
                Ok(old) => changes.push(Change::Registry { path, old, new, lasting: false }),
                Err(e) => self.log(LogKind::Failed, format!("Skipped {path}: {e}")),
            }
        }
        for game in self.games().into_iter().filter(|g| !g.contains(['\t', '\n', '\r'])) {
            let path = RegPath { root: Root::CurrentUser, key: GPU_CHOICES.into(), name: game };
            // One text holds several options. Keep the others, and keep the
            // graphics chip if the user already picked one.
            let old = match self.read_registry(&path) {
                Ok(None) => None,
                Ok(Some(RegValue::Text(t))) if !t.contains("GpuPreference") && !t.contains(['\t', '\n', '\r']) => Some(t),
                _ => continue,
            };
            let mut text = old.clone().unwrap_or_default();
            if !text.is_empty() && !text.ends_with(';') {
                text.push(';');
            }
            let new = Some(RegValue::Text(text + "GpuPreference=2;"));
            changes.push(Change::Registry { path, old: old.map(RegValue::Text), new, lasting: false });
        }
        for (path, new) in added_after_restart(self.nvidia_keys(), self.network_keys()) {
            match self.read_registry(&path) {
                Ok(None) => changes.push(Change::Registry { path, old: None, new: Some(new), lasting: true }),
                Ok(Some(now)) if now == new => {}
                Ok(Some(now)) => self.log(LogKind::Info, format!("Left {path} as it was: {now}")),
                Err(e) => self.log(LogKind::Info, format!("Left {path} as it was: {e}")),
            }
        }
        if self.has_nvidia() {
            for (id, new, name) in DRIVER {
                match self.read_driver(id) {
                    Ok(old) => changes.push(Change::Driver { id, old, new }),
                    Err(e) => self.log(LogKind::Failed, format!("Skipped {name}: {e}")),
                }
            }
        }
        if let Some((name, old, new)) = self.screen() {
            changes.push(Change::Screen { name, old, new });
        }
        Ok(changes)
    }

    fn facts(&self) -> Vec<String> {
        self.describe_pc()
    }

    /// Follows the user to another power plan or power mode.
    fn context(&mut self) -> Option<String> {
        Some(format!("{} {:?}", self.active_scheme().ok()?, self.ac_mode()))
    }

    fn matters(c: &Change) -> bool {
        c.matters()
    }

    fn outlasts(c: &Change) -> bool {
        c.lasts()
    }

    fn same_place(a: &Change, b: &Change) -> bool {
        matches!((a, b), (Change::Registry { path: a, .. }, Change::Registry { path: b, .. }) if a == b)
    }

    fn is_main(c: &Change) -> bool {
        matches!(c, Change::Setting { .. })
    }

    fn write(&mut self, c: &Change, new_value: bool) -> Result<(), String> {
        match c {
            Change::Setting { scheme, group, setting, old, new } => {
                self.write_dc(*scheme, *group, *setting, if new_value { *new } else { *old })
            }
            Change::Mode { old, new } => self.set_dc_mode(if new_value { *new } else { *old }),
            Change::Registry { path, old, new, .. } => {
                self.write_registry(path, if new_value { new } else { old }.as_ref())
            }
            Change::Driver { id, old, new } => self.write_driver(*id, if new_value { Some(*new) } else { *old }),
            Change::Screen { name, old, new } => self.set_refresh_rate(name, if new_value { *new } else { *old }),
        }
    }

    fn wording(&self, c: &Change) -> (LogKind, String) {
        match c {
            Change::Setting { scheme, group, setting, old, new } => {
                let name = self.setting_name(*scheme, *group, *setting);
                (LogKind::Changed, format!("Changed {name} on battery: {old} to {new}"))
            }
            Change::Mode { .. } => {
                (LogKind::Changed, "Changed the battery power mode to Best performance".into())
            }
            Change::Registry { path, old: Some(old), new: Some(new), .. } => {
                (LogKind::Changed, format!("Changed {path}: {old} to {new}"))
            }
            Change::Registry { path, new: Some(new), .. } => {
                let wait = if c.lasts() { ", works after a restart" } else { "" };
                (LogKind::Created, format!("Created {path} = {new}{wait}"))
            }
            Change::Registry { path, .. } => (LogKind::Deleted, format!("Deleted {path}")),
            Change::Driver { id, old, new } => {
                let old = old.map_or("driver default".into(), |v| v.to_string());
                (LogKind::Changed, format!("Changed {}: {old} to {new}", driver_name(*id)))
            }
            Change::Screen { old, new, .. } => {
                (LogKind::Changed, format!("Changed the screen's refresh rate: {old} to {new} Hz"))
            }
        }
    }

    fn original(&self, c: &Change) -> String {
        match c {
            Change::Setting { scheme, group, setting, old, .. } => {
                format!("{} on battery: {old}", self.setting_name(*scheme, *group, *setting))
            }
            Change::Mode { .. } => "the battery power mode".into(),
            Change::Registry { path, old: Some(old), .. } => format!("{path}: {old}"),
            Change::Registry { path, .. } => format!("{path}: removed again"),
            Change::Driver { id, old, .. } => {
                format!("{}: {}", driver_name(*id), old.map_or("driver default".into(), |v| v.to_string()))
            }
            Change::Screen { old, .. } => format!("the screen's refresh rate: {old} Hz"),
        }
    }

    fn in_effect(&self, c: &Change) -> bool {
        match c {
            Change::Setting { scheme, group, setting, new, .. } => {
                self.read_dc(*scheme, *group, *setting) == Ok(*new)
            }
            Change::Mode { new, .. } => self.dc_mode() == Some(*new),
            Change::Registry { path, new, .. } => self.read_registry(path).as_ref() == Ok(new),
            Change::Driver { id, new, .. } => self.read_driver(*id) == Ok(Some(*new)),
            Change::Screen { name, new, .. } => self.refresh_rate(name) == Some(*new),
        }
    }

    fn commit(&mut self) -> Result<(), String> {
        let scheme = self.active_scheme()?;
        self.activate(scheme)
    }

    fn encode(changes: &[Change]) -> String {
        encode(changes)
    }

    fn decode(&self, text: &str) -> Result<Vec<Change>, String> {
        decode(text)
    }

    fn readable(changes: &[Change]) -> String {
        reg_file(changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Controller, Event, Matched, Status};
    use std::collections::BTreeMap;

    const PLAN: Guid = Guid(1);
    const OTHER_PLAN: Guid = Guid(2);
    const MODE: Guid = BEST_PERFORMANCE;
    const SUB_ENERGY_SAVER: Guid = Guid(0xde830923_a562_41af_a086_e3a2c6bad2da);
    const ENERGY_SAVER_THRESHOLD: Guid = Guid(0xe69653ca_cf7f_4f05_aa73_cb833fa90ad4);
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
        driver: BTreeMap<u32, u32>,
        hertz: u32,
        backup: Option<String>,
        deny_writes: bool,
        deny_backup: bool,
        activations: usize,
    }

    impl Store for Fake {
        fn export(&mut self, _: &str) -> Result<String, String> { Ok("file.reg".into()) }
        fn log(&mut self, _: LogKind, _: String) {}
        fn load_backup(&self) -> Result<Option<String>, String> { Ok(self.backup.clone()) }
        fn save_backup(&mut self, t: &str) -> Result<(), String> {
            if self.deny_backup { return Err("denied".into()); }
            // Only the part that waits for a restart may be written over.
            let old = self.backup.as_deref().map(|b| decode(b).unwrap()).unwrap_or_default();
            let new = decode(t).unwrap();
            assert!(old.iter().all(|c| new.contains(c) || !c.lasts()), "lost part of a backup");
            self.backup = Some(t.into());
            Ok(())
        }
        fn clear_backup(&mut self) -> Result<(), String> { self.backup = None; Ok(()) }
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
        fn games(&self) -> Vec<String> { vec![r"C:\Games\a.exe".into()] }
        fn nvidia_keys(&self) -> Vec<String> { vec!["gpu".into()] }
        fn network_keys(&self) -> Vec<String> { vec!["wifi".into()] }
        fn has_nvidia(&self) -> bool { true }
        fn read_driver(&self, id: u32) -> Result<Option<u32>, String> { Ok(self.driver.get(&id).copied()) }
        fn write_driver(&mut self, id: u32, v: Option<u32>) -> Result<(), String> {
            match v {
                Some(v) => self.driver.insert(id, v),
                None => self.driver.remove(&id),
            };
            Ok(())
        }
        fn screen(&self) -> Option<(String, u32, u32)> { Some(("screen".into(), self.hertz, 144)) }
        fn refresh_rate(&self, _: &str) -> Option<u32> { Some(self.hertz) }
        fn set_refresh_rate(&mut self, _: &str, hertz: u32) -> Result<(), String> { self.hertz = hertz; Ok(()) }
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
    }

    fn laptop() -> Fake {
        let mut f = Fake { scheme: PLAN, ac_mode: Some(MODE), dc_mode: Some(Guid(0)), hertz: 60, ..Default::default() };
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
        assert_eq!(c.matched(), Matched { done: 30, total: 30 });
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
    fn stops_at_the_chosen_level() {
        let mut c = Controller::new(laptop());
        c.set_stop_at(40);
        assert!(c.enable(&battery(40)).is_err());
        c.enable(&battery(41)).unwrap();
        assert_eq!(c.tick(&battery(41)), None);
        assert_eq!(c.tick(&battery(40)), Some(Event::LowBattery(40)));
        unchanged(&c.backend, &laptop());
        // Never lower than the safe minimum.
        c.set_stop_at(0);
        assert!(c.enable(&battery(10)).is_err());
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
        assert_eq!(next.recover(), Ok(false));
        next.disable().unwrap();
        unchanged(&next.backend, &laptop());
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
    fn driver_screen_and_graphics_choice_come_back() {
        let game = RegPath { root: Root::CurrentUser, key: GPU_CHOICES.into(), name: r"C:\Games\a.exe".into() };
        let mut original = laptop();
        original.driver.insert(DRIVER[2].0, 5);
        original.registry.insert(game.clone(), RegValue::Text("SwapEffectUpgradeEnable=1".into()));
        let mut c = Controller::new(original.clone());
        c.enable(&battery(50)).unwrap();
        assert_eq!(c.backend.hertz, 144);
        assert_eq!(c.backend.driver[&DRIVER[0].0], 1023);
        let both = RegValue::Text("SwapEffectUpgradeEnable=1;GpuPreference=2;".into());
        assert_eq!(c.backend.registry[&game], both);
        c.disable().unwrap();
        unchanged(&c.backend, &original);
    }

    #[test]
    fn restart_changes_stay_until_turned_off() {
        let original = laptop();
        let mut c = Controller::new(original.clone());
        c.enable(&battery(50)).unwrap();
        assert!(c.needs_restart());
        c.pause().unwrap();
        // Only those are left, and the next start does not undo them.
        let added = added_after_restart(vec!["gpu".into()], vec!["wifi".into()]);
        assert_eq!(c.backend.registry.len(), added.len());
        assert_eq!(c.saved(), added.len());
        let mut next = Controller::new(c.backend.clone());
        assert_eq!(next.recover(), Ok(false));
        next.enable(&battery(50)).unwrap();
        assert!(!next.needs_restart());
        next.disable().unwrap();
        unchanged(&next.backend, &original);
    }

    #[test]
    fn a_crash_after_a_restart_loses_no_originals() {
        let original = laptop();
        let mut c = Controller::new(original.clone());
        c.enable(&battery(50)).unwrap();
        let mut next = Controller::new(c.backend.clone());
        assert_eq!(next.recover(), Ok(true));
        next.disable().unwrap();
        unchanged(&next.backend, &original);
    }

    #[test]
    fn existing_values_are_not_replaced() {
        let mut original = laptop();
        for (path, _) in added_after_restart(vec!["gpu".into()], vec!["wifi".into()]) {
            original.registry.insert(path, RegValue::Number(77));
        }
        let mut c = Controller::new(original.clone());
        c.enable(&battery(50)).unwrap();
        assert!(!c.needs_restart());
        for (path, _) in added_after_restart(vec!["gpu".into()], vec!["wifi".into()]) {
            assert_eq!(c.backend.registry[&path], RegValue::Number(77));
        }
        c.disable().unwrap();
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
            Change::Registry { path: path.clone(), old: None, new: Some(RegValue::Number(1)), lasting: false },
            Change::Registry { path: path.clone(), old: Some(RegValue::Number(255)), new: None, lasting: false },
            Change::Registry { path, old: Some(RegValue::Text(r#"a\"b"#.into())), new: None, lasting: false },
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
