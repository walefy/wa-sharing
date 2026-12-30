use super::bitrate::Bitrate;
use crate::{Events, PeerState, webrtc};
use anyhow::{Context, Result};
use gst::prelude::*;
use gst_webrtc::{WebRTCRTPTransceiver, WebRTCRTPTransceiverDirection};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::channel,
    },
    time::Duration,
};
use tokio::{sync::mpsc, time::timeout};

const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const UNLINK_TIMEOUT: Duration = Duration::from_secs(1);

pub struct Viewer {
    pub webrtc: gst::Element,
    bin: gst::Bin,
    tee_pad: gst::Pad,
}

pub struct Negotiation {
    webrtc: gst::Element,
    bin: gst::Bin,
    tee_pad: gst::Pad,
    ready: mpsc::UnboundedReceiver<()>,
}

impl Viewer {
    pub fn add(
        pipeline: &gst::Pipeline,
        tee: &gst::Element,
        id: u64,
        bitrate: &Bitrate,
        events: Events,
    ) -> Result<(Self, Negotiation)> {
        let webrtc = webrtc::new_element(id, events)?;
        let bin = sending_bin(&webrtc)?;
        send_only(&webrtc);
        let bitrate = bitrate.clone();
        webrtc.connect("request-aux-sender", false, move |_| {
            bitrate
                .report_listener(id)
                .map(|listener| listener.to_value())
        });

        let (ready_tx, ready) = mpsc::unbounded_channel();
        webrtc.connect("on-negotiation-needed", false, move |_| {
            let _ = ready_tx.send(());
            None
        });

        pipeline.add(&bin)?;
        let tee_pad = tee.request_pad_simple("src_%u").context("pad")?;
        let viewer = Self {
            webrtc: webrtc.clone(),
            bin: bin.clone(),
            tee_pad: tee_pad.clone(),
        };
        let negotiation = Negotiation {
            webrtc,
            bin,
            tee_pad,
            ready,
        };
        Ok((viewer, negotiation))
    }

    pub fn is_connected(&self) -> bool {
        webrtc::connection_state(&self.webrtc) == PeerState::Connected
    }

    pub fn remove(self, pipeline: &gst::Pipeline, tee: &gst::Element) {
        self.unlink();
        let _ = self.bin.set_state(gst::State::Null);
        let _ = pipeline.remove(&self.bin);
        tee.release_request_pad(&self.tee_pad);
    }

    fn unlink(&self) {
        let (unlinked_tx, unlinked) = channel();
        let input = self.bin.static_pad("sink");
        self.tee_pad
            .add_probe(gst::PadProbeType::IDLE, move |pad, _| {
                if let Some(input) = &input {
                    let _ = pad.unlink(input);
                }
                let _ = unlinked_tx.send(());
                gst::PadProbeReturn::Remove
            });
        let _ = unlinked.recv_timeout(UNLINK_TIMEOUT);
    }
}

impl Negotiation {
    pub async fn create_offer(mut self) -> Result<String> {
        self.bin.sync_state_with_parent()?;
        self.tee_pad
            .link(&self.bin.static_pad("sink").context("pad")?)?;
        timeout(FIRST_FRAME_TIMEOUT, self.ready.recv())
            .await
            .context("A captura não enviou imagem.")?;
        webrtc::create_offer(&self.webrtc).await
    }
}

fn sending_bin(webrtc: &gst::Element) -> Result<gst::Bin> {
    let queue = gst::ElementFactory::make("queue")
        .property_from_str("leaky", "downstream")
        .property("max-size-buffers", 30u32)
        .property("max-size-bytes", 0u32)
        .property("max-size-time", 0u64)
        .build()?;
    let payloader = gst::ElementFactory::make("rtph264pay")
        .property_from_str("aggregate-mode", "zero-latency")
        .property("pt", 96u32)
        .property("mtu", 1200u32)
        .property("auto-header-extension", true)
        .build()?;
    let caps = gst::ElementFactory::make("capsfilter")
        .property("caps", rtp_caps())
        .build()?;

    let bin = gst::Bin::new();
    bin.add_many([&queue, &payloader, &caps, webrtc])?;
    gst::Element::link_many([&queue, &payloader, &caps])?;
    caps.link_pads(Some("src"), webrtc, Some("sink_%u"))?;
    drop_until_connected(webrtc, &caps.static_pad("src").context("pad")?);
    let input = queue.static_pad("sink").context("pad")?;
    bin.add_pad(&gst::GhostPad::with_target(&input)?)?;
    Ok(bin)
}

fn rtp_caps() -> gst::Caps {
    gst::Caps::builder("application/x-rtp")
        .field("media", "video")
        .field("encoding-name", "H264")
        .field("payload", 96i32)
        .field("clock-rate", 90_000i32)
        .field("rtcp-fb-transport-cc", true)
        .field(
            format!("extmap-{}", webrtc::REPORTS_ID),
            webrtc::REPORTS_URI,
        )
        .build()
}

fn drop_until_connected(webrtc: &gst::Element, output: &gst::Pad) {
    let connected = Arc::new(AtomicBool::new(false));
    let is_connected = connected.clone();
    webrtc.connect_notify(Some("connection-state"), move |webrtc, _| {
        if webrtc::connection_state(webrtc) == PeerState::Connected {
            connected.store(true, Ordering::Relaxed);
        }
    });
    let media = gst::PadProbeType::BUFFER | gst::PadProbeType::BUFFER_LIST;
    output.add_probe(media, move |_, _| {
        if is_connected.load(Ordering::Relaxed) {
            gst::PadProbeReturn::Remove
        } else {
            gst::PadProbeReturn::Drop
        }
    });
}

fn send_only(webrtc: &gst::Element) {
    let transceiver: WebRTCRTPTransceiver = webrtc.emit_by_name("get-transceiver", &[&0i32]);
    transceiver.set_property("direction", WebRTCRTPTransceiverDirection::Sendonly);
    transceiver.set_property("do-nack", true);
}
