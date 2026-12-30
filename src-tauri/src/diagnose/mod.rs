mod cgnat;
mod network;
mod sound;
mod system;
mod video;

use serde::Serialize;
use tokio::task::spawn_blocking;

#[derive(Serialize, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
enum Level {
    Ok,
    Warn,
    Fail,
}

#[derive(Serialize, Clone, Debug)]
pub struct Check {
    area: &'static str,
    name: &'static str,
    level: Level,
    result: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    fix: Option<&'static str>,
}

struct Subject {
    area: &'static str,
    name: &'static str,
}

impl Subject {
    fn ok(&self, result: impl Into<String>) -> Check {
        self.check(Level::Ok, result, None)
    }

    fn warn(&self, result: impl Into<String>, fix: &'static str) -> Check {
        self.check(Level::Warn, result, Some(fix))
    }

    fn fail(&self, result: impl Into<String>, fix: &'static str) -> Check {
        self.check(Level::Fail, result, Some(fix))
    }

    fn check(&self, level: Level, result: impl Into<String>, fix: Option<&'static str>) -> Check {
        Check {
            area: self.area,
            name: self.name,
            level,
            result: result.into(),
            fix,
        }
    }
}

pub fn self_check() -> bool {
    let checks = [system::app_files(), video::encoder(), video::decoder()];
    for check in &checks {
        println!("[{:?}] {}: {}", check.level, check.name, check.result);
    }
    !checks
        .iter()
        .any(|check| matches!(check.level, Level::Fail))
}

pub async fn run(emit: impl Fn(Check)) {
    let this_pc = async {
        emit(system::app_version());
        emit(system::operating_system());
        emit(system::app_files());
        emit(video::capture().await);
        let codecs = spawn_blocking(|| [video::encoder(), video::decoder()]).await;
        codecs.into_iter().flatten().for_each(&emit);
        let sounds = spawn_blocking(|| [sound::output(), sound::capture()]).await;
        sounds.into_iter().flatten().for_each(&emit);
    };
    let connection = async {
        network::connection().await.into_iter().for_each(&emit);
    };
    let rooms = async {
        emit(network::rooms().await);
    };
    tokio::join!(this_pc, connection, rooms);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn prints_this_pc() {
        gst::init().unwrap();
        run(|check| {
            let Check {
                area,
                name,
                level,
                result,
                ..
            } = check;
            println!("[{level:?}] {area} / {name}: {result}");
        })
        .await;
    }
}
