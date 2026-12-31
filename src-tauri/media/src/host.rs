mod bitrate;
mod capture;
mod pacing;
mod sound;
#[cfg(all(test, target_os = "linux"))]
mod tests;
mod track;
mod viewer;

use crate::{Events, Quality, best_encoder, bus, webrtc};
use anyhow::{Context, Result, anyhow};
use bitrate::Bitrate;
use capture::Switcher;
use gst::prelude::*;
use gst_webrtc::WebRTCSDPType;
use sound::Sound;
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};
use viewer::Viewer;

pub struct Host {
    pipeline: gst::Pipeline,
    tee: gst::Element,
    viewers: Mutex<HashMap<u64, Viewer>>,
    bitrate: Bitrate,
    sound: Sound,
    switcher: Switcher,
    frames: Arc<AtomicU64>,
    bytes: Arc<AtomicU64>,
    last_sample: Mutex<Sample>,
    events: Events,
}

struct Sample {
    at: Instant,
    frames: u64,
    bytes: u64,
}

impl Host {
    pub fn start(source: &str, quality: Quality, events: Events) -> Result<Self> {
        let pipeline = encoding_pipeline(quality)?;
        pipeline.use_clock(Some(&gst::SystemClock::obtain()));
        capture::renegotiate_memory_on_resize(&pipeline)?;
        let capture = capture::attach(&pipeline, source)?;
        let encoder = pipeline.by_name("encoder").context("encoder")?;
        let host = Self {
            bitrate: Bitrate::new(encoder, quality),
            sound: Sound::of(&pipeline).context("som")?,
            switcher: Switcher::default(),
            tee: pipeline.by_name("out").context("tee")?,
            pipeline,
            viewers: Mutex::default(),
            frames: Arc::default(),
            bytes: Arc::default(),
            last_sample: Mutex::new(Sample {
                at: Instant::now(),
                frames: 0,
                bytes: 0,
            }),
            events: events.clone(),
        };
        host.count_output()?;
        capture::Supervisor::spawn(
            &host.pipeline,
            capture,
            source,
            host.switcher.clone(),
            host.frames.clone(),
            host.sound.failures.clone(),
            events,
        );
        host.pipeline
            .set_state(gst::State::Playing)
            .context("Não foi possível iniciar a captura.")?;
        Ok(host)
    }

    pub fn set_sound_inputs(&self, sources: &[String]) {
        self.sound.set_inputs(sources);
    }

    pub fn switch_source(&self, source: &str) -> Result<()> {
        self.switcher.switch(&self.pipeline, source)
    }

    pub fn is_capturing_sound(&self) -> bool {
        self.sound.is_capturing()
    }

    fn count_output(&self) -> Result<()> {
        let (frames, bytes) = (self.frames.clone(), self.bytes.clone());
        let input = self.tee.static_pad("sink").context("pad")?;
        input.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
            if let Some(buffer) = info.buffer() {
                frames.fetch_add(1, Ordering::Relaxed);
                bytes.fetch_add(buffer.size() as u64, Ordering::Relaxed);
            }
            gst::PadProbeReturn::Ok
        });
        Ok(())
    }

    pub fn fps_and_mbps(&self) -> (f64, f64) {
        let current = Sample {
            at: Instant::now(),
            frames: self.frames.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
        };
        let mut last = self.last_sample.lock().unwrap();
        let seconds = (current.at - last.at).as_secs_f64().max(0.001);
        let frames = (current.frames - last.frames) as f64;
        let megabits = (current.bytes - last.bytes) as f64 * 8.0 / 1e6;
        *last = current;
        (frames / seconds, megabits / seconds)
    }

    pub async fn offer(&self, id: u64, hears_sound: bool) -> Result<String> {
        let (viewer, negotiation) = Viewer::add(
            &self.pipeline,
            &self.tee,
            hears_sound.then_some(&self.sound.tee),
            id,
            &self.bitrate,
            self.events.clone(),
        )?;
        self.bitrate.add(id);
        self.viewers.lock().unwrap().insert(id, viewer);
        let offer = negotiation.create_offer().await;
        if offer.is_err() {
            self.remove(id);
        }
        offer
    }

    pub async fn answer(&self, id: u64, sdp: &str) -> Result<()> {
        let webrtc = self
            .viewers
            .lock()
            .unwrap()
            .get(&id)
            .map(|viewer| viewer.webrtc.clone())
            .context("Essa entrada expirou.")?;
        webrtc::set_remote(&webrtc, WebRTCSDPType::Answer, sdp).await
    }

    pub fn viewer_count(&self) -> usize {
        self.viewers.lock().unwrap().len()
    }

    pub fn has_viewer(&self, id: u64) -> bool {
        self.viewers.lock().unwrap().contains_key(&id)
    }

    pub fn is_connected(&self, id: u64) -> bool {
        self.viewers
            .lock()
            .unwrap()
            .get(&id)
            .is_some_and(Viewer::is_connected)
    }

    pub fn remove_gone_viewers(&self) {
        let viewers = self.viewers.lock().unwrap();
        let gone = viewers.iter().filter(|(_, viewer)| viewer.is_gone());
        let gone: Vec<u64> = gone.map(|(id, _)| *id).collect();
        drop(viewers);
        for id in gone {
            self.remove(id);
        }
    }

    pub fn request_keyframe(&self) {
        if let Some(input) = self.tee.static_pad("sink") {
            let request = gst_video::UpstreamForceKeyUnitEvent::builder()
                .all_headers(true)
                .build();
            input.push_event(request);
        }
    }

    pub fn remove(&self, id: u64) {
        self.bitrate.remove(id);
        let viewer = self.viewers.lock().unwrap().remove(&id);
        if let Some(viewer) = viewer {
            viewer.remove(&self.pipeline);
        }
    }

    pub fn stop(&self) {
        bus::shut_down(&self.pipeline);
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop();
    }
}

fn encoding_pipeline(quality: Quality) -> Result<gst::Pipeline> {
    let encoder = best_encoder().context("Nenhum codificador de vídeo funcionou neste PC.")?;
    let description = format!(
        "videorate name=rate skip-to-first=true ! video/x-raw(ANY),framerate={}/1 \
         ! {} \
         ! h264parse config-interval=-1 \
         ! video/x-h264,stream-format=byte-stream,alignment=au \
         ! tee name=out allow-not-linked=true {}",
        quality.fps,
        encoder.encoder_pipeline(quality),
        sound::description()
    );
    gst::parse::launch(&description)?
        .downcast()
        .map_err(|_| anyhow!("pipeline inválida"))
}
