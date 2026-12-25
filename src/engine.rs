//! Runs the controller on its own thread, behind a hidden window. The window
//! hears about power changes and about shutdown, even while the UI is minimized.

use crate::core::{Controller, Event, Matched, Status, CUTOFF_PERCENT};
use crate::win::{self, wide, LogLine, Windows};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_COMMAND_FROM_UI: u32 = WM_APP + 1;
const TIMER_MS: u32 = 2000;

#[derive(Clone, Copy, PartialEq)]
#[repr(usize)]
enum Command {
    Disable,
    Enable,
    Quit,
}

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
}

#[derive(Clone, PartialEq)]
pub struct Notice {
    pub text: String,
    pub error: bool,
}

struct State {
    controller: Controller<Windows>,
    shared: Arc<Mutex<Snapshot>>,
    repaint: Box<dyn Fn()>,
}

thread_local!(static STATE: RefCell<Option<State>> = const { RefCell::new(None) });

fn lock(m: &Mutex<Snapshot>) -> MutexGuard<'_, Snapshot> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    fn notify(&self, text: impl Into<String>, error: bool) {
        lock(&self.shared).notice = Some(Notice { text: text.into(), error });
    }

    fn publish(&self, status: Status, finished_command: bool) {
        let plan = self.controller.backend.plan_name();
        let saved = self.controller.saved();
        let changed = {
            let mut s = lock(&self.shared);
            let before = s.clone();
            s.status = status;
            s.on = self.controller.is_on();
            s.matched = self.controller.matched();
            s.plan = plan;
            s.saved = saved;
            s.log = self.controller.backend.lines.clone();
            s.busy &= !finished_command;
            *s != before
        };
        if changed || finished_command {
            (self.repaint)();
        }
    }

    fn tick(&mut self) {
        let status = win::status();
        if let Some(event) = self.controller.tick(&status) {
            let (text, error) = match event {
                Event::LowBattery(p) => (
                    format!(
                        "Stopped at {p}% battery. Your normal battery settings are back. \
                         Plug in soon."
                    ),
                    false,
                ),
                Event::UnknownCharge => (
                    "Stopped because Windows can't read the battery level. \
                     Your normal battery settings are back."
                        .to_string(),
                    false,
                ),
                Event::Failed(e) => (format!("Stopped. {e}"), true),
            };
            self.notify(text.clone(), error);
            // On its own thread, so the box never holds up the engine.
            std::thread::spawn(move || win::message(&text));
        }
        self.publish(status, false);
    }

    fn enable(&mut self) {
        let status = win::status();
        lock(&self.shared).notice = None;
        if let Err(e) = self.controller.enable(&status) {
            self.notify(e, true);
        } else if status.battery_saver {
            self.notify("Battery saver is on and slows the PC down. Turn it off in Windows.", true);
        }
        self.publish(status, true);
    }

    fn disable(&mut self) {
        lock(&self.shared).notice = None;
        if let Err(e) = self.controller.disable() {
            self.notify(e, true);
        }
        self.publish(win::status(), true);
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Task Manager and taskkill close every window of a program. This one has to
    // outlive the UI, which tells it to quit when the settings are back.
    if msg == WM_CLOSE {
        return 0;
    }
    let mut quit = false;
    let handled = STATE.with(|cell| {
        // Busy means Windows called us from inside a call we made; the timer
        // comes around again.
        let Ok(mut state) = cell.try_borrow_mut() else { return false };
        let Some(state) = state.as_mut() else { return false };
        match msg {
            WM_TIMER | WM_POWERBROADCAST => state.tick(),
            WM_COMMAND_FROM_UI if w == Command::Enable as usize => state.enable(),
            WM_COMMAND_FROM_UI if w == Command::Disable as usize => state.disable(),
            WM_COMMAND_FROM_UI if w == Command::Quit as usize => {
                // The UI thread checks the result once this thread is done.
                let _ = state.controller.disable();
                quit = true;
            }
            // Shutdown, restart or sign out: last chance to put things back.
            WM_ENDSESSION if w != 0 => {
                let _ = state.controller.disable();
            }
            _ => return false,
        }
        true
    });
    if quit {
        PostQuitMessage(0);
    }
    match (handled, msg) {
        (true, WM_POWERBROADCAST) => 1,
        (true, _) => 0,
        (false, _) => DefWindowProcW(hwnd, msg, w, l),
    }
}

/// Creates the hidden top-level window. Message-only windows would not get
/// power or shutdown broadcasts.
fn create_window() -> Result<HWND, String> {
    let class = wide("FullchargeEngine");
    // SAFETY: the class name outlives both calls and window_proc has the right signature.
    unsafe {
        let instance = GetModuleHandleW(null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(window_proc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            0, class.as_ptr(), class.as_ptr(), WS_OVERLAPPED, 0, 0, 0, 0, null_mut(), null_mut(),
            instance, null(),
        );
        if hwnd.is_null() || SetTimer(hwnd, 1, TIMER_MS, None) == 0 {
            return Err(format!("Could not start: {}", std::io::Error::last_os_error()));
        }
        Ok(hwnd)
    }
}

pub struct Engine {
    window: usize,
    shared: Arc<Mutex<Snapshot>>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    pub fn start(repaint: impl Fn() + Send + 'static) -> Result<Self, String> {
        let shared = Arc::new(Mutex::new(Snapshot::default()));
        let for_thread = shared.clone();
        let (ready, started) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let window = create_window();
            let ok = window.is_ok();
            if ok {
                let mut state = State {
                    controller: Controller::new(Windows::new()),
                    shared: for_thread,
                    repaint: Box::new(repaint),
                };
                match state.controller.recover() {
                    Ok(true) => state.notify(
                        "Fullcharge was closed unexpectedly last time. Your normal settings are back.",
                        false,
                    ),
                    Ok(false) => {}
                    Err(e) => state.notify(e, true),
                }
                state.publish(win::status(), false);
                STATE.with(|cell| *cell.borrow_mut() = Some(state));
            }
            let _ = ready.send(window.map(|h| h as usize));
            if !ok {
                return;
            }
            // SAFETY: a standard message loop for this thread's window.
            unsafe {
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    DispatchMessageW(&msg);
                }
            }
        });
        let window = started.recv().map_err(|_| "The engine did not start.".to_string())??;
        Ok(Self { window, shared, thread: Some(thread) })
    }

    pub fn snapshot(&self) -> Snapshot {
        lock(&self.shared).clone()
    }

    pub fn set_on(&self, on: bool) {
        lock(&self.shared).busy = true;
        if !self.send(if on { Command::Enable } else { Command::Disable }) {
            lock(&self.shared).busy = false;
        }
    }

    fn send(&self, c: Command) -> bool {
        // SAFETY: posting to a window handle is safe even if it is gone.
        unsafe { PostMessageW(self.window as HWND, WM_COMMAND_FROM_UI, c as usize, 0) != 0 }
    }
}

impl Drop for Engine {
    /// Puts the settings back and waits until that is done.
    fn drop(&mut self) {
        if self.send(Command::Quit) {
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
        // Does nothing if the engine already did it.
        if let Err(e) = Controller::new(Windows::new()).recover() {
            win::message(&format!("{e}\n\nOpen Fullcharge again to retry."));
        }
    }
}

// The texts above promise a stop at 10%.
const _: () = assert!(CUTOFF_PERCENT == 10);
