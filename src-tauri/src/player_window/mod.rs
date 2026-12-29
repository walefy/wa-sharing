#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::{close, open};
#[cfg(windows)]
pub use windows::{close, open};
