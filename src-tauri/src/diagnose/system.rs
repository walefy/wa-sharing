use super::{Check, Subject};

const REQUIRED_ELEMENTS: &[&str] = &[
    "webrtcbin",
    "nicesrc",
    "dtlssrtpenc",
    "srtpenc",
    "rtph264pay",
    "rtphdrexttwcc",
    "h264parse",
    "videorate",
    "x264enc",
    "avdec_h264",
    "audiotestsrc",
    "audiomixer",
    "audioconvert",
    "audioresample",
    "volume",
    "opusenc",
    "opusdec",
    "rtpopuspay",
    "rtpopusdepay",
];

#[cfg(target_os = "linux")]
const PLATFORM_ELEMENTS: &[&str] = &[
    "pipewiresrc",
    "pulsesink",
    "videoconvertscale",
    "gtkwaylandsink",
    "gtkglsink",
    "glsinkbin",
];
#[cfg(windows)]
const PLATFORM_ELEMENTS: &[&str] = &[
    "d3d11screencapturesrc",
    "wasapi2src",
    "wasapi2sink",
    "d3d11convert",
    "d3d11download",
    "d3d11videosink",
    "videoconvertscale",
];

pub fn app_version() -> Check {
    let subject = Subject {
        area: "Sistema",
        name: "Versão do app",
    };
    subject.ok(env!("CARGO_PKG_VERSION"))
}

pub fn operating_system() -> Check {
    let subject = Subject {
        area: "Sistema",
        name: "Sistema operacional",
    };
    subject.ok(system_name())
}

#[cfg(target_os = "linux")]
fn system_name() -> String {
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map_or("Linux".into(), |name| name.trim_matches('"').into())
}

#[cfg(windows)]
fn system_name() -> String {
    "Windows".into()
}

pub fn app_files() -> Check {
    let subject = Subject {
        area: "Sistema",
        name: "Arquivos do app",
    };
    let missing: Vec<&str> = REQUIRED_ELEMENTS
        .iter()
        .chain(PLATFORM_ELEMENTS)
        .copied()
        .filter(|element| gst::ElementFactory::find(element).is_none())
        .collect();
    if missing.is_empty() {
        subject.ok("Completos")
    } else {
        eprintln!("componentes ausentes: {}", missing.join(", "));
        subject.fail(
            "Incompletos",
            "Faltam componentes de vídeo. Extraia o app de novo, com todos os arquivos.",
        )
    }
}
