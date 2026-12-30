use crate::{
    player_window,
    signaling::{self, Accepted, Session},
    state::{App, Reply, failure, notify_ui},
};
use anyhow::Result;
use std::{
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};
use tauri::{AppHandle, Manager, State, async_runtime::spawn};
use tokio::{
    sync::{mpsc, oneshot},
    task::spawn_blocking,
    time::{sleep, timeout},
};
use wa_media::{MediaEvent, PeerState, Player, sound_output};

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(25);
const FREEZE_CHECK_INTERVAL: Duration = Duration::from_secs(2);
const MAX_SILENT_CHECKS: u32 = 2;

pub struct Viewing {
    id: u64,
    player: Player,
    session: Option<Arc<Session>>,
}

#[tauri::command]
pub async fn join_room(
    app: AppHandle,
    state: State<'_, App>,
    code: String,
    name: String,
) -> Reply<()> {
    if state.viewing.lock().unwrap().is_some() {
        return Err("Você já está assistindo a uma sala.".into());
    }
    let announce_waiting = || notify_ui(&app, "join-waiting", ());
    let accepted = signaling::request_entry(&code, &name, announce_waiting)
        .await
        .map_err(failure)?;

    let id = state.next_id();
    let sink = open_window(&app, id).await.map_err(failure)?;
    let (events_tx, events) = mpsc::unbounded_channel();
    let player = spawn_blocking(move || Player::new(sink, sound_output(), events_tx))
        .await
        .map_err(failure)?;
    let connected = match player {
        Ok(player) => connect(&state, id, player, accepted).await,
        Err(error) => Err(error),
    };
    let (session, frames) = match connected {
        Ok(connected) => connected,
        Err(error) => {
            close(&app);
            return Err(failure(error));
        }
    };

    let (connected_tx, connected) = oneshot::channel();
    spawn(follow_player(app.clone(), id, events, connected_tx));
    if !matches!(timeout(CONNECTION_TIMEOUT, connected).await, Ok(Ok(()))) {
        close_if_current(&app, id);
        return Err(
            "Não foi possível conectar direto ao seu amigo. Rodem o diagnóstico nos dois PCs."
                .into(),
        );
    }
    spawn(close_when_frozen(app, id, session, frames));
    Ok(())
}

#[tauri::command]
pub fn leave_room(app: AppHandle) {
    close(&app);
}

#[tauri::command]
pub fn set_volume(state: State<App>, volume: f64) {
    if let Some(viewing) = state.viewing.lock().unwrap().as_ref() {
        viewing.player.set_volume(volume);
    }
}

async fn open_window(app: &AppHandle, id: u64) -> Result<gst::Element> {
    let (sink_tx, sink) = oneshot::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let on_close = move || end_viewing(&handle, id, None);
        let _ = sink_tx.send(player_window::open(on_close));
    })?;
    sink.await?
}

async fn connect(
    state: &App,
    id: u64,
    player: Player,
    accepted: Accepted,
) -> Result<(Arc<Session>, Weak<AtomicU64>)> {
    let connected = accepted.connect(&player).await;
    let frames = Arc::downgrade(&player.frames());
    let session = connected.as_ref().ok().cloned();
    *state.viewing.lock().unwrap() = Some(Viewing {
        id,
        player,
        session,
    });
    Ok((connected?, frames))
}

async fn follow_player(
    app: AppHandle,
    id: u64,
    mut events: mpsc::UnboundedReceiver<MediaEvent>,
    connected: oneshot::Sender<()>,
) {
    let mut connected = Some(connected);
    while let Some(event) = events.recv().await {
        let reason = match event {
            MediaEvent::Ended(reason) => reason,
            MediaEvent::Peer { state, .. } => match state {
                PeerState::Connected => {
                    if let Some(connected) = connected.take() {
                        let _ = connected.send(());
                    }
                    continue;
                }
                PeerState::Failed => Some("A conexão com a sala caiu.".into()),
                PeerState::Closed => Some("A transmissão terminou.".into()),
                _ => continue,
            },
        };
        return end_viewing(&app, id, reason);
    }
}

async fn close_when_frozen(
    app: AppHandle,
    id: u64,
    session: Arc<Session>,
    frames: Weak<AtomicU64>,
) {
    let mut last_frames = 0;
    let mut silent_checks = 0;
    while silent_checks < MAX_SILENT_CHECKS {
        sleep(FREEZE_CHECK_INTERVAL).await;
        let Some(counter) = frames.upgrade() else {
            return;
        };
        let current_frames = counter.load(Ordering::Relaxed);
        drop(counter);

        let is_playing = current_frames != last_frames;
        last_frames = current_frames;
        if is_playing || session.is_alive().await {
            silent_checks = 0;
        } else {
            silent_checks += 1;
        }
    }
    end_viewing(&app, id, Some("A transmissão terminou.".into()));
}

fn end_viewing(app: &AppHandle, id: u64, reason: Option<String>) {
    if close_if_current(app, id) {
        notify_ui(app, "watch-ended", reason);
    }
}

fn close_if_current(app: &AppHandle, id: u64) -> bool {
    let state = app.state::<App>();
    let viewing = state
        .viewing
        .lock()
        .unwrap()
        .take_if(|viewing| viewing.id == id);
    let was_open = viewing.is_some();
    if was_open {
        shut_down(app, viewing);
    }
    was_open
}

fn close(app: &AppHandle) {
    let state = app.state::<App>();
    let viewing = state.viewing.lock().unwrap().take();
    shut_down(app, viewing);
}

fn shut_down(app: &AppHandle, viewing: Option<Viewing>) {
    let app = app.clone();
    thread::spawn(move || {
        if let Some(Viewing {
            player, session, ..
        }) = viewing
        {
            drop(player);
            if let Some(session) = session {
                spawn(async move { session.leave().await });
            }
        }
        let _ = app.run_on_main_thread(player_window::close);
    });
}
