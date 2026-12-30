use super::sound::Failures;
use crate::{Events, MediaEvent, bus};
use anyhow::{Context, Result};
use gst::prelude::*;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{Sender, channel},
    },
    thread,
    time::Duration,
};

const CAPTURE_ENDED: &str = "capture-ended";
const SOURCE_CHANGED: &str = "source-changed";
const SWITCH_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CONSECUTIVE_FAILURES: u32 = 5;
const HEALTHY_FRAMES: u64 = 30;
const RESTART_DELAY: Duration = Duration::from_millis(150);

pub fn attach(pipeline: &gst::Pipeline, source: &str) -> Result<gst::Bin> {
    let description = format!(
        "{source} ! queue name=capture leaky=downstream \
         max-size-buffers=2 max-size-bytes=0 max-size-time=0"
    );
    let capture = gst::parse::bin_from_description(&description, true)?;
    let queue = capture.by_name("capture").context("queue")?;
    drop_stale_frames(&queue.static_pad("sink").context("pad")?);

    let output = capture.static_pad("src").context("pad")?;
    turn_end_into_restart(&capture, &output);
    pipeline.add(&capture)?;
    let rate = pipeline.by_name("rate").context("videorate")?;
    output.link(&rate.static_pad("sink").context("pad")?)?;
    Ok(capture)
}

fn turn_end_into_restart(capture: &gst::Bin, output: &gst::Pad) {
    let capture = capture.downgrade();
    output.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
        let ended = info
            .event()
            .is_some_and(|event| event.type_() == gst::EventType::Eos);
        if !ended {
            return gst::PadProbeReturn::Ok;
        }
        if let Some(capture) = capture.upgrade() {
            let notice = gst::Structure::new_empty(CAPTURE_ENDED);
            let message = gst::message::Application::builder(notice)
                .src(&capture)
                .build();
            let _ = capture.post_message(message);
        }
        gst::PadProbeReturn::Drop
    });
}

fn drop_stale_frames(pad: &gst::Pad) {
    pad.add_probe(gst::PadProbeType::BUFFER, |pad, info| {
        let is_stale = info
            .buffer()
            .is_some_and(|buffer| does_not_fit(buffer, pad.current_caps()));
        if is_stale {
            gst::PadProbeReturn::Drop
        } else {
            gst::PadProbeReturn::Ok
        }
    });
}

fn does_not_fit(buffer: &gst::BufferRef, caps: Option<gst::Caps>) -> bool {
    let Some(meta) = buffer.meta::<gst_video::VideoMeta>() else {
        return false;
    };
    let Some((width, height)) = caps.as_deref().and_then(announced_size) else {
        return false;
    };
    let (frame_width, frame_height) = (meta.width() as i32, meta.height() as i32);
    let is_smaller = frame_width < width || frame_height < height;
    let is_different = (frame_width, frame_height) != (width, height);
    let is_cropped = buffer.meta::<gst_video::VideoCropMeta>().is_some();
    is_smaller || (is_different && !is_cropped)
}

fn announced_size(caps: &gst::CapsRef) -> Option<(i32, i32)> {
    let structure = caps.structure(0)?;
    Some((structure.get("width").ok()?, structure.get("height").ok()?))
}

pub fn renegotiate_memory_on_resize(pipeline: &gst::Pipeline) -> Result<()> {
    let Some(convert) = pipeline.by_name("convert") else {
        return Ok(());
    };
    let negotiated = Mutex::new(None);
    let input = convert.static_pad("sink").context("pad")?;
    input.add_probe(gst::PadProbeType::BUFFER, move |pad, _| {
        let current = pad.current_caps();
        let mut negotiated = negotiated.lock().unwrap();
        if *negotiated != current {
            if let Some(caps) = &current {
                pad.query(&mut gst::query::Allocation::new(Some(caps), true));
            }
            *negotiated = current;
        }
        gst::PadProbeReturn::Ok
    });
    Ok(())
}

#[derive(Clone, Default)]
pub struct Switcher(Arc<Mutex<Option<Switch>>>);

struct Switch {
    source: String,
    done: Sender<()>,
}

impl Switcher {
    pub fn switch(&self, pipeline: &gst::Pipeline, source: &str) -> Result<()> {
        let (done, finished) = channel();
        *self.0.lock().unwrap() = Some(Switch {
            source: source.into(),
            done,
        });
        let notice = gst::Structure::new_empty(SOURCE_CHANGED);
        let message = gst::message::Application::builder(notice)
            .src(pipeline)
            .build();
        bus::of(pipeline).post(message)?;
        finished
            .recv_timeout(SWITCH_TIMEOUT)
            .context("A troca não funcionou. A transmissão pode ter terminado.")
    }

    fn take(&self) -> Option<Switch> {
        self.0.lock().unwrap().take()
    }
}

enum Incident {
    None,
    SourceChanged,
    CaptureLost,
    EncoderFailed,
}

pub struct Supervisor {
    pipeline: gst::glib::WeakRef<gst::Pipeline>,
    capture: gst::Bin,
    source: String,
    switcher: Switcher,
    frames: Arc<AtomicU64>,
    sound_failures: Failures,
    events: Events,
    failures: u32,
    frames_at_last_failure: u64,
}

impl Supervisor {
    pub fn spawn(
        pipeline: &gst::Pipeline,
        capture: gst::Bin,
        source: &str,
        switcher: Switcher,
        frames: Arc<AtomicU64>,
        sound_failures: Failures,
        events: Events,
    ) {
        let bus = bus::of(pipeline);
        let mut supervisor = Self {
            pipeline: pipeline.downgrade(),
            capture,
            source: source.to_owned(),
            switcher,
            frames,
            sound_failures,
            events,
            failures: 0,
            frames_at_last_failure: 0,
        };
        thread::spawn(move || supervisor.run(&bus));
    }

    fn run(&mut self, bus: &gst::Bus) {
        for message in bus.iter_timed(gst::ClockTime::NONE) {
            if bus::is_stop(&message) {
                return;
            }
            let keep_running = match self.classify(&message) {
                Incident::None => true,
                Incident::SourceChanged => self.switch(),
                Incident::CaptureLost => self.recover(),
                Incident::EncoderFailed => self.give_up("O codificador de vídeo falhou."),
            };
            if !keep_running {
                return;
            }
        }
    }

    fn classify(&self, message: &gst::Message) -> Incident {
        let from_capture = self.is_from_capture(message);
        match message.view() {
            gst::MessageView::Application(_) if from_capture => Incident::CaptureLost,
            gst::MessageView::Application(application)
                if application
                    .structure()
                    .is_some_and(|notice| notice.name() == SOURCE_CHANGED) =>
            {
                Incident::SourceChanged
            }
            gst::MessageView::Error(error) => {
                bus::log_error(error);
                if from_capture {
                    Incident::CaptureLost
                } else if self.sound_failures.record(message) {
                    Incident::None
                } else if self.is_from_pipeline(message) {
                    Incident::EncoderFailed
                } else {
                    Incident::None
                }
            }
            _ => Incident::None,
        }
    }

    fn is_from_capture(&self, message: &gst::Message) -> bool {
        message.src().is_some_and(|source| {
            source == self.capture.upcast_ref::<gst::Object>()
                || source.has_as_ancestor(&self.capture)
        })
    }

    fn is_from_pipeline(&self, message: &gst::Message) -> bool {
        self.pipeline.upgrade().is_some_and(|pipeline| {
            message
                .src()
                .is_some_and(|source| source.has_as_ancestor(&pipeline))
        })
    }

    fn switch(&mut self) -> bool {
        let Some(switch) = self.switcher.take() else {
            return true;
        };
        self.source = switch.source;
        self.failures = 0;
        let is_open = self.reopen();
        if is_open {
            let _ = switch.done.send(());
        }
        is_open
    }

    fn recover(&mut self) -> bool {
        self.count_failure();
        if self.failures > MAX_CONSECUTIVE_FAILURES {
            return self.give_up("A janela ou tela não está mais disponível.");
        }
        self.reopen()
    }

    fn reopen(&mut self) -> bool {
        let Some(pipeline) = self.pipeline.upgrade() else {
            return false;
        };
        let _ = self.capture.set_state(gst::State::Null);
        let _ = pipeline.remove(&self.capture);
        thread::sleep(RESTART_DELAY);
        let stopped_meanwhile = pipeline.current_state() == gst::State::Null;
        if stopped_meanwhile {
            return false;
        }

        match attach(&pipeline, &self.source) {
            Ok(capture) => {
                let _ = capture.sync_state_with_parent();
                self.capture = capture;
                true
            }
            Err(error) => {
                eprintln!("captura: {error:#}");
                self.give_up("A captura não pôde ser reaberta.")
            }
        }
    }

    fn count_failure(&mut self) {
        let frames = self.frames.load(Ordering::Relaxed);
        let was_healthy = frames > self.frames_at_last_failure + HEALTHY_FRAMES;
        self.failures = if was_healthy { 1 } else { self.failures + 1 };
        self.frames_at_last_failure = frames;
    }

    fn give_up(&self, reason: &str) -> bool {
        let _ = self.events.send(MediaEvent::Ended(Some(reason.into())));
        false
    }
}
