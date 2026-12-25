#![windows_subsystem = "windows"]
//! Fullcharge, created by lolcat.

#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() {
    if !fullcharge::win::claim_single_instance() {
        fullcharge::win::message("Fullcharge is already running.");
        return;
    }
    if let Err(e) = ui::run() {
        fullcharge::win::message(&format!("Fullcharge could not open its window.\n\n{e}"));
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Fullcharge only runs on Windows.");
}
