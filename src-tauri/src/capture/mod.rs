#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::{Capture, sources, thumbnail};
#[cfg(windows)]
pub use windows::{Capture, is_window, sources, thumbnail, window_process};

#[derive(serde::Serialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Window,
    Screen,
}

#[derive(serde::Serialize, Clone)]
pub struct Source {
    pub id: String,
    pub kind: SourceKind,
    pub title: String,
    pub detail: String,
}
