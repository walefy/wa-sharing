use super::{bitrate::Bitrate, pacing::spread_packets};
use crate::webrtc;
use anyhow::{Context, Result};
use gst::prelude::*;
use std::{sync::mpsc::channel, time::Duration};

const UNLINK_TIMEOUT: Duration = Duration::from_secs(1);
const VIDEO_QUEUE: &str =
    "queue name=frames leaky=downstream max-size-buffers=30 max-size-bytes=0 max-size-time=0";
const SOUND_QUEUE: &str =
    "queue leaky=downstream max-size-buffers=20 max-size-bytes=0 max-size-time=0";

#[derive(Clone)]
pub struct Track {
    tee: gst::Element,
    tee_pad: gst::Pad,
    input: gst::Pad,
    pub rtp: gst::Pad,
}

impl Track {
    pub fn video(
        tee: &gst::Element,
        bin: &gst::Bin,
        webrtc: &gst::Element,
        bitrate: &Bitrate,
    ) -> Result<Self> {
        let caps = gst::Caps::builder("application/x-rtp")
            .field("media", "video")
            .field("encoding-name", "H264")
            .field("payload", 96i32)
            .field("clock-rate", 90_000i32)
            .field("rtcp-fb-transport-cc", true)
            .field(
                format!("extmap-{}", webrtc::REPORTS_ID),
                webrtc::REPORTS_URI,
            )
            .build();
        let payloader =
            "rtph264pay aggregate-mode=zero-latency pt=96 mtu=1200 auto-header-extension=true";
        let track = Self::new(
            tee,
            bin,
            webrtc,
            &format!("{VIDEO_QUEUE} ! {payloader} ! identity name=packets"),
            &caps,
        )?;
        let packets = bin.by_name("packets").context("pacotes")?;
        let frames = bin.by_name("frames").context("quadros")?;
        spread_packets(&packets, &frames, bitrate.clone())?;
        Ok(track)
    }

    pub fn sound(tee: &gst::Element, bin: &gst::Bin, webrtc: &gst::Element) -> Result<Self> {
        let caps = gst::Caps::builder("application/x-rtp")
            .field("media", "audio")
            .field("encoding-name", "OPUS")
            .field("payload", 111i32)
            .field("clock-rate", 48_000i32)
            .build();
        let payloader = "rtpopuspay pt=111 mtu=1200";
        Self::new(
            tee,
            bin,
            webrtc,
            &format!("{SOUND_QUEUE} ! {payloader}"),
            &caps,
        )
    }

    fn new(
        tee: &gst::Element,
        bin: &gst::Bin,
        webrtc: &gst::Element,
        payloading: &str,
        caps: &gst::Caps,
    ) -> Result<Self> {
        let chain = gst::parse::bin_from_description(
            &format!("{payloading} ! capsfilter caps=\"{caps}\""),
            true,
        )?;
        bin.add(&chain)?;
        chain.link_pads(Some("src"), webrtc, Some("sink_%u"))?;
        let input = gst::GhostPad::builder_with_target(&chain.static_pad("sink").context("pad")?)?
            .name(format!("sink-{}", chain.name()))
            .build();
        bin.add_pad(&input)?;
        Ok(Self {
            tee: tee.clone(),
            tee_pad: tee.request_pad_simple("src_%u").context("pad")?,
            input: input.upcast(),
            rtp: chain.static_pad("src").context("pad")?,
        })
    }

    pub fn start(&self) -> Result<()> {
        self.tee_pad.link(&self.input)?;
        Ok(())
    }

    pub fn stop(&self) {
        let (unlinked_tx, unlinked) = channel();
        let input = self.input.clone();
        self.tee_pad
            .add_probe(gst::PadProbeType::IDLE, move |pad, _| {
                let _ = pad.unlink(&input);
                let _ = unlinked_tx.send(());
                gst::PadProbeReturn::Remove
            });
        let _ = unlinked.recv_timeout(UNLINK_TIMEOUT);
    }

    pub fn release(&self) {
        self.tee.release_request_pad(&self.tee_pad);
    }
}
