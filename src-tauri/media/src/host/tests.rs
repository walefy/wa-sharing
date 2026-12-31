use super::Host;
use crate::{
    MediaEvent, PeerState, Player, Quality, best_decoder, best_encoder,
    codecs::to_rgb,
    stun::{SERVERS, public_address},
};
use gst::prelude::*;
use std::{
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    net::UdpSocket,
    sync::mpsc::{UnboundedReceiver, unbounded_channel},
    time::{sleep, timeout},
};

const BALL: &str = "videotestsrc is-live=true do-timestamp=true pattern=ball \
                    ! video/x-raw,format=NV12,width=2560,height=1440,framerate=60/1";
const PARTICLES: &str = "videotestsrc is-live=true do-timestamp=true pattern=snow \
                         ! video/x-raw,format=NV12,width=64,height=36,framerate=60/1";
const PUSHED_FRAMES: &str = "appsrc name=app is-live=true format=time do-timestamp=true";
const FRAME_TIME: Duration = Duration::from_millis(16);

fn start_host(source: &str) -> (Host, UnboundedReceiver<MediaEvent>) {
    start_host_at(source, Quality::STANDARD.kbps)
}

fn start_host_at(source: &str, kbps: u32) -> (Host, UnboundedReceiver<MediaEvent>) {
    gst::init().unwrap();
    let (events_tx, events) = unbounded_channel();
    let quality = Quality {
        kbps,
        ..Quality::STANDARD
    };
    let host = Host::start(source, quality, events_tx).unwrap();
    (host, events)
}

fn silent_sink() -> gst::Element {
    gst::ElementFactory::make("fakesink")
        .property("sync", true)
        .build()
        .unwrap()
}

async fn connect(host: &Host, id: u64, sink: gst::Element) -> Player {
    let (events, _) = unbounded_channel();
    let player = Player::new(sink, silent_sink(), events).unwrap();
    negotiate(host, id, &player).await;
    player
}

async fn negotiate(host: &Host, id: u64, player: &Player) {
    let offer = host.offer(id, true).await.unwrap();
    let answer = player.answer(&offer).await.unwrap();
    host.answer(id, &answer).await.unwrap();
}

async fn connect_counter(host: &Host, id: u64) -> (Player, Arc<AtomicU64>) {
    let sink = gst::ElementFactory::make("fakesink")
        .property("sync", true)
        .build()
        .unwrap();
    let player = connect(host, id, sink).await;
    let frames = player.frames();
    (player, frames)
}

fn assert_still_streaming(events: &mut UnboundedReceiver<MediaEvent>) {
    while let Ok(event) = events.try_recv() {
        assert!(!matches!(event, MediaEvent::Ended(_)), "{event:?}");
    }
}

fn bgra_caps(width: u32, height: u32) -> String {
    format!("video/x-raw,format=BGRA,width={width},height={height},framerate=60/1")
}

fn push_frame(app: &gst::Element, width: u32, height: u32) {
    let mut buffer = gst::Buffer::with_size((width * height * 4) as usize).unwrap();
    gst_video::VideoMeta::add(
        buffer.get_mut().unwrap(),
        gst_video::VideoFrameFlags::empty(),
        gst_video::VideoFormat::Bgra,
        width,
        height,
    )
    .unwrap();
    let _: gst::FlowReturn = app.emit_by_name("push-buffer", &[&buffer]);
}

#[tokio::test(flavor = "multi_thread")]
async fn streams_1080p60_to_two_viewers() {
    let (host, mut events) = start_host(BALL);
    println!("{:?}, {:?}", best_encoder(), best_decoder());
    let (_first, first_frames) = connect_counter(&host, 1).await;
    let (second, second_frames) = connect_counter(&host, 2).await;
    sleep(Duration::from_secs(3)).await;
    host.fps_and_mbps();
    let first_before = first_frames.load(Ordering::Relaxed);
    let second_before = second_frames.load(Ordering::Relaxed);
    sleep(Duration::from_secs(5)).await;

    let (fps, mbps) = host.fps_and_mbps();
    let first_fps = (first_frames.load(Ordering::Relaxed) - first_before) / 5;
    let second_fps = (second_frames.load(Ordering::Relaxed) - second_before) / 5;
    println!("host {fps:.1} fps {mbps:.1} Mbps; espectadores {first_fps} e {second_fps} fps");
    assert!(fps > 57.0 && first_fps >= 55 && second_fps >= 55);

    host.remove(2);
    drop(second);
    let before = first_frames.load(Ordering::Relaxed);
    sleep(Duration::from_secs(2)).await;
    assert!(first_frames.load(Ordering::Relaxed) - before > 100);
    assert_still_streaming(&mut events);

    host.stop();
    let stopped_at = host.frames.load(Ordering::Relaxed);
    sleep(Duration::from_millis(500)).await;
    assert_eq!(host.frames.load(Ordering::Relaxed), stopped_at);
}

#[tokio::test(flavor = "multi_thread")]
async fn sharp_particles_keep_the_frame_rate() {
    let (host, mut events) = start_host_at(PARTICLES, 50_000);
    let (_player, frames) = connect_counter(&host, 1).await;
    sleep(Duration::from_secs(15)).await;

    host.fps_and_mbps();
    let before = frames.load(Ordering::Relaxed);
    sleep(Duration::from_secs(4)).await;
    let (fps, mbps) = host.fps_and_mbps();
    let received = (frames.load(Ordering::Relaxed) - before) / 4;
    println!("{fps:.0} fps, {mbps:.1} Mbps, chegam {received}");
    assert!(fps > 57.0 && received >= 55 && mbps > 40.0);
    assert_still_streaming(&mut events);
}

#[tokio::test(flavor = "multi_thread")]
async fn sound_always_starts() {
    for _ in 0..20 {
        let (host, _events) = start_host(BALL);
        let packets = Arc::new(AtomicU64::new(0));
        let counter = packets.clone();
        let sound = host.sound.tee.static_pad("sink").unwrap();
        sound.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
            counter.fetch_add(1, Ordering::Relaxed);
            gst::PadProbeReturn::Ok
        });
        sleep(Duration::from_millis(500)).await;
        assert!(packets.load(Ordering::Relaxed) > 5);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn colors_survive_the_trip() {
    for color in [[16u8, 16, 16], [192, 72, 48], [48, 112, 176]] {
        let [red, green, blue] = color;
        let (host, _events) = start_host(&format!(
            "videotestsrc is-live=true pattern=solid-color \
             foreground-color=0xff{red:02x}{green:02x}{blue:02x} \
             ! video/x-raw,format=BGRx,width=1280,height=720,framerate=30/1"
        ));
        let (sink, mut pixels) = center_pixel_sink();
        let _player = connect(&host, 1, sink).await;

        let mut seen = [0; 3];
        for _ in 0..10 {
            seen = timeout(Duration::from_secs(8), pixels.recv())
                .await
                .unwrap()
                .unwrap();
        }
        println!("cor {color:?} chegou {seen:?}");
        let matches = color.iter().zip(seen).all(|(a, b)| a.abs_diff(b) <= 3);
        assert!(matches, "{color:?} chegou {seen:?}");
    }
}

fn center_pixel_sink() -> (gst::Element, UnboundedReceiver<[u8; 3]>) {
    let description = format!("{} ! fakesink name=out", to_rgb(best_decoder().unwrap()));
    let sink = gst::parse::bin_from_description(&description, true).unwrap();
    let output = sink.by_name("out").unwrap().static_pad("sink").unwrap();
    let (pixels_tx, pixels) = unbounded_channel();
    output.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
        let frame = info.buffer().unwrap().map_readable().unwrap();
        let center = (1920 * 540 + 960) * 4;
        let _ = pixels_tx.send([frame[center + 2], frame[center + 1], frame[center]]);
        gst::PadProbeReturn::Ok
    });
    (sink.upcast(), pixels)
}

#[tokio::test(flavor = "multi_thread")]
async fn capture_failure_does_not_end_the_stream() {
    let (host, mut events) = start_host(&format!("{BALL} ! identity error-after=100"));
    let (_player, frames) = connect_counter(&host, 1).await;
    sleep(Duration::from_secs(5)).await;
    let before = frames.load(Ordering::Relaxed);
    sleep(Duration::from_secs(4)).await;
    let seen = frames.load(Ordering::Relaxed) - before;
    println!("quadros vistos em 4 s com falhas: {seen}");
    assert!(seen > 160);
    assert_still_streaming(&mut events);
}

#[tokio::test(flavor = "multi_thread")]
async fn dead_capture_ends_the_stream() {
    let (_host, mut events) =
        start_host("videotestsrc is-live=true num-buffers=1 ! video/x-raw,framerate=60/1");
    let event = timeout(Duration::from_secs(6), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(event, MediaEvent::Ended(Some(_))), "{event:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn survives_window_resize() {
    let (host, mut events) = start_host(&format!(
        "videotestsrc is-live=true pattern=ball ! capsfilter name=size caps={}",
        bgra_caps(900, 700)
    ));
    let size = host.pipeline.by_name("size").unwrap();
    for (width, height) in [(1600, 1000), (641, 483), (1920, 1080), (300, 900)] {
        sleep(Duration::from_millis(700)).await;
        size.set_property_from_str("caps", &bgra_caps(width, height));
    }
    sleep(Duration::from_millis(700)).await;
    host.fps_and_mbps();
    sleep(Duration::from_secs(1)).await;
    let (fps, _) = host.fps_and_mbps();
    assert_still_streaming(&mut events);
    assert!(fps > 50.0, "{fps}");
}

#[tokio::test(flavor = "multi_thread")]
async fn ignores_stale_frame_after_resize() {
    let (host, mut events) = start_host(PUSHED_FRAMES);
    let app = host.pipeline.by_name("app").unwrap();
    app.set_property_from_str("caps", &bgra_caps(900, 700));
    for _ in 0..20 {
        push_frame(&app, 900, 700);
        sleep(FRAME_TIME).await;
    }
    app.set_property_from_str("caps", &bgra_caps(1600, 1000));
    push_frame(&app, 900, 700);
    for _ in 0..40 {
        push_frame(&app, 1600, 1000);
        sleep(FRAME_TIME).await;
    }
    assert_still_streaming(&mut events);
    assert!(host.frames.load(Ordering::Relaxed) > 40);
}

#[tokio::test(flavor = "multi_thread")]
async fn window_can_shrink() {
    let (host, mut events) = start_host(PUSHED_FRAMES);
    let app = host.pipeline.by_name("app").unwrap();
    let mut asked_for_memory = false;
    for (width, height) in [
        (1600, 1000),
        (900, 700),
        (1268, 580),
        (300, 900),
        (1920, 1080),
    ] {
        app.set_property_from_str("caps", &bgra_caps(width, height));
        let before = host.frames.load(Ordering::Relaxed);
        for _ in 0..40 {
            push_frame(&app, width, height);
            sleep(FRAME_TIME).await;
        }
        let encoded = host.frames.load(Ordering::Relaxed) - before;
        println!("{width}x{height}: {encoded} quadros");
        assert!(encoded > 25);
        if !asked_for_memory {
            ask_for_memory_like_pipewire(&host);
            asked_for_memory = true;
        }
    }
    assert_still_streaming(&mut events);
}

fn ask_for_memory_like_pipewire(host: &Host) {
    let convert = host.pipeline.by_name("convert").unwrap();
    let input = convert.static_pad("sink").unwrap();
    let caps = input.current_caps();
    assert!(input.query(&mut gst::query::Allocation::new(caps.as_ref(), true)));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "usa a internet"]
async fn offer_has_the_public_address() {
    let (host, _events) = start_host(BALL);
    let offer = host.offer(1, true).await.unwrap();
    let socket = UdpSocket::bind("0.0.0.0:0").await.unwrap();
    let public = public_address(&socket, SERVERS[0]).await.unwrap();
    assert!(offer.contains(&format!(" {} ", public.ip())));
}

#[tokio::test(flavor = "multi_thread")]
async fn sound_follows_the_chosen_inputs() {
    let (host, mut video_events) = start_host(BALL);
    let (sound, level) = level_meter();
    let (events, _) = unbounded_channel();
    let player = Player::new(silent_sink(), sound, events).unwrap();
    negotiate(&host, 1, &player).await;
    sleep(Duration::from_secs(3)).await;
    assert!(level.current() < SILENCE_DB, "{}", level.current());

    let tone = "audiotestsrc is-live=true volume=0.5".to_owned();
    host.set_sound_inputs(std::slice::from_ref(&tone));
    sleep(Duration::from_secs(1)).await;
    println!("com som: {} dB", level.current());
    assert!(level.current() > LOUD_DB && host.is_capturing_sound());

    player.set_volume(0.0);
    sleep(Duration::from_millis(500)).await;
    assert!(level.current() < SILENCE_DB, "{}", level.current());
    player.set_volume(1.0);

    let broken = format!("{tone} ! identity error-after=20");
    host.set_sound_inputs(&[broken, "does-not-exist".to_owned()]);
    sleep(Duration::from_secs(1)).await;
    assert!(!host.is_capturing_sound());
    assert!(level.current() < SILENCE_DB, "{}", level.current());

    host.set_sound_inputs(&[tone]);
    sleep(Duration::from_secs(1)).await;
    assert!(level.current() > LOUD_DB, "{}", level.current());
    assert_still_streaming(&mut video_events);
}

#[tokio::test(flavor = "multi_thread")]
async fn older_viewers_get_only_the_video() {
    let (host, _video_events) = start_host(BALL);
    let count = |offer: String| {
        (
            offer.matches("m=video").count(),
            offer.matches("m=audio").count(),
        )
    };
    assert_eq!(count(host.offer(1, false).await.unwrap()), (1, 0));
    assert_eq!(count(host.offer(2, true).await.unwrap()), (1, 1));
}

const SILENCE_DB: f64 = -60.0;
const LOUD_DB: f64 = -20.0;

struct Level(Arc<Mutex<f64>>);

impl Level {
    fn current(&self) -> f64 {
        *self.0.lock().unwrap()
    }
}

fn level_meter() -> (gst::Element, Level) {
    let description = "audioconvert ! audio/x-raw,format=S16LE ! fakesink name=out sync=true";
    let sink = gst::parse::bin_from_description(description, true).unwrap();
    let output = sink.by_name("out").unwrap().static_pad("sink").unwrap();
    let level = Arc::new(Mutex::new(f64::NEG_INFINITY));
    let measured = level.clone();
    output.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
        let samples = info.buffer().unwrap().map_readable().unwrap();
        let loudest = samples
            .chunks_exact(2)
            .map(|sample| f64::from(i16::from_le_bytes([sample[0], sample[1]])).abs())
            .fold(0.0, f64::max);
        *measured.lock().unwrap() = 20.0 * (loudest / f64::from(i16::MAX)).log10();
        gst::PadProbeReturn::Ok
    });
    (sink.upcast(), Level(level))
}

#[tokio::test(flavor = "multi_thread")]
async fn video_survives_a_broken_sound_output() {
    let (host, _video_events) = start_host(BALL);
    let broken = "audioconvert ! identity error-after=50 ! fakesink sync=true";
    let broken = gst::parse::bin_from_description(broken, true).unwrap();
    let (events, mut player_events) = unbounded_channel();
    let player = Player::new(silent_sink(), broken.upcast(), events).unwrap();
    negotiate(&host, 1, &player).await;
    sleep(Duration::from_secs(4)).await;

    let before = player.frames().load(Ordering::Relaxed);
    sleep(Duration::from_secs(1)).await;
    let received = player.frames().load(Ordering::Relaxed) - before;
    assert!(received > 40, "{received}");
    while let Ok(event) = player_events.try_recv() {
        assert!(!matches!(event, MediaEvent::Ended(_)), "{event:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn source_changes_without_dropping_the_viewer() {
    let (host, mut video_events) = start_host(BALL);
    let (events, mut player_events) = unbounded_channel();
    let player = Player::new(silent_sink(), silent_sink(), events).unwrap();
    negotiate(&host, 1, &player).await;
    sleep(Duration::from_secs(3)).await;

    for source in [
        "videotestsrc is-live=true ! video/x-raw,format=BGRx,width=800,height=1200,framerate=30/1",
        BALL,
    ] {
        let source = source.to_owned();
        let started = std::time::Instant::now();
        tokio::task::block_in_place(|| host.switch_source(&source)).unwrap();
        println!("troca em {:.0?}", started.elapsed());
        sleep(Duration::from_secs(1)).await;
        let before = player.frames().load(Ordering::Relaxed);
        sleep(Duration::from_secs(1)).await;
        let received = player.frames().load(Ordering::Relaxed) - before;
        assert!(received > 40, "{received}");
    }
    assert_still_streaming(&mut video_events);
    while let Ok(event) = player_events.try_recv() {
        assert!(!matches!(event, MediaEvent::Ended(_)), "{event:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_connection_reuses_the_open_video() {
    let (host, _video_events) = start_host(BALL);
    let (events, mut player_events) = unbounded_channel();
    let player = Player::new(silent_sink(), silent_sink(), events).unwrap();
    negotiate(&host, 1, &player).await;
    sleep(Duration::from_secs(2)).await;

    for id in [2, 3] {
        host.remove(id - 1);
        tokio::task::block_in_place(|| player.start_new_connection()).unwrap();
        negotiate(&host, id, &player).await;
        sleep(Duration::from_secs(2)).await;
        let before = player.frames().load(Ordering::Relaxed);
        sleep(Duration::from_secs(1)).await;
        let received = player.frames().load(Ordering::Relaxed) - before;
        assert!(received > 50, "{received}");
        assert_eq!(player.connection_id(), id - 1);
    }
    while let Ok(event) = player_events.try_recv() {
        assert!(!matches!(event, MediaEvent::Ended(_)), "{event:?}");
    }
}

struct Cable {
    is_cut: Arc<AtomicBool>,
    address: SocketAddr,
}

impl Cable {
    async fn to(host: SocketAddr) -> Self {
        let socket = UdpSocket::bind((host.ip(), 0)).await.unwrap();
        let address = socket.local_addr().unwrap();
        let is_cut = Arc::new(AtomicBool::new(false));
        let cut = is_cut.clone();
        tokio::spawn(async move {
            let mut packet = [0; 2048];
            let mut viewer = None;
            while let Ok((size, from)) = socket.recv_from(&mut packet).await {
                let is_from_host = from.port() == host.port();
                if !is_from_host {
                    viewer = Some(from);
                }
                let to = if is_from_host { viewer } else { Some(host) };
                if let Some(to) = to.filter(|_| !cut.load(Ordering::Relaxed)) {
                    let _ = socket.send_to(&packet[..size], to).await;
                }
            }
        });
        Self { is_cut, address }
    }
}

fn udp_candidate(sdp: &str) -> SocketAddr {
    let candidate = sdp
        .lines()
        .find(|line| line.starts_with("a=candidate") && line.contains("UDP") && line.contains('.'))
        .unwrap();
    let fields: Vec<&str> = candidate.split(' ').collect();
    format!("{}:{}", fields[4], fields[5]).parse().unwrap()
}

fn without_candidates(sdp: &str) -> String {
    let lines = sdp.lines().filter(|line| !line.starts_with("a=candidate"));
    lines.map(|line| format!("{line}\r\n")).collect()
}

fn only_through(sdp: &str, cable: &Cable) -> String {
    let candidate = format!(
        "a=candidate:1 1 UDP 2015363327 {} {} typ host\r\na=end-of-candidates\r\n",
        cable.address.ip(),
        cable.address.port()
    );
    without_candidates(sdp).replacen("a=ice-ufrag", &format!("{candidate}a=ice-ufrag"), 1)
}

async fn time_until(events: &mut UnboundedReceiver<MediaEvent>, wanted: PeerState) -> Duration {
    let started = std::time::Instant::now();
    while let Ok(Some(event)) = timeout(Duration::from_secs(35), events.recv()).await {
        println!("{:.1?}: {event:?}", started.elapsed());
        if matches!(event, MediaEvent::Peer { state, .. } if state == wanted) {
            return started.elapsed();
        }
    }
    panic!("não chegou a {wanted:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_still_screen_is_not_mistaken_for_a_cut_cable() {
    let (host, _events) = start_host(
        "videotestsrc is-live=true num-buffers=90 ! video/x-raw,format=NV12,width=640,height=360 \
         ! identity eos-after=9999",
    );
    let (events, mut player_events) = unbounded_channel();
    let player = Player::new(silent_sink(), silent_sink(), events).unwrap();
    negotiate(&host, 1, &player).await;
    time_until(&mut player_events, PeerState::Connected).await;
    for _ in 0..30 {
        sleep(Duration::from_millis(250)).await;
        let silence = player.network_silence();
        assert!(silence < Duration::from_secs(1), "{silence:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn both_sides_notice_a_cut_cable() {
    let (host, mut host_events) = start_host(BALL);
    let (events, mut player_events) = unbounded_channel();
    let player = Player::new(silent_sink(), silent_sink(), events).unwrap();
    let offer = host.offer(1, true).await.unwrap();
    let cable = Cable::to(udp_candidate(&offer)).await;
    let answer = player.answer(&only_through(&offer, &cable)).await.unwrap();
    host.answer(1, &without_candidates(&answer)).await.unwrap();
    time_until(&mut player_events, PeerState::Connected).await;
    time_until(&mut host_events, PeerState::Connected).await;
    sleep(Duration::from_secs(2)).await;

    cable.is_cut.store(true, Ordering::Relaxed);
    println!("cabo cortado");
    host.remove_gone_viewers();
    assert!(player.network_silence() < Duration::from_millis(500));
    sleep(Duration::from_secs(5)).await;
    assert!(player.network_silence() > Duration::from_secs(4));
    assert_eq!(host.viewer_count(), 1);
    sleep(Duration::from_secs(17)).await;
    host.remove_gone_viewers();
    assert_eq!(host.viewer_count(), 0);
}
