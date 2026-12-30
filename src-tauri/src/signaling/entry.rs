use super::{clean_name, proof::Meeting};
use crate::{
    contacts::Contacts,
    relay::{Body, HostCard, Link, Role, parse_code},
};
use anyhow::{Context, Result};
use std::{
    fmt,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::{sleep, timeout};
use wa_media::Player;

const NO_RELAY: &str =
    "Sem acesso ao serviço que conecta as salas. Confira sua internet e o relógio do PC.";
const ROOM_NOT_FOUND: &str =
    "Sala não encontrada. Confira o código e se a transmissão está aberta.";
const ONLINE_TIMEOUT: Duration = Duration::from_secs(12);
const SEARCH_TIMEOUT: Duration = Duration::from_millis(5900);
const ENTRY_TIMEOUT: Duration = Duration::from_secs(90);
const REPEAT_INTERVAL: Duration = Duration::from_secs(2);
const PING_TIMEOUT: Duration = Duration::from_secs(4);
const FAREWELL_TIME: Duration = Duration::from_secs(1);

#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Destination {
    Code(String),
    Friend(String),
}

#[derive(Clone)]
pub struct Visitor {
    pub name: String,
    pub contacts: Arc<Contacts>,
}

#[derive(Debug)]
pub enum NoEntry {
    RoomNotFound,
    Unreachable(String),
    Denied(String),
}

impl fmt::Display for NoEntry {
    fn fmt(&self, output: &mut fmt::Formatter) -> fmt::Result {
        output.write_str(match self {
            Self::RoomNotFound => ROOM_NOT_FOUND,
            Self::Unreachable(reason) | Self::Denied(reason) => reason,
        })
    }
}

impl std::error::Error for NoEntry {}

impl From<anyhow::Error> for NoEntry {
    fn from(error: anyhow::Error) -> Self {
        Self::Denied(error.to_string())
    }
}

pub struct Accepted {
    link: Arc<Link>,
    peer: u64,
    offer: String,
    host: Option<HostCard>,
    visitor: Visitor,
}

pub async fn request_entry(
    destination: &Destination,
    visitor: Visitor,
    on_waiting: impl Fn(),
) -> Result<Accepted, NoEntry> {
    request_entry_on(&super::public_relays(), destination, visitor, on_waiting).await
}

pub(super) async fn request_entry_on(
    relays: &[String],
    destination: &Destination,
    visitor: Visitor,
    on_waiting: impl Fn(),
) -> Result<Accepted, NoEntry> {
    let (room, expected_host) = match destination {
        Destination::Code(code) => (parse_code(code)?, None),
        Destination::Friend(id) => {
            let room = visitor.contacts.room_of(id).context("Amigo inválido.")?;
            (room, Some(id.as_str()))
        }
    };
    let link = Arc::new(Link::open(&[room], Role::Viewer, relays)?);
    knock(link, visitor, expected_host, None, on_waiting).await
}

async fn knock(
    link: Arc<Link>,
    visitor: Visitor,
    expected_host: Option<&str>,
    previous_peer: Option<u64>,
    on_waiting: impl Fn(),
) -> Result<Accepted, NoEntry> {
    let peer = rand::random();
    let meeting = Meeting {
        topic: link.topic(peer),
        peer,
    };
    let guest = meeting.guest_card(&visitor.contacts.identity)?;
    let started = Instant::now();
    wait_online(&link).await?;

    let search_started = Instant::now();
    let mut is_waiting = false;
    while started.elapsed() < ENTRY_TIMEOUT {
        let request = Body::Join {
            name: visitor.name.clone(),
            hears_sound: true,
            guest: Some(guest.clone()),
        };
        link.send(peer, request);
        let round_started = Instant::now();
        loop {
            let remaining = REPEAT_INTERVAL.saturating_sub(round_started.elapsed());
            let Ok(Some(message)) = timeout(remaining, link.recv()).await else {
                break;
            };
            let is_room_closing =
                previous_peer == Some(message.peer) && matches!(message.body, Body::Gone);
            if message.peer != peer && !is_room_closing {
                continue;
            }
            match message.body {
                Body::Waiting if !is_waiting => {
                    is_waiting = true;
                    on_waiting();
                }
                Body::Offer { sdp: offer, host } => {
                    let host = meeting.proven_host(host, &offer);
                    let host_id = host.as_ref().map(|host| host.id.as_str());
                    let is_someone_else = expected_host.is_some() && expected_host != host_id;
                    if is_someone_else {
                        continue;
                    }
                    return Ok(Accepted {
                        link,
                        peer,
                        offer,
                        host,
                        visitor,
                    });
                }
                Body::Refused { reason } => return Err(NoEntry::Denied(reason)),
                Body::Gone => return Err(NoEntry::Denied("A transmissão terminou.".into())),
                _ => {}
            }
        }
        if !is_waiting && search_started.elapsed() > SEARCH_TIMEOUT {
            return Err(NoEntry::RoomNotFound);
        }
    }
    let reason = "Ninguém respondeu ao seu pedido. Tente de novo.";
    Err(NoEntry::Unreachable(reason.into()))
}

async fn wait_online(link: &Link) -> Result<(), NoEntry> {
    let started = Instant::now();
    while !link.is_online() {
        if started.elapsed() > ONLINE_TIMEOUT {
            return Err(NoEntry::Unreachable(NO_RELAY.into()));
        }
        sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

impl Accepted {
    pub async fn connect(self, player: &Player) -> Result<Arc<Session>> {
        let sdp = player.answer(&self.offer).await?;
        let meeting = Meeting {
            topic: self.link.topic(self.peer),
            peer: self.peer,
        };
        let identity = &self.visitor.contacts.identity;
        let signature = meeting.sign_answer(identity, &self.offer, &sdp)?;
        let answer = Body::Answer {
            sdp,
            signature: Some(signature),
        };
        tokio::spawn(repeat_answer(self.link.clone(), self.peer, answer));
        Ok(self.into_session())
    }

    pub(super) fn into_session(self) -> Arc<Session> {
        Arc::new(Session {
            link: self.link,
            peer: self.peer,
            host: self.host,
            visitor: self.visitor,
        })
    }
}

async fn repeat_answer(link: Arc<Link>, peer: u64, answer: Body) {
    for delay in [0, 2, 4] {
        sleep(Duration::from_secs(delay)).await;
        link.send(peer, answer.clone());
    }
}

#[derive(Debug, PartialEq)]
pub enum Presence {
    Alive,
    Lost,
    Ended,
    Unknown,
}

pub struct Session {
    link: Arc<Link>,
    peer: u64,
    host: Option<HostCard>,
    visitor: Visitor,
}

impl Session {
    pub fn remember_host(&self) {
        if let Some(host) = &self.host {
            let contacts = &self.visitor.contacts;
            contacts.remember_host(&host.id, &clean_name(&host.name), host.keeps_guest);
        }
    }

    pub fn can_return(&self) -> bool {
        self.host.is_some()
    }

    pub async fn return_to_room(&self) -> Result<Accepted, NoEntry> {
        let host = self.host.as_ref().map(|host| host.id.as_str());
        knock(
            self.link.clone(),
            self.visitor.clone(),
            host,
            Some(self.peer),
            || {},
        )
        .await
    }

    pub async fn presence(&self) -> Presence {
        self.link.send(self.peer, Body::Ping);
        timeout(PING_TIMEOUT, self.wait_presence())
            .await
            .unwrap_or(Presence::Unknown)
    }

    async fn wait_presence(&self) -> Presence {
        while let Some(message) = self.link.recv().await {
            if message.peer != self.peer {
                continue;
            }
            match message.body {
                Body::Alive => return Presence::Alive,
                Body::Lost => return Presence::Lost,
                Body::Gone => return Presence::Ended,
                _ => {}
            }
        }
        Presence::Unknown
    }

    pub async fn leave(&self) {
        self.link.send(self.peer, Body::Leave);
        sleep(FAREWELL_TIME).await;
    }
}
