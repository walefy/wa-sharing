use super::{Check, Subject};

const REQUIRED_ELEMENTS: &[&str] = &[
    "webrtcbin",
    "nicesrc",
    "dtlssrtpenc",
    "srtpenc",
    "rtph264pay",
    "h264parse",
    "videorate",
];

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
    let is_complete = REQUIRED_ELEMENTS
        .iter()
        .all(|element| gst::ElementFactory::find(element).is_some());
    if is_complete {
        subject.ok("Completos")
    } else {
        subject.fail(
            "Incompletos",
            "Faltam componentes de vídeo. Extraia o app de novo, com todos os arquivos.",
        )
    }
}
