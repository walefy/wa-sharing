//! O que pode ser capturado e o trecho de pipeline correspondente.
use anyhow::{Context, Result};
use serde::Serialize;

#[derive(Serialize, Clone)]
pub struct Source { pub id: String, pub kind: &'static str, pub title: String, pub detail: String }
pub use platform::{Capture, sources};

/// Só em desenvolvimento: WA_TEST=1 oferece uma imagem animada, sem abrir o seletor do sistema.
#[cfg(target_os = "linux")]
fn test_image() -> bool { cfg!(debug_assertions) && std::env::var_os("WA_TEST").is_some() }

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use ashpd::desktop::{PersistMode, Session, screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType}};
    use std::os::fd::{AsRawFd, OwnedFd};

    /// No Wayland só o sistema conhece as janelas: o seletor dele abre ao transmitir.
    pub fn sources() -> Vec<Source> {
        let make = |id: &str, kind, title: &str| Source { id: id.into(), kind, title: title.into(), detail: "O sistema abre o seletor".into() };
        let mut list = vec![make("portal-window", "window", "Escolher janela"), make("portal-screen", "screen", "Escolher tela")];
        if test_image() { list.push(Source { id: "test".into(), kind: "screen", title: "Imagem de teste".into(), detail: "Só em desenvolvimento".into() }); }
        list
    }

    pub struct Capture { pub description: String, session: Option<Session<Screencast>>, _fd: Option<OwnedFd> }
    impl Capture {
        pub async fn open(id: &str) -> Result<Self> {
            if id == "test" && test_image() {
                return Ok(Self { description: "videotestsrc is-live=true pattern=ball ! video/x-raw,format=BGRA,width=1600,height=900,framerate=60/1".into(), session: None, _fd: None });
            }
            let kind = match id { "portal-window" => SourceType::WINDOW, "portal-screen" => SourceType::MONITOR, _ => anyhow::bail!("Escolha uma janela ou tela.") };
            let proxy = Screencast::new().await.context("Este sistema não oferece captura de tela.")?;
            let session = proxy.create_session(Default::default()).await?;
            proxy.select_sources(&session, SelectSourcesOptions::default().set_cursor_mode(CursorMode::EMBEDDED)
                .set_sources(kind).set_multiple(false).set_persist_mode(PersistMode::DoNot)).await?;
            let streams = proxy.start(&session, None, Default::default()).await?.response().context("Nenhuma janela ou tela foi escolhida.")?;
            let node = streams.streams().first().context("Nenhuma janela ou tela foi escolhida.")?.pipe_wire_node_id();
            let fd = proxy.open_pipe_wire_remote(&session, Default::default()).await?;
            // keepalive: uma tela parada não gera quadros novos.
            // video/x-raw força memória comum: por DMABuf, COSMIC + PipeWire falha com "error alloc buffers".
            let description = format!("pipewiresrc fd={} path={node} do-timestamp=true keepalive-time=100 ! video/x-raw", fd.as_raw_fd());
            Ok(Self { description, session: Some(session), _fd: Some(fd) })
        }
        pub async fn close(self) { if let Some(s) = self.session { let _ = s.close().await; } }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::{Win32::{Foundation::*, Graphics::{Dwm::*, Gdi::*}, System::Threading::*, UI::WindowsAndMessaging::*}, core::{BOOL, PWSTR}};

    unsafe extern "system" fn on_window(hwnd: HWND, out: LPARAM) -> BOOL {
        unsafe {
            let out = &mut *(out.0 as *mut Vec<Source>);
            if !IsWindowVisible(hwnd).as_bool() || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 { return true.into(); }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let mut text = [0u16; 256];
            let len = GetWindowTextW(hwnd, &mut text) as usize;
            if cloaked != 0 || len == 0 || pid == GetCurrentProcessId() { return true.into(); }
            let mut detail = String::new();
            if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                let (mut path, mut size) = ([0u16; 1024], 1024u32);
                if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut size).is_ok() {
                    detail = String::from_utf16_lossy(&path[..size as usize]).rsplit('\\').next().unwrap_or_default().into();
                }
                let _ = CloseHandle(process);
            }
            if IsIconic(hwnd).as_bool() { detail.push_str(", minimizada"); }
            out.push(Source { id: format!("w{}", hwnd.0 as usize), kind: "window", title: String::from_utf16_lossy(&text[..len]), detail });
        }
        true.into()
    }
    unsafe extern "system" fn on_monitor(monitor: HMONITOR, _: HDC, rect: *mut RECT, out: LPARAM) -> BOOL {
        let (out, r) = unsafe { (&mut *(out.0 as *mut Vec<Source>), *rect) };
        let n = out.iter().filter(|s| s.kind == "screen").count() + 1;
        out.push(Source { id: format!("m{}", monitor.0 as usize), kind: "screen", title: format!("Tela {n}"), detail: format!("{} × {}", r.right - r.left, r.bottom - r.top) });
        true.into()
    }
    pub fn sources() -> Vec<Source> {
        let mut out: Vec<Source> = vec![];
        let param = LPARAM(&raw mut out as isize);
        unsafe { let _ = EnumWindows(Some(on_window), param); let _ = EnumDisplayMonitors(None, None, Some(on_monitor), param); }
        out
    }

    pub struct Capture { pub description: String }
    impl Capture {
        pub async fn open(id: &str) -> Result<Self> {
            // Só aceita algo que ainda existe na lista.
            let source = sources().into_iter().find(|s| s.id == id).context("Essa janela não está mais aberta.")?;
            let target = if source.kind == "window" { "window-capture-mode=client window-handle" } else { "monitor-handle" };
            Ok(Self { description: format!("d3d11screencapturesrc capture-api=wgc show-cursor=true {target}={} ! video/x-raw(memory:D3D11Memory)", &id[1..]) })
        }
        pub async fn close(self) {}
    }
}
