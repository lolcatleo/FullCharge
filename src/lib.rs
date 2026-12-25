//! Fullcharge, created by lolcat.
pub mod core;
pub mod engine;
pub mod speed;

#[cfg(target_os = "linux")]
pub mod helper;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "linux")]
pub use linux as platform;

#[cfg(windows)]
mod nvidia;
#[cfg(windows)]
pub mod win;
#[cfg(windows)]
pub use win as platform;
#[cfg(any(windows, test))]
pub mod windows_plan;
