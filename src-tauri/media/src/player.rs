mod recovery;
mod sound;

use crate::{Events, MediaEvent, arrivals::Arrivals, best_decoder, bus, codecs::to_rgb, webrtc};
use anyhow::{Context, Result};
use gst::prelude::*;
use gst_webrtc::WebRTCRTPTransceiver;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use recovery::ask_again_for_a_full_image;
pub use sound::{is_available as has_sound_output, output as sound_output};

const WAYLAND_SINK: &str = "gtkwaylandsink";
const VIDEO_BIN: &str = "incoming-video";

pub struct Player {
    pipeline: gst::Pipeline,
    connection: Mutex<Connection>,
    outputs: Outputs,
    events: Events,
    frames: Arc<AtomicU64>,
}

struct Connection {
    id: u64,
    webrtc: gst::Element,
    arrivals: Arrivals,
}

#[derive(Clone)]
struct Outputs {
    video: gst::Element,
    decoder: &'static str,
    sound: gst::Element,
    volume: Arc<Mutex<f64>>,
}

impl Player {
    pub fn new(sink: gst::Element, sound_output: gst::Element, events: Events) -> Result<Self> {
        let decoder =
            best_decoder().context("Nenhum decodificador de vídeo funcionou neste PC.")?;
        let pipeline = gst::Pipeline::new();
        pipeline.use_clock(Some(&gst::SystemClock::obtain()));
        show_late_frames(&sink);

        let frames = count_frames(&sink)?;
        let outputs = Outputs {
            video: sink,
            decoder,
            sound: sound_output,
            volume: Arc::new(Mutex::new(1.0)),
        };
        let connection = open_connection(&pipeline, 0, &outputs, &events)?;
        bus::report_end(&pipeline, sound::BIN, events.clone());
        pipeline.set_state(gst::State::Playing)?;
        Ok(Self {
            pipeline,
            connection: Mutex::new(connection),
            outputs,
            events,
            frames,
        })
    }

    pub fn connection_id(&self) -> u64 {
        self.connection.lock().unwrap().id
    }

    pub fn network_silence(&self) -> Duration {
        self.connection.lock().unwrap().arrivals.silence()
    }

    pub fn start_new_connection(&self) -> Result<()> {
        let mut connection = self.connection.lock().unwrap();
        discard(&self.pipeline, &connection.webrtc);
        if let Some(chain) = self.pipeline.by_name(VIDEO_BIN) {
            discard(&self.pipeline, &chain);
        }
        sound::release_output(&self.pipeline, &self.outputs.sound);

        let id = connection.id + 1;
        *connection = open_connection(&self.pipeline, id, &self.outputs, &self.events)?;
        connection.webrtc.sync_state_with_parent()?;
        Ok(())
    }

    pub fn stop(&self) {
        bus::shut_down(&self.pipeline);
    }

    pub fn frames(&self) -> Arc<AtomicU64> {
        self.frames.clone()
    }

    pub fn set_volume(&self, volume: f64) {
        let volume = volume.clamp(0.0, 1.0);
        let mut current = self.outputs.volume.lock().unwrap();
        *current = volume;
        sound::set_volume(&self.pipeline, volume);
    }

    pub async fn answer(&self, offer: &str) -> Result<String> {
        let webrtc = self.connection.lock().unwrap().webrtc.clone();
        webrtc::create_answer(&webrtc, offer).await
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
    }
}

fn open_connection(
    pipeline: &gst::Pipeline,
    id: u64,
    outputs: &Outputs,
    events: &Events,
) -> Result<Connection> {
    let webrtc = webrtc::new_element(id, events.clone())?;
    let arrivals = Arrivals::watch(&webrtc);
    pipeline.add(&webrtc)?;
    recover_lost_packets(&webrtc);
    request_only_missing_packets(&webrtc);
    show_incoming_video(pipeline, &webrtc, outputs.clone(), events.clone());
    play_incoming_sound(pipeline, &webrtc, outputs.clone());
    Ok(Connection {
        id,
        webrtc,
        arrivals,
    })
}

fn discard(pipeline: &gst::Pipeline, element: &impl IsA<gst::Element>) {
    let _ = element.set_state(gst::State::Null);
    let _ = pipeline.remove(element);
}

fn recover_lost_packets(webrtc: &gst::Element) {
    webrtc.connect("on-new-transceiver", false, |arguments| {
        if let Ok(transceiver) = arguments[1].get::<WebRTCRTPTransceiver>() {
            transceiver.set_property("do-nack", true);
        }
        None
    });
}

fn request_only_missing_packets(webrtc: &gst::Element) {
    let rtpbin = webrtc
        .downcast_ref::<gst::Bin>()
        .and_then(|webrtc| webrtc.by_name("rtpbin"));
    if let Some(rtpbin) = rtpbin {
        rtpbin.connect("new-jitterbuffer", false, |arguments| {
            if let Ok(buffer) = arguments[1].get::<gst::Element>() {
                buffer.set_property("rtx-next-seqnum", false);
            }
            None
        });
    }
}

fn show_late_frames(sink: &gst::Element) {
    let mut outputs = vec![sink.clone()];
    if let Some(bin) = sink.downcast_ref::<gst::Bin>() {
        outputs.extend(bin.iterate_recurse().into_iter().flatten());
    }
    for output in outputs {
        if output.has_property("max-lateness") {
            output.set_property("max-lateness", -1i64);
            output.set_property("qos", false);
        }
    }
}

fn count_frames(sink: &gst::Element) -> Result<Arc<AtomicU64>> {
    let frames = Arc::new(AtomicU64::new(0));
    let counter = frames.clone();
    let pad = sink.static_pad("sink").context("pad")?;
    pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
        counter.fetch_add(1, Ordering::Relaxed);
        gst::PadProbeReturn::Ok
    });
    Ok(frames)
}

fn show_incoming_video(
    pipeline: &gst::Pipeline,
    webrtc: &gst::Element,
    outputs: Outputs,
    events: Events,
) {
    let pipeline = pipeline.downgrade();
    webrtc.connect_pad_added(move |_, pad| {
        let Some(pipeline) = pipeline.upgrade() else {
            return;
        };
        let already_showing = pipeline.by_name(VIDEO_BIN).is_some();
        if pad.direction() != gst::PadDirection::Src || already_showing || sound::is_sound(pad) {
            return;
        }
        if let Err(error) = connect_sink(&pipeline, pad, &outputs.video, outputs.decoder) {
            let reason = format!("Falha ao abrir o vídeo: {error}");
            let _ = events.send(MediaEvent::Ended(Some(reason)));
        }
    });
}

fn play_incoming_sound(pipeline: &gst::Pipeline, webrtc: &gst::Element, outputs: Outputs) {
    let pipeline = pipeline.downgrade();
    webrtc.connect_pad_added(move |_, pad| {
        let Some(pipeline) = pipeline.upgrade() else {
            return;
        };
        let already_playing = outputs.sound.parent().is_some();
        if already_playing || !sound::is_sound(pad) {
            return;
        }
        let volume = outputs.volume.lock().unwrap();
        if let Err(error) = sound::play(&pipeline, pad, &outputs.sound, *volume) {
            eprintln!("som: {error:#}");
        }
    });
}

fn connect_sink(
    pipeline: &gst::Pipeline,
    pad: &gst::Pad,
    sink: &gst::Element,
    decoder: &str,
) -> Result<()> {
    let description = decoding_pipeline(sink, decoder);
    let chain = gst::parse::bin_from_description_with_name(&description, true, VIDEO_BIN)?;
    pipeline.add(&chain)?;
    if sink.parent().is_none() {
        pipeline.add(sink)?;
    }
    chain.link(sink)?;
    sink.sync_state_with_parent()?;
    chain.sync_state_with_parent()?;
    let packets = chain.static_pad("sink").context("pad")?;
    let frames = chain.by_name("frames").context("quadros")?;
    ask_again_for_a_full_image(&packets, &frames)?;
    pad.link(&packets)?;
    Ok(())
}

fn decoding_pipeline(sink: &gst::Element, decoder: &str) -> String {
    let needs_rgb = sink
        .factory()
        .is_some_and(|factory| factory.name() == WAYLAND_SINK);
    let decode = if needs_rgb {
        format!("{decoder} ! {}", to_rgb(decoder))
    } else {
        decoder.to_owned()
    };
    format!(
        "rtph264depay name=frames request-keyframe=true wait-for-keyframe=true ! h264parse ! {decode} \
         ! queue max-size-buffers=3 max-size-bytes=0 max-size-time=0"
    )
}
