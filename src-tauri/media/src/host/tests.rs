use super::Host;
use crate::{
    MediaEvent, Player, Quality, best_decoder, best_encoder,
    codecs::to_rgb,
    stun::{SERVERS, public_address},
};
use gst::prelude::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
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
const PUSHED_FRAMES: &str = "appsrc name=app is-live=true format=time do-timestamp=true";
const FRAME_TIME: Duration = Duration::from_millis(16);

fn start_host(source: &str) -> (Host, UnboundedReceiver<MediaEvent>) {
    gst::init().unwrap();
    let (events_tx, events) = unbounded_channel();
    let host = Host::start(source, Quality::MAX, events_tx).unwrap();
    (host, events)
}

async fn connect(host: &Host, id: u64, sink: gst::Element) -> Player {
    let (events, _) = unbounded_channel();
    let player = Player::new(sink, events).unwrap();
    let offer = host.offer(id).await.unwrap();
    let answer = player.answer(&offer).await.unwrap();
    host.answer(id, &answer).await.unwrap();
    player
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
    let offer = host.offer(1).await.unwrap();
    let socket = UdpSocket::bind("0.0.0.0:0").await.unwrap();
    let public = public_address(&socket, SERVERS[0]).await.unwrap();
    assert!(offer.contains(&format!(" {} ", public.ip())));
}
