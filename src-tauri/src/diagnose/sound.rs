use super::{Check, Subject};
use crate::sound::can_isolate_programs;

pub fn output() -> Check {
    let subject = Subject {
        area: "Som",
        name: "Saída de som",
    };
    if wa_media::has_sound_output() {
        subject.ok("Disponível")
    } else {
        subject.warn(
            "Não encontrada",
            "Você não vai ouvir as transmissões. Conecte um fone ou caixa de som e rode de novo.",
        )
    }
}

pub fn capture() -> Check {
    let subject = Subject {
        area: "Som",
        name: "Som por programa",
    };
    if can_isolate_programs() {
        subject.ok("Disponível")
    } else {
        subject.warn(
            "Indisponível",
            "Transmita a tela toda para enviar som. No Windows, atualize para a versão 2004 ou mais nova.",
        )
    }
}
