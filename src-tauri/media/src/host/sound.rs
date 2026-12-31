use crate::bus;
use anyhow::{Context, Result};
use gst::{glib::GString, prelude::*};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const MIXER: &str = "sound-mixer";
const SILENCE_INPUT: &str = "sink_0";
const OUTPUT: &str = "sound-out";
const INPUT_PREFIX: &str = "sound-input";
const FORMAT: &str = "audio/x-raw,format=F32LE,layout=interleaved,rate=48000,channels=2";

#[derive(Clone, Default)]
pub struct Failures(Arc<Mutex<HashSet<GString>>>);

pub struct Sound {
    pipeline: gst::Pipeline,
    mixer: gst::Element,
    pub tee: gst::Element,
    inputs: Mutex<HashMap<String, Input>>,
    pub failures: Failures,
}

struct Input {
    bin: gst::Bin,
    mixer_pad: gst::Pad,
}

pub fn description() -> String {
    format!(
        "audiotestsrc is-live=true wave=silence samplesperbuffer=480 ! {FORMAT} \
         ! audiomixer name={MIXER} latency=20000000 output-buffer-duration=10000000 \
         ! {FORMAT} ! audioconvert ! audio/x-raw,format=S16LE \
         ! opusenc bitrate=128000 bitrate-type=constrained-vbr frame-size=10 \
         ! tee name={OUTPUT} allow-not-linked=true"
    )
}

impl Sound {
    pub fn of(pipeline: &gst::Pipeline) -> Option<Self> {
        let mixer = pipeline.by_name(MIXER)?;
        ignore_silent_inputs_once_started(&mixer)?;
        Some(Self {
            pipeline: pipeline.clone(),
            mixer,
            tee: pipeline.by_name(OUTPUT)?,
            inputs: Mutex::default(),
            failures: Failures::default(),
        })
    }

    pub fn set_inputs(&self, wanted: &[String]) {
        let mut inputs = self.inputs.lock().unwrap();
        let unwanted: Vec<Input> = inputs
            .extract_if(|source, input| !wanted.contains(source) || self.has_stopped(input))
            .map(|(_, input)| input)
            .collect();
        for input in unwanted {
            self.disconnect(input);
        }
        for source in wanted {
            if inputs.contains_key(source) {
                continue;
            }
            match self.connect(source) {
                Ok(input) => {
                    inputs.insert(source.clone(), input);
                }
                Err(error) => eprintln!("som: {error:#}"),
            }
        }
    }

    pub fn is_capturing(&self) -> bool {
        let inputs = self.inputs.lock().unwrap();
        inputs.values().any(|input| !self.has_stopped(input))
    }

    fn has_stopped(&self, input: &Input) -> bool {
        self.failures.contains(&input.bin.name())
            || input.mixer_pad.pad_flags().contains(gst::PadFlags::EOS)
    }

    fn connect(&self, source: &str) -> Result<Input> {
        let description = format!(
            "{source} ! queue leaky=downstream max-size-time=200000000 max-size-buffers=0 \
             max-size-bytes=0 ! audioconvert ! audioresample ! capsfilter caps={FORMAT}"
        );
        let bin = gst::parse::bin_from_description(&description, true)?;
        bin.set_property("name", format!("{INPUT_PREFIX}-{}", bin.name()));
        self.pipeline.add(&bin)?;
        let mixer_pad = self.mixer.request_pad_simple("sink_%u").context("pad")?;
        let input = Input { bin, mixer_pad };
        match start(&input) {
            Ok(()) => Ok(input),
            Err(error) => {
                self.disconnect(input);
                Err(error)
            }
        }
    }

    fn disconnect(&self, input: Input) {
        let _ = input.bin.set_state(gst::State::Null);
        let _ = self.pipeline.remove(&input.bin);
        self.mixer.release_request_pad(&input.mixer_pad);
        self.failures.forget(&input.bin.name());
    }
}

fn ignore_silent_inputs_once_started(mixer: &gst::Element) -> Option<()> {
    let silence = mixer.static_pad(SILENCE_INPUT)?;
    let mixer = mixer.downgrade();
    let first_was_queued = AtomicBool::new(false);
    silence.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
        if !first_was_queued.swap(true, Ordering::Relaxed) {
            return gst::PadProbeReturn::Ok;
        }
        if let Some(mixer) = mixer.upgrade() {
            mixer.set_property("ignore-inactive-pads", true);
        }
        gst::PadProbeReturn::Remove
    })?;
    Some(())
}

fn start(input: &Input) -> Result<()> {
    let output = input.bin.static_pad("src").context("pad")?;
    output.link(&input.mixer_pad)?;
    input.bin.sync_state_with_parent()?;
    Ok(())
}

impl Failures {
    pub fn record(&self, message: &gst::Message) -> bool {
        let failed = bus::source_within(message, INPUT_PREFIX);
        let is_from_sound = failed.is_some();
        self.0.lock().unwrap().extend(failed);
        is_from_sound
    }

    fn contains(&self, name: &GString) -> bool {
        self.0.lock().unwrap().contains(name)
    }

    fn forget(&self, name: &GString) {
        self.0.lock().unwrap().remove(name);
    }
}
