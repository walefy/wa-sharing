mod thumbnail;

use super::{Source, SourceKind};
use anyhow::{Context, Result};
use std::ffi::c_void;
use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
            Gdi::{EnumDisplayMonitors, HDC, HMONITOR},
        },
        System::Threading::{
            GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId,
            IsIconic, IsWindowVisible, WS_EX_TOOLWINDOW,
        },
    },
    core::{BOOL, PWSTR},
};

const KEEP_ENUMERATING: BOOL = BOOL(1);

pub fn sources() -> Vec<Source> {
    let mut sources: Vec<Source> = vec![];
    let list = LPARAM(&raw mut sources as isize);
    unsafe {
        let _ = EnumWindows(Some(add_window), list);
        let _ = EnumDisplayMonitors(None, None, Some(add_monitor), list);
    }
    sources
}

unsafe extern "system" fn add_window(window: HWND, list: LPARAM) -> BOOL {
    let sources = unsafe { &mut *(list.0 as *mut Vec<Source>) };
    sources.extend(describe_window(window));
    KEEP_ENUMERATING
}

unsafe extern "system" fn add_monitor(
    monitor: HMONITOR,
    _: HDC,
    area: *mut RECT,
    list: LPARAM,
) -> BOOL {
    let (sources, area) = unsafe { (&mut *(list.0 as *mut Vec<Source>), *area) };
    let screens = sources
        .iter()
        .filter(|source| source.kind == SourceKind::Screen)
        .count();
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    sources.push(Source {
        id: format!("m{}", monitor.0 as usize),
        kind: SourceKind::Screen,
        title: format!("Tela {}", screens + 1),
        detail: format!("{width} × {height}"),
    });
    KEEP_ENUMERATING
}

fn describe_window(window: HWND) -> Option<Source> {
    let process_id = process_id(window);
    let is_own_window = process_id == unsafe { GetCurrentProcessId() };
    if is_own_window || !is_shown_to_user(window) {
        return None;
    }
    let title = window_title(window)?;
    let mut detail = program_name(process_id).unwrap_or_default();
    if unsafe { IsIconic(window) }.as_bool() {
        detail.push_str(", minimizada");
    }
    Some(Source {
        id: format!("w{}", window.0 as usize),
        kind: SourceKind::Window,
        title,
        detail,
    })
}

fn is_shown_to_user(window: HWND) -> bool {
    let is_visible = unsafe { IsWindowVisible(window) }.as_bool();
    let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
    let is_tool = style & WS_EX_TOOLWINDOW.0 != 0;
    is_visible && !is_tool && !is_cloaked(window)
}

fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    let _ = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    cloaked != 0
}

fn window_title(window: HWND) -> Option<String> {
    let mut text = [0u16; 256];
    let length = unsafe { GetWindowTextW(window, &mut text) } as usize;
    (length > 0).then(|| String::from_utf16_lossy(&text[..length]))
}

pub fn thumbnail(source: &str) -> Option<Vec<u8>> {
    if let Some(window) = handle_after('w', source) {
        return thumbnail::of_window(HWND(window));
    }
    thumbnail::of_monitor(HMONITOR(handle_after('m', source)?))
}

fn handle_after(prefix: char, source: &str) -> Option<*mut c_void> {
    let handle: usize = source.strip_prefix(prefix)?.parse().ok()?;
    Some(handle as *mut c_void)
}

pub fn is_window(source: &str) -> bool {
    source.starts_with('w')
}

pub fn window_process(source: &str) -> Option<u32> {
    let id = process_id(HWND(handle_after('w', source)?));
    (id != 0).then_some(id)
}

fn process_id(window: HWND) -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
    id
}

fn program_name(process_id: u32) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id).ok()?;
        let found = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(process);
        found.ok()?;
    }
    let path = String::from_utf16_lossy(&path[..length as usize]);
    path.rsplit('\\').next().map(str::to_owned)
}

pub struct Capture {
    pub description: String,
}

impl Capture {
    pub async fn open(id: &str) -> Result<Self> {
        let source = sources()
            .into_iter()
            .find(|source| source.id == id)
            .context("Essa janela não está mais aberta.")?;
        let target = match source.kind {
            SourceKind::Window => "window-capture-mode=client window-handle",
            SourceKind::Screen => "monitor-handle",
        };
        let handle = &id[1..];
        let description = format!(
            "d3d11screencapturesrc capture-api=wgc show-cursor=true {target}={handle} \
             ! video/x-raw(memory:D3D11Memory)"
        );
        Ok(Self { description })
    }

    pub async fn close(self) {}
}
