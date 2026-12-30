use super::{
    admission::Admission,
    clean_name,
    guests::{Guest, Guests, Stage},
    proof::Meeting,
};
use crate::{
    contacts::Contacts,
    relay::{Body, Envelope, GuestCard, Link, Role, new_code, parse_code},
};
use anyhow::Result;
use std::{iter::once, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc::UnboundedSender, oneshot},
    task::{JoinHandle, spawn_blocking},
    time::{interval, sleep},
};
use wa_media::Host;

const MAX_VIEWERS: usize = 5;
const MAX_REMEMBERED_GUESTS: usize = 500;
const CLEANING_INTERVAL: Duration = Duration::from_secs(5);
const FAREWELL_TIME: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Refuse,
    Once,
    Always,
}

pub struct JoinRequest {
    pub id: u64,
    pub name: String,
    pub can_be_kept: bool,
    pub decision: oneshot::Sender<Decision>,
}

pub struct Room {
    pub code: String,
    reception: Arc<Reception>,
    task: JoinHandle<()>,
}

pub(super) struct Reception {
    pub link: Link,
    pub guests: Guests,
    pub host: Arc<Host>,
    pub host_name: String,
    pub contacts: Arc<Contacts>,
    requests: UnboundedSender<JoinRequest>,
}

impl Room {
    pub fn open(
        host: Arc<Host>,
        contacts: Arc<Contacts>,
        host_name: &str,
        requests: UnboundedSender<JoinRequest>,
    ) -> Result<Self> {
        Self::open_on(&super::public_relays(), host, contacts, host_name, requests)
    }

    pub(super) fn open_on(
        relays: &[String],
        host: Arc<Host>,
        contacts: Arc<Contacts>,
        host_name: &str,
        requests: UnboundedSender<JoinRequest>,
    ) -> Result<Self> {
        let code = new_code();
        let friends = contacts
            .list()
            .into_iter()
            .filter(|friend| friend.may_watch_me);
        let rooms_of_friends = friends.flat_map(|friend| contacts.rooms_open_to(&friend.id));
        let rooms: Vec<String> = once(parse_code(&code)?).chain(rooms_of_friends).collect();
        let reception = Arc::new(Reception {
            link: Link::open(&rooms, Role::Host, relays)?,
            guests: Guests::default(),
            host,
            host_name: clean_name(host_name),
            contacts,
            requests,
        });
        Ok(Self {
            code,
            task: tokio::spawn(reception.clone().run()),
            reception,
        })
    }

    pub fn is_ready(&self) -> bool {
        self.reception.link.is_online()
    }

    pub fn viewers(&self) -> Vec<String> {
        let host = &self.reception.host;
        let guests = self.reception.guests.lock();
        let connected = guests.iter().filter(|(peer, _)| host.is_connected(**peer));
        let mut names: Vec<String> = connected.map(|(_, guest)| guest.name.clone()).collect();
        names.sort();
        names
    }

    pub fn revoke(&self, id: &str) {
        self.reception.guests.revoke(id);
    }

    pub async fn close(self) {
        self.task.abort();
        let _ = self.task.await;
        let guests: Vec<u64> = self.reception.guests.lock().keys().copied().collect();
        if guests.is_empty() {
            return;
        }
        for guest in guests {
            self.reception.link.send(guest, Body::Gone);
        }
        let reception = self.reception;
        tokio::spawn(async move {
            sleep(FAREWELL_TIME).await;
            drop(reception);
        });
    }
}

impl Reception {
    async fn run(self: Arc<Self>) {
        let mut cleaning = interval(CLEANING_INTERVAL);
        loop {
            let message = tokio::select! {
                message = self.link.recv() => message,
                _ = cleaning.tick() => {
                    let host = self.host.clone();
                    let _ = spawn_blocking(move || host.remove_gone_viewers()).await;
                    continue;
                }
            };
            let Some(Envelope { peer, body, .. }) = message else {
                return;
            };
            match body {
                Body::Join {
                    name,
                    hears_sound,
                    guest,
                } => self.receive_guest(peer, &name, hears_sound, guest),
                Body::Answer { sdp, signature } => {
                    self.finish_connection(peer, &sdp, signature.as_deref())
                        .await;
                }
                Body::Ping => self.confirm_presence(peer),
                Body::Leave => self.dismiss(peer).await,
                _ => {}
            }
        }
    }

    fn receive_guest(
        self: &Arc<Self>,
        peer: u64,
        name: &str,
        hears_sound: bool,
        card: Option<GuestCard>,
    ) {
        let stage = self
            .guests
            .lock()
            .get(&peer)
            .map(|guest| guest.stage.clone());
        let reply = match stage {
            Some(Stage::Waiting) => Body::Waiting,
            Some(Stage::Offered { sdp, host }) => Body::Offer { sdp, host },
            Some(Stage::Refused(reason)) => Body::Refused { reason },
            Some(Stage::Answered) => return,
            None => self.welcome(peer, name, hears_sound, card),
        };
        self.link.send(peer, reply);
    }

    fn welcome(
        self: &Arc<Self>,
        peer: u64,
        name: &str,
        hears_sound: bool,
        card: Option<GuestCard>,
    ) -> Body {
        let id = self.meeting(peer).proven_guest(card);
        let is_known = id
            .as_ref()
            .is_some_and(|id| self.guests.was_admitted(id) || self.contacts.may_watch_me(id));
        let previous = match &id {
            Some(id) if is_known => self.guests.admit(id, peer),
            _ => None,
        };
        if self.is_full(previous) {
            return Body::Refused {
                reason: "A sala está cheia.".into(),
            };
        }
        let name = clean_name(name);
        let guest = Guest {
            name: name.clone(),
            id: id.clone(),
            stage: Stage::Waiting,
        };
        self.guests.lock().insert(peer, guest);

        let admission = Admission {
            peer,
            name,
            id,
            hears_sound,
            reception: Arc::downgrade(self),
        };
        if is_known {
            tokio::spawn(admission.readmit(previous));
        } else {
            tokio::spawn(admission.ask(&self.requests));
        }
        Body::Waiting
    }

    pub fn meeting(&self, peer: u64) -> Meeting {
        Meeting {
            topic: self.link.topic(peer),
            peer,
        }
    }

    fn is_full(&self, leaving: Option<u64>) -> bool {
        let is_leaving = leaving.is_some_and(|peer| self.host.has_viewer(peer));
        let viewers = self.host.viewer_count() - usize::from(is_leaving);
        viewers + self.guests.waiting_count() >= MAX_VIEWERS
            || self.guests.lock().len() > MAX_REMEMBERED_GUESTS
    }

    async fn finish_connection(&self, peer: u64, sdp: &str, signature: Option<&str>) {
        if !self.take_answer(peer, sdp, signature) {
            return;
        }
        if let Err(error) = self.host.answer(peer, sdp).await {
            eprintln!("resposta: {error:#}");
        }
    }

    fn take_answer(&self, peer: u64, sdp: &str, signature: Option<&str>) -> bool {
        let meeting = self.meeting(peer);
        let mut guests = self.guests.lock();
        let Some(guest) = guests.get_mut(&peer) else {
            return false;
        };
        let Stage::Offered { sdp: offer, .. } = &guest.stage else {
            return false;
        };
        let is_authentic = guest.id.as_ref().is_none_or(|id| {
            signature.is_some_and(|signature| meeting.is_answer_from(id, offer, sdp, signature))
        });
        if is_authentic {
            guest.stage = Stage::Answered;
        }
        is_authentic
    }

    fn confirm_presence(&self, peer: u64) {
        let can_return = self
            .guests
            .lock()
            .get(&peer)
            .is_some_and(|guest| guest.id.is_some());
        let reply = if self.host.has_viewer(peer) {
            Body::Alive
        } else if can_return {
            Body::Lost
        } else {
            Body::Gone
        };
        self.link.send(peer, reply);
    }

    async fn dismiss(&self, peer: u64) {
        self.guests.dismiss(peer);
        remove_viewer(self.host.clone(), peer).await;
    }
}

pub(super) async fn remove_viewer(host: Arc<Host>, peer: u64) {
    let _ = spawn_blocking(move || host.remove(peer)).await;
}
