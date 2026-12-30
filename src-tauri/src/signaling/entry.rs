use crate::relay::{Body, Link, Role, parse_code};
use anyhow::{Result, bail};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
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

pub struct Accepted {
    link: Arc<Link>,
    peer: u64,
    offer: String,
}

pub async fn request_entry(code: &str, name: &str, on_waiting: impl Fn()) -> Result<Accepted> {
    request_entry_on(&super::public_relays(), code, name, on_waiting).await
}

pub(super) async fn request_entry_on(
    relays: &[String],
    code: &str,
    name: &str,
    on_waiting: impl Fn(),
) -> Result<Accepted> {
    let link = Arc::new(Link::open(&parse_code(code)?, Role::Viewer, relays)?);
    let peer = rand::random();
    let started = Instant::now();
    wait_online(&link).await?;

    let search_started = Instant::now();
    let mut is_waiting = false;
    while started.elapsed() < ENTRY_TIMEOUT {
        let request = Body::Join {
            name: name.into(),
            hears_sound: true,
        };
        link.send(peer, request);
        let round_started = Instant::now();
        loop {
            let remaining = REPEAT_INTERVAL.saturating_sub(round_started.elapsed());
            let Ok(Some(message)) = timeout(remaining, link.recv()).await else {
                break;
            };
            if message.peer != peer {
                continue;
            }
            match message.body {
                Body::Waiting if !is_waiting => {
                    is_waiting = true;
                    on_waiting();
                }
                Body::Offer { sdp: offer } => return Ok(Accepted { link, peer, offer }),
                Body::Refused { reason } => bail!(reason),
                Body::Gone => bail!("A transmissão terminou."),
                _ => {}
            }
        }
        if !is_waiting && search_started.elapsed() > SEARCH_TIMEOUT {
            bail!(ROOM_NOT_FOUND);
        }
    }
    bail!("Ninguém respondeu ao seu pedido. Tente de novo.")
}

async fn wait_online(link: &Link) -> Result<()> {
    let started = Instant::now();
    while !link.is_online() {
        if started.elapsed() > ONLINE_TIMEOUT {
            bail!(NO_RELAY);
        }
        sleep(Duration::from_millis(100)).await;
    }
    Ok(())
}

impl Accepted {
    pub async fn connect(self, player: &Player) -> Result<Arc<Session>> {
        let Self { link, peer, offer } = self;
        let sdp = player.answer(&offer).await?;
        tokio::spawn(repeat_answer(link.clone(), peer, sdp));
        Ok(Session::new(link, peer))
    }

    #[cfg(test)]
    pub(super) fn into_session(self) -> Arc<Session> {
        Session::new(self.link, self.peer)
    }
}

async fn repeat_answer(link: Arc<Link>, peer: u64, sdp: String) {
    for delay in [0, 2, 4] {
        sleep(Duration::from_secs(delay)).await;
        link.send(peer, Body::Answer { sdp: sdp.clone() });
    }
}

pub struct Session {
    link: Arc<Link>,
    peer: u64,
    ended: AtomicBool,
}

impl Session {
    fn new(link: Arc<Link>, peer: u64) -> Arc<Self> {
        Arc::new(Self {
            link,
            peer,
            ended: AtomicBool::new(false),
        })
    }

    pub async fn is_alive(&self) -> bool {
        if self.ended.load(Ordering::Relaxed) {
            return false;
        }
        self.link.send(self.peer, Body::Ping);
        timeout(PING_TIMEOUT, self.wait_presence())
            .await
            .unwrap_or(false)
    }

    async fn wait_presence(&self) -> bool {
        while let Some(message) = self.link.recv().await {
            if message.peer != self.peer {
                continue;
            }
            match message.body {
                Body::Alive => return true,
                Body::Gone => {
                    self.ended.store(true, Ordering::Relaxed);
                    return false;
                }
                _ => {}
            }
        }
        false
    }

    pub async fn leave(&self) {
        self.link.send(self.peer, Body::Leave);
        sleep(FAREWELL_TIME).await;
    }
}
