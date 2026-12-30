use crate::{Events, MediaEvent};
use gst::{glib::GString, prelude::*};
use std::{thread, time::Duration};

const STOP: &str = "stop";
const STOP_NOTICE_TIME: Duration = Duration::from_millis(20);

pub fn of(pipeline: &gst::Pipeline) -> gst::Bus {
    pipeline.bus().expect("pipeline sempre tem bus")
}

pub fn is_stop(message: &gst::Message) -> bool {
    match message.view() {
        gst::MessageView::Application(application) => application
            .structure()
            .is_some_and(|structure| structure.name() == STOP),
        _ => false,
    }
}

pub fn log_error(error: &gst::message::Error) {
    eprintln!("gstreamer: {} ({:?})", error.error(), error.debug());
}

pub fn report_end(pipeline: &gst::Pipeline, optional: &'static str, events: Events) {
    let bus = of(pipeline);
    let pipeline = pipeline.downgrade();
    thread::spawn(move || {
        for message in bus.iter_timed(gst::ClockTime::NONE) {
            if is_stop(&message) {
                return;
            }
            let reason = match message.view() {
                gst::MessageView::Eos(_) => None,
                gst::MessageView::Latency(_) => {
                    if let Some(pipeline) = pipeline.upgrade() {
                        let _ = pipeline.recalculate_latency();
                    }
                    continue;
                }
                gst::MessageView::Error(error) => {
                    log_error(error);
                    if source_within(&message, optional).is_some() {
                        continue;
                    }
                    Some(error.error().to_string())
                }
                _ => continue,
            };
            let _ = events.send(MediaEvent::Ended(reason));
            return;
        }
    });
}

pub fn source_within(message: &gst::Message, bin_prefix: &str) -> Option<GString> {
    let mut source = message.src().cloned();
    while let Some(object) = source {
        if object.name().starts_with(bin_prefix) {
            return Some(object.name());
        }
        source = object.parent();
    }
    None
}

pub fn shut_down(pipeline: &gst::Pipeline) {
    let stop = gst::message::Application::new(gst::Structure::new_empty(STOP));
    let _ = of(pipeline).post(stop);
    thread::sleep(STOP_NOTICE_TIME);
    let _ = pipeline.set_state(gst::State::Null);
}
