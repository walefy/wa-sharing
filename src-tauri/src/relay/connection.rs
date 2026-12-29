use super::{Channel, cipher::EPHEMERAL_KIND};
use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::broadcast::{Receiver, error::RecvError},
    time::{interval, sleep, timeout},
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const PING_INTERVAL: Duration = Duration::from_secs(30);
const SILENCE_LIMIT: Duration = Duration::from_secs(90);
const FIRST_RETRY: Duration = Duration::from_secs(2);
const SLOWEST_RETRY: Duration = Duration::from_secs(60);

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub async fn keep_connected(url: String, channel: Arc<Channel>, mut outbox: Receiver<String>) {
    let mut retry = FIRST_RETRY;
    loop {
        if let Ok(Ok((socket, _))) = timeout(CONNECT_TIMEOUT, connect_async(&url)).await {
            let _online = Online::new(&channel);
            if let Err(error) = exchange(socket, &channel, &mut outbox, &url).await {
                eprintln!("{url}: {error:#}");
            }
        }
        sleep(retry).await;
        retry = (retry * 2).min(SLOWEST_RETRY);
    }
}

struct Online<'a>(&'a Channel);

impl<'a> Online<'a> {
    fn new(channel: &'a Channel) -> Self {
        channel.connected_relays.fetch_add(1, Ordering::Relaxed);
        Self(channel)
    }
}

impl Drop for Online<'_> {
    fn drop(&mut self) {
        self.0.connected_relays.fetch_sub(1, Ordering::Relaxed);
    }
}

async fn exchange(
    socket: Socket,
    channel: &Channel,
    outbox: &mut Receiver<String>,
    url: &str,
) -> Result<()> {
    let (mut write, mut read) = socket.split();
    let filter = json!({ "kinds": [EPHEMERAL_KIND], "#t": [channel.cipher.topic] });
    let subscribe = json!(["REQ", "sala", filter]);
    write.send(Message::text(subscribe.to_string())).await?;

    let mut ping = interval(PING_INTERVAL);
    loop {
        tokio::select! {
            event = outbox.recv() => match event {
                Ok(event) => write.send(Message::text(event)).await?,
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return Ok(()),
            },
            _ = ping.tick() => write.send(Message::Ping(Default::default())).await?,
            message = timeout(SILENCE_LIMIT, read.next()) => {
                let message = message.context("sem resposta")?.context("fechou")??;
                if let Message::Text(text) = message {
                    handle(channel, &text, url)?;
                }
            }
        }
    }
}

fn handle(channel: &Channel, text: &str, url: &str) -> Result<()> {
    let Ok(message) = serde_json::from_str::<Value>(text) else {
        return Ok(());
    };
    match message[0].as_str() {
        Some("EVENT") => channel.receive(message[2]["content"].as_str().unwrap_or_default()),
        Some("OK") if message[2] == false => bail!("mensagem recusada: {}", message[3]),
        Some("CLOSED") => bail!("sala recusada: {}", message[2]),
        Some("NOTICE") => eprintln!("{url}: {}", message[1]),
        _ => {}
    }
    Ok(())
}
