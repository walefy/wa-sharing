use super::{
    Accepted, Decision, Destination, JoinRequest, NoEntry, Presence, Room, Session, Visitor,
    entry::request_entry_on, public_relays,
};
use crate::{contacts::Contacts, relay::new_code};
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

fn new_contacts() -> Arc<Contacts> {
    Arc::new(Contacts::temporary())
}

fn bia(contacts: &Arc<Contacts>) -> Visitor {
    Visitor {
        name: " Bia\n".into(),
        contacts: contacts.clone(),
    }
}

fn code_of(room: &Room) -> Destination {
    Destination::Code(room.code.clone())
}

fn open_room(
    relays: &[String],
    contacts: &Arc<Contacts>,
) -> (Arc<Host>, Room, UnboundedReceiver<JoinRequest>) {
    gst::init().unwrap();
    let source = "videotestsrc is-live=true \
                  ! video/x-raw,format=NV12,width=1920,height=1080,framerate=60/1";
    let (events, _) = unbounded_channel();
    let host = Arc::new(Host::start(source, Quality::STANDARD, events).unwrap());
    let (requests_tx, requests) = unbounded_channel();
    let room = Room::open_on(relays, host.clone(), contacts.clone(), "Teco", requests_tx).unwrap();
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
    let (host, room, mut requests) = open_room(relays, &new_contacts());
    while !room.is_ready() {
        sleep(Duration::from_millis(20)).await;
    }
    println!("sala pronta em {:.0?}", started.elapsed());

    let decisions = tokio::spawn(async move {
        for decision in [Decision::Refuse, Decision::Once] {
            let request = requests.recv().await.unwrap();
            assert_eq!(request.name, "Bia");
            let _ = request.decision.send(decision);
        }
        requests
    });
    let guest = new_contacts();
    let refusal = request_entry_on(relays, &code_of(&room), bia(&guest), || {}).await;
    let refusal = refusal.err().unwrap().to_string();
    assert_eq!(refusal, "Sua entrada não foi aceita.");

    let started = Instant::now();
    let accepted = request_entry_on(relays, &code_of(&room), bia(&guest), || {})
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

    assert_eq!(session.presence().await, Presence::Alive);
    session.leave().await;
    assert_eq!(session.presence().await, Presence::Ended);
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
    let entry = request_entry_on(
        &relays,
        &Destination::Code(new_code()),
        bia(&new_contacts()),
        || panic!("sala inexistente"),
    )
    .await;
    let error = entry.err().unwrap().to_string();
    assert!(error.starts_with("Sala não encontrada"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(8));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "usa a internet"]
async fn internet_missing_room() {
    let started = Instant::now();
    let entry = request_entry_on(
        &public_relays(),
        &Destination::Code(new_code()),
        bia(&new_contacts()),
        || {},
    )
    .await;
    println!("{} em {:.1?}", entry.err().unwrap(), started.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_the_room_warns_the_viewer() {
    let relays = [local_relay().await];
    let (_host, room, mut requests) = open_room(&relays, &new_contacts());
    tokio::spawn(async move {
        while let Some(request) = requests.recv().await {
            let _ = request.decision.send(Decision::Once);
        }
    });
    let accepted = request_entry_on(&relays, &code_of(&room), bia(&new_contacts()), || {})
        .await
        .unwrap();
    let session = accepted.into_session();
    assert_eq!(session.presence().await, Presence::Alive);
    room.close().await;
    let asked = Instant::now();
    assert_eq!(session.presence().await, Presence::Ended);
    assert!(asked.elapsed() < Duration::from_secs(2));
}

fn silent_sink() -> gst::Element {
    gst::ElementFactory::make("fakesink")
        .property("sync", true)
        .build()
        .unwrap()
}

async fn new_player() -> (Player, UnboundedReceiver<MediaEvent>) {
    let (events_tx, events) = unbounded_channel();
    let player = Player::new(silent_sink(), silent_sink(), events_tx).unwrap();
    (player, events)
}

async fn enter(accepted: Accepted) -> (Player, Arc<Session>) {
    let (player, mut events) = new_player().await;
    let session = accepted.connect(&player).await.unwrap();
    timeout(Duration::from_secs(15), wait_connected(&mut events))
        .await
        .expect("não conectou");
    session.remember_host();
    (player, session)
}

fn answer_next(mut requests: UnboundedReceiver<JoinRequest>, decision: Decision) {
    tokio::spawn(async move {
        let request = requests.recv().await.unwrap();
        assert!(request.can_be_kept);
        let _ = request.decision.send(decision);
        assert!(requests.recv().await.is_none(), "pediu entrada de novo");
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kept_friend_enters_the_next_room_without_code_or_approval() {
    let relays = [local_relay().await];
    let (host_contacts, guest) = (new_contacts(), new_contacts());

    let (_host, room, requests) = open_room(&relays, &host_contacts);
    answer_next(requests, Decision::Always);
    let entry = request_entry_on(&relays, &code_of(&room), bia(&guest), || {}).await;
    let (player, _session) = enter(entry.unwrap()).await;
    drop(player);
    room.close().await;

    let [friend] = guest.list().try_into().unwrap();
    assert_eq!((friend.name.as_str(), friend.lets_me_watch), ("Teco", true));
    let destination = Destination::Friend(friend.id);

    let (_host, room, mut requests) = open_room(&relays, &host_contacts);
    let entry = request_entry_on(&relays, &destination, bia(&guest), || {}).await;
    let (_player, _session) = enter(entry.unwrap()).await;
    assert!(requests.try_recv().is_err());
    assert_eq!(room.viewers(), ["Bia"]);
    room.close().await;

    host_contacts.stop_letting_watch(&guest.identity.id());
    let (_host, _room, _requests) = open_room(&relays, &host_contacts);
    let entry = request_entry_on(&relays, &destination, bia(&guest), || {}).await;
    assert!(matches!(entry, Err(NoEntry::RoomNotFound)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_viewer_returns_without_asking_again() {
    let relays = [local_relay().await];
    let (host, room, requests) = open_room(&relays, &new_contacts());
    answer_next(requests, Decision::Once);
    let guest = new_contacts();
    let entry = request_entry_on(&relays, &code_of(&room), bia(&guest), || {}).await;
    let (player, session) = enter(entry.unwrap()).await;
    assert!(guest.list().is_empty());

    tokio::task::block_in_place(|| player.start_new_connection()).unwrap();
    let returned = session.return_to_room().await.unwrap();
    let returned = returned.connect(&player).await.unwrap();
    timeout(Duration::from_secs(5), wait_frames(&player, 200))
        .await
        .expect("vídeo não voltou");
    assert_eq!(host.viewer_count(), 1);
    assert_eq!(returned.presence().await, Presence::Alive);
    assert_eq!(session.presence().await, Presence::Lost);

    room.close().await;
    let ended = returned.return_to_room().await;
    assert!(matches!(ended, Err(NoEntry::Denied(_))));
}
