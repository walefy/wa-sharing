use crate::relay::{Body, Envelope, Link, Role, new_code};
use anyhow::Result;
use std::{
    collections::HashMap,
    mem::replace,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::{
    sync::{mpsc::UnboundedSender, oneshot},
    task::{JoinHandle, spawn_blocking},
    time::{sleep, timeout},
};
use wa_media::Host;

const MAX_VIEWERS: usize = 5;
const MAX_REMEMBERED_GUESTS: usize = 500;
const MAX_NAME_LENGTH: usize = 24;
const DECISION_TIMEOUT: Duration = Duration::from_secs(75);
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(30);
const FAREWELL_TIME: Duration = Duration::from_secs(1);

pub struct JoinRequest {
    pub id: u64,
    pub name: String,
    pub decision: oneshot::Sender<bool>,
}

enum Guest {
    Waiting,
    Offered(String),
    Answered,
    Refused(String),
}

type Guests = Arc<Mutex<HashMap<u64, Guest>>>;

pub struct Room {
    pub code: String,
    link: Arc<Link>,
    guests: Guests,
    reception: JoinHandle<()>,
}

impl Room {
    pub fn open(host: Arc<Host>, requests: UnboundedSender<JoinRequest>) -> Result<Self> {
        Self::open_on(&super::public_relays(), host, requests)
    }

    pub(super) fn open_on(
        relays: &[String],
        host: Arc<Host>,
        requests: UnboundedSender<JoinRequest>,
    ) -> Result<Self> {
        let code = new_code();
        let link = Arc::new(Link::open(&code, Role::Host, relays)?);
        let guests = Guests::default();
        let reception = Reception {
            link: link.clone(),
            guests: guests.clone(),
            host,
            requests,
        };
        Ok(Self {
            code,
            link,
            guests,
            reception: tokio::spawn(reception.run()),
        })
    }

    pub fn is_ready(&self) -> bool {
        self.link.is_online()
    }

    pub async fn close(self) {
        self.reception.abort();
        let guests: Vec<u64> = self.guests.lock().unwrap().keys().copied().collect();
        if guests.is_empty() {
            return;
        }
        for guest in guests {
            self.link.send(guest, Body::Gone);
        }
        tokio::spawn(async move {
            sleep(FAREWELL_TIME).await;
            drop(self.link);
        });
    }
}

struct Reception {
    link: Arc<Link>,
    guests: Guests,
    host: Arc<Host>,
    requests: UnboundedSender<JoinRequest>,
}

impl Reception {
    async fn run(self) {
        while let Some(Envelope { peer, body, .. }) = self.link.recv().await {
            match body {
                Body::Join { name, hears_sound } => self.receive_guest(peer, &name, hears_sound),
                Body::Answer { sdp } => self.finish_connection(peer, &sdp).await,
                Body::Ping => self.confirm_presence(peer),
                Body::Leave => self.dismiss(peer).await,
                _ => {}
            }
        }
    }

    fn receive_guest(&self, peer: u64, name: &str, hears_sound: bool) {
        let reply = match self.guests.lock().unwrap().get(&peer) {
            Some(Guest::Waiting) => Some(Body::Waiting),
            Some(Guest::Offered(sdp)) => Some(Body::Offer { sdp: sdp.clone() }),
            Some(Guest::Refused(reason)) => Some(Body::Refused {
                reason: reason.clone(),
            }),
            Some(Guest::Answered) => return,
            None => None,
        };
        let reply = reply.unwrap_or_else(|| self.ask_for_entry(peer, name, hears_sound));
        self.link.send(peer, reply);
    }

    fn ask_for_entry(&self, peer: u64, name: &str, hears_sound: bool) -> Body {
        if self.is_full() {
            return Body::Refused {
                reason: "A sala está cheia.".into(),
            };
        }
        self.guests.lock().unwrap().insert(peer, Guest::Waiting);
        let (decision_tx, decision) = oneshot::channel();
        let _ = self.requests.send(JoinRequest {
            id: peer,
            name: clean_name(name),
            decision: decision_tx,
        });
        let admission = Admission {
            peer,
            hears_sound,
            link: self.link.clone(),
            guests: self.guests.clone(),
            host: Arc::downgrade(&self.host),
        };
        tokio::spawn(admission.run(decision));
        Body::Waiting
    }

    fn is_full(&self) -> bool {
        let guests = self.guests.lock().unwrap();
        let waiting = guests
            .values()
            .filter(|guest| matches!(guest, Guest::Waiting))
            .count();
        self.host.viewer_count() + waiting >= MAX_VIEWERS || guests.len() > MAX_REMEMBERED_GUESTS
    }

    async fn finish_connection(&self, peer: u64, sdp: &str) {
        let is_first_answer = self
            .guests
            .lock()
            .unwrap()
            .get_mut(&peer)
            .is_some_and(|guest| matches!(replace(guest, Guest::Answered), Guest::Offered(_)));
        if !is_first_answer {
            return;
        }
        if let Err(error) = self.host.answer(peer, sdp).await {
            eprintln!("resposta: {error:#}");
        }
    }

    fn confirm_presence(&self, peer: u64) {
        let reply = if self.host.has_viewer(peer) {
            Body::Alive
        } else {
            Body::Gone
        };
        self.link.send(peer, reply);
    }

    async fn dismiss(&self, peer: u64) {
        self.guests.lock().unwrap().remove(&peer);
        remove_viewer(self.host.clone(), peer).await;
    }
}

struct Admission {
    peer: u64,
    hears_sound: bool,
    link: Arc<Link>,
    guests: Guests,
    host: Weak<Host>,
}

impl Admission {
    async fn run(self, decision: oneshot::Receiver<bool>) {
        let accepted = matches!(timeout(DECISION_TIMEOUT, decision).await, Ok(Ok(true)));
        if !accepted {
            return self.refuse("Sua entrada não foi aceita.");
        }
        if !self.send_offer().await {
            return;
        }
        sleep(CONNECTION_TIMEOUT).await;
        self.free_place_if_not_connected().await;
    }

    async fn send_offer(&self) -> bool {
        let Some(host) = self.host.upgrade() else {
            return false;
        };
        match host.offer(self.peer, self.hears_sound).await {
            Ok(sdp) => {
                self.remember(Guest::Offered(sdp.clone()));
                self.link.send(self.peer, Body::Offer { sdp });
                true
            }
            Err(error) => {
                eprintln!("oferta: {error:#}");
                self.refuse("Quem transmite não conseguiu abrir a conexão. Tente de novo.");
                false
            }
        }
    }

    async fn free_place_if_not_connected(&self) {
        let Some(host) = self.host.upgrade() else {
            return;
        };
        if !host.is_connected(self.peer) {
            remove_viewer(host, self.peer).await;
        }
    }

    fn refuse(&self, reason: &str) {
        self.remember(Guest::Refused(reason.into()));
        let reason = reason.into();
        self.link.send(self.peer, Body::Refused { reason });
    }

    fn remember(&self, guest: Guest) {
        self.guests.lock().unwrap().insert(self.peer, guest);
    }
}

async fn remove_viewer(host: Arc<Host>, peer: u64) {
    let _ = spawn_blocking(move || host.remove(peer)).await;
}

fn clean_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_LENGTH)
        .collect();
    match name.trim() {
        "" => "Sem nome".into(),
        name => name.into(),
    }
}
