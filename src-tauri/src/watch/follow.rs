use super::{end_viewing, keep_session};
use crate::{
    signaling::{NoEntry, Presence, Session},
    state::notify_ui,
};
use std::{
    sync::{Arc, Weak, atomic::Ordering},
    time::Duration,
};
use tauri::AppHandle;
use tokio::{
    sync::mpsc::UnboundedReceiver,
    task::spawn_blocking,
    time::{sleep, timeout},
};
use wa_media::{MediaEvent, PeerState, Player};

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(25);
const RETURN_TIME: Duration = Duration::from_secs(60);
const RETURN_INTERVAL: Duration = Duration::from_secs(1);
const FREEZE_CHECK_INTERVAL: Duration = Duration::from_secs(1);
const MAX_SILENT_CHECKS: u32 = 3;
const NETWORK_SILENCE_LIMIT: Duration = Duration::from_secs(4);
const ROOM_ENDED: &str = "A transmissão terminou.";
const CONNECTION_LOST: &str = "A conexão com a sala caiu.";

pub struct Follower {
    pub app: AppHandle,
    pub id: u64,
    pub player: Weak<Player>,
    pub events: UnboundedReceiver<MediaEvent>,
}

enum End {
    Lost,
    Finished(Option<String>),
}

impl Follower {
    pub async fn wait_connected(&mut self) -> bool {
        let connected = async {
            while let Some(event) = self.events.recv().await {
                match self.state_after(event) {
                    Ok(PeerState::Connected) => return true,
                    Ok(PeerState::Failed) | Err(_) => return false,
                    Ok(_) => {}
                }
            }
            false
        };
        timeout(CONNECTION_TIMEOUT, connected)
            .await
            .unwrap_or(false)
    }

    pub async fn run(mut self, mut session: Arc<Session>) {
        loop {
            match self.wait_end(&session).await {
                End::Finished(reason) => return self.end(reason),
                End::Lost if !session.can_return() => {
                    return self.end(Some(CONNECTION_LOST.into()));
                }
                End::Lost => {}
            }
            notify_ui(&self.app, "watch-reconnecting", true);
            session = match self.come_back(&session).await {
                Ok(session) => session,
                Err(reason) => return self.end(reason),
            };
            notify_ui(&self.app, "watch-reconnecting", false);
        }
    }

    fn end(&self, reason: Option<String>) {
        end_viewing(&self.app, self.id, reason);
    }

    async fn wait_end(&mut self, session: &Session) -> End {
        let player = self.player.clone();
        tokio::select! {
            end = self.wait_player_end() => end,
            end = wait_frozen(player, session) => end,
        }
    }

    async fn wait_player_end(&mut self) -> End {
        while let Some(event) = self.events.recv().await {
            match self.state_after(event) {
                Ok(PeerState::Failed) => return End::Lost,
                Ok(PeerState::Closed) => return End::Finished(Some(ROOM_ENDED.into())),
                Ok(_) => {}
                Err(reason) => return End::Finished(reason),
            }
        }
        End::Finished(None)
    }

    fn state_after(&self, event: MediaEvent) -> Result<PeerState, Option<String>> {
        match event {
            MediaEvent::Ended(reason) => Err(reason),
            MediaEvent::Peer { id, state } => {
                let current = self.player.upgrade().map(|player| player.connection_id());
                let is_current = current == Some(id);
                Ok(if is_current { state } else { PeerState::New })
            }
        }
    }

    async fn come_back(&mut self, session: &Session) -> Result<Arc<Session>, Option<String>> {
        let attempts = async {
            loop {
                match session.return_to_room().await {
                    Ok(accepted) => {
                        let player = self.player.upgrade().ok_or(None)?;
                        let renewed = player.clone();
                        let _ = spawn_blocking(move || renewed.start_new_connection()).await;
                        let connected = accepted.connect(&player).await;
                        drop(player);
                        if let Ok(session) = connected
                            && self.wait_connected().await
                        {
                            return Ok(session);
                        }
                    }
                    Err(NoEntry::Denied(reason)) => return Err(Some(reason)),
                    Err(NoEntry::RoomNotFound | NoEntry::Unreachable(_)) => {}
                }
                if self.player.upgrade().is_none() {
                    return Err(None);
                }
                sleep(RETURN_INTERVAL).await;
            }
        };
        let session = timeout(RETURN_TIME, attempts)
            .await
            .unwrap_or_else(|_| Err(Some("A conexão com a sala caiu e não voltou.".into())))?;
        keep_session(&self.app, self.id, session.clone());
        Ok(session)
    }
}

async fn wait_frozen(player: Weak<Player>, session: &Session) -> End {
    let mut last_frames = 0;
    let mut silent_checks = 0;
    while silent_checks < MAX_SILENT_CHECKS {
        sleep(FREEZE_CHECK_INTERVAL).await;
        let Some(player) = player.upgrade() else {
            return End::Finished(None);
        };
        let is_cut = player.network_silence() > NETWORK_SILENCE_LIMIT;
        if is_cut && session.can_return() {
            return End::Lost;
        }
        let current_frames = player.frames().load(Ordering::Relaxed);
        drop(player);
        let is_playing = current_frames != last_frames;
        last_frames = current_frames;
        if is_playing {
            silent_checks = 0;
            continue;
        }
        match session.presence().await {
            Presence::Alive => silent_checks = 0,
            Presence::Lost => return End::Lost,
            Presence::Ended => return End::Finished(Some(ROOM_ENDED.into())),
            Presence::Unknown => silent_checks += 1,
        }
    }
    End::Lost
}
