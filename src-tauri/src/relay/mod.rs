mod cipher;
mod code;
mod connection;
mod message;

pub use code::{new_code, parse_code};
pub use message::{Body, Envelope, GuestCard, HostCard};

use anyhow::Result;
use cipher::{EPHEMERAL_KIND, RoomCipher};
use connection::keep_connected;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::{
    sync::{Mutex as AsyncMutex, broadcast, mpsc},
    task::JoinSet,
};

pub const RELAYS: &[&str] = &[
    "wss://nos.lol",
    "wss://offchain.pub",
    "wss://relay.snort.social",
    "wss://nostr.mom",
    "wss://relay.nostr.net",
    "wss://relay.primal.net",
];
const OUTBOX_SIZE: usize = 64;
const MAX_REMEMBERED_MESSAGES: usize = 10_000;

#[derive(Clone, Copy, PartialEq)]
pub enum Role {
    Host,
    Viewer,
}

pub struct Link {
    channel: Arc<Channel>,
    outbox: broadcast::Sender<String>,
    inbox: AsyncMutex<mpsc::UnboundedReceiver<Envelope>>,
    _connections: JoinSet<()>,
}

struct Channel {
    rooms: RwLock<Vec<Arc<RoomCipher>>>,
    room_of_peer: Mutex<HashMap<u64, Arc<RoomCipher>>>,
    role: Role,
    seen: Mutex<HashSet<u64>>,
    inbox: mpsc::UnboundedSender<Envelope>,
    connected_relays: AtomicUsize,
}

impl Link {
    pub fn open(room_secrets: &[String], role: Role, relays: &[String]) -> Result<Self> {
        let (inbox_tx, inbox) = mpsc::unbounded_channel();
        let (outbox, _) = broadcast::channel(OUTBOX_SIZE);
        let channel = Arc::new(Channel {
            rooms: RwLock::new(ciphers(room_secrets)?),
            room_of_peer: Mutex::default(),
            role,
            seen: Mutex::default(),
            inbox: inbox_tx,
            connected_relays: AtomicUsize::new(0),
        });
        let mut connections = JoinSet::new();
        for url in relays {
            connections.spawn(keep_connected(
                url.clone(),
                channel.clone(),
                outbox.subscribe(),
            ));
        }
        Ok(Self {
            channel,
            outbox,
            inbox: AsyncMutex::new(inbox),
            _connections: connections,
        })
    }

    pub fn also_listen(&self, room_secrets: &[String]) -> Result<()> {
        let added = ciphers(room_secrets)?;
        self.channel.rooms.write().unwrap().extend(added);
        let _ = self.outbox.send(self.channel.subscription());
        Ok(())
    }

    pub fn is_online(&self) -> bool {
        self.channel.connected_relays.load(Ordering::Relaxed) > 0
    }

    pub fn topic(&self, peer: u64) -> String {
        self.channel.room(peer).topic.clone()
    }

    pub fn send(&self, peer: u64, body: Body) {
        let envelope = Envelope {
            to_host: self.channel.role == Role::Viewer,
            peer,
            message_id: rand::random(),
            body,
        };
        match self.channel.room(peer).seal(&envelope) {
            Ok(event) => {
                let _ = self.outbox.send(event);
            }
            Err(error) => eprintln!("mensagem: {error:#}"),
        }
    }

    pub async fn recv(&self) -> Option<Envelope> {
        self.inbox.lock().await.recv().await
    }
}

fn ciphers(room_secrets: &[String]) -> Result<Vec<Arc<RoomCipher>>> {
    room_secrets
        .iter()
        .map(|secret| RoomCipher::new(secret).map(Arc::new))
        .collect()
}

impl Channel {
    fn subscription(&self) -> String {
        let rooms = self.rooms.read().unwrap();
        let topics: Vec<&str> = rooms.iter().map(|room| room.topic.as_str()).collect();
        let filter = json!({ "kinds": [EPHEMERAL_KIND], "#t": topics });
        json!(["REQ", "sala", filter]).to_string()
    }

    fn room(&self, peer: u64) -> Arc<RoomCipher> {
        let room = self.room_of_peer.lock().unwrap().get(&peer).cloned();
        room.unwrap_or_else(|| self.rooms.read().unwrap()[0].clone())
    }

    fn receive(&self, event: &Value) {
        let topic = event["tags"][0][1].as_str().unwrap_or_default();
        let content = event["content"].as_str().unwrap_or_default();
        let rooms = self.rooms.read().unwrap();
        let Some(room) = rooms.iter().find(|room| room.topic == topic).cloned() else {
            return;
        };
        drop(rooms);
        let Some(envelope) = room.open(content) else {
            return;
        };
        let is_for_me = envelope.to_host == (self.role == Role::Host);
        if is_for_me && self.is_first_copy(envelope.message_id) {
            self.remember_room(envelope.peer, room);
            let _ = self.inbox.send(envelope);
        }
    }

    fn remember_room(&self, peer: u64, room: Arc<RoomCipher>) {
        let mut rooms = self.room_of_peer.lock().unwrap();
        if rooms.len() > MAX_REMEMBERED_MESSAGES {
            rooms.clear();
        }
        rooms.entry(peer).or_insert(room);
    }

    fn is_first_copy(&self, message_id: u64) -> bool {
        let mut seen = self.seen.lock().unwrap();
        if seen.len() > MAX_REMEMBERED_MESSAGES {
            seen.clear();
        }
        seen.insert(message_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::future::join_all;
    use std::time::{Duration, Instant};
    use tokio::time::{sleep, timeout};

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "usa a internet"]
    async fn public_relays() {
        join_all(RELAYS.iter().map(|url| measure(url))).await;
    }

    async fn measure(url: &str) {
        let code = [new_code()];
        let relays = [url.to_owned()];
        let host = Link::open(&code, Role::Host, &relays).unwrap();
        let viewer = Link::open(&code, Role::Viewer, &relays).unwrap();
        let started = Instant::now();
        let both_online = async {
            while !host.is_online() || !viewer.is_online() {
                sleep(Duration::from_millis(20)).await;
            }
        };
        let _ = timeout(Duration::from_secs(9), both_online).await;
        let opened = started.elapsed();
        sleep(Duration::from_millis(700)).await;

        let mut delivered = 0;
        let mut slowest = Duration::ZERO;
        for _ in 0..5 {
            let sent = Instant::now();
            let sdp = "x".repeat(6000);
            viewer.send(
                1,
                Body::Answer {
                    sdp,
                    signature: None,
                },
            );
            if timeout(Duration::from_secs(4), host.recv()).await.is_ok() {
                delivered += 1;
                slowest = slowest.max(sent.elapsed());
            }
        }
        println!("{url}: abriu em {opened:.0?}, {delivered}/5 entregues, pior {slowest:.0?}");
    }
}
