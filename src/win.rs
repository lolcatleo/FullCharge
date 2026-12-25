//! The real Windows power settings and registry.

use crate::core::{valid_stop, LogKind, Settings, Status, Store};
use crate::engine::{add_line, LogLine};
use crate::nvidia;
use crate::windows_plan::{Backend, Guid, RegPath, RegValue, Root};
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Power::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const MODES_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes";
const AC_MODE_VALUE: &str = "ActiveOverlayAcPowerScheme";
const DC_MODE_VALUE: &str = "ActiveOverlayDcPowerScheme";
/// Texts that differ between systems.
pub const NAME: &str = "Windows";
pub const PLAN_LABEL: &str = "Windows plan";
pub const SETTINGS_RISK: &str = "Registry and power settings change";

const APP_KEY: &str = r"SOFTWARE\lolcat\Fullcharge";
/// Where the app kept its backup while it was called Unplugged.
const OLD_APP_KEY: &str = r"SOFTWARE\lolcat\Unplugged";
const BACKUP_VALUE: &str = "Backup";

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn check(what: &str, code: u32) -> Result<(), String> {
    match code {
        ERROR_SUCCESS => Ok(()),
        ERROR_ACCESS_DENIED => {
            Err(format!("{what}: access denied. Right-click the app and choose Run as administrator."))
        }
        ERROR_ACCESS_DISABLED_BY_POLICY => {
            Err(format!("{what}: blocked by your organization's policy."))
        }
        _ => Err(format!("{what}: {}", std::io::Error::from_raw_os_error(code as i32))),
    }
}

fn to_win(g: Guid) -> GUID {
    GUID::from_u128(g.0)
}

fn from_win(g: &GUID) -> Guid {
    let tail = u64::from_be_bytes(g.data4);
    Guid((g.data1 as u128) << 96 | (g.data2 as u128) << 80 | (g.data3 as u128) << 64 | tail as u128)
}

fn hive(root: Root) -> HKEY {
    match root {
        Root::LocalMachine => HKEY_LOCAL_MACHINE,
        Root::CurrentUser => HKEY_CURRENT_USER,
    }
}

fn reg_read(root: Root, key: &str, value: &str) -> Result<Option<RegValue>, String> {
    let (k, v) = (wide(key), wide(value));
    let (mut kind, mut bytes) = (0, 0u32);
    // SAFETY: the strings are NUL terminated and the buffer has `bytes` bytes.
    unsafe {
        let get = |kind: &mut u32, buf: *mut c_void, bytes: &mut u32| {
            let flags = RRF_RT_ANY | RRF_NOEXPAND;
            RegGetValueW(hive(root), k.as_ptr(), v.as_ptr(), flags, kind, buf, bytes)
        };
        match get(&mut kind, null_mut(), &mut bytes) {
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => return Ok(None),
            code => check("Reading the registry", code)?,
        }
        let mut buf = vec![0u16; bytes as usize / 2 + 2];
        bytes = (buf.len() * 2) as u32;
        check("Reading the registry", get(&mut kind, buf.as_mut_ptr().cast(), &mut bytes))?;
        match kind {
            REG_DWORD => Ok(Some(RegValue::Number(buf[0] as u32 | (buf[1] as u32) << 16))),
            REG_SZ => {
                let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
                let text = String::from_utf16(&buf[..end]).map_err(|_| "its text is not valid")?;
                Ok(Some(RegValue::Text(text)))
            }
            _ => Err("it has an unexpected type".into()),
        }
    }
}

fn reg_string(key: &str, value: &str) -> Result<Option<String>, String> {
    match reg_read(Root::LocalMachine, key, value)? {
        Some(RegValue::Text(t)) => Ok(Some(t)),
        Some(_) => Err("Reading the registry: a value has an unexpected type.".into()),
        None => Ok(None),
    }
}

fn reg_write(root: Root, key: &str, value: &str, new: &RegValue) -> Result<(), String> {
    let (k, v) = (wide(key), wide(value));
    let (kind, data) = match new {
        RegValue::Number(n) => (REG_DWORD, n.to_le_bytes().to_vec()),
        RegValue::Text(t) => (REG_SZ, wide(t).iter().flat_map(|c| c.to_le_bytes()).collect()),
    };
    // SAFETY: the pointers and the length describe live buffers.
    check("Writing the registry", unsafe {
        RegSetKeyValueW(
            hive(root), k.as_ptr(), v.as_ptr(), kind, data.as_ptr().cast(), data.len() as u32,
        )
    })
}

fn reg_write_string(key: &str, value: &str, text: &str) -> Result<(), String> {
    reg_write(Root::LocalMachine, key, value, &RegValue::Text(text.into()))
}

fn reg_delete(root: Root, key: &str, value: &str) -> Result<(), String> {
    let (k, v) = (wide(key), wide(value));
    // SAFETY: the strings are NUL terminated.
    match unsafe { RegDeleteKeyValueW(hive(root), k.as_ptr(), v.as_ptr()) } {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
        code => check("Writing the registry", code),
    }
}

/// Names of the keys below a key.
fn subkeys(root: Root, key: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut handle: HKEY = null_mut();
    // SAFETY: the handle is only used after it was opened, and closed once.
    unsafe {
        if RegOpenKeyExW(hive(root), wide(key).as_ptr(), 0, KEY_READ, &mut handle) != ERROR_SUCCESS {
            return names;
        }
        for i in 0..500 {
            let mut name = [0u16; 256];
            let mut length = name.len() as u32;
            let code = RegEnumKeyExW(
                handle, i, name.as_mut_ptr(), &mut length, null_mut(), null_mut(), null_mut(), null_mut(),
            );
            if code != ERROR_SUCCESS {
                break;
            }
            names.push(String::from_utf16_lossy(&name[..length as usize]));
        }
        RegCloseKey(handle);
    }
    names
}

/// Driver keys of one kind of device where a value starts with `start`.
fn device_keys(class: &str, value: &str, start: &str) -> Vec<String> {
    let class = format!(r"SYSTEM\CurrentControlSet\Control\Class\{class}");
    subkeys(Root::LocalMachine, &class)
        .into_iter()
        .filter(|k| k.len() == 4 && k.bytes().all(|b| b.is_ascii_digit()))
        .map(|k| format!(r"{class}\{k}"))
        .filter(|key| match reg_read(Root::LocalMachine, key, value) {
            Ok(Some(RegValue::Text(t))) => t.to_lowercase().starts_with(start),
            _ => false,
        })
        .collect()
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|c| *c == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn display_devices() -> Vec<DISPLAY_DEVICEW> {
    (0..64)
        .map_while(|i| {
            // SAFETY: the struct is plain data with its size set.
            unsafe {
                let mut d: DISPLAY_DEVICEW = std::mem::zeroed();
                d.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
                (EnumDisplayDevicesW(null(), i, &mut d, 0) != 0).then_some(d)
            }
        })
        .collect()
}

/// Screens that show the desktop.
fn screens() -> Vec<String> {
    let shown = |d: &&DISPLAY_DEVICEW| d.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0;
    display_devices().iter().filter(shown).map(|d| text(&d.DeviceName)).collect()
}

fn display_mode(screen: &str, which: u32) -> Option<DEVMODEW> {
    // SAFETY: the struct is plain data with its size set.
    unsafe {
        let mut mode: DEVMODEW = std::mem::zeroed();
        mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        (EnumDisplaySettingsW(wide(screen).as_ptr(), which, &mut mode) != 0).then_some(mode)
    }
}

/// The CPU speed that Windows may use right now, and the CPU's rated speed, in
/// MHz. A lower first number means the laptop itself is holding it back.
pub fn cpu_limit() -> Option<(u32, u32)> {
    let cores = std::thread::available_parallelism().map_or(64, |n| n.get()).max(64);
    let size = std::mem::size_of::<PROCESSOR_POWER_INFORMATION>();
    // SAFETY: the buffer is as large as the size passed along.
    let info = unsafe {
        let mut info: Vec<PROCESSOR_POWER_INFORMATION> = vec![std::mem::zeroed(); cores];
        let code = CallNtPowerInformation(
            ProcessorInformation, null(), 0, info.as_mut_ptr().cast(), (size * cores) as u32,
        );
        if code != 0 {
            return None;
        }
        info
    };
    let used = info.iter().filter(|c| c.MaxMhz > 0);
    used.max_by_key(|c| c.MaxMhz).map(|c| (c.MhzLimit, c.MaxMhz))
}

/// Facts for the log that help to find out why a laptop is slow.
pub fn describe_pc() -> Vec<String> {
    let bios = |name| match reg_read(Root::LocalMachine, r"HARDWARE\DESCRIPTION\System\BIOS", name) {
        Ok(Some(RegValue::Text(t))) => t,
        _ => "unknown".into(),
    };
    let mut lines = vec![format!("Laptop: {} {}", bios("SystemManufacturer"), bios("SystemProductName"))];
    let mut graphics: Vec<String> = display_devices().iter().map(|d| text(&d.DeviceString)).collect();
    graphics.sort();
    graphics.dedup();
    lines.push(format!("Graphics: {}", graphics.join(", ")));
    let fixed = subkeys(Root::LocalMachine, r"SOFTWARE\Policies\Microsoft\Power\PowerSettings").len();
    if fixed > 0 {
        lines.push(format!("{fixed} power settings are fixed by a policy on this PC and can't change"));
    }
    if let Some((limit, max)) = cpu_limit() {
        lines.push(format!("CPU: allowed {limit} of {max} MHz"));
    }
    lines
}

/// Local date and time, for file names and for the log.
fn now() -> (String, String) {
    // SAFETY: the struct is plain data that Windows fills in.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    (
        format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond),
        format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond),
    )
}

/// Where the log and the .reg copies go.
pub fn folder() -> PathBuf {
    std::env::temp_dir().join("Fullcharge")
}

/// Creates a new file and never opens an existing one: other programs can
/// write to the temp folder, and this app runs as administrator.
fn new_file(name: &str, extension: &str) -> Result<(PathBuf, File), String> {
    std::fs::create_dir_all(folder()).map_err(|e| e.to_string())?;
    let stamp = now().0;
    for n in 1..100 {
        let suffix = if n == 1 { String::new() } else { format!("-{n}") };
        let path = folder().join(format!("{name}-{stamp}{suffix}.{extension}"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("too many files with the same name".into())
}

/// Anything missing or unreadable keeps its default.
pub fn load_settings() -> Settings {
    let number = |name| match reg_read(Root::LocalMachine, APP_KEY, name) {
        Ok(Some(RegValue::Number(n))) => Some(n),
        _ => None,
    };
    let usual = Settings::default();
    Settings {
        stop_at: number("StopAt").map_or(usual.stop_at, |n| valid_stop(n.min(100) as u8)),
        glass: number("LiquidGlass").map_or(usual.glass, |n| n != 0),
    }
}

pub fn save_settings(s: Settings) -> Result<(), String> {
    reg_write(Root::LocalMachine, APP_KEY, "StopAt", &RegValue::Number(s.stop_at.into()))?;
    reg_write(Root::LocalMachine, APP_KEY, "LiquidGlass", &RegValue::Number(s.glass.into()))
}

/// Shows the folder in File Explorer.
pub fn open_folder() {
    let _ = std::fs::create_dir_all(folder());
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let _ = std::process::Command::new(format!(r"{windows}\explorer.exe")).arg(folder()).spawn();
}

type GetMode = unsafe extern "system" fn(*mut GUID) -> u32;
type SetMode = unsafe extern "system" fn(*const GUID) -> u32;

/// Power mode functions that older Windows versions do not have.
struct ModeApi {
    get_ac: Option<GetMode>,
    get_dc: Option<GetMode>,
    set_dc: Option<SetMode>,
    /// Windows 10: sets the mode of the current power source only.
    set_current: Option<SetMode>,
}

pub struct Windows {
    modes: ModeApi,
    pub lines: Arc<Vec<LogLine>>,
    log_file: Option<File>,
}

impl Windows {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        // SAFETY: the signatures match powersetting.h; missing names give None.
        let modes = unsafe {
            let dll = GetModuleHandleW(wide("powrprof.dll").as_ptr());
            let find = |name: &[u8]| {
                if dll.is_null() { None } else { GetProcAddress(dll, name.as_ptr()) }
            };
            let get = |n: &[u8]| find(n).map(|f| std::mem::transmute::<_, GetMode>(f));
            let set = |n: &[u8]| find(n).map(|f| std::mem::transmute::<_, SetMode>(f));
            ModeApi {
                get_ac: get(b"PowerGetUserConfiguredACPowerMode\0"),
                get_dc: get(b"PowerGetUserConfiguredDCPowerMode\0"),
                set_dc: set(b"PowerSetUserConfiguredDCPowerMode\0"),
                set_current: set(b"PowerSetActiveOverlayScheme\0"),
            }
        };
        Self { modes, lines: Arc::default(), log_file: None }
    }

    pub fn plan_name(&self) -> Option<String> {
        let scheme = to_win(self.active_scheme().ok()?);
        let mut buf = [0u16; 256];
        let mut bytes = std::mem::size_of_val(&buf) as u32;
        // SAFETY: `bytes` is the size of `buf`.
        let code = unsafe {
            PowerReadFriendlyName(null_mut(), &scheme, null(), null(), buf.as_mut_ptr().cast(), &mut bytes)
        };
        let end = buf.iter().position(|c| *c == 0)?;
        (code == ERROR_SUCCESS && end > 0).then(|| String::from_utf16_lossy(&buf[..end]))
    }

    fn mode(&self, get: Option<GetMode>, value: &str) -> Option<Guid> {
        if let Some(get) = get {
            let mut g = to_win(Guid(0));
            // SAFETY: `g` is a valid place for one GUID.
            if unsafe { get(&mut g) } == ERROR_SUCCESS {
                return Some(from_win(&g));
            }
        }
        reg_string(MODES_KEY, value).ok()??.parse().ok()
    }
}

impl Backend for Windows {
    fn active_scheme(&self) -> Result<Guid, String> {
        let mut p: *mut GUID = null_mut();
        // SAFETY: on success Windows hands over one GUID, freed with LocalFree.
        unsafe {
            check("Reading the power plan", PowerGetActiveScheme(null_mut(), &mut p))?;
            if p.is_null() {
                return Err("Windows did not report a power plan.".into());
            }
            let g = from_win(&*p);
            LocalFree(p.cast());
            Ok(g)
        }
    }

    fn settings(&self, scheme: Guid, group: Guid) -> Vec<Guid> {
        let (s, g) = (to_win(scheme), to_win(group));
        let mut found = Vec::new();
        for index in 0..2000 {
            let mut id = to_win(Guid(0));
            let mut size = std::mem::size_of::<GUID>() as u32;
            // SAFETY: `size` is the size of `id`.
            let code = unsafe {
                PowerEnumerate(
                    null_mut(), &s, &g, ACCESS_INDIVIDUAL_SETTING, index, (&raw mut id).cast(), &mut size,
                )
            };
            if code != ERROR_SUCCESS {
                break;
            }
            found.push(from_win(&id));
        }
        found
    }

    fn read_ac(&self, scheme: Guid, group: Guid, setting: Guid) -> Result<u32, String> {
        let mut v = 0;
        // SAFETY: all pointers are to live values.
        check("Reading a power setting", unsafe {
            PowerReadACValueIndex(null_mut(), &to_win(scheme), &to_win(group), &to_win(setting), &mut v)
        })?;
        Ok(v)
    }

    fn read_dc(&self, scheme: Guid, group: Guid, setting: Guid) -> Result<u32, String> {
        let mut v = 0;
        // SAFETY: all pointers are to live values.
        check("Reading a power setting", unsafe {
            PowerReadDCValueIndex(null_mut(), &to_win(scheme), &to_win(group), &to_win(setting), &mut v)
        })?;
        Ok(v)
    }

    fn write_dc(&mut self, scheme: Guid, group: Guid, setting: Guid, v: u32) -> Result<(), String> {
        // SAFETY: all pointers are to live values.
        check("Changing a power setting", unsafe {
            PowerWriteDCValueIndex(null_mut(), &to_win(scheme), &to_win(group), &to_win(setting), v)
        })
    }

    fn activate(&mut self, scheme: Guid) -> Result<(), String> {
        // SAFETY: the GUID outlives the call.
        check("Applying the power plan", unsafe { PowerSetActiveScheme(null_mut(), &to_win(scheme)) })
    }

    fn ac_mode(&self) -> Option<Guid> {
        self.mode(self.modes.get_ac, AC_MODE_VALUE)
    }

    fn dc_mode(&self) -> Option<Guid> {
        self.mode(self.modes.get_dc, DC_MODE_VALUE)
    }

    fn set_dc_mode(&mut self, mode: Guid) -> Result<(), String> {
        let g = to_win(mode);
        if let Some(set) = self.modes.set_dc {
            // SAFETY: the GUID outlives the call.
            return check("Changing the power mode", unsafe { set(&g) });
        }
        if let (Some(set), false) = (self.modes.set_current, status().plugged_in) {
            // SAFETY: the GUID outlives the call.
            check("Changing the power mode", unsafe { set(&g) })?;
        }
        reg_write_string(MODES_KEY, DC_MODE_VALUE, &mode.to_string())
    }

    fn games(&self) -> Vec<String> {
        const LIST: &str = r"System\GameConfigStore\Children";
        let mut games: Vec<String> = subkeys(Root::CurrentUser, LIST)
            .into_iter()
            .filter_map(|k| match reg_read(Root::CurrentUser, &format!(r"{LIST}\{k}"), "MatchedExeFullPath") {
                Ok(Some(RegValue::Text(path))) => Some(path),
                _ => None,
            })
            .filter(|path| std::path::Path::new(path).is_file())
            .collect();
        games.sort();
        games.dedup();
        games
    }

    fn nvidia_keys(&self) -> Vec<String> {
        device_keys("{4d36e968-e325-11ce-bfc1-08002be10318}", "ProviderName", "nvidia")
    }

    fn network_keys(&self) -> Vec<String> {
        // Built-in adapters only: virtual ones have nothing to switch off.
        device_keys("{4d36e972-e325-11ce-bfc1-08002be10318}", "MatchingDeviceId", r"pci\")
    }

    fn describe_pc(&self) -> Vec<String> {
        describe_pc()
    }

    fn has_nvidia(&self) -> bool {
        nvidia::is_present()
    }

    fn read_driver(&self, id: u32) -> Result<Option<u32>, String> {
        nvidia::read(id)
    }

    fn write_driver(&mut self, id: u32, v: Option<u32>) -> Result<(), String> {
        nvidia::write(id, v)
    }

    fn screen(&self) -> Option<(String, u32, u32)> {
        // With more screens a laptop is mostly at a desk, and an outside
        // screen may not show every rate it claims to have.
        let [name] = &screens()[..] else { return None };
        let now = display_mode(name, ENUM_CURRENT_SETTINGS)?;
        let best = (0..)
            .map_while(|i| display_mode(name, i))
            .filter(|m| {
                let same_size = (m.dmPelsWidth, m.dmPelsHeight) == (now.dmPelsWidth, now.dmPelsHeight);
                // SAFETY: display modes use this part of the unions.
                let progressive = unsafe { m.Anonymous2.dmDisplayFlags } & DM_INTERLACED == 0;
                same_size && progressive && m.dmBitsPerPel == now.dmBitsPerPel
            })
            .map(|m| m.dmDisplayFrequency)
            .max()?;
        let current = now.dmDisplayFrequency;
        // 59 and 60 are the same rate, rounded differently.
        Some((name.clone(), current, if best > current + 2 { best } else { current }))
    }

    fn refresh_rate(&self, screen: &str) -> Option<u32> {
        Some(display_mode(screen, ENUM_CURRENT_SETTINGS)?.dmDisplayFrequency)
    }

    fn set_refresh_rate(&mut self, screen: &str, hertz: u32) -> Result<(), String> {
        let name = wide(screen);
        // Back to what Windows has saved, if that is the wanted rate. It also
        // brings back a variable rate, which has no number of its own.
        let saved = display_mode(screen, ENUM_REGISTRY_SETTINGS);
        if saved.is_some_and(|m| m.dmDisplayFrequency == hertz) {
            // SAFETY: no mode means the saved one.
            let code = unsafe { ChangeDisplaySettingsExW(name.as_ptr(), null(), null_mut(), 0, null()) };
            if code == DISP_CHANGE_SUCCESSFUL && self.refresh_rate(screen) == Some(hertz) {
                return Ok(());
            }
        }
        let mut mode = display_mode(screen, ENUM_CURRENT_SETTINGS).ok_or("the screen is gone")?;
        mode.dmDisplayFrequency = hertz;
        mode.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;
        // Test first. Without a flag to save it, a restart also undoes it.
        for flags in [CDS_TEST, 0] {
            // SAFETY: the mode came from Windows and has its size set.
            let code = unsafe { ChangeDisplaySettingsExW(name.as_ptr(), &mode, null_mut(), flags, null()) };
            if code != DISP_CHANGE_SUCCESSFUL {
                return Err(format!("the screen refused {hertz} Hz (code {code})"));
            }
        }
        Ok(())
    }

    fn setting_name(&self, scheme: Guid, group: Guid, setting: Guid) -> String {
        let mut buf = [0u16; 256];
        let mut bytes = std::mem::size_of_val(&buf) as u32;
        // SAFETY: `bytes` is the size of `buf` and the GUIDs outlive the call.
        let code = unsafe {
            PowerReadFriendlyName(
                null_mut(), &to_win(scheme), &to_win(group), &to_win(setting),
                buf.as_mut_ptr().cast(), &mut bytes,
            )
        };
        let end = buf.iter().position(|c| *c == 0).unwrap_or(0);
        if code == ERROR_SUCCESS && end > 0 {
            String::from_utf16_lossy(&buf[..end])
        } else {
            format!("power setting {setting}")
        }
    }

    fn read_registry(&self, path: &RegPath) -> Result<Option<RegValue>, String> {
        reg_read(path.root, &path.key, &path.name)
    }

    fn write_registry(&mut self, path: &RegPath, v: Option<&RegValue>) -> Result<(), String> {
        match v {
            Some(v) => reg_write(path.root, &path.key, &path.name, v),
            None => reg_delete(path.root, &path.key, &path.name),
        }
    }
}

impl Store for Windows {
    fn export(&mut self, reg_file: &str) -> Result<String, String> {
        let (path, mut file) = new_file("original-registry", "reg")?;
        // Registry Editor expects UTF-16 with a byte order mark.
        let text = format!("\u{feff}{}", reg_file.replace('\n', "\r\n"));
        let bytes: Vec<u8> = text.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        file.write_all(&bytes).and_then(|_| file.sync_all()).map_err(|e| e.to_string())?;
        Ok(path.display().to_string())
    }

    fn log(&mut self, kind: LogKind, text: String) {
        let time = now().1;
        if self.log_file.is_none() {
            self.log_file = new_file("log", "txt").ok().map(|(_, file)| file);
        }
        if let Some(file) = &mut self.log_file {
            let _ = write!(file, "{time}  {text}\r\n");
        }
        add_line(&mut self.lines, LogLine { time, kind, text });
    }

    fn load_backup(&self) -> Result<Option<String>, String> {
        match reg_string(APP_KEY, BACKUP_VALUE)? {
            None => reg_string(OLD_APP_KEY, BACKUP_VALUE),
            found => Ok(found),
        }
    }

    fn save_backup(&mut self, text: &str) -> Result<(), String> {
        reg_write_string(APP_KEY, BACKUP_VALUE, text)?;
        // Must reach the disk before any setting changes.
        // SAFETY: a predefined key is always valid.
        check("Saving the backup", unsafe { RegFlushKey(HKEY_LOCAL_MACHINE) })
    }

    fn clear_backup(&mut self) -> Result<(), String> {
        reg_delete(Root::LocalMachine, OLD_APP_KEY, BACKUP_VALUE)?;
        reg_delete(Root::LocalMachine, APP_KEY, BACKUP_VALUE)
    }
}

#[cfg(feature = "sim")]
pub fn status() -> Status {
    // "<plugged in 0|1> <percent>"
    let text = std::env::var("FULLCHARGE_SIM").ok().and_then(|p| std::fs::read_to_string(p).ok());
    let text = text.unwrap_or_default();
    let mut words = text.split_whitespace();
    Status {
        plugged_in: words.next() == Some("1"),
        has_battery: true,
        percent: words.next().and_then(|w| w.parse().ok()),
        seconds_left: Some(7800),
        battery_saver: false,
    }
}

#[cfg(not(feature = "sim"))]
pub fn status() -> Status {
    // SAFETY: the struct is plain data that Windows fills in.
    let s = unsafe {
        let mut s: SYSTEM_POWER_STATUS = std::mem::zeroed();
        if GetSystemPowerStatus(&mut s) == 0 {
            return Status { has_battery: true, ..Default::default() };
        }
        s
    };
    Status {
        plugged_in: s.ACLineStatus == 1,
        has_battery: s.BatteryFlag == 255 || s.BatteryFlag & 128 == 0,
        percent: (s.BatteryLifePercent <= 100).then_some(s.BatteryLifePercent),
        seconds_left: (s.BatteryLifeTime != u32::MAX).then_some(s.BatteryLifeTime),
        battery_saver: s.SystemStatusFlag == 1,
    }
}

/// False when another copy is already running, under this name or the old one.
pub fn claim_single_instance() -> bool {
    [r"Global\FullchargeByLolcat", r"Global\UnpluggedByLolcat"].iter().all(|name| {
        // SAFETY: the handle is kept open on purpose until the process ends.
        unsafe {
            let handle = CreateMutexW(null(), 0, wide(name).as_ptr());
            !handle.is_null() && GetLastError() != ERROR_ALREADY_EXISTS
        }
    })
}

/// Rounds the corners of the frameless window. False on Windows 10, which
/// only has square ones.
pub fn round_corners(window: isize) -> bool {
    let round = DWMWCP_ROUND;
    // SAFETY: the attribute takes one value of this size.
    unsafe {
        DwmSetWindowAttribute(
            window as HWND, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&raw const round).cast(),
            std::mem::size_of_val(&round) as u32,
        ) == S_OK
    }
}

/// The part of the window's screen that is free of the taskbar, in pixels.
fn work_area(window: isize) -> Option<RECT> {
    // SAFETY: `info` has the size it says it has.
    unsafe {
        let monitor = MonitorFromWindow(window as HWND, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        (GetMonitorInfoW(monitor, &mut info) != 0).then_some(info.rcWork)
    }
}

/// Width and height of the free screen area in pixels.
pub fn screen_size(window: isize) -> Option<(f32, f32)> {
    let area = work_area(window)?;
    Some(((area.right - area.left) as f32, (area.bottom - area.top) as f32))
}

/// Resizes the window around its center and keeps it on its screen. False,
/// without any change, when that size does not fit.
pub fn resize(window: isize, width: f32, height: f32) -> bool {
    let Some(area) = work_area(window) else { return false };
    let (w, h) = (width.round() as i32, height.round() as i32);
    if w > area.right - area.left || h > area.bottom - area.top {
        return false;
    }
    // SAFETY: `now` is a valid place for one RECT.
    unsafe {
        let mut now: RECT = std::mem::zeroed();
        if GetWindowRect(window as HWND, &mut now) == 0 {
            return false;
        }
        let x = ((now.left + now.right - w) / 2).clamp(area.left, area.right - w);
        let y = now.top.clamp(area.top, area.bottom - h);
        SetWindowPos(window as HWND, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) != 0
    }
}

/// Whether the user lets Windows animate.
pub fn animations_enabled() -> bool {
    let mut on: BOOL = 1;
    // SAFETY: this query writes one BOOL.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    on != 0
}

pub fn message(text: &str) {
    // SAFETY: the strings are NUL terminated and outlive the call.
    unsafe {
        MessageBoxW(
            null_mut(), wide(text).as_ptr(), wide("Fullcharge").as_ptr(),
            MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST,
        );
    }
}
