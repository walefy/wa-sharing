#[cfg(any(windows, test))]
mod call_process;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::{can_isolate_programs, inputs, programs};
#[cfg(windows)]
pub use windows::{can_isolate_programs, inputs, programs};

use std::{sync::Weak, time::Duration};
use tokio::{sync::watch, task::spawn_blocking, time::timeout};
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

#[derive(Clone)]
pub struct Target {
    pub source: String,
    pub choice: Choice,
}

pub async fn follow(host: Weak<Host>, mut target: watch::Receiver<Target>) {
    loop {
        let wanted = target.borrow_and_update().clone();
        let host = host.clone();
        let refreshed = spawn_blocking(move || refresh(&host, &wanted)).await;
        if !matches!(refreshed, Ok(true)) {
            return;
        }
        if let Ok(Err(_)) = timeout(REFRESH_INTERVAL, target.changed()).await {
            return;
        }
    }
}

fn refresh(host: &Weak<Host>, Target { source, choice }: &Target) -> bool {
    let wanted = if choice.enabled {
        inputs(source, choice.program.as_deref())
    } else {
        vec![]
    };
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
