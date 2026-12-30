use anyhow::{Context, Result};
use gst::prelude::*;

pub const BIN: &str = "sound";
const QUEUE: &str = "sound-queue";
const VOLUME: &str = "sound-volume";

#[cfg(target_os = "linux")]
const OUTPUT: &str = "pulsesink client-name=\"WA Sharing\" buffer-time=40000 latency-time=10000";
#[cfg(windows)]
const OUTPUT: &str = "wasapi2sink low-latency=true";

pub fn output() -> gst::Element {
    match open_output() {
        Ok(output) => output,
        Err(error) => {
            eprintln!("som: {error:#}");
            silent_output()
        }
    }
}

pub fn is_available() -> bool {
    let opened = open_output();
    if let Ok(output) = &opened {
        let _ = output.set_state(gst::State::Null);
    }
    opened.is_ok()
}

fn open_output() -> Result<gst::Element> {
    let output = gst::parse::launch(OUTPUT)?;
    let opened = output.set_state(gst::State::Ready);
    if opened.is_err() {
        let _ = output.set_state(gst::State::Null);
    }
    opened.context("Nenhuma saída de som disponível.")?;
    Ok(output)
}

fn silent_output() -> gst::Element {
    gst::ElementFactory::make("fakesink")
        .property("sync", true)
        .build()
        .expect("fakesink faz parte do GStreamer")
}

pub fn play(
    pipeline: &gst::Pipeline,
    pad: &gst::Pad,
    output: &gst::Element,
    volume: f64,
) -> Result<()> {
    let description = format!(
        "queue name={QUEUE} max-size-time=500000000 leaky=downstream ! rtpopusdepay \
         ! opusdec plc=true ! audioconvert ! audioresample \
         ! volume name={VOLUME} volume={volume}"
    );
    let bin = gst::parse::bin_from_description_with_name(&description, false, BIN)?;
    let queue = bin.by_name(QUEUE).context("queue")?;
    let input = gst::GhostPad::with_target(&queue.static_pad("sink").context("pad")?)?;
    bin.add_pad(&input)?;
    bin.add(output)?;
    bin.by_name(VOLUME).context("volume")?.link(output)?;
    keep_failures_inside(&queue.static_pad("src").context("pad")?);
    pipeline.add(&bin)?;
    bin.sync_state_with_parent()?;
    pad.link(&input)?;
    Ok(())
}

pub fn release_output(pipeline: &gst::Pipeline, output: &gst::Element) {
    let Some(bin) = pipeline
        .by_name(BIN)
        .and_then(|bin| bin.downcast::<gst::Bin>().ok())
    else {
        return;
    };
    let _ = bin.set_state(gst::State::Null);
    let _ = bin.remove(output);
    let _ = pipeline.remove(&bin);
}

fn keep_failures_inside(pad: &gst::Pad) {
    pad.add_probe(gst::PadProbeType::BUFFER, |pad, info| {
        let Some(gst::PadProbeData::Buffer(buffer)) = info.data.take() else {
            return gst::PadProbeReturn::Ok;
        };
        if let Some(next) = pad.peer() {
            let _ = next.chain(buffer);
        }
        info.flow_res = Ok(gst::FlowSuccess::Ok);
        gst::PadProbeReturn::Handled
    });
}

pub fn set_volume(pipeline: &gst::Pipeline, volume: f64) {
    if let Some(element) = pipeline.by_name(VOLUME) {
        element.set_property("volume", volume);
    }
}

pub fn is_sound(pad: &gst::Pad) -> bool {
    pad.current_caps()
        .or_else(|| Some(pad.query_caps(None)))
        .and_then(|caps| caps.structure(0)?.get::<String>("media").ok())
        .is_some_and(|media| media == "audio")
}
