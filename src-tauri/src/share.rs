use crate::{
    capture::Capture,
    signaling::{Decision, JoinRequest, Room},
    sound,
    state::{App, Reply, failure, notify_ui},
};
use std::{
    mem::replace,
    sync::{Arc, Weak},
    time::Duration,
};
use tauri::{AppHandle, Manager, State, async_runtime::spawn};
use tokio::{
    sync::{mpsc, watch},
    task::spawn_blocking,
    time::sleep,
};
use wa_media::{Host, MediaEvent, PeerState, Quality};

const RECONNECT_TIME: Duration = Duration::from_secs(8);

pub struct Share {
    id: u64,
    host: Arc<Host>,
    room: Room,
    capture: Capture,
    sound: watch::Sender<sound::Target>,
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
    name: String,
) -> Reply<()> {
    let mut current = state.share.lock().await;
    if current.is_some() {
        return Err("Você já está transmitindo.".into());
    }
    let quality = quality.validate().map_err(failure)?;
    let capture = Capture::open(&source).await.map_err(failure)?;

    let (events_tx, events) = mpsc::unbounded_channel();
    let description = capture.description.clone();
    let started = spawn_blocking(move || Host::start(&description, quality, events_tx))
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
    let room = match Room::open(host.clone(), state.contacts.clone(), &name, requests_tx) {
        Ok(room) => room,
        Err(error) => {
            let _ = spawn_blocking(move || drop(host)).await;
            capture.close().await;
            return Err(failure(error));
        }
    };

    let id = state.next_id();
    spawn(announce_requests(app.clone(), requests));
    spawn(follow_host(app.clone(), id, Arc::downgrade(&host), events));
    let (sound, sound_target) = watch::channel(sound::Target {
        source,
        choice: sound,
    });
    spawn(sound::follow(Arc::downgrade(&host), sound_target));
    *current = Some(Share {
        id,
        host,
        room,
        capture,
        sound,
    });
    Ok(())
}

#[tauri::command]
pub async fn switch_share(
    state: State<'_, App>,
    source: String,
    sound: sound::Choice,
) -> Reply<()> {
    let capture = Capture::open(&source).await.map_err(failure)?;
    let mut current = state.share.lock().await;
    let Some(share) = current.as_mut() else {
        capture.close().await;
        return Err("A transmissão terminou.".into());
    };
    let host = share.host.clone();
    let description = capture.description.clone();
    let switched = spawn_blocking(move || host.switch_source(&description))
        .await
        .map_err(failure)?;
    let previous = replace(&mut share.capture, capture);
    previous.close().await;
    share.sound.send_replace(sound::Target {
        source,
        choice: sound,
    });
    switched.map_err(failure)
}

#[tauri::command]
pub async fn change_sound(state: State<'_, App>, sound: sound::Choice) -> Reply<()> {
    let current = state.share.lock().await;
    let share = current.as_ref().ok_or("A transmissão terminou.")?;
    share.sound.send_modify(|target| target.choice = sound);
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
    Ok(Stats {
        code: share.room.code.clone(),
        ready: share.room.is_ready(),
        fps,
        mbps,
        sound: share.sound_status(),
        viewers: share.room.viewers(),
    })
}

impl Share {
    pub fn revoke(&self, friend: &str) {
        self.room.revoke(friend);
    }

    fn sound_status(&self) -> SoundStatus {
        if !self.sound.borrow().choice.enabled {
            SoundStatus::Off
        } else if self.host.is_capturing_sound() {
            SoundStatus::On
        } else {
            SoundStatus::Waiting
        }
    }
}

#[tauri::command]
pub fn answer_request(state: State<App>, id: String, decision: Decision) {
    let Ok(id) = id.parse::<u64>() else { return };
    let request = state.pending_requests.lock().unwrap().remove(&id);
    if let Some(answer) = request {
        let _ = answer.send(decision);
    }
}

async fn announce_requests(app: AppHandle, mut requests: mpsc::UnboundedReceiver<JoinRequest>) {
    while let Some(request) = requests.recv().await {
        let JoinRequest {
            id,
            name,
            can_be_kept,
            decision,
        } = request;
        let state = app.state::<App>();
        state.pending_requests.lock().unwrap().insert(id, decision);
        notify_ui(&app, "join-request", (id.to_string(), name, can_be_kept));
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
