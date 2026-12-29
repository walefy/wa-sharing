#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod capture;
mod diagnose;
mod player_window;
mod relay;
mod signaling;

use wa_media::{Host, MediaEvent, PeerState, Player, Quality};
use signaling::Room;
use std::{collections::HashMap, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}}, time::Duration};
use tauri::{AppHandle, Emitter, Manager, State, ipc::Channel};
use tokio::sync::{Mutex as AsyncMutex, mpsc, oneshot};

type Reply<T> = Result<T, String>;
fn text(e: impl Into<anyhow::Error>) -> String { let e = e.into(); eprintln!("{e:#}"); e.to_string() }

struct Share { generation: u64, host: Arc<Host>, room: Room, capture: capture::Capture }
#[derive(Default)]
struct App {
    share: AsyncMutex<Option<Share>>,
    watching: Mutex<Option<(u64, Player, Option<Arc<signaling::Session>>)>>,
    /// Pedidos à espera de resposta e nomes de quem está assistindo.
    pending: Mutex<HashMap<u64, oneshot::Sender<bool>>>,
    names: Mutex<HashMap<u64, String>>,
    generation: AtomicU64,
}

#[derive(serde::Serialize)]
struct Stats { code: String, ready: bool, fps: f64, mbps: f64, viewers: Vec<String> }

#[tauri::command]
async fn sources() -> Vec<capture::Source> { tokio::task::spawn_blocking(capture::sources).await.unwrap_or_default() }

#[tauri::command]
async fn start_share(app: AppHandle, state: State<'_, App>, source: String, quality: Quality) -> Reply<()> {
    let mut slot = state.share.lock().await;
    if slot.is_some() { return Err("Você já está transmitindo.".into()); }
    let quality = quality.validate().map_err(text)?;
    let capture = capture::Capture::open(&source).await.map_err(text)?;
    let (events_tx, mut events) = mpsc::unbounded_channel();
    let description = capture.description.clone();
    let started = tokio::task::spawn_blocking(move || Host::start(&description, quality, events_tx)).await.map_err(text)?;
    let host = match started { Ok(h) => Arc::new(h), Err(e) => { capture.close().await; return Err(text(e)); } };
    let (requests_tx, mut requests) = mpsc::unbounded_channel::<signaling::JoinRequest>();
    let room = match Room::open(host.clone(), requests_tx) {
        Ok(r) => r,
        Err(e) => { let _ = tokio::task::spawn_blocking(move || drop(host)).await; capture.close().await; return Err(text(e)); }
    };
    let generation = state.generation.fetch_add(1, Ordering::Relaxed);
    state.names.lock().unwrap().clear();

    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(r) = requests.recv().await {
            let state = handle.state::<App>();
            state.names.lock().unwrap().insert(r.id, r.name.clone());
            state.pending.lock().unwrap().insert(r.id, r.decision);
            let _ = handle.emit_to("main", "join-request", (r.id.to_string(), r.name));
        }
    });
    let weak = Arc::downgrade(&host);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(event) = events.recv().await {
            match event {
                MediaEvent::Ended(reason) => {
                    let handle = handle.clone();
                    // Em outra task: parar a transmissão também encerra este laço.
                    tauri::async_runtime::spawn(async move {
                        if close_share(&handle, Some(generation)).await { let _ = handle.emit_to("main", "share-ended", reason); }
                    });
                }
                MediaEvent::Peer { id, state } => {
                    let Some(host) = weak.upgrade() else { return };
                    let wait = match state {
                        PeerState::Connected => { host.refresh(); continue }
                        PeerState::Failed | PeerState::Closed => 0,
                        PeerState::Disconnected => 8, // pode ser só uma oscilação da rede
                        _ => continue,
                    };
                    let weak = weak.clone();
                    drop(host);
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(wait)).await;
                        if let Some(host) = weak.upgrade() && !host.connected(id) { let _ = tokio::task::spawn_blocking(move || host.remove(id)).await; }
                    });
                }
            }
        }
    });
    *slot = Some(Share { generation, host, room, capture });
    Ok(())
}

async fn close_share(app: &AppHandle, only: Option<u64>) -> bool {
    let state = app.state::<App>();
    let share = {
        let mut slot = state.share.lock().await;
        if only.is_some() && slot.as_ref().map(|s| s.generation) != only { return false; }
        slot.take()
    };
    let Some(Share { host, room, capture, .. }) = share else { return false };
    state.pending.lock().unwrap().clear();
    room.close().await;
    let _ = tokio::task::spawn_blocking(move || { host.stop(); drop(host) }).await;
    capture.close().await;
    true
}

#[tauri::command]
async fn stop_share(app: AppHandle) { close_share(&app, None).await; }

#[tauri::command]
async fn share_stats(state: State<'_, App>) -> Reply<Stats> {
    let slot = state.share.lock().await;
    let share = slot.as_ref().ok_or("A transmissão terminou.")?;
    let (fps, mbps) = share.host.stats();
    let viewers = state.names.lock().unwrap().iter().filter(|(id, _)| share.host.connected(**id)).map(|(_, n)| n.clone()).collect();
    Ok(Stats { code: share.room.code.clone(), ready: share.room.ready(), fps, mbps, viewers })
}

#[tauri::command]
fn answer_request(state: State<App>, id: String, accept: bool) {
    if let Some(tx) = id.parse().ok().and_then(|id: u64| state.pending.lock().unwrap().remove(&id)) { let _ = tx.send(accept); }
}

fn close_player(app: &AppHandle, only: Option<u64>) -> bool {
    let player = {
        let state = app.state::<App>();
        let mut slot = state.watching.lock().unwrap();
        if only.is_some() && slot.as_ref().map(|w| w.0) != only { return false; }
        slot.take()
    };
    let closed = player.is_some();
    // Parar a pipeline na thread principal travaria o GTK, que ela usa para desenhar.
    let app = app.clone();
    std::thread::spawn(move || {
        if let Some((_, player, session)) = player {
            drop(player);
            if let Some(session) = session { tauri::async_runtime::spawn(async move { session.leave().await }); }
        }
        let _ = app.run_on_main_thread(player_window::close);
    });
    closed
}

#[tauri::command]
async fn join_room(app: AppHandle, state: State<'_, App>, code: String, name: String) -> Reply<()> {
    if state.watching.lock().unwrap().is_some() { return Err("Você já está assistindo a uma sala.".into()); }
    let accepted = signaling::request_entry(&code, &name, || { let _ = app.emit_to("main", "join-waiting", ()); }).await.map_err(text)?;
    let generation = state.generation.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let closing = handle.clone();
        let _ = tx.send(player_window::open(move || if close_player(&closing, Some(generation)) { let _ = closing.emit_to("main", "watch-ended", None::<String>); }));
    }).map_err(text)?;
    let sink = rx.await.map_err(text)?.map_err(text)?;
    let (events_tx, mut events) = mpsc::unbounded_channel();
    let player = tokio::task::spawn_blocking(move || Player::new(sink, events_tx)).await.map_err(text)?;
    let result = match player {
        Ok(player) => {
            let result = accepted.connect(&player).await;
            let frames = player.frames();
            *state.watching.lock().unwrap() = Some((generation, player, None));
            result.map(|session| (Arc::new(session), frames))
        }
        Err(e) => Err(e),
    };
    let (session, frames) = match result { Ok(r) => r, Err(e) => { close_player(&app, None); return Err(text(e)); } };

    if let Some(w) = state.watching.lock().unwrap().as_mut() { w.2 = Some(session.clone()); }

    let (up_tx, up) = oneshot::channel::<()>();
    let mut up_tx = Some(up_tx);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(event) = events.recv().await {
            let reason = match event {
                MediaEvent::Peer { state: PeerState::Connected, .. } => { up_tx.take().map(|t| t.send(())); continue }
                MediaEvent::Peer { state: PeerState::Failed, .. } => Some("A conexão com a sala caiu.".to_owned()),
                MediaEvent::Peer { state: PeerState::Closed, .. } => Some("A transmissão terminou.".to_owned()),
                MediaEvent::Peer { .. } => continue,
                MediaEvent::Ended(reason) => reason,
            };
            if close_player(&handle, Some(generation)) { let _ = handle.emit_to("main", "watch-ended", reason); }
            return;
        }
    });
    if !matches!(tokio::time::timeout(Duration::from_secs(25), up).await, Ok(Ok(()))) {
        close_player(&app, Some(generation));
        return Err("Não foi possível conectar direto ao seu amigo. Rodem o diagnóstico nos dois PCs.".into());
    }
    let weak = Arc::downgrade(&frames);
    drop(frames);
    tauri::async_runtime::spawn(async move {
        let (mut last, mut silent) = (0, 0);
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            // Player já fechado: nada a vigiar.
            let Some(now) = weak.upgrade().map(|f| f.load(Ordering::Relaxed)) else { return };
            if now != last { (last, silent) = (now, 0); continue; }
            if session.alive().await { silent = 0; continue; }
            silent += 1;
            if silent >= 2 {
                if close_player(&app, Some(generation)) { let _ = app.emit_to("main", "watch-ended", Some("A transmissão terminou.")); }
                return;
            }
        }
    });
    Ok(())
}

#[tauri::command]
fn leave_room(app: AppHandle) { close_player(&app, None); }

#[tauri::command]
async fn diagnose(on_check: Channel<diagnose::Check>) { diagnose::run(move |c| { let _ = on_check.send(c); }).await }

fn main() {
    if let Err(e) = gst::init() { eprintln!("GStreamer: {e}"); std::process::exit(1); }
    tauri::Builder::default()
        .manage(App::default())
        .invoke_handler(tauri::generate_handler![sources, start_share, stop_share, share_stats, answer_request, join_room, leave_room, diagnose])
        .on_window_event(|window, event| if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) { window.app_handle().exit(0) })
        .run(tauri::generate_context!())
        .expect("falha ao abrir o app");
}
