mod follow;

use crate::{
    player_window,
    signaling::{Accepted, Destination, NoEntry, Session, Visitor, request_entry},
    state::{App, Reply, failure, notify_ui},
};
use anyhow::{Result, bail};
use follow::Follower;
use std::{sync::Arc, thread};
use tauri::{AppHandle, Manager, State, async_runtime::spawn};
use tokio::{
    sync::{mpsc, oneshot},
    task::spawn_blocking,
};
use wa_media::{Player, sound_output};

pub struct Viewing {
    id: u64,
    player: Arc<Player>,
    session: Option<Arc<Session>>,
}

#[tauri::command]
pub async fn join_room(
    app: AppHandle,
    state: State<'_, App>,
    destination: Destination,
    name: String,
) -> Reply<()> {
    if state.viewing.lock().unwrap().is_some() {
        return Err("Você já está assistindo a uma sala.".into());
    }
    let visitor = Visitor {
        name,
        contacts: state.contacts.clone(),
    };
    let announce_waiting = || notify_ui(&app, "join-waiting", ());
    let accepted = request_entry(&destination, visitor, announce_waiting)
        .await
        .map_err(|error| explain(&state, &destination, error))?;

    let id = state.next_id();
    let sink = open_window(&app, id).await.map_err(failure)?;
    let (events_tx, events) = mpsc::unbounded_channel();
    let player = spawn_blocking(move || Player::new(sink, sound_output(), events_tx))
        .await
        .map_err(failure)?;
    let player = match player {
        Ok(player) => Arc::new(player),
        Err(error) => {
            close(&app);
            return Err(failure(error));
        }
    };
    let follower = Follower {
        app: app.clone(),
        id,
        player: Arc::downgrade(&player),
        events,
    };
    *state.viewing.lock().unwrap() = Some(Viewing {
        id,
        player: player.clone(),
        session: None,
    });
    let connected = start_watching(follower, &player, accepted).await;
    if connected.is_err() {
        close_if_current(&app, id);
    }
    connected.map_err(failure)
}

async fn start_watching(mut follower: Follower, player: &Player, accepted: Accepted) -> Result<()> {
    let session = accepted.connect(player).await?;
    keep_session(&follower.app, follower.id, session.clone());
    if !follower.wait_connected().await {
        bail!("Não foi possível conectar direto ao seu amigo. Rodem o diagnóstico nos dois PCs.");
    }
    session.remember_host();
    spawn(follower.run(session));
    Ok(())
}

fn explain(state: &App, destination: &Destination, error: NoEntry) -> String {
    let friend = match destination {
        Destination::Friend(id) => state.contacts.name_of(id),
        Destination::Code(_) => None,
    };
    match (friend, error) {
        (Some(name), NoEntry::RoomNotFound) => format!("{name} não está transmitindo agora."),
        (_, error) => failure(error),
    }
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

fn keep_session(app: &AppHandle, id: u64, session: Arc<Session>) {
    let state = app.state::<App>();
    let mut current = state.viewing.lock().unwrap();
    match current.as_mut().filter(|viewing| viewing.id == id) {
        Some(viewing) => viewing.session = Some(session),
        None => {
            spawn(async move { session.leave().await });
        }
    }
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
            player.stop();
            drop(player);
            if let Some(session) = session {
                spawn(async move { session.leave().await });
            }
        }
        let _ = app.run_on_main_thread(player_window::close);
    });
}
