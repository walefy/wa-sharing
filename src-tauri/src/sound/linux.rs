use super::{Programs, is_call_program};
use gst::prelude::*;
use std::sync::OnceLock;

const PIPEWIRE: &str = "pipewiredeviceprovider";
const PLAYING_PROGRAMS: &str = "Stream/Output/Audio";
const NEVER_FALL_BACK_TO_THE_MICROPHONE: &str =
    "props,node.dont-reconnect=true,node.dont-fallback=true";

struct Stream {
    serial: String,
    program: String,
    is_call: bool,
}

pub fn can_isolate_programs() -> bool {
    provider().is_some()
}

pub fn programs() -> Programs {
    let mut names: Vec<String> = streams().into_iter().map(|stream| stream.program).collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    Programs {
        automatic: false,
        names,
    }
}

pub fn inputs(_source: &str, program: Option<&str>) -> Vec<String> {
    streams()
        .into_iter()
        .filter(|stream| match program {
            Some(program) => stream.program == program,
            None => !stream.is_call,
        })
        .map(|stream| {
            format!(
                "pipewiresrc target-object={} client-name=\"WA Sharing\" do-timestamp=true \
                 stream-properties=\"{NEVER_FALL_BACK_TO_THE_MICROPHONE}\"",
                stream.serial
            )
        })
        .collect()
}

fn provider() -> Option<&'static gst::DeviceProvider> {
    static PROVIDER: OnceLock<Option<gst::DeviceProvider>> = OnceLock::new();
    PROVIDER
        .get_or_init(|| {
            let provider = gst::DeviceProviderFactory::by_name(PIPEWIRE)?;
            provider.start().ok()?;
            Some(provider)
        })
        .as_ref()
}

fn streams() -> Vec<Stream> {
    let Some(provider) = provider() else {
        return vec![];
    };
    provider
        .devices()
        .into_iter()
        .filter(|device| device.has_classes(PLAYING_PROGRAMS))
        .filter_map(|device| describe(&device))
        .collect()
}

fn describe(device: &gst::Device) -> Option<Stream> {
    let properties = device.properties()?;
    let text = |name: &str| properties.get::<String>(name).ok();
    let is_own = text("application.process.id") == Some(std::process::id().to_string());
    if is_own {
        return None;
    }
    let name = text("application.name").or_else(|| text("node.name"))?;
    let binary = text("application.process.binary").unwrap_or_default();
    let is_call = is_call_program(&name) || is_call_program(&binary);
    Some(Stream {
        serial: text("object.serial")?,
        program: if is_call { binary } else { name },
        is_call,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process::{Child, Command},
        sync::{
            Arc,
            atomic::{AtomicU32, Ordering},
        },
        thread::sleep,
        time::Duration,
    };
    use tokio::sync::mpsc::unbounded_channel;
    use wa_media::{Host, Player, Quality};

    struct Program(Child);

    impl Program {
        fn playing(name: &str) -> Self {
            let child = Command::new("gst-launch-1.0")
                .args([
                    "-q",
                    "audiotestsrc",
                    "is-live=true",
                    "volume=0.003",
                    "!",
                    "pulsesink",
                ])
                .arg(format!("client-name={name}"))
                .spawn()
                .unwrap();
            Self(child)
        }
    }

    impl Drop for Program {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn loudest_sample(sink: &gst::Bin) -> Arc<AtomicU32> {
        let loudest = Arc::new(AtomicU32::new(0));
        let heard = loudest.clone();
        let output = sink.by_name("out").unwrap().static_pad("sink").unwrap();
        output.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
            let samples = info.buffer().unwrap().map_readable().unwrap();
            let sample = samples
                .chunks_exact(2)
                .map(|bytes| i16::from_le_bytes([bytes[0], bytes[1]]).unsigned_abs())
                .max();
            heard.fetch_max(sample.unwrap_or(0).into(), Ordering::Relaxed);
            gst::PadProbeReturn::Ok
        });
        loudest
    }

    async fn stream_to(sound_output: gst::Element) -> (Host, Player) {
        let screen = "videotestsrc is-live=true ! video/x-raw,framerate=60/1";
        let (events, _) = unbounded_channel();
        let host = Host::start(screen, Quality::MAX, true, events).unwrap();
        let video = gst::ElementFactory::make("fakesink").build().unwrap();
        let (events, _) = unbounded_channel();
        let player = Player::new(video, sound_output, events).unwrap();
        let offer = host.offer(1, true).await.unwrap();
        let answer = player.answer(&offer).await.unwrap();
        host.answer(1, &answer).await.unwrap();
        (host, player)
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "precisa do PipeWire em execução"]
    async fn plays_on_this_pc_without_capturing_itself() {
        gst::init().unwrap();
        let (_host, _player) = stream_to(wa_media::sound_output()).await;
        sleep(Duration::from_secs(4));
        let is_own = |device: &gst::Device| {
            let id = device
                .properties()
                .and_then(|all| all.get::<String>("application.process.id").ok());
            device.has_classes(PLAYING_PROGRAMS) && id == Some(std::process::id().to_string())
        };
        let own_streams = provider().unwrap().devices().into_iter().filter(is_own);
        assert_eq!(own_streams.count(), 1);
        assert!(!programs().names.contains(&"WA Sharing".to_owned()));
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "precisa do PipeWire em execução"]
    async fn sends_the_program_and_never_the_microphone() {
        gst::init().unwrap();
        let game = Program::playing("wa-jogo");
        let sound = "audioconvert ! audio/x-raw,format=S16LE ! fakesink name=out sync=true";
        let sound = gst::parse::bin_from_description(sound, true).unwrap();
        let loudest = loudest_sample(&sound);
        let (host, _player) = stream_to(sound.upcast()).await;

        host.set_sound_inputs(&inputs("", Some("wa-jogo")));
        sleep(Duration::from_secs(4));
        let while_playing = loudest.swap(0, Ordering::Relaxed);
        assert!(host.is_capturing_sound());
        assert!(while_playing > 50, "{while_playing}");

        drop(game);
        sleep(Duration::from_millis(500));
        loudest.store(0, Ordering::Relaxed);
        sleep(Duration::from_secs(2));
        assert_eq!(loudest.load(Ordering::Relaxed), 0);
        host.set_sound_inputs(&inputs("", Some("wa-jogo")));
        assert!(!host.is_capturing_sound());
    }

    #[test]
    #[ignore = "precisa do PipeWire em execução"]
    fn finds_programs_as_they_come_and_go() {
        gst::init().unwrap();
        assert!(can_isolate_programs());
        let game = Program::playing("wa-jogo");
        let _call = Program::playing("wa-discord");
        sleep(Duration::from_secs(2));

        let has_game = || programs().names.contains(&"wa-jogo".to_owned());
        assert!(has_game());
        assert_eq!(inputs("", Some("wa-jogo")).len(), 1);
        let streams = streams();
        let calls = streams.iter().filter(|stream| stream.is_call).count();
        assert!(calls >= 1);
        assert_eq!(inputs("", None).len(), streams.len() - calls);

        drop(game);
        sleep(Duration::from_secs(1));
        assert!(!has_game());
        assert!(inputs("", Some("wa-jogo")).is_empty());
    }
}
