//! Canal de mensagens entre quem conhece o código da sala, por relays públicos do Nostr.
//! Os relays só veem mensagens cifradas e um assunto que não revela o código. Nenhum vídeo passa por aqui.
use anyhow::{Context, Result, bail};
use base64::{Engine, prelude::BASE64_STANDARD};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce, aead::Aead};
use futures_util::{SinkExt, StreamExt};
use k256::schnorr::SigningKey;
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering}}, time::{Duration, SystemTime, UNIX_EPOCH}};
use tokio::{sync::{Mutex as AsyncMutex, broadcast, mpsc}, task::JoinSet, time::timeout};
use tokio_tungstenite::{connect_async, tungstenite::Message};

/// Os dois lados precisam ter ao menos um em comum: mude a lista só somando relays novos.
pub const RELAYS: &[&str] = &[
    "wss://nos.lol", "wss://offchain.pub", "wss://relay.snort.social",
    "wss://nostr.mom", "wss://relay.nostr.net", "wss://relay.primal.net",
];
/// Tipo efêmero: os relays repassam e não guardam.
const KIND: u32 = 25_519;
/// Sem 0/O e 1/I, para o código poder ser ditado.
const LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 16;

pub fn new_code() -> String {
    let code: Vec<u8> = (0..CODE_LEN).map(|_| LETTERS[rand::rng().random_range(0..LETTERS.len())]).collect();
    code.chunks(4).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join("-")
}
pub fn parse_code(text: &str) -> Result<String> {
    let code: String = text.chars().filter(|c| !c.is_whitespace() && *c != '-').map(|c| c.to_ascii_uppercase()).collect();
    if code.len() != CODE_LEN || !code.bytes().all(|b| LETTERS.contains(&b)) { bail!("Código inválido. Copie o código inteiro."); }
    Ok(code)
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub enum Body {
    // de quem assiste
    Join { name: String }, Answer { sdp: String }, Ping, Leave,
    // de quem transmite
    Waiting, Refused { reason: String }, Offer { sdp: String }, Alive, Gone,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Envelope { to_host: bool, pub peer: u64, n: u64, pub body: Body }

struct Keys { topic: String, cipher: ChaCha20Poly1305, signer: SigningKey }
impl Keys {
    fn new(code: &str) -> Result<Self> {
        let derive = |label: &str| Sha256::new().chain_update(b"wa-sharing/1/").chain_update(label).chain_update(b"/").chain_update(code).finalize();
        let topic = derive("topic").iter().map(|b| format!("{b:02x}")).collect();
        // Identidade descartável, nova a cada sala.
        Ok(Self { topic, cipher: ChaCha20Poly1305::new(&derive("key")), signer: SigningKey::from_bytes(&rand::random::<[u8; 32]>())? })
    }
    fn seal(&self, envelope: &Envelope) -> Result<String> {
        let nonce: [u8; 12] = rand::random();
        let mut data = nonce.to_vec();
        data.extend(self.cipher.encrypt(Nonce::from_slice(&nonce), serde_json::to_vec(envelope)?.as_slice()).ok().context("cifra")?);
        self.event(&BASE64_STANDARD.encode(data))
    }
    fn event(&self, content: &str) -> Result<String> {
        let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let pubkey = hex(&self.signer.verifying_key().to_bytes());
        let created = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let tags = json!([["t", self.topic]]);
        let id = Sha256::digest(serde_json::to_string(&json!([0, pubkey, created, KIND, tags, content]))?);
        let sig = self.signer.sign_raw(&id, &rand::random())?;
        Ok(json!(["EVENT", { "id": hex(&id), "pubkey": pubkey, "created_at": created, "kind": KIND, "tags": tags, "content": content, "sig": hex(&sig.to_bytes()) }]).to_string())
    }
    fn open(&self, content: &str) -> Option<Envelope> {
        let data = BASE64_STANDARD.decode(content).ok()?;
        let (nonce, sealed) = data.split_at_checked(12)?;
        serde_json::from_slice(&self.cipher.decrypt(Nonce::from_slice(nonce), sealed).ok()?).ok()
    }
}

struct Shared { keys: Keys, host: bool, seen: Mutex<HashSet<u64>>, inbox: mpsc::UnboundedSender<Envelope>, online: AtomicUsize }

pub struct Link { shared: Arc<Shared>, out: broadcast::Sender<String>, inbox: AsyncMutex<mpsc::UnboundedReceiver<Envelope>>, _tasks: JoinSet<()> }

impl Link {
    pub fn open(code: &str, host: bool, relays: &[String]) -> Result<Self> {
        let (inbox_tx, inbox) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared { keys: Keys::new(&parse_code(code)?)?, host, seen: Mutex::default(), inbox: inbox_tx, online: AtomicUsize::new(0) });
        let (out, _) = broadcast::channel(64);
        let mut tasks = JoinSet::new();
        for url in relays {
            // Inscrito antes de conectar: o que for enviado enquanto isso sai assim que o relay abrir.
            tasks.spawn(keep_relay(url.clone(), shared.clone(), out.subscribe()));
        }
        Ok(Self { shared, out, inbox: AsyncMutex::new(inbox), _tasks: tasks })
    }
    /// Quantos relays estão conectados agora.
    pub fn online(&self) -> usize { self.shared.online.load(Ordering::Relaxed) }
    pub fn send(&self, peer: u64, body: Body) {
        match self.shared.keys.seal(&Envelope { to_host: !self.shared.host, peer, n: rand::random(), body }) {
            Ok(event) => { let _ = self.out.send(event); }
            Err(e) => eprintln!("mensagem: {e:#}"),
        }
    }
    pub async fn recv(&self) -> Option<Envelope> { self.inbox.lock().await.recv().await }
}

async fn keep_relay(url: String, shared: Arc<Shared>, mut out: broadcast::Receiver<String>) {
    let mut wait = 2;
    loop {
        if let Ok(Ok((socket, _))) = timeout(Duration::from_secs(8), connect_async(&url)).await {
            shared.online.fetch_add(1, Ordering::Relaxed);
            let guard = Online(&shared);
            if let Err(e) = talk(socket, &shared, &mut out, &url).await { eprintln!("{url}: {e:#}"); }
            drop(guard);
        }
        tokio::time::sleep(Duration::from_secs(wait)).await;
        wait = (wait * 2).min(60);
    }
}
struct Online<'a>(&'a Shared);
impl Drop for Online<'_> { fn drop(&mut self) { self.0.online.fetch_sub(1, Ordering::Relaxed); } }

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;
async fn talk(socket: Socket, shared: &Shared, out: &mut broadcast::Receiver<String>, url: &str) -> Result<()> {
    let (mut write, mut read) = socket.split();
    write.send(Message::text(json!(["REQ", "sala", { "kinds": [KIND], "#t": [shared.keys.topic] }]).to_string())).await?;
    let mut beat = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            event = out.recv() => match event {
                Ok(event) => write.send(Message::text(event)).await?,
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return Ok(()),
            },
            _ = beat.tick() => write.send(Message::Ping(Default::default())).await?,
            // Sem nem um pong em 90 s, a conexão morreu.
            message = timeout(Duration::from_secs(90), read.next()) => {
                let Message::Text(text) = message.context("sem resposta")?.context("fechou")?? else { continue };
                let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
                match value[0].as_str() {
                    Some("EVENT") => receive(shared, value[2]["content"].as_str().unwrap_or_default()),
                    Some("OK") if value[2] == false => bail!("mensagem recusada: {}", value[3]),
                    Some("CLOSED") => bail!("sala recusada: {}", value[2]),
                    Some("NOTICE") => eprintln!("{url}: {}", value[1]),
                    _ => {}
                }
            }
        }
    }
}
/// A mesma mensagem chega por vários relays; só a primeira conta.
fn receive(shared: &Shared, content: &str) {
    let Some(envelope) = shared.keys.open(content).filter(|e| e.to_host == shared.host) else { return };
    let mut seen = shared.seen.lock().unwrap();
    if seen.len() > 10_000 { seen.clear(); }
    if seen.insert(envelope.n) { let _ = shared.inbox.send(envelope); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn code_round_trip() {
        let code = new_code();
        assert_eq!(code.len(), 19);
        assert_eq!(parse_code(&format!(" {} ", code.to_lowercase())).unwrap(), code.replace('-', ""));
        for bad in ["", "ABCD", "ABCD-ABCD-ABCD-ABC0", "ABCD-ABCD-ABCD-ABCÉ"] { assert!(parse_code(bad).is_err(), "{bad}"); }
    }
    #[test]
    fn only_the_code_opens_a_message() {
        let (a, b, c) = (Keys::new("A").unwrap(), Keys::new("A").unwrap(), Keys::new("B").unwrap());
        let event: Value = serde_json::from_str(&a.seal(&Envelope { to_host: true, peer: 7, n: 1, body: Body::Ping }).unwrap()).unwrap();
        let content = event[1]["content"].as_str().unwrap();
        assert_eq!(b.open(content).unwrap().peer, 7);
        assert!(c.open(content).is_none() && a.topic == b.topic && a.topic != c.topic);
    }
    /// Usa a internet: mede cada relay com uma mensagem do tamanho de uma oferta.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn public_relays() {
        futures_util::future::join_all(RELAYS.iter().map(|url| async move {
            let (code, relays) = (new_code(), [url.to_string()]);
            let (host, viewer) = (Link::open(&code, true, &relays).unwrap(), Link::open(&code, false, &relays).unwrap());
            let start = std::time::Instant::now();
            while (host.online() == 0 || viewer.online() == 0) && start.elapsed().as_secs() < 9 { tokio::time::sleep(Duration::from_millis(20)).await; }
            let opened = start.elapsed();
            tokio::time::sleep(Duration::from_millis(700)).await;
            let mut got = 0; let mut slowest = Duration::ZERO;
            for _ in 0..5 {
                let sent = std::time::Instant::now();
                viewer.send(1, Body::Answer { sdp: "x".repeat(6000) });
                if timeout(Duration::from_secs(4), host.recv()).await.is_ok() { got += 1; slowest = slowest.max(sent.elapsed()); }
            }
            println!("{url}: abriu em {opened:.0?}, {got}/5 entregues, pior {slowest:.0?}");
        })).await;
    }
}
