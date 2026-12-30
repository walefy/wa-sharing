use crate::{
    capture::Capture,
    signaling::{JoinRequest, Room},
    sound,
    state::{App, Reply, failure, notify_ui},
};
use std::{
    sync::{Arc, Weak},
    time::Duration,
};
use tauri::{AppHandle, Manager, State, async_runtime::spawn};
use tokio::{sync::mpsc, task::spawn_blocking, time::sleep};
use wa_media::{Host, MediaEvent, PeerState, Quality};

const RECONNECT_TIME: Duration = Duration::from_secs(8);

pub struct Share {
    id: u64,
    host: Arc<Host>,
    room: Room,
    capture: Capture,
    has_sound: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum SoundStatus {
    Off,
    Waiting,
    On,
}

#[derive(serde::Serialize)]
pub struct Stats {
    code: String,
    ready: bool,
    fps: f64,
    mbps: f64,
    sound: SoundStatus,
    viewers: Vec<String>,
}

#[tauri::command]
pub async fn start_share(
    app: AppHandle,
    state: State<'_, App>,
    source: String,
    quality: Quality,
    sound: sound::Choice,
) -> Reply<()> {
    let mut current = state.share.lock().await;
    if current.is_some() {
        return Err("Você já está transmitindo.".into());
    }
    let quality = quality.validate().map_err(failure)?;
    let capture = Capture::open(&source).await.map_err(failure)?;

    let (events_tx, events) = mpsc::unbounded_channel();
    let description = capture.description.clone();
    let has_sound = sound.enabled;
    let started = spawn_blocking(move || Host::start(&description, quality, has_sound, events_tx))
        .await
        .map_err(failure)?;
    let host = match started {
        Ok(host) => Arc::new(host),
        Err(error) => {
            capture.close().await;
            return Err(failure(error));
        }
    };

    let (requests_tx, requests) = mpsc::unbounded_channel();
    let room = match Room::open(host.clone(), requests_tx) {
        Ok(room) => room,
        Err(error) => {
            let _ = spawn_blocking(move || drop(host)).await;
            capture.close().await;
            return Err(failure(error));
        }
    };

    let id = state.next_id();
    state.viewer_names.lock().unwrap().clear();
    spawn(announce_requests(app.clone(), requests));
    spawn(follow_host(app.clone(), id, Arc::downgrade(&host), events));
    if has_sound {
        spawn(sound::follow(Arc::downgrade(&host), source, sound));
    }
    *current = Some(Share {
        id,
        host,
        room,
        capture,
        has_sound,
    });
    Ok(())
}

#[tauri::command]
pub async fn stop_share(app: AppHandle) {
    let state = app.state::<App>();
    let share = state.share.lock().await.take();
    if let Some(share) = share {
        close(&app, share).await;
    }
}

#[tauri::command]
pub async fn share_stats(state: State<'_, App>) -> Reply<Stats> {
    let current = state.share.lock().await;
    let share = current.as_ref().ok_or("A transmissão terminou.")?;
    let (fps, mbps) = share.host.fps_and_mbps();
    let viewers = state
        .viewer_names
        .lock()
        .unwrap()
        .iter()
        .filter(|(id, _)| share.host.is_connected(**id))
        .map(|(_, name)| name.clone())
        .collect();
    Ok(Stats {
        code: share.room.code.clone(),
        ready: share.room.is_ready(),
        fps,
        mbps,
        sound: share.sound_status(),
        viewers,
    })
}

impl Share {
    fn sound_status(&self) -> SoundStatus {
        if !self.has_sound {
            SoundStatus::Off
        } else if self.host.is_capturing_sound() {
            SoundStatus::On
        } else {
            SoundStatus::Waiting
        }
    }
}

#[tauri::command]
pub fn answer_request(state: State<App>, id: String, accept: bool) {
    let Ok(id) = id.parse::<u64>() else { return };
    let request = state.pending_requests.lock().unwrap().remove(&id);
    if let Some(decision) = request {
        let _ = decision.send(accept);
    }
}

async fn announce_requests(app: AppHandle, mut requests: mpsc::UnboundedReceiver<JoinRequest>) {
    while let Some(request) = requests.recv().await {
        let JoinRequest { id, name, decision } = request;
        let state = app.state::<App>();
        state.viewer_names.lock().unwrap().insert(id, name.clone());
        state.pending_requests.lock().unwrap().insert(id, decision);
        notify_ui(&app, "join-request", (id.to_string(), name));
    }
}

async fn follow_host(
    app: AppHandle,
    share_id: u64,
    host: Weak<Host>,
    mut events: mpsc::UnboundedReceiver<MediaEvent>,
) {
    while let Some(event) = events.recv().await {
        match event {
            MediaEvent::Ended(reason) => {
                spawn(end_share(app.clone(), share_id, reason));
            }
            MediaEvent::Peer { id, state } => match state {
                PeerState::Connected => {
                    if let Some(host) = host.upgrade() {
                        host.request_keyframe();
                    }
                }
                PeerState::Failed | PeerState::Closed => {
                    spawn(remove_if_disconnected(host.clone(), id, Duration::ZERO));
                }
                PeerState::Disconnected => {
                    spawn(remove_if_disconnected(host.clone(), id, RECONNECT_TIME));
                }
                _ => {}
            },
        }
    }
}

async fn remove_if_disconnected(host: Weak<Host>, id: u64, patience: Duration) {
    sleep(patience).await;
    let Some(host) = host.upgrade() else { return };
    if !host.is_connected(id) {
        let _ = spawn_blocking(move || host.remove(id)).await;
    }
}

async fn end_share(app: AppHandle, id: u64, reason: Option<String>) {
    let state = app.state::<App>();
    let share = state.share.lock().await.take_if(|share| share.id == id);
    if let Some(share) = share {
        close(&app, share).await;
        notify_ui(&app, "share-ended", reason);
    }
}

async fn close(app: &AppHandle, share: Share) {
    let Share {
        host,
        room,
        capture,
        ..
    } = share;
    app.state::<App>().pending_requests.lock().unwrap().clear();
    room.close().await;
    let _ = spawn_blocking(move || host.stop()).await;
    capture.close().await;
}
