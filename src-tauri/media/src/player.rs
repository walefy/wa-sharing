use crate::{Events, MediaEvent, best_decoder, bus, codecs::to_rgb, webrtc};
use anyhow::{Context, Result};
use gst::prelude::*;
use gst_webrtc::WebRTCRTPTransceiver;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

const WAYLAND_SINK: &str = "gtkwaylandsink";

pub struct Player {
    pipeline: gst::Pipeline,
    webrtc: gst::Element,
    frames: Arc<AtomicU64>,
}

impl Player {
    pub fn new(sink: gst::Element, events: Events) -> Result<Self> {
        let decoder =
            best_decoder().context("Nenhum decodificador de vídeo funcionou neste PC.")?;
        let pipeline = gst::Pipeline::new();
        let webrtc = webrtc::new_element(0, events.clone())?;
        pipeline.add(&webrtc)?;
        recover_lost_packets(&webrtc);
        request_only_missing_packets(&webrtc);
        show_late_frames(&sink);

        let frames = count_frames(&sink)?;
        show_incoming_video(&pipeline, &webrtc, sink, decoder, events.clone());
        bus::report_end(&pipeline, events);
        pipeline.set_state(gst::State::Playing)?;
        Ok(Self {
            pipeline,
            webrtc,
            frames,
        })
    }

    pub fn frames(&self) -> Arc<AtomicU64> {
        self.frames.clone()
    }

    pub async fn answer(&self, offer: &str) -> Result<String> {
        webrtc::create_answer(&self.webrtc, offer).await
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        bus::shut_down(&self.pipeline);
    }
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
    sink: gst::Element,
    decoder: &'static str,
    events: Events,
) {
    let pipeline = pipeline.downgrade();
    webrtc.connect_pad_added(move |_, pad| {
        let Some(pipeline) = pipeline.upgrade() else {
            return;
        };
        let already_showing = sink.parent().is_some();
        if pad.direction() != gst::PadDirection::Src || already_showing {
            return;
        }
        if let Err(error) = connect_sink(&pipeline, pad, &sink, decoder) {
            let reason = format!("Falha ao abrir o vídeo: {error}");
            let _ = events.send(MediaEvent::Ended(Some(reason)));
        }
    });
}

fn connect_sink(
    pipeline: &gst::Pipeline,
    pad: &gst::Pad,
    sink: &gst::Element,
    decoder: &str,
) -> Result<()> {
    let chain = gst::parse::bin_from_description(&decoding_pipeline(sink, decoder), true)?;
    pipeline.add_many([chain.upcast_ref(), sink])?;
    chain.link(sink)?;
    sink.sync_state_with_parent()?;
    chain.sync_state_with_parent()?;
    pad.link(&chain.static_pad("sink").context("pad")?)?;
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
        "rtph264depay request-keyframe=true wait-for-keyframe=true ! h264parse ! {decode} \
         ! queue max-size-buffers=3 max-size-bytes=0 max-size-time=0"
    )
}
