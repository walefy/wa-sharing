//! Entrada na sala: pedido, aceite e troca dos dados de conexão. O transporte está em `relay.rs`.
use crate::relay::{Body, Link, RELAYS, new_code, parse_code};
use anyhow::{Result, bail};
use std::{collections::HashMap, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};
use tokio::{sync::{mpsc, oneshot}, task::JoinHandle, time::{sleep, timeout}};
use wa_media::{Host, Player};

pub const MAX_VIEWERS: usize = 5;
const NO_RELAY: &str = "Sem acesso ao serviço que conecta as salas. Confira sua internet e o relógio do PC.";

pub struct JoinRequest { pub id: u64, pub name: String, pub decision: oneshot::Sender<bool> }

fn relays() -> Vec<String> { RELAYS.iter().map(|r| r.to_string()).collect() }
fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(24).collect();
    if name.trim().is_empty() { "Sem nome".into() } else { name.trim().into() }
}

/// Situação de cada pedido. Quem assiste repete as mensagens até ter resposta; aqui cada uma só vale uma vez.
enum Guest { Waiting, Offered(String), Answered, Refused(String) }
type Guests = Arc<Mutex<HashMap<u64, Guest>>>;

pub struct Room { pub code: String, link: Arc<Link>, guests: Guests, task: JoinHandle<()> }

impl Room {
    pub fn open(host: Arc<Host>, requests: mpsc::UnboundedSender<JoinRequest>) -> Result<Self> { Self::open_on(&relays(), host, requests) }
    fn open_on(relays: &[String], host: Arc<Host>, requests: mpsc::UnboundedSender<JoinRequest>) -> Result<Self> {
        let code = new_code();
        let link = Arc::new(Link::open(&code, true, relays)?);
        let guests = Guests::default();
        let task = tokio::spawn(serve(link.clone(), guests.clone(), host, requests));
        Ok(Self { code, link, guests, task })
    }
    pub fn ready(&self) -> bool { self.link.online() > 0 }
    /// Avisa quem está assistindo e fecha a sala.
    pub async fn close(self) {
        self.task.abort();
        let peers: Vec<u64> = self.guests.lock().unwrap().keys().copied().collect();
        for peer in &peers { self.link.send(*peer, Body::Gone); }
        // Tempo para o aviso sair antes de os relays serem desligados.
        if !peers.is_empty() { tokio::spawn(async move { sleep(Duration::from_secs(1)).await; drop(self.link); }); }
    }
}

async fn serve(link: Arc<Link>, guests: Guests, host: Arc<Host>, requests: mpsc::UnboundedSender<JoinRequest>) {
    while let Some(message) = link.recv().await {
        let peer = message.peer;
        match message.body {
            Body::Join { name } => {
                let reply = {
                    let mut map = guests.lock().unwrap();
                    match map.get(&peer) {
                        Some(Guest::Waiting) => Body::Waiting,
                        Some(Guest::Offered(sdp)) => Body::Offer { sdp: sdp.clone() },
                        Some(Guest::Refused(reason)) => Body::Refused { reason: reason.clone() },
                        Some(Guest::Answered) => continue,
                        None => {
                            let waiting = map.values().filter(|g| matches!(g, Guest::Waiting)).count();
                            if host.viewers() + waiting >= MAX_VIEWERS || map.len() > 500 { Body::Refused { reason: "A sala está cheia.".into() } }
                            else {
                                let (decision, answer) = oneshot::channel();
                                map.insert(peer, Guest::Waiting);
                                let _ = requests.send(JoinRequest { id: peer, name: clean_name(&name), decision });
                                tokio::spawn(admit(peer, answer, link.clone(), guests.clone(), Arc::downgrade(&host)));
                                Body::Waiting
                            }
                        }
                    }
                };
                link.send(peer, reply);
            }
            Body::Answer { sdp } => {
                let first = guests.lock().unwrap().get_mut(&peer).is_some_and(|g| matches!(std::mem::replace(g, Guest::Answered), Guest::Offered(_)));
                if first && let Err(e) = host.answer(peer, &sdp).await { eprintln!("resposta: {e:#}"); }
            }
            Body::Ping => link.send(peer, if host.has(peer) { Body::Alive } else { Body::Gone }),
            Body::Leave => {
                guests.lock().unwrap().remove(&peer);
                let host = host.clone();
                let _ = tokio::task::spawn_blocking(move || host.remove(peer)).await;
            }
            _ => {}
        }
    }
}

async fn admit(peer: u64, answer: oneshot::Receiver<bool>, link: Arc<Link>, guests: Guests, host: std::sync::Weak<Host>) {
    let accepted = matches!(timeout(Duration::from_secs(75), answer).await, Ok(Ok(true)));
    let refuse = |reason: &str| { guests.lock().unwrap().insert(peer, Guest::Refused(reason.into())); link.send(peer, Body::Refused { reason: reason.into() }); };
    if !accepted { return refuse("Sua entrada não foi aceita."); }
    let Some(strong) = host.upgrade() else { return };
    match strong.offer(peer).await {
        Ok(sdp) => {
            guests.lock().unwrap().insert(peer, Guest::Offered(sdp.clone()));
            link.send(peer, Body::Offer { sdp });
        }
        Err(e) => { eprintln!("oferta: {e:#}"); return refuse("Quem transmite não conseguiu abrir a conexão. Tente de novo."); }
    }
    drop(strong);
    sleep(Duration::from_secs(30)).await;
    // Desistiu no meio do caminho: não ocupar uma vaga.
    if let Some(host) = host.upgrade() && !host.connected(peer) { let _ = tokio::task::spawn_blocking(move || host.remove(peer)).await; }
}

/// Uma entrada já aceita por quem transmite.
pub struct Accepted { link: Arc<Link>, peer: u64, sdp: String }

/// `on_waiting` é chamado quando a sala existe e o pedido apareceu para quem transmite.
pub async fn request_entry(code: &str, name: &str, on_waiting: impl Fn()) -> Result<Accepted> { request_on(&relays(), code, name, on_waiting).await }
async fn request_on(relays: &[String], code: &str, name: &str, on_waiting: impl Fn()) -> Result<Accepted> {
    let link = Arc::new(Link::open(&parse_code(code)?, false, relays)?);
    let peer = rand::random();
    let start = Instant::now();
    let mut waiting = false;
    let mut searching = None;
    while start.elapsed() < Duration::from_secs(90) {
        if link.online() == 0 && !waiting {
            if start.elapsed() > Duration::from_secs(12) { bail!(NO_RELAY); }
            sleep(Duration::from_millis(100)).await;
            continue;
        }
        // Repetir cobre relays que conectaram depois; quem transmite ignora os repetidos.
        link.send(peer, Body::Join { name: name.into() });
        let searching = *searching.get_or_insert_with(Instant::now);
        let round = Instant::now();
        while let Ok(Some(message)) = timeout(Duration::from_secs(2).saturating_sub(round.elapsed()), link.recv()).await {
            if message.peer != peer { continue; }
            match message.body {
                Body::Waiting => if !std::mem::replace(&mut waiting, true) { on_waiting() },
                Body::Offer { sdp } => return Ok(Accepted { link, peer, sdp }),
                Body::Refused { reason } => bail!(reason),
                Body::Gone => bail!("A transmissão terminou."),
                _ => {}
            }
        }
        if !waiting && searching.elapsed() > Duration::from_millis(5900) { bail!("Sala não encontrada. Confira o código e se a transmissão está aberta."); }
    }
    bail!("Ninguém respondeu ao seu pedido. Tente de novo.")
}

impl Accepted {
    pub async fn connect(self, player: &Player) -> Result<Session> {
        let sdp = player.answer(&self.sdp).await?;
        let (link, peer) = (self.link.clone(), self.peer);
        tokio::spawn(async move {
            for wait in [0, 2, 4] { sleep(Duration::from_secs(wait)).await; link.send(peer, Body::Answer { sdp: sdp.clone() }); }
        });
        Ok(Session { link: self.link, peer: self.peer, gone: AtomicBool::new(false) })
    }
}

pub struct Session { link: Arc<Link>, peer: u64, gone: AtomicBool }
impl Session {
    /// A transmissão ainda existe? Usado quando a imagem para de chegar.
    pub async fn alive(&self) -> bool {
        if self.gone.load(Ordering::Relaxed) { return false; }
        self.link.send(self.peer, Body::Ping);
        let reply = async {
            while let Some(m) = self.link.recv().await {
                if m.peer != self.peer { continue; }
                match m.body { Body::Alive => return true, Body::Gone => { self.gone.store(true, Ordering::Relaxed); return false; } _ => {} }
            }
            false
        };
        timeout(Duration::from_secs(4), reply).await.unwrap_or(false)
    }
    /// Avisa que saiu. Sem isto, quem transmite só percebe segundos depois.
    pub async fn leave(&self) {
        self.link.send(self.peer, Body::Leave);
        sleep(Duration::from_secs(1)).await;
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use axum::{Router, extract::{State, ws::{Message, WebSocketUpgrade}}, response::Response, routing::get};
    use gst::prelude::*;
    use serde_json::{Value, json};
    use tokio::sync::broadcast;
    use wa_media::{MediaEvent, PeerState, Quality};

    /// Relay mínimo: repassa cada evento a todas as conexões.
    async fn local_relay() -> String {
        async fn accept(State(bus): State<broadcast::Sender<Value>>, ws: WebSocketUpgrade) -> Response {
            ws.on_upgrade(async move |mut socket| {
                let mut events = bus.subscribe();
                loop { tokio::select! {
                    event = events.recv() => { let _ = socket.send(Message::text(json!(["EVENT", "sala", event.unwrap()]).to_string())).await; }
                    message = socket.recv() => match message {
                        Some(Ok(Message::Text(t))) => { let v: Value = serde_json::from_str(&t).unwrap(); if v[0] == "EVENT" { let _ = bus.send(v[1].clone()); } }
                        Some(Ok(_)) => {} _ => return,
                    }
                } }
            })
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, Router::new().route("/", get(accept)).with_state(broadcast::channel(64).0)).await });
        url
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn room_requires_approval_then_connects() {
        // Um relay fora do ar e dois vivos: nada se perde nem se repete.
        exercise_room(&["ws://127.0.0.1:9".into(), local_relay().await, local_relay().await]).await;
    }
    /// Usa a internet: cargo test internet_room -- --ignored
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn internet_room() { exercise_room(&relays()).await; }

    async fn exercise_room(relays: &[String]) {
        gst::init().unwrap();
        let (tx, _events) = mpsc::unbounded_channel();
        let host = Arc::new(Host::start("videotestsrc is-live=true ! video/x-raw,format=NV12,width=1920,height=1080,framerate=60/1", Quality::MAX, tx).unwrap());
        let (req_tx, mut requests) = mpsc::unbounded_channel();
        let began = Instant::now();
        let room = Room::open_on(relays, host.clone(), req_tx).unwrap();
        while !room.ready() { sleep(Duration::from_millis(20)).await; }
        println!("sala pronta em {:.0?}", began.elapsed());
        let decide = tokio::spawn(async move {
            for ok in [false, true] { let r: JoinRequest = requests.recv().await.unwrap(); assert_eq!(r.name, "Bia"); let _ = r.decision.send(ok); }
            requests
        });
        assert_eq!(request_on(relays, &room.code, "Bia", || {}).await.err().unwrap().to_string(), "Sua entrada não foi aceita.");
        let began = Instant::now();
        let accepted = request_on(relays, &room.code, " Bia\n", || {}).await.unwrap();
        let sink = gst::ElementFactory::make("fakesink").build().unwrap();
        let (frame_tx, mut frames) = mpsc::unbounded_channel();
        sink.static_pad("sink").unwrap().add_probe(gst::PadProbeType::BUFFER, move |_, _| { let _ = frame_tx.send(()); gst::PadProbeReturn::Ok });
        let (tx, mut events) = mpsc::unbounded_channel();
        let player = Player::new(sink, tx).unwrap();
        let session = accepted.connect(&player).await.unwrap();
        timeout(Duration::from_secs(15), async {
            while !matches!(events.recv().await, Some(MediaEvent::Peer { state: PeerState::Connected, .. })) {}
            println!("pedido até conectar: {:.0?}", began.elapsed());
            for _ in 0..60 { frames.recv().await.unwrap(); }
        }).await.expect("vídeo não chegou");
        assert!(session.alive().await);
        session.leave().await;
        assert!(!session.alive().await && host.viewers() == 0);
        assert!(decide.await.unwrap().try_recv().is_err(), "pedido repetido");
        room.close().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn missing_room_fails_fast() {
        let start = Instant::now();
        let error = request_on(&[local_relay().await], &new_code(), "Bia", || panic!("ninguém respondeu")).await.err().unwrap();
        assert!(error.to_string().starts_with("Sala não encontrada") && start.elapsed() < Duration::from_secs(8));
    }
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn internet_missing_room() {
        let start = Instant::now();
        println!("{} em {:.1?}", request_entry(&new_code(), "Bia", || {}).await.err().unwrap(), start.elapsed());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn closing_the_room_warns_the_viewer() {
        let relays = [local_relay().await];
        gst::init().unwrap();
        let (tx, _events) = mpsc::unbounded_channel();
        let host = Arc::new(Host::start("videotestsrc is-live=true ! video/x-raw,format=NV12,width=640,height=360,framerate=30/1", Quality::MAX, tx).unwrap());
        let (req_tx, mut requests) = mpsc::unbounded_channel();
        let room = Room::open_on(&relays, host, req_tx).unwrap();
        tokio::spawn(async move { while let Some(r) = requests.recv().await { let _ = r.decision.send(true); } });
        let accepted = request_on(&relays, &room.code, "Bia", || {}).await.unwrap();
        let session = Session { link: accepted.link, peer: accepted.peer, gone: AtomicBool::new(false) };
        assert!(session.alive().await);
        room.close().await;
        let asked = Instant::now();
        assert!(!session.alive().await && asked.elapsed() < Duration::from_secs(2));
    }
}
