//! Runs the controller on its own thread, behind a hidden window. The window
//! hears about power changes and about shutdown, even while the UI is minimized.

use super::{describe, lock, Notice, Snapshot};
use crate::core::{Controller, LogKind, Status, Store};
use crate::win::{self, wide, Windows};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::{mpsc, Arc, Mutex};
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
    /// Goes with the new percentage.
    StopAt,
}

struct State {
    controller: Controller<Windows>,
    shared: Arc<Mutex<Snapshot>>,
    repaint: Box<dyn Fn()>,
    /// Ticks since the boost started.
    ticks: u32,
    /// Already told that the laptop holds its CPU back.
    told: bool,
    /// Windows is shutting down and the settings are already dealt with.
    ending: bool,
}

thread_local!(static STATE: RefCell<Option<State>> = const { RefCell::new(None) });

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
            let (text, error) = describe(event);
            self.notify(text.clone(), error);
            // On its own thread, so the box never holds up the engine.
            std::thread::spawn(move || win::message(&text));
        }
        self.watch(&status);
        self.publish(status, false);
    }

    /// Says so when the laptop's own limits are what makes it slow.
    fn watch(&mut self, status: &Status) {
        if !self.controller.is_on() {
            (self.ticks, self.told) = (0, false);
            return;
        }
        self.ticks += 1;
        if self.told || status.plugged_in || self.ticks % 5 != 0 {
            return;
        }
        if let Some((limit, max)) = win::cpu_limit().filter(|(limit, max)| limit * 10 < max * 9) {
            self.told = true;
            let percent = limit * 100 / max;
            let text = format!(
                "Your laptop itself is holding the CPU at {percent}% of its rated speed. Apps can't lift that."
            );
            self.controller.backend.log(LogKind::Info, format!("{text} ({limit} of {max} MHz)"));
            self.notify(text, false);
        }
    }

    fn enable(&mut self) {
        let status = win::status();
        lock(&self.shared).notice = None;
        if let Err(e) = self.controller.enable(&status) {
            self.notify(e, true);
        } else if status.battery_saver {
            self.notify("Battery saver is on and slows the PC down. Turn it off in Windows.", true);
        } else if self.controller.needs_restart() {
            self.notify("Some changes only work after a restart. Leave this on, restart, then turn it on again.", false);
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
            WM_COMMAND_FROM_UI if w == Command::StopAt as usize => {
                state.controller.set_stop_at(l as u8);
                state.tick();
            }
            WM_COMMAND_FROM_UI if w == Command::Quit as usize => {
                // The UI thread checks the result once this thread is done.
                if !state.ending {
                    let _ = state.controller.disable();
                }
                quit = true;
            }
            // Shutdown, restart or sign out: last chance to put things back.
            WM_ENDSESSION if w != 0 => {
                let _ = state.controller.pause();
                state.ending = true;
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
    pub fn start(stop_at: u8, repaint: impl Fn() + Send + 'static) -> Result<Self, String> {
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
                    ticks: 0,
                    told: false,
                    ending: false,
                };
                state.controller.set_stop_at(stop_at);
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

    pub fn set_stop_at(&self, percent: u8) {
        self.post(Command::StopAt, percent as isize);
    }

    fn send(&self, c: Command) -> bool {
        self.post(c, 0)
    }

    fn post(&self, c: Command, value: isize) -> bool {
        // SAFETY: posting to a window handle is safe even if it is gone.
        unsafe { PostMessageW(self.window as HWND, WM_COMMAND_FROM_UI, c as usize, value) != 0 }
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
