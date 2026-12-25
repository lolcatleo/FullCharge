#![cfg_attr(windows, windows_subsystem = "windows")]
//! Fullcharge, created by lolcat.

mod glass;
mod theme;
mod ui;

use fullcharge::platform;

fn main() {
    #[cfg(target_os = "linux")]
    if std::env::args().nth(1).as_deref() == Some(fullcharge::helper::FLAG) {
        std::process::exit(fullcharge::helper::run());
    }
    if !platform::claim_single_instance() {
        platform::message("Fullcharge is already running.");
        return;
    }
    if let Err(e) = ui::run() {
        platform::message(&format!("Fullcharge could not open its window.\n\n{e}"));
    }
}
