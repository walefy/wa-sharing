use crate::Quality;
use anyhow::{Context, Result, anyhow};
use gst::prelude::*;
use std::{
    iter,
    sync::OnceLock,
    time::{Duration, Instant},
};

const BENCHMARK_FRAMES: u32 = 180;

struct Encoder {
    name: &'static str,
    gpu: bool,
    convert: &'static str,
    format: &'static str,
    encode: &'static str,
}

#[cfg(target_os = "linux")]
const ENCODERS: &[Encoder] = &[
    Encoder {
        name: "VA-API",
        gpu: true,
        convert: "vapostproc name=convert",
        format: "video/x-raw(memory:VAMemory),format=NV12,colorimetry=2:3:7:1",
        encode: "vah264enc rate-control=cbr bitrate={kbps} key-int-max={gop} b-frames=0 ref-frames=1 target-usage=6",
    },
    Encoder {
        name: "NVENC",
        gpu: true,
        convert: "videoconvertscale n-threads=4",
        format: "video/x-raw,format=NV12",
        encode: "nvh264enc bitrate={kbps} gop-size={gop} rc-mode=cbr zerolatency=true",
    },
    Encoder {
        name: "x264",
        gpu: false,
        convert: "videoconvertscale n-threads=4",
        format: "video/x-raw,format=I420",
        encode: "x264enc tune=zerolatency speed-preset=ultrafast bitrate={kbps} key-int-max={gop}",
    },
];

#[cfg(windows)]
const ENCODERS: &[Encoder] = &[
    Encoder {
        name: "NVENC",
        gpu: true,
        convert: "d3d11convert",
        format: "video/x-raw(memory:D3D11Memory),format=NV12",
        encode: "nvd3d11h264enc bitrate={kbps} gop-size={gop} rc-mode=cbr zerolatency=true",
    },
    Encoder {
        name: "AMF",
        gpu: true,
        convert: "d3d11convert",
        format: "video/x-raw(memory:D3D11Memory),format=NV12",
        encode: "amfh264enc bitrate={kbps} gop-size={gop} rate-control=cbr usage=low-latency",
    },
    Encoder {
        name: "Quick Sync",
        gpu: true,
        convert: "d3d11convert",
        format: "video/x-raw(memory:D3D11Memory),format=NV12",
        encode: "qsvh264enc bitrate={kbps} gop-size={gop} rate-control=cbr low-latency=true",
    },
    Encoder {
        name: "Media Foundation",
        gpu: true,
        convert: "d3d11convert",
        format: "video/x-raw(memory:D3D11Memory),format=NV12",
        encode: "mfh264enc bitrate={kbps} gop-size={gop} rc-mode=cbr low-latency=true bframes=0",
    },
    Encoder {
        name: "x264",
        gpu: false,
        convert: "d3d11download ! videoconvertscale n-threads=4",
        format: "video/x-raw,format=I420",
        encode: "x264enc tune=zerolatency speed-preset=ultrafast bitrate={kbps} key-int-max={gop}",
    },
];

#[cfg(target_os = "linux")]
const DECODERS: &[&str] = &["vah264dec", "nvh264dec", "avdec_h264"];
#[cfg(windows)]
const DECODERS: &[&str] = &["d3d11h264dec", "avdec_h264"];

#[cfg(target_os = "linux")]
const TEST_UPLOAD: &str = "";
#[cfg(windows)]
const TEST_UPLOAD: &str = "! d3d11upload";

impl Encoder {
    fn is_available(&self) -> bool {
        let name = self.encode.split_whitespace().next().unwrap_or_default();
        gst::ElementFactory::find(name).is_some()
    }

    fn pipeline(&self, quality: Quality) -> String {
        let Self {
            convert, format, ..
        } = self;
        let (width, height) = (quality.width(), quality.height);
        let encode = supported_options(self.encode)
            .replace("{kbps}", &quality.kbps.to_string())
            .replace("{gop}", &quality.keyframe_interval().to_string());
        format!(
            "{convert} add-borders=true \
             ! {format},width={width},height={height},pixel-aspect-ratio=1/1 \
             ! {encode} name=encoder"
        )
    }
}

fn supported_options(encode: &str) -> String {
    let (name, options) = encode.split_once(' ').unwrap_or((encode, ""));
    let Ok(encoder) = gst::ElementFactory::make(name).build() else {
        return encode.to_owned();
    };
    let supported = options.split_whitespace().filter(|option| {
        option
            .split_once('=')
            .is_some_and(|(property, _)| encoder.has_property(property))
    });
    iter::once(name)
        .chain(supported)
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Debug)]
pub struct Benchmark {
    index: usize,
    pub name: &'static str,
    pub gpu: bool,
    pub fps: f64,
    pub failures: Vec<String>,
}

impl Benchmark {
    pub(crate) fn encoder_pipeline(&self, quality: Quality) -> String {
        ENCODERS[self.index].pipeline(quality)
    }
}

pub fn best_encoder() -> Option<Benchmark> {
    static CACHE: OnceLock<Option<Benchmark>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let mut failures = vec![];
            for (index, encoder) in ENCODERS.iter().enumerate() {
                if !encoder.is_available() {
                    continue;
                }
                match measure_encoder(encoder) {
                    Ok(fps) => {
                        return Some(Benchmark {
                            index,
                            name: encoder.name,
                            gpu: encoder.gpu,
                            fps,
                            failures,
                        });
                    }
                    Err(error) => failures.push(format!("{}: {error}", encoder.name)),
                }
            }
            None
        })
        .clone()
}

pub fn best_decoder() -> Option<&'static str> {
    static CACHE: OnceLock<Option<&str>> = OnceLock::new();
    *CACHE.get_or_init(|| {
        let encoder = best_encoder()?;
        DECODERS
            .iter()
            .copied()
            .find(|decoder| can_decode(decoder, &encoder))
    })
}

fn measure_encoder(encoder: &Encoder) -> Result<f64> {
    let quality = Quality::STANDARD;
    let pipeline = format!(
        "{} ! {} ! fakesink sync=false",
        test_video(BENCHMARK_FRAMES, quality),
        encoder.pipeline(quality)
    );
    let elapsed = run_to_end(&pipeline, Duration::from_secs(12))?;
    Ok(f64::from(BENCHMARK_FRAMES) / elapsed.as_secs_f64())
}

fn can_decode(decoder: &str, encoder: &Benchmark) -> bool {
    let quality = Quality {
        height: 720,
        fps: 30,
        ..Quality::STANDARD
    };
    let pipeline = format!(
        "{} ! {} ! h264parse ! {decoder} ! fakesink sync=false",
        test_video(30, quality),
        encoder.encoder_pipeline(quality)
    );
    run_to_end(&pipeline, Duration::from_secs(8)).is_ok()
}

fn test_video(frames: u32, quality: Quality) -> String {
    format!(
        "videotestsrc num-buffers={frames} \
         ! video/x-raw,format=NV12,width={},height={},framerate={}/1 {TEST_UPLOAD}",
        quality.width(),
        quality.height,
        quality.fps
    )
}

fn run_to_end(description: &str, limit: Duration) -> Result<Duration> {
    let pipeline = gst::parse::launch(description)?;
    let result = play_to_end(&pipeline, limit);
    let _ = pipeline.set_state(gst::State::Null);
    result
}

fn play_to_end(pipeline: &gst::Element, limit: Duration) -> Result<Duration> {
    let bus = pipeline.bus().context("pipeline sem bus")?;
    let started = Instant::now();
    pipeline.set_state(gst::State::Playing)?;
    let limit = gst::ClockTime::from_mseconds(limit.as_millis() as u64);
    let message = bus
        .timed_pop_filtered(limit, &[gst::MessageType::Eos, gst::MessageType::Error])
        .context("tempo esgotado")?;
    if let gst::MessageView::Error(error) = message.view() {
        return Err(anyhow!("{}", error.error()));
    }
    Ok(started.elapsed())
}

pub(crate) fn to_rgb(decoder: &str) -> &'static str {
    if decoder.starts_with("va") {
        "vapostproc ! video/x-raw,format=BGRx,colorimetry=1:1:5:1"
    } else {
        "videoconvert n-threads=4 ! video/x-raw,format=BGRx"
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn unknown_option_does_not_disable_the_encoder() {
        gst::init().unwrap();
        let options = supported_options("x264enc bitrate={kbps} made-up=true tune=zerolatency");
        assert_eq!(options, "x264enc bitrate={kbps} tune=zerolatency");
    }

    #[test]
    fn every_option_exists_in_available_encoders() {
        gst::init().unwrap();
        for encoder in ENCODERS.iter().filter(|encoder| encoder.is_available()) {
            assert_eq!(supported_options(encoder.encode), encoder.encode);
        }
    }
}
