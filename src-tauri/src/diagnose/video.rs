use super::{Check, Subject};

const MIN_COMFORTABLE_FPS: f64 = 75.0;
const UPDATE_DRIVER: &str = "Atualize o driver da placa de vídeo.";

pub async fn capture() -> Check {
    let subject = Subject {
        area: "Vídeo",
        name: "Captura de tela",
    };
    if can_capture().await {
        subject.ok("Disponível")
    } else {
        subject.fail(
            "Indisponível",
            "Atualize o sistema. No Linux, instale o portal de captura do seu ambiente.",
        )
    }
}

#[cfg(target_os = "linux")]
async fn can_capture() -> bool {
    use ashpd::desktop::screencast::Screencast;

    if gst::ElementFactory::find("pipewiresrc").is_none() {
        return false;
    }
    match Screencast::new().await {
        Ok(screencast) => screencast.available_source_types().await.is_ok(),
        Err(_) => false,
    }
}

#[cfg(windows)]
async fn can_capture() -> bool {
    gst::ElementFactory::find("d3d11screencapturesrc").is_some_and(|factory| {
        factory
            .create()
            .property_from_str("capture-api", "wgc")
            .build()
            .is_ok()
    })
}

pub fn encoder() -> Check {
    let subject = Subject {
        area: "Vídeo",
        name: "Codificação",
    };
    let Some(encoder) = wa_media::best_encoder() else {
        return subject.fail("Nenhuma funcionou", UPDATE_DRIVER);
    };
    let mut result = format!("{}, {:.0} fps em 1080p", encoder.name, encoder.fps);
    if !encoder.gpu && !encoder.failures.is_empty() {
        result = format!("{result}. Falhou: {}", encoder.failures.join("; "));
    }
    if encoder.fps < MIN_COMFORTABLE_FPS {
        subject.warn(
            result,
            "Pouca folga para 1080p60. Use 720p ou 30 quadros por segundo.",
        )
    } else if !encoder.gpu {
        subject.warn(
            result,
            "Está usando o processador, o que pode pesar nos jogos. Atualize o driver da placa de vídeo.",
        )
    } else {
        subject.ok(result)
    }
}

pub fn decoder() -> Check {
    let subject = Subject {
        area: "Vídeo",
        name: "Reprodução",
    };
    match wa_media::best_decoder() {
        None => subject.fail("Nenhuma funcionou", UPDATE_DRIVER),
        Some("avdec_h264") => subject.warn(
            "Pelo processador",
            "Assistir vai usar mais processador. Atualize o driver da placa de vídeo.",
        ),
        Some(_) => subject.ok("Pela placa de vídeo"),
    }
}
