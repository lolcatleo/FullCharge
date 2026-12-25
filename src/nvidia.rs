//! Settings of the NVIDIA driver, through its own library. The numbers come
//! from NVIDIA's public NVAPI headers. Without that driver nothing happens.

use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

type Handle = *mut c_void;
type Query = unsafe extern "C" fn(u32) -> *const c_void;

const SETTING_NOT_FOUND: i32 = -160;
/// NVDRS_SETTING, version 1: 12320 bytes, here as 32-bit words.
const WORDS: usize = 3080;
const VERSION: u32 = (WORDS as u32 * 4) | 1 << 16;
/// Where its fields are, in words.
const ID: usize = 1025;
const LOCATION: usize = 1027;
const IS_PREDEFINED: usize = 1028;
const CURRENT: usize = 2055;

/// An open copy of the driver's settings.
struct Session {
    query: Query,
    session: Handle,
    /// The profile that applies to every program.
    profile: Handle,
}

impl Session {
    fn open() -> Result<Self, String> {
        // SAFETY: the library comes from the system folder, and each function
        // is called with the signature from NVIDIA's headers.
        unsafe {
            let name = crate::win::wide("nvapi64.dll");
            let dll = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if dll.is_null() {
                return Err("no NVIDIA driver".into());
            }
            let query = GetProcAddress(dll, c"nvapi_QueryInterface".as_ptr().cast());
            let query: Query = std::mem::transmute(query.ok_or("the NVIDIA driver is too old")?);
            let mut s = Self { query, session: null_mut(), profile: null_mut() };
            let start: unsafe extern "C" fn() -> i32 = std::mem::transmute(s.find(0x0150_e828)?);
            check(start())?;
            let create: unsafe extern "C" fn(*mut Handle) -> i32 = std::mem::transmute(s.find(0x0694_d52e)?);
            check(create(&mut s.session))?;
            let load: unsafe extern "C" fn(Handle) -> i32 = std::mem::transmute(s.find(0x375d_bd6b)?);
            check(load(s.session))?;
            let base: unsafe extern "C" fn(Handle, *mut Handle) -> i32 =
                std::mem::transmute(s.find(0xda84_66a0)?);
            check(base(s.session, &mut s.profile))?;
            Ok(s)
        }
    }

    unsafe fn find(&self, id: u32) -> Result<*const c_void, String> {
        let f = (self.query)(id);
        if f.is_null() { Err("the NVIDIA driver is too old".into()) } else { Ok(f) }
    }

    fn read(&self, id: u32) -> Result<Option<u32>, String> {
        let mut setting = vec![0u32; WORDS];
        setting[0] = VERSION;
        // SAFETY: the buffer has the size that its version field gives.
        let code = unsafe {
            let get: unsafe extern "C" fn(Handle, Handle, u32, *mut u32) -> i32 =
                std::mem::transmute(self.find(0x73bf_8338)?);
            get(self.session, self.profile, id, setting.as_mut_ptr())
        };
        if code == SETTING_NOT_FOUND {
            return Ok(None);
        }
        check(code)?;
        // A value from elsewhere, or NVIDIA's own, is not one the user chose.
        let chosen = setting[LOCATION] == 0 && setting[IS_PREDEFINED] == 0;
        Ok(chosen.then_some(setting[CURRENT]))
    }

    fn write(&self, id: u32, value: Option<u32>) -> Result<(), String> {
        // SAFETY: as in `read`.
        unsafe {
            match value {
                Some(value) => {
                    let mut setting = vec![0u32; WORDS];
                    setting[0] = VERSION;
                    setting[ID] = id;
                    setting[CURRENT] = value;
                    let set: unsafe extern "C" fn(Handle, Handle, *mut u32) -> i32 =
                        std::mem::transmute(self.find(0x577d_d202)?);
                    check(set(self.session, self.profile, setting.as_mut_ptr()))?;
                }
                None => {
                    let delete: unsafe extern "C" fn(Handle, Handle, u32) -> i32 =
                        std::mem::transmute(self.find(0xe4a2_6362)?);
                    match delete(self.session, self.profile, id) {
                        SETTING_NOT_FOUND => {}
                        code => check(code)?,
                    }
                }
            }
            let save: unsafe extern "C" fn(Handle) -> i32 = std::mem::transmute(self.find(0xfcbc_7e14)?);
            check(save(self.session))
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the session was opened by this struct and is not used again.
        unsafe {
            if let (false, Ok(f)) = (self.session.is_null(), self.find(0xdad9_cff8)) {
                let close: unsafe extern "C" fn(Handle) -> i32 = std::mem::transmute(f);
                close(self.session);
            }
        }
    }
}

fn check(code: i32) -> Result<(), String> {
    if code == 0 { Ok(()) } else { Err(format!("the NVIDIA driver refused (code {code})")) }
}

pub fn is_present() -> bool {
    Session::open().is_ok()
}

/// None when the user never chose a value.
pub fn read(id: u32) -> Result<Option<u32>, String> {
    Session::open()?.read(id)
}

/// None goes back to the driver's own value.
pub fn write(id: u32, value: Option<u32>) -> Result<(), String> {
    Session::open()?.write(id, value)
}
