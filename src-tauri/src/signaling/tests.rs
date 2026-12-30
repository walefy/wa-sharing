use super::{
    JoinRequest, Room,
    entry::{request_entry, request_entry_on},
    public_relays,
};
use crate::relay::new_code;
use axum::{
    Router,
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    routing::get,
};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    net::TcpListener,
    sync::{
        broadcast,
        mpsc::{UnboundedReceiver, unbounded_channel},
    },
    time::{sleep, timeout},
};
use wa_media::{Host, MediaEvent, PeerState, Player, Quality};

type Bus = broadcast::Sender<Value>;

async fn local_relay() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let (bus, _) = broadcast::channel::<Value>(64);
    let accept = async |State(bus): State<Bus>, upgrade: WebSocketUpgrade| {
        upgrade.on_upgrade(|socket| repeat_events(socket, bus))
    };
    let router = Router::new().route("/", get(accept)).with_state(bus);
    tokio::spawn(async move { axum::serve(listener, router).await });
    url
}

async fn repeat_events(mut socket: WebSocket, bus: Bus) {
    let mut events = bus.subscribe();
    loop {
        tokio::select! {
            event = events.recv() => {
                let message = json!(["EVENT", "sala", event.unwrap()]).to_string();
                let _ = socket.send(Message::text(message)).await;
            }
            message = socket.recv() => match message {
                Some(Ok(Message::Text(text))) => {
                    let message: Value = serde_json::from_str(&text).unwrap();
                    if message[0] == "EVENT" {
                        let _ = bus.send(message[1].clone());
                    }
                }
                Some(Ok(_)) => {}
                _ => return,
            }
        }
    }
}

fn open_room(relays: &[String]) -> (Arc<Host>, Room, UnboundedReceiver<JoinRequest>) {
    gst::init().unwrap();
    let source = "videotestsrc is-live=true \
                  ! video/x-raw,format=NV12,width=1920,height=1080,framerate=60/1";
    let (events, _) = unbounded_channel();
    let host = Arc::new(Host::start(source, Quality::MAX, true, events).unwrap());
    let (requests_tx, requests) = unbounded_channel();
    let room = Room::open_on(relays, host.clone(), requests_tx).unwrap();
    (host, room, requests)
}

#[tokio::test(flavor = "multi_thread")]
async fn room_requires_approval_then_connects() {
    let offline = "ws://127.0.0.1:9".to_owned();
    refuse_then_accept(&[offline, local_relay().await, local_relay().await]).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "usa a internet"]
async fn internet_room() {
    refuse_then_accept(&public_relays()).await;
}

async fn refuse_then_accept(relays: &[String]) {
    let started = Instant::now();
    let (host, room, mut requests) = open_room(relays);
    while !room.is_ready() {
        sleep(Duration::from_millis(20)).await;
    }
    println!("sala pronta em {:.0?}", started.elapsed());

    let decisions = tokio::spawn(async move {
        for accept in [false, true] {
            let request = requests.recv().await.unwrap();
            assert_eq!(request.name, "Bia");
            let _ = request.decision.send(accept);
        }
        requests
    });
    let refusal = request_entry_on(relays, &room.code, "Bia", || {}).await;
    let refusal = refusal.err().unwrap().to_string();
    assert_eq!(refusal, "Sua entrada não foi aceita.");

    let started = Instant::now();
    let accepted = request_entry_on(relays, &room.code, " Bia\n", || {})
        .await
        .unwrap();
    let sink = gst::ElementFactory::make("fakesink").build().unwrap();
    let (events_tx, mut events) = unbounded_channel();
    let player = Player::new(sink, silent_sink(), events_tx).unwrap();
    let session = accepted.connect(&player).await.unwrap();
    timeout(Duration::from_secs(15), wait_connected(&mut events))
        .await
        .expect("não conectou");
    println!("pedido até conectar: {:.0?}", started.elapsed());
    timeout(Duration::from_secs(5), wait_frames(&player, 60))
        .await
        .expect("vídeo não chegou");

    assert!(session.is_alive().await);
    session.leave().await;
    assert!(!session.is_alive().await);
    assert_eq!(host.viewer_count(), 0);
    let mut requests = decisions.await.unwrap();
    assert!(requests.try_recv().is_err(), "pedido repetido");
    room.close().await;
}

async fn wait_connected(events: &mut UnboundedReceiver<MediaEvent>) {
    while let Some(event) = events.recv().await {
        let state = PeerState::Connected;
        if matches!(event, MediaEvent::Peer { state: current, .. } if current == state) {
            return;
        }
    }
    panic!("o player fechou");
}

async fn wait_frames(player: &Player, count: u64) {
    let frames = player.frames();
    while frames.load(std::sync::atomic::Ordering::Relaxed) < count {
        sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_room_fails_fast() {
    let relays = [local_relay().await];
    let started = Instant::now();
    let entry = request_entry_on(&relays, &new_code(), "Bia", || panic!("sala inexistente")).await;
    let error = entry.err().unwrap().to_string();
    assert!(error.starts_with("Sala não encontrada"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(8));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "usa a internet"]
async fn internet_missing_room() {
    let started = Instant::now();
    let entry = request_entry(&new_code(), "Bia", || {}).await;
    println!("{} em {:.1?}", entry.err().unwrap(), started.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_the_room_warns_the_viewer() {
    let relays = [local_relay().await];
    let (_host, room, mut requests) = open_room(&relays);
    tokio::spawn(async move {
        while let Some(request) = requests.recv().await {
            let _ = request.decision.send(true);
        }
    });
    let accepted = request_entry_on(&relays, &room.code, "Bia", || {})
        .await
        .unwrap();
    let session = accepted.into_session();
    assert!(session.is_alive().await);
    room.close().await;
    let asked = Instant::now();
    assert!(!session.is_alive().await);
    assert!(asked.elapsed() < Duration::from_secs(2));
}

fn silent_sink() -> gst::Element {
    gst::ElementFactory::make("fakesink")
        .property("sync", true)
        .build()
        .unwrap()
}
