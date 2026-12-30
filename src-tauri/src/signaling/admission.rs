use super::{
    guests::Stage,
    room::{Decision, JoinRequest, Reception, remove_viewer},
};
use crate::relay::Body;
use anyhow::Result;
use std::{sync::Weak, time::Duration};
use tokio::{
    sync::{mpsc::UnboundedSender, oneshot},
    time::{sleep, timeout},
};

const DECISION_TIMEOUT: Duration = Duration::from_secs(75);
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Admission {
    pub peer: u64,
    pub name: String,
    pub id: Option<String>,
    pub hears_sound: bool,
    pub reception: Weak<Reception>,
}

impl Admission {
    pub fn ask(self, requests: &UnboundedSender<JoinRequest>) -> impl Future<Output = ()> + use<> {
        let my_id = self
            .reception
            .upgrade()
            .map(|room| room.contacts.identity.id());
        let can_be_kept = self.id.is_some() && self.id != my_id;
        let (decision_tx, decision) = oneshot::channel();
        let _ = requests.send(JoinRequest {
            id: self.peer,
            name: self.name.clone(),
            can_be_kept,
            decision: decision_tx,
        });
        async move {
            let decision = timeout(DECISION_TIMEOUT, decision).await;
            match decision {
                Ok(Ok(decision)) if decision != Decision::Refuse => self.accept(decision).await,
                _ => self.refuse("Sua entrada não foi aceita."),
            }
        }
    }

    async fn accept(self, decision: Decision) {
        if let (Some(id), Some(reception)) = (&self.id, self.reception.upgrade()) {
            reception.guests.admit(id, self.peer);
            if decision == Decision::Always {
                reception.contacts.let_watch_me(id, &self.name);
                let rooms = reception.contacts.rooms_open_to(id);
                if let Err(error) = reception.link.also_listen(&rooms) {
                    eprintln!("amigo: {error:#}");
                }
            }
        }
        self.connect().await;
    }

    pub async fn readmit(self, previous: Option<u64>) {
        if let (Some(previous), Some(reception)) = (previous, self.reception.upgrade()) {
            reception.guests.set_stage(previous, Stage::Answered);
            remove_viewer(reception.host.clone(), previous).await;
        }
        self.connect().await;
    }

    async fn connect(self) {
        if let Err(error) = self.send_offer().await {
            eprintln!("oferta: {error:#}");
            return self.refuse("Quem transmite não conseguiu abrir a conexão. Tente de novo.");
        }
        sleep(CONNECTION_TIMEOUT).await;
        self.free_place_if_not_connected().await;
    }

    async fn send_offer(&self) -> Result<()> {
        let Some(reception) = self.reception.upgrade() else {
            return Ok(());
        };
        let sdp = reception.host.offer(self.peer, self.hears_sound).await?;
        let keeps_guest = self
            .id
            .as_ref()
            .is_some_and(|id| reception.contacts.may_watch_me(id));
        let host = reception.meeting(self.peer).host_card(
            &reception.contacts.identity,
            &reception.host_name,
            keeps_guest,
            &sdp,
        )?;
        let stage = Stage::Offered {
            sdp: sdp.clone(),
            host: Some(host.clone()),
        };
        reception.guests.set_stage(self.peer, stage);
        let host = Some(host);
        reception.link.send(self.peer, Body::Offer { sdp, host });
        Ok(())
    }

    async fn free_place_if_not_connected(&self) {
        let Some(host) = self.reception.upgrade().map(|room| room.host.clone()) else {
            return;
        };
        if !host.is_connected(self.peer) {
            remove_viewer(host, self.peer).await;
        }
    }

    fn refuse(&self, reason: &str) {
        let Some(reception) = self.reception.upgrade() else {
            return;
        };
        let reason = reason.to_owned();
        let stage = Stage::Refused(reason.clone());
        reception.guests.set_stage(self.peer, stage);
        reception.link.send(self.peer, Body::Refused { reason });
    }
}
