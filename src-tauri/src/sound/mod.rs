#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::{can_isolate_programs, inputs, programs};
#[cfg(windows)]
pub use windows::{can_isolate_programs, inputs, programs};

use std::{sync::Weak, time::Duration};
use tokio::{task::spawn_blocking, time::sleep};
use wa_media::Host;

const REFRESH_INTERVAL: Duration = Duration::from_millis(1500);
const CALL_PROGRAMS: [&str; 5] = ["discord", "vesktop", "webcord", "legcord", "armcord"];

#[derive(serde::Deserialize, Clone)]
pub struct Choice {
    pub enabled: bool,
    pub program: Option<String>,
}

#[derive(serde::Serialize)]
pub struct Programs {
    automatic: bool,
    names: Vec<String>,
}

pub async fn follow(host: Weak<Host>, source: String, choice: Choice) {
    loop {
        let (source, choice) = (source.clone(), choice.clone());
        let host = host.clone();
        let refreshed = spawn_blocking(move || refresh(&host, &source, &choice)).await;
        if !matches!(refreshed, Ok(true)) {
            return;
        }
        sleep(REFRESH_INTERVAL).await;
    }
}

fn refresh(host: &Weak<Host>, source: &str, choice: &Choice) -> bool {
    let wanted = inputs(source, choice.program.as_deref());
    let Some(host) = host.upgrade() else {
        return false;
    };
    host.set_sound_inputs(&wanted);
    true
}

fn is_call_program(name: &str) -> bool {
    let name = name.to_lowercase();
    CALL_PROGRAMS.iter().any(|program| name.contains(program))
}
