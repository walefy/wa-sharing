use anyhow::{Context, Result};
use gst::prelude::*;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const STALL: Duration = Duration::from_millis(200);
const REQUEST_INTERVAL: Duration = Duration::from_millis(300);

pub fn ask_again_for_a_full_image(packets: &gst::Pad, frames: &gst::Element) -> Result<()> {
    let last_frame = Arc::new(Mutex::new(Instant::now()));
    let media = gst::PadProbeType::BUFFER | gst::PadProbeType::BUFFER_LIST;

    let arrived = last_frame.clone();
    frames
        .static_pad("src")
        .context("pad")?
        .add_probe(media, move |_, _| {
            *arrived.lock().unwrap() = Instant::now();
            gst::PadProbeReturn::Ok
        });

    let last_request = Mutex::new(Instant::now());
    packets.add_probe(media, move |pad, _| {
        let is_stalled = last_frame.lock().unwrap().elapsed() > STALL;
        let mut last_request = last_request.lock().unwrap();
        if is_stalled && last_request.elapsed() > REQUEST_INTERVAL {
            *last_request = Instant::now();
            pad.push_event(
                gst_video::UpstreamForceKeyUnitEvent::builder()
                    .all_headers(true)
                    .build(),
            );
        }
        gst::PadProbeReturn::Ok
    });
    Ok(())
}
