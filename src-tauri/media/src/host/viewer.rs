use super::{bitrate::Bitrate, track::Track};
use crate::{Events, PeerState, arrivals::Arrivals, webrtc};
use anyhow::{Context, Result};
use gst::prelude::*;
use gst_webrtc::{WebRTCRTPTransceiver, WebRTCRTPTransceiverDirection};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{sync::mpsc, time::timeout};

const VIDEO_TRACK: i32 = 0;
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const SILENCE_LIMIT: Duration = Duration::from_secs(20);

pub struct Viewer {
    pub webrtc: gst::Element,
    arrivals: Arrivals,
    bin: gst::Bin,
    tracks: Vec<Track>,
}

pub struct Negotiation {
    webrtc: gst::Element,
    bin: gst::Bin,
    tracks: Vec<Track>,
    ready: mpsc::UnboundedReceiver<()>,
}

impl Viewer {
    pub fn add(
        pipeline: &gst::Pipeline,
        video: &gst::Element,
        sound: Option<&gst::Element>,
        id: u64,
        bitrate: &Bitrate,
        events: Events,
    ) -> Result<(Self, Negotiation)> {
        let webrtc = webrtc::new_element(id, events)?;
        let arrivals = Arrivals::watch(&webrtc);
        let bin = gst::Bin::new();
        bin.add(&webrtc)?;
        let mut tracks = vec![Track::video(video, &bin, &webrtc, bitrate)?];
        if let Some(sound) = sound {
            tracks.push(Track::sound(sound, &bin, &webrtc)?);
        }
        drop_until_connected(&webrtc, &tracks);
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
        let viewer = Self {
            webrtc: webrtc.clone(),
            arrivals,
            bin: bin.clone(),
            tracks: tracks.clone(),
        };
        let negotiation = Negotiation {
            webrtc,
            bin,
            tracks,
            ready,
        };
        Ok((viewer, negotiation))
    }

    pub fn is_connected(&self) -> bool {
        webrtc::connection_state(&self.webrtc) == PeerState::Connected
    }

    pub fn is_gone(&self) -> bool {
        self.is_connected() && self.arrivals.silence() > SILENCE_LIMIT
    }

    pub fn remove(self, pipeline: &gst::Pipeline) {
        for track in &self.tracks {
            track.stop();
        }
        let _ = self.bin.set_state(gst::State::Null);
        let _ = pipeline.remove(&self.bin);
        for track in &self.tracks {
            track.release();
        }
    }
}

impl Negotiation {
    pub async fn create_offer(mut self) -> Result<String> {
        self.bin.sync_state_with_parent()?;
        for track in &self.tracks {
            track.start()?;
        }
        timeout(FIRST_FRAME_TIMEOUT, self.ready.recv())
            .await
            .context("A captura não enviou imagem.")?;
        webrtc::create_offer(&self.webrtc).await
    }
}

fn drop_until_connected(webrtc: &gst::Element, tracks: &[Track]) {
    let connected = Arc::new(AtomicBool::new(false));
    let on_change = connected.clone();
    webrtc.connect_notify(Some("connection-state"), move |webrtc, _| {
        if webrtc::connection_state(webrtc) == PeerState::Connected {
            on_change.store(true, Ordering::Relaxed);
        }
    });
    let media = gst::PadProbeType::BUFFER | gst::PadProbeType::BUFFER_LIST;
    for track in tracks {
        let connected = connected.clone();
        track.rtp.add_probe(media, move |_, _| {
            if connected.load(Ordering::Relaxed) {
                gst::PadProbeReturn::Remove
            } else {
                gst::PadProbeReturn::Drop
            }
        });
    }
}

fn send_only(webrtc: &gst::Element) {
    let mut index = 0;
    while let Some(transceiver) =
        webrtc.emit_by_name::<Option<WebRTCRTPTransceiver>>("get-transceiver", &[&index])
    {
        transceiver.set_property("direction", WebRTCRTPTransceiverDirection::Sendonly);
        transceiver.set_property("do-nack", index == VIDEO_TRACK);
        index += 1;
    }
}
