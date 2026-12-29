//! Vídeo: captura -> encoder único -> um webrtcbin por espectador, e o caminho inverso no player.
use anyhow::{Context, Result, anyhow, bail};
pub use gst_webrtc::WebRTCPeerConnectionState as PeerState;
use gst::prelude::*;
use gst_webrtc::{WebRTCICEGatheringState, WebRTCPeerConnectionState, WebRTCSDPType, WebRTCSessionDescription};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, atomic::{AtomicU64, Ordering}},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};

const STUN: &str = "stun://stun.cloudflare.com:3478";
const RTP_CAPS: &str = "application/x-rtp,media=video,encoding-name=H264,payload=96,clock-rate=90000";

#[derive(Clone, Copy, Debug, serde::Deserialize)]
pub struct Quality {
    pub height: u32,
    pub fps: u32,
}

impl Quality {
    pub const MAX: Self = Self { height: 1080, fps: 60 };
    pub fn validate(self) -> Result<Self> {
        if !matches!(self.height, 720 | 1080) || !matches!(self.fps, 30 | 60) {
            bail!("Qualidade não suportada.");
        }
        Ok(self)
    }
    fn width(self) -> u32 { self.height * 16 / 9 }
    fn kbps(self) -> u32 {
        match (self.height, self.fps) { (1080, 60) => 10_000, (1080, _) => 6_500, (_, 60) => 6_000, _ => 4_000 }
    }
}

#[derive(Debug)]
pub enum MediaEvent {
    /// A captura ou o player parou, com o motivo quando foi erro.
    Ended(Option<String>),
    Peer { id: u64, state: WebRTCPeerConnectionState },
}
pub type Events = mpsc::UnboundedSender<MediaEvent>;

/// No VA-API, `colorimetry=2:3:7:1` é bt709 com a curva sRGB da tela: sem isso o vapostproc clareia os tons escuros.
/// Conversão + encoder, em ordem de preferência. `{w} {h} {fps} {kbps} {gop}` são substituídos.
struct Encoder { name: &'static str, gpu: bool, chain: &'static str }

#[cfg(target_os = "linux")]
const ENCODERS: &[Encoder] = &[
    Encoder { name: "VA-API", gpu: true, chain: "vapostproc name=convert add-borders=true ! video/x-raw(memory:VAMemory),format=NV12,colorimetry=2:3:7:1,width={w},height={h},pixel-aspect-ratio=1/1 ! vah264enc rate-control=cbr bitrate={kbps} key-int-max={gop} b-frames=0 ref-frames=1 target-usage=6" },
    Encoder { name: "NVENC", gpu: true, chain: "videoconvertscale add-borders=true n-threads=4 ! video/x-raw,format=NV12,width={w},height={h},pixel-aspect-ratio=1/1 ! nvh264enc bitrate={kbps} gop-size={gop} rc-mode=cbr zerolatency=true" },
    Encoder { name: "x264", gpu: false, chain: CPU_ENCODER },
];
#[cfg(windows)]
const ENCODERS: &[Encoder] = &[
    Encoder { name: "NVENC", gpu: true, chain: "d3d11convert add-borders=true ! video/x-raw(memory:D3D11Memory),format=NV12,width={w},height={h},pixel-aspect-ratio=1/1 ! nvd3d11h264enc bitrate={kbps} gop-size={gop} rc-mode=cbr zero-reorder-delay=true" },
    Encoder { name: "AMF", gpu: true, chain: "d3d11convert add-borders=true ! video/x-raw(memory:D3D11Memory),format=NV12,width={w},height={h},pixel-aspect-ratio=1/1 ! amfh264enc bitrate={kbps} gop-size={gop} rate-control=cbr usage=low-latency" },
    Encoder { name: "Quick Sync", gpu: true, chain: "d3d11convert add-borders=true ! video/x-raw(memory:D3D11Memory),format=NV12,width={w},height={h},pixel-aspect-ratio=1/1 ! qsvh264enc bitrate={kbps} gop-size={gop} rate-control=cbr low-latency=true" },
    Encoder { name: "Media Foundation", gpu: true, chain: "d3d11convert add-borders=true ! video/x-raw(memory:D3D11Memory),format=NV12,width={w},height={h},pixel-aspect-ratio=1/1 ! mfh264enc bitrate={kbps} gop-size={gop} rc-mode=cbr low-latency=true bframes=0" },
    Encoder { name: "x264", gpu: false, chain: concat!("d3d11download ! ", "videoconvertscale add-borders=true n-threads=4 ! video/x-raw,format=I420,width={w},height={h},pixel-aspect-ratio=1/1 ! x264enc tune=zerolatency speed-preset=ultrafast bitrate={kbps} key-int-max={gop}") },
];
#[cfg(target_os = "linux")]
const CPU_ENCODER: &str = "videoconvertscale add-borders=true n-threads=4 ! video/x-raw,format=I420,width={w},height={h},pixel-aspect-ratio=1/1 ! x264enc tune=zerolatency speed-preset=ultrafast bitrate={kbps} key-int-max={gop}";

#[cfg(target_os = "linux")]
const DECODERS: &[&str] = &["vah264dec", "nvh264dec", "avdec_h264"];
#[cfg(windows)]
const DECODERS: &[&str] = &["d3d11h264dec", "avdec_h264"];
#[cfg(target_os = "linux")]
const TEST_UPLOAD: &str = "";
#[cfg(windows)]
const TEST_UPLOAD: &str = "! d3d11upload ";

fn encoder_chain(encoder: &Encoder, q: Quality) -> String {
    [("{w}", q.width()), ("{h}", q.height), ("{fps}", q.fps), ("{kbps}", q.kbps()), ("{gop}", q.fps * 2)]
        .iter().fold(encoder.chain.to_owned(), |s, (k, v)| s.replace(k, &v.to_string()))
}

#[derive(Clone, Debug)]
pub struct Benchmark { index: usize, pub name: &'static str, pub gpu: bool, pub fps: f64 }

fn run_to_end(description: &str, limit: Duration) -> Result<Duration> {
    let pipeline = gst::parse::launch(description)?;
    let start = Instant::now();
    let bus = pipeline.bus().context("pipeline sem bus")?;
    let result = pipeline.set_state(gst::State::Playing).map_err(anyhow::Error::from).and_then(|_| {
        match bus.timed_pop_filtered(gst::ClockTime::from_mseconds(limit.as_millis() as u64), &[gst::MessageType::Eos, gst::MessageType::Error]) {
            None => bail!("tempo esgotado"),
            Some(m) => match m.view() { gst::MessageView::Error(e) => Err(anyhow!("{}", e.error())), _ => Ok(start.elapsed()) },
        }
    });
    let _ = pipeline.set_state(gst::State::Null);
    result
}

/// Codifica 3 s de vídeo de teste de verdade e fica com o primeiro encoder que funcionar. Bloqueia.
pub fn best_encoder() -> Option<Benchmark> {
    static CACHE: OnceLock<Option<Benchmark>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let q = Quality::MAX;
        ENCODERS.iter().enumerate().find_map(|(index, e)| {
            let description = format!(
                "videotestsrc num-buffers=180 pattern=smpte ! video/x-raw,format=NV12,width={},height={},framerate={}/1 {TEST_UPLOAD}! {} ! fakesink sync=false",
                q.width(), q.height, q.fps, encoder_chain(e, q));
            let took = run_to_end(&description, Duration::from_secs(12)).ok()?;
            Some(Benchmark { index, name: e.name, gpu: e.gpu, fps: 180.0 / took.as_secs_f64() })
        })
    }).clone()
}

/// Primeiro decoder que decodifica o que o nosso encoder produz. Bloqueia.
pub fn best_decoder() -> Option<&'static str> {
    static CACHE: OnceLock<Option<&str>> = OnceLock::new();
    *CACHE.get_or_init(|| {
        let e = &ENCODERS[best_encoder()?.index];
        let q = Quality { height: 720, fps: 30 };
        DECODERS.iter().copied().find(|d| run_to_end(&format!(
            "videotestsrc num-buffers=30 ! video/x-raw,format=NV12,width=1280,height=720,framerate=30/1 {TEST_UPLOAD}! {} ! h264parse ! {d} ! fakesink sync=false",
            encoder_chain(e, q)), Duration::from_secs(8)).is_ok())
    })
}

/// `1:1:5:1` repete a curva que o vídeo recebido declara, para o vapostproc não mexer no brilho.
fn to_rgb(decoder: &str) -> &'static str {
    if decoder.starts_with("va") { "vapostproc ! video/x-raw,format=BGRx,colorimetry=1:1:5:1" } else { "videoconvert n-threads=4 ! video/x-raw,format=BGRx" }
}

const CAPTURE_ENDED: &str = "capture-ended";

/// Captura em um bin próprio: se ela falhar, é trocada sem tocar no encoder nem nos espectadores.
fn attach_capture(pipeline: &gst::Pipeline, source: &str) -> Result<gst::Bin> {
    let bin = gst::parse::bin_from_description(&format!("{source} ! queue name=capture leaky=downstream max-size-buffers=2 max-size-bytes=0 max-size-time=0"), true)?;
    drop_stale_frames(&bin.by_name("capture").context("queue")?.static_pad("sink").context("pad")?);
    let out = bin.static_pad("src").context("pad")?;
    let weak = bin.downgrade();
    out.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
        if !info.event().is_some_and(|e| e.type_() == gst::EventType::Eos) { return gst::PadProbeReturn::Ok; }
        // Um EOS encerraria o encoder de vez; vira um pedido para trocar a captura.
        if let Some(bin) = weak.upgrade() {
            let _ = bin.post_message(gst::message::Application::builder(gst::Structure::new_empty(CAPTURE_ENDED)).src(&bin).build());
        }
        gst::PadProbeReturn::Drop
    });
    pipeline.add(&bin)?;
    out.link(&pipeline.by_name("rate").context("videorate")?.static_pad("sink").context("pad")?)?;
    Ok(bin)
}

fn watch_host(pipeline: &gst::Pipeline, mut capture: gst::Bin, source: String, frames: Arc<AtomicU64>, events: Events) {
    let (bus, weak) = (pipeline.bus().expect("pipeline sempre tem bus"), pipeline.downgrade());
    std::thread::spawn(move || {
        let (mut failures, mut seen) = (0, 0);
        for message in bus.iter_timed(gst::ClockTime::NONE) {
            let from_capture = message.src().is_some_and(|s| s == capture.upcast_ref::<gst::Object>() || s.has_as_ancestor(&capture));
            match message.view() {
                gst::MessageView::Application(a) if a.structure().is_some_and(|s| s.name() == "stop") => return,
                gst::MessageView::Application(_) if from_capture => {}
                gst::MessageView::Error(e) => {
                    eprintln!("gstreamer: {} ({:?})", e.error(), e.debug());
                    // Cada falha pode gerar dois avisos; o segundo vem de uma captura já retirada.
                    let retired = weak.upgrade().is_none_or(|p| !message.src().is_some_and(|s| s.has_as_ancestor(&p)));
                    if !from_capture && retired { continue; }
                    if !from_capture { let _ = events.send(MediaEvent::Ended(Some("O codificador de vídeo falhou.".into()))); return; }
                }
                _ => continue,
            }
            let now = frames.load(Ordering::Relaxed);
            failures = if now > seen + 30 { 1 } else { failures + 1 };
            seen = now;
            let Some(pipeline) = weak.upgrade() else { return };
            if failures > 5 { let _ = events.send(MediaEvent::Ended(Some("A janela ou tela não está mais disponível.".into()))); return; }
            let _ = capture.set_state(gst::State::Null);
            let _ = pipeline.remove(&capture);
            std::thread::sleep(Duration::from_millis(150));
            // Host parado durante a espera: não reabrir nada.
            if pipeline.current_state() == gst::State::Null { return; }
            match attach_capture(&pipeline, &source) {
                // Se falhar ao iniciar, o erro volta por este mesmo laço.
                Ok(new) => { let _ = new.sync_state_with_parent(); capture = new; }
                Err(e) => { eprintln!("captura: {e:#}"); let _ = events.send(MediaEvent::Ended(Some("A captura não pôde ser reaberta.".into()))); return; }
            }
        }
    });
}

/// Avisa o fim da pipeline. A thread sai quando a pipeline é parada (`stop_watch`).
fn watch_bus(pipeline: &gst::Pipeline, events: Events) {
    let bus = pipeline.bus().expect("pipeline sempre tem bus");
    std::thread::spawn(move || {
        for message in bus.iter_timed(gst::ClockTime::NONE) {
            match message.view() {
                gst::MessageView::Application(_) => return,
                gst::MessageView::Eos(_) => { let _ = events.send(MediaEvent::Ended(None)); return; }
                gst::MessageView::Error(e) => {
                    eprintln!("gstreamer: {} ({:?})", e.error(), e.debug());
                    let _ = events.send(MediaEvent::Ended(Some(e.error().to_string())));
                    return;
                }
                _ => {}
            }
        }
    });
}
fn shut_down(pipeline: &gst::Pipeline) {
    if let Some(bus) = pipeline.bus() {
        let _ = bus.post(gst::message::Application::new(gst::Structure::new_empty("stop")));
    }
    // set_state(Null) também esvazia o bus, então a thread precisa de um instante para ver o aviso.
    std::thread::sleep(Duration::from_millis(20));
    let _ = pipeline.set_state(gst::State::Null);
}

async fn promised(run: impl FnOnce(&gst::Promise)) -> Result<Option<gst::Structure>> {
    let (tx, rx) = oneshot::channel();
    let promise = gst::Promise::with_change_func(move |reply| {
        let _ = tx.send(reply.map(|r| r.map(|s| s.to_owned())).map_err(|e| anyhow!("WebRTC: {e:?}")));
    });
    run(&promise);
    let reply = tokio::time::timeout(Duration::from_secs(10), rx).await.context("WebRTC não respondeu")???;
    if let Some(error) = reply.as_ref().and_then(|s| s.get::<gst::glib::Error>("error").ok()) {
        bail!("WebRTC: {error}");
    }
    Ok(reply)
}

/// Define a descrição local e espera os endereços de conexão, para trocar tudo em uma mensagem só.
async fn finish_local(webrtc: &gst::Element, description: WebRTCSessionDescription) -> Result<String> {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let handler = webrtc.connect_notify(Some("ice-gathering-state"), move |w, _| {
        let _ = tx.send(w.property::<WebRTCICEGatheringState>("ice-gathering-state"));
    });
    promised(|p| webrtc.emit_by_name::<()>("set-local-description", &[&description, p])).await?;
    let gathered = async {
        while webrtc.property::<WebRTCICEGatheringState>("ice-gathering-state") != WebRTCICEGatheringState::Complete {
            if rx.recv().await.is_none() { break; }
        }
    };
    // Sem STUN ainda dá para tentar com os endereços locais já encontrados.
    let _ = tokio::time::timeout(Duration::from_secs(6), gathered).await;
    webrtc.disconnect(handler);
    let local = webrtc.property::<Option<WebRTCSessionDescription>>("local-description").context("sem descrição local")?;
    Ok(local.sdp().as_text()?)
}

async fn set_remote(webrtc: &gst::Element, kind: WebRTCSDPType, sdp: &str) -> Result<()> {
    let sdp = gst_sdp::SDPMessage::parse_buffer(sdp.as_bytes()).map_err(|_| anyhow!("Resposta de conexão inválida."))?;
    let description = WebRTCSessionDescription::new(kind, sdp);
    promised(|p| webrtc.emit_by_name::<()>("set-remote-description", &[&description, p])).await?;
    Ok(())
}

fn new_webrtc(id: u64, events: Events) -> Result<gst::Element> {
    let webrtc = gst::ElementFactory::make("webrtcbin")
        .property_from_str("bundle-policy", "max-bundle").property("stun-server", STUN).property("latency", 60u32).build()?;
    webrtc.connect_notify(Some("connection-state"), move |w, _| {
        let _ = events.send(MediaEvent::Peer { id, state: w.property("connection-state") });
    });
    Ok(webrtc)
}

/// Ao redimensionar uma janela, o pipewiresrc pode reenviar um quadro do tamanho antigo já com o formato novo.
/// Convertê-lo derruba a pipeline, então ele é descartado.
fn drop_stale_frames(pad: &gst::Pad) {
    pad.add_probe(gst::PadProbeType::BUFFER, |pad, info| {
        let size = info.buffer().and_then(|b| b.meta::<gst_video::VideoMeta>()).map(|m| (m.width() as i32, m.height() as i32));
        let expected = pad.current_caps().and_then(|c| { let s = c.structure(0)?; Some((s.get("width").ok()?, s.get("height").ok()?)) });
        // Com recorte, a imagem completa pode ser maior que o formato anunciado.
        let cropped = info.buffer().is_some_and(|b| b.meta::<gst_video::VideoCropMeta>().is_some());
        match (size, expected) {
            (Some(a), Some(b)) if a.0 < b.0 || a.1 < b.1 || (a != b && !cropped) => gst::PadProbeReturn::Drop,
            _ => gst::PadProbeReturn::Ok,
        }
    });
}

/// O vapostproc só atualiza o tamanho da memória de entrada em uma allocation query, e o pipewiresrc só faz a primeira.
/// Sem isto, diminuir a janela derruba a captura ("gst_video_frame_copy ... failed").
fn renegotiate_on_resize(pipeline: &gst::Pipeline) -> Result<()> {
    let Some(convert) = pipeline.by_name("convert") else { return Ok(()) };
    let last = Mutex::new(None);
    convert.static_pad("sink").context("pad")?.add_probe(gst::PadProbeType::BUFFER, move |pad, _| {
        let caps = pad.current_caps();
        let mut last = last.lock().unwrap();
        if *last != caps {
            if let Some(caps) = &caps { pad.query(&mut gst::query::Allocation::new(Some(caps), true)); }
            *last = caps;
        }
        gst::PadProbeReturn::Ok
    });
    Ok(())
}

struct Peer { tee_pad: gst::Pad, queue: gst::Element, bin: gst::Bin, webrtc: gst::Element }

pub struct Host {
    pipeline: gst::Pipeline,
    tee: gst::Element,
    peers: Mutex<HashMap<u64, Peer>>,
    frames: Arc<AtomicU64>,
    bytes: Arc<AtomicU64>,
    last: Mutex<(Instant, u64, u64)>,
    events: Events,
}

impl Host {
    /// `source` é o trecho de captura da pipeline. Bloqueia enquanto escolhe o encoder.
    pub fn start(source: &str, q: Quality, events: Events) -> Result<Self> {
        let best = best_encoder().context("Nenhum codificador de vídeo funcionou neste PC.")?;
        let pipeline = gst::parse::launch(&format!(
            "videorate name=rate skip-to-first=true ! video/x-raw(ANY),framerate={}/1 ! {} ! h264parse config-interval=-1 ! video/x-h264,stream-format=byte-stream,alignment=au ! tee name=out allow-not-linked=true",
            q.fps, encoder_chain(&ENCODERS[best.index], q)))?
            .downcast::<gst::Pipeline>().map_err(|_| anyhow!("pipeline inválida"))?;
        renegotiate_on_resize(&pipeline)?;
        let capture = attach_capture(&pipeline, source)?;
        let tee = pipeline.by_name("out").context("tee")?;
        let (frames, bytes) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let (f, b) = (frames.clone(), bytes.clone());
        tee.static_pad("sink").context("pad")?.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
            if let Some(buffer) = info.buffer() { f.fetch_add(1, Ordering::Relaxed); b.fetch_add(buffer.size() as u64, Ordering::Relaxed); }
            gst::PadProbeReturn::Ok
        });
        watch_host(&pipeline, capture, source.to_owned(), frames.clone(), events.clone());
        let host = Self { pipeline, tee, peers: Mutex::default(), frames, bytes, last: Mutex::new((Instant::now(), 0, 0)), events };
        host.pipeline.set_state(gst::State::Playing).context("Não foi possível iniciar a captura.")?;
        Ok(host)
    }

    /// Quadros por segundo e Mbps desde a última chamada.
    pub fn stats(&self) -> (f64, f64) {
        let (now, f, b) = (Instant::now(), self.frames.load(Ordering::Relaxed), self.bytes.load(Ordering::Relaxed));
        let mut last = self.last.lock().unwrap();
        let secs = (now - last.0).as_secs_f64().max(0.001);
        let result = ((f - last.1) as f64 / secs, (b - last.2) as f64 * 8.0 / 1e6 / secs);
        *last = (now, f, b);
        result
    }

    pub async fn offer(&self, id: u64) -> Result<String> {
        let webrtc = new_webrtc(id, self.events.clone())?;
        let bin = gst::Bin::new();
        let queue = gst::ElementFactory::make("queue").property_from_str("leaky", "downstream")
            .property("max-size-buffers", 30u32).property("max-size-bytes", 0u32).property("max-size-time", 0u64).build()?;
        let pay = gst::ElementFactory::make("rtph264pay").property_from_str("aggregate-mode", "zero-latency")
            .property("pt", 96u32).property("mtu", 1200u32).build()?;
        let caps = gst::ElementFactory::make("capsfilter").property_from_str("caps", RTP_CAPS).build()?;
        bin.add_many([&queue, &pay, &caps, &webrtc])?;
        gst::Element::link_many([&queue, &pay, &caps])?;
        caps.link_pads(Some("src"), &webrtc, Some("sink_%u"))?;
        let transceiver: gst_webrtc::WebRTCRTPTransceiver = webrtc.emit_by_name("get-transceiver", &[&0i32]);
        transceiver.set_property("direction", gst_webrtc::WebRTCRTPTransceiverDirection::Sendonly);
        transceiver.set_property("do-nack", true);
        let (ready_tx, mut ready) = mpsc::unbounded_channel::<()>();
        webrtc.connect("on-negotiation-needed", false, move |_| { let _ = ready_tx.send(()); None });

        bin.add_pad(&gst::GhostPad::with_target(&queue.static_pad("sink").context("pad")?)?)?;
        self.pipeline.add(&bin)?;
        let tee_pad = self.tee.request_pad_simple("src_%u").context("pad")?;
        // Registrado antes de qualquer espera: em erro, remove() limpa tudo.
        self.peers.lock().unwrap().insert(id, Peer { tee_pad: tee_pad.clone(), queue, bin: bin.clone(), webrtc: webrtc.clone() });
        let negotiate = async {
            bin.sync_state_with_parent()?;
            tee_pad.link(&bin.static_pad("sink").context("pad")?)?;
            tokio::time::timeout(Duration::from_secs(5), ready.recv()).await.context("A captura não enviou imagem.")?;
            let reply = promised(|p| webrtc.emit_by_name::<()>("create-offer", &[&None::<gst::Structure>, p])).await?.context("oferta vazia")?;
            finish_local(&webrtc, reply.get::<WebRTCSessionDescription>("offer")?).await
        };
        let result = negotiate.await;
        if result.is_err() { self.remove(id); }
        result
    }

    pub async fn answer(&self, id: u64, sdp: &str) -> Result<()> {
        let webrtc = self.peers.lock().unwrap().get(&id).map(|p| p.webrtc.clone()).context("Essa entrada expirou.")?;
        set_remote(&webrtc, WebRTCSDPType::Answer, sdp).await
    }

    pub fn viewers(&self) -> usize { self.peers.lock().unwrap().len() }
    pub fn has(&self, id: u64) -> bool { self.peers.lock().unwrap().contains_key(&id) }
    pub fn connected(&self, id: u64) -> bool {
        self.peers.lock().unwrap().get(&id).is_some_and(|p| p.webrtc.property::<WebRTCPeerConnectionState>("connection-state") == WebRTCPeerConnectionState::Connected)
    }

    /// Pede um quadro completo, para quem acabou de entrar não esperar o próximo.
    pub fn refresh(&self) {
        if let Some(pad) = self.tee.static_pad("sink") {
            pad.push_event(gst_video::UpstreamForceKeyUnitEvent::builder().all_headers(true).build());
        }
    }

    /// Bloqueia por pouco tempo; não chamar de um callback do GStreamer.
    pub fn remove(&self, id: u64) {
        let Some(peer) = self.peers.lock().unwrap().remove(&id) else { return };
        let (tx, rx) = std::sync::mpsc::channel();
        let sink = peer.bin.static_pad("sink");
        peer.tee_pad.add_probe(gst::PadProbeType::IDLE, move |pad, _| {
            if let Some(sink) = &sink { let _ = pad.unlink(sink); }
            let _ = tx.send(());
            gst::PadProbeReturn::Remove
        });
        let _ = rx.recv_timeout(Duration::from_secs(1));
        drop(peer.queue);
        let _ = peer.bin.set_state(gst::State::Null);
        let _ = self.pipeline.remove(&peer.bin);
        self.tee.release_request_pad(&peer.tee_pad);
    }
}
impl Host {
    /// Para a captura na hora, mesmo que alguém ainda guarde uma referência. Bloqueia por pouco tempo.
    pub fn stop(&self) { shut_down(&self.pipeline); }
}
impl Drop for Host { fn drop(&mut self) { shut_down(&self.pipeline); } }

pub struct Player { pipeline: gst::Pipeline, webrtc: gst::Element, frames: Arc<AtomicU64> }

impl Player {
    /// `sink` recebe o vídeo decodificado. Bloqueia enquanto escolhe o decoder.
    pub fn new(sink: gst::Element, events: Events) -> Result<Self> {
        let decoder = best_decoder().context("Nenhum decodificador de vídeo funcionou neste PC.")?;
        let pipeline = gst::Pipeline::new();
        let webrtc = new_webrtc(0, events.clone())?;
        pipeline.add(&webrtc)?;
        // O compositor do Wayland pode ler NV12 com a fórmula de cor errada (bt601); em RGB não há o que interpretar.
        let convert = match sink.factory() {
            Some(f) if f.name() == "gtkwaylandsink" => format!("! {}", to_rgb(decoder)),
            _ => String::new(),
        };
        let weak = pipeline.downgrade();
        let failed = events.clone();
        let video = sink.clone();
        webrtc.connect_pad_added(move |_, pad| {
            let Some(pipeline) = weak.upgrade() else { return };
            if pad.direction() != gst::PadDirection::Src || sink.parent().is_some() { return; }
            let build = || -> Result<()> {
                let chain = gst::parse::bin_from_description(&format!("rtph264depay request-keyframe=true wait-for-keyframe=true ! h264parse ! {decoder} {convert} ! queue max-size-buffers=3 max-size-bytes=0 max-size-time=0"), true)?;
                pipeline.add_many([chain.upcast_ref(), &sink])?;
                chain.link(&sink)?;
                sink.sync_state_with_parent()?;
                chain.sync_state_with_parent()?;
                pad.link(&chain.static_pad("sink").context("pad")?)?;
                Ok(())
            };
            if let Err(e) = build() { let _ = failed.send(MediaEvent::Ended(Some(format!("Falha ao abrir o vídeo: {e}")))); }
        });
        let frames = Arc::new(AtomicU64::new(0));
        let f = frames.clone();
        video.static_pad("sink").context("pad")?.add_probe(gst::PadProbeType::BUFFER, move |_, _| { f.fetch_add(1, Ordering::Relaxed); gst::PadProbeReturn::Ok });
        watch_bus(&pipeline, events);
        pipeline.set_state(gst::State::Playing)?;
        Ok(Self { pipeline, webrtc, frames })
    }
    /// Contador de quadros recebidos.
    pub fn frames(&self) -> Arc<AtomicU64> { self.frames.clone() }

    pub async fn answer(&self, offer: &str) -> Result<String> {
        set_remote(&self.webrtc, WebRTCSDPType::Offer, offer).await?;
        let reply = promised(|p| self.webrtc.emit_by_name::<()>("create-answer", &[&None::<gst::Structure>, p])).await?.context("resposta vazia")?;
        finish_local(&self.webrtc, reply.get::<WebRTCSessionDescription>("answer")?).await
    }
}
impl Drop for Player { fn drop(&mut self) { shut_down(&self.pipeline); } }

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    const SOURCE: &str = "videotestsrc is-live=true pattern=ball ! video/x-raw,format=NV12,width=2560,height=1440,framerate=60/1";

    async fn join(host: &Host, id: u64) -> (Player, Arc<AtomicU64>) {
        let sink = gst::ElementFactory::make("fakesink").property("sync", true).build().unwrap();
        let count = Arc::new(AtomicU64::new(0));
        let c = count.clone();
        sink.static_pad("sink").unwrap().add_probe(gst::PadProbeType::BUFFER, move |_, _| { c.fetch_add(1, Ordering::Relaxed); gst::PadProbeReturn::Ok });
        let (tx, _rx) = mpsc::unbounded_channel();
        let player = Player::new(sink, tx).unwrap();
        let offer = host.offer(id).await.unwrap();
        host.answer(id, &player.answer(&offer).await.unwrap()).await.unwrap();
        (player, count)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn streams_1080p60_to_two_viewers() {
        gst::init().unwrap();
        println!("encoder {:?}, decoder {:?}", best_encoder(), best_decoder());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let host = Host::start(SOURCE, Quality::MAX, tx).unwrap();
        let (_a, seen_a) = join(&host, 1).await;
        let (b, seen_b) = join(&host, 2).await;
        tokio::time::sleep(Duration::from_secs(3)).await;
        host.stats();
        let (a0, b0) = (seen_a.load(Ordering::Relaxed), seen_b.load(Ordering::Relaxed));
        tokio::time::sleep(Duration::from_secs(5)).await;
        let (fps, mbps) = host.stats();
        let (fa, fb) = ((seen_a.load(Ordering::Relaxed) - a0) / 5, (seen_b.load(Ordering::Relaxed) - b0) / 5);
        println!("host {fps:.1} fps {mbps:.1} Mbps; espectadores {fa} e {fb} fps");
        assert!(fps > 57.0 && fa >= 55 && fb >= 55);
        // Quem sai não derruba quem fica.
        host.remove(2); drop(b);
        let a1 = seen_a.load(Ordering::Relaxed);
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(seen_a.load(Ordering::Relaxed) - a1 > 100);
        while let Ok(e) = rx.try_recv() { assert!(!matches!(e, MediaEvent::Ended(_)), "{e:?}"); }
        // Parar vale na hora, mesmo com o host ainda referenciado.
        host.stop();
        let stopped = host.frames.load(Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(host.frames.load(Ordering::Relaxed), stopped);
    }

    /// A cor que chega a quem assiste é a mesma da tela transmitida.
    #[tokio::test(flavor = "multi_thread")]
    async fn colors_survive_the_trip() {
        gst::init().unwrap();
        for color in [[16u8, 16, 16], [192, 72, 48], [48, 112, 176]] {
            let [r, g, b] = color;
            let (tx, _rx) = mpsc::unbounded_channel();
            let host = Host::start(&format!("videotestsrc is-live=true pattern=solid-color foreground-color=0xff{r:02x}{g:02x}{b:02x} ! video/x-raw,format=BGRx,width=1280,height=720,framerate=30/1"), Quality::MAX, tx).unwrap();
            let sink = gst::parse::bin_from_description(&format!("identity name=in ! {} ! fakesink name=out", to_rgb(best_decoder().unwrap())), true).unwrap();
            let input = sink.by_name("in").unwrap();
            let (pixel_tx, mut pixels) = mpsc::unbounded_channel();
            sink.by_name("out").unwrap().static_pad("sink").unwrap().add_probe(gst::PadProbeType::BUFFER, move |_, info| {
                let map = info.buffer().unwrap().map_readable().unwrap();
                let at = (1920 * 540 + 960) * 4;
                let _ = pixel_tx.send([map[at + 2], map[at + 1], map[at]]);
                gst::PadProbeReturn::Ok
            });
            let (tx, _events) = mpsc::unbounded_channel();
            let player = Player::new(sink.upcast(), tx).unwrap();
            let offer = host.offer(1).await.unwrap();
            host.answer(1, &player.answer(&offer).await.unwrap()).await.unwrap();
            let mut seen = [0; 3];
            for _ in 0..10 { seen = tokio::time::timeout(Duration::from_secs(8), pixels.recv()).await.unwrap().unwrap(); }
            println!("cor {color:?} chegou {seen:?}");
            let caps = |e: gst::Element| e.static_pad("sink").unwrap().current_caps().unwrap().structure(0).unwrap().get::<String>("colorimetry").ok();
            println!("etiquetas: captura {:?}, decodificado {:?}", caps(host.pipeline.by_name("convert").unwrap()), caps(input.clone()));
            assert!(color.iter().zip(seen).all(|(a, b)| a.abs_diff(b) <= 3), "{color:?} chegou {seen:?}");
        }
    }

    /// A captura falha a cada 100 quadros; o encoder e a contagem seguem.
    #[tokio::test(flavor = "multi_thread")]
    async fn capture_failure_does_not_end_the_stream() {
        gst::init().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let host = Host::start(&format!("{} ! identity error-after=100", SOURCE.replace("is-live=true", "is-live=true do-timestamp=true")), Quality::MAX, tx).unwrap();
        let (_player, seen) = join(&host, 1).await;
        tokio::time::sleep(Duration::from_secs(5)).await;
        let before = seen.load(Ordering::Relaxed);
        tokio::time::sleep(Duration::from_secs(4)).await;
        let got = seen.load(Ordering::Relaxed) - before;
        println!("quadros vistos em 4 s com falhas: {got}");
        assert!(got > 160);
        while let Ok(e) = rx.try_recv() { assert!(!matches!(e, MediaEvent::Ended(_)), "{e:?}"); }
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn dead_capture_ends_the_stream() {
        gst::init().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let _host = Host::start("videotestsrc is-live=true num-buffers=1 ! video/x-raw,framerate=60/1", Quality::MAX, tx).unwrap();
        let event = tokio::time::timeout(Duration::from_secs(6), rx.recv()).await.unwrap().unwrap();
        assert!(matches!(event, MediaEvent::Ended(Some(_))), "{event:?}");
    }

    /// Uma janela capturada muda de tamanho a qualquer momento.
    #[tokio::test(flavor = "multi_thread")]
    async fn survives_window_resize() {
        gst::init().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let host = Host::start("videotestsrc is-live=true pattern=ball ! capsfilter name=size caps=video/x-raw,format=BGRA,width=900,height=700,framerate=60/1", Quality::MAX, tx).unwrap();
        let size = host.pipeline.by_name("size").unwrap();
        for (w, h) in [(1600, 1000), (641, 483), (1920, 1080), (300, 900)] {
            tokio::time::sleep(Duration::from_millis(700)).await;
            size.set_property_from_str("caps", &format!("video/x-raw,format=BGRA,width={w},height={h},framerate=60/1"));
        }
        tokio::time::sleep(Duration::from_millis(700)).await;
        host.stats();
        tokio::time::sleep(Duration::from_secs(1)).await;
        let fps = host.stats().0;
        while let Ok(e) = rx.try_recv() { panic!("{e:?}"); }
        assert!(fps > 50.0, "{fps}");
    }

    /// O pipewiresrc pode reenviar um quadro do tamanho antigo depois de anunciar o novo.
    #[tokio::test(flavor = "multi_thread")]
    async fn ignores_stale_frame_after_resize() {
        gst::init().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let host = Host::start("appsrc name=app is-live=true format=time do-timestamp=true", Quality::MAX, tx).unwrap();
        let app = host.pipeline.by_name("app").unwrap();
        let caps = |w: u32, h: u32| app.set_property_from_str("caps", &format!("video/x-raw,format=BGRA,width={w},height={h},framerate=60/1"));
        let push = |w: u32, h: u32| {
            let mut buffer = gst::Buffer::with_size((w * h * 4) as usize).unwrap();
            gst_video::VideoMeta::add(buffer.get_mut().unwrap(), gst_video::VideoFrameFlags::empty(), gst_video::VideoFormat::Bgra, w, h).unwrap();
            let _: gst::FlowReturn = app.emit_by_name("push-buffer", &[&buffer]);
        };
        caps(900, 700);
        for _ in 0..20 { push(900, 700); tokio::time::sleep(Duration::from_millis(16)).await; }
        caps(1600, 1000);
        push(900, 700);
        for _ in 0..40 { push(1600, 1000); tokio::time::sleep(Duration::from_millis(16)).await; }
        while let Ok(e) = rx.try_recv() { panic!("{e:?}"); }
        assert!(host.frames.load(Ordering::Relaxed) > 40);
    }

    /// Quadros em memória comum, como os do pipewiresrc, com a janela aumentando e diminuindo.
    #[tokio::test(flavor = "multi_thread")]
    async fn window_can_shrink() {
        gst::init().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let host = Host::start("appsrc name=app is-live=true format=time do-timestamp=true", Quality::MAX, tx).unwrap();
        let app = host.pipeline.by_name("app").unwrap();
        let convert = host.pipeline.by_name("convert").unwrap().static_pad("sink").unwrap();
        for (w, h) in [(1600u32, 1000u32), (900, 700), (1268, 580), (300, 900), (1920, 1080)] {
            app.set_property_from_str("caps", &format!("video/x-raw,format=BGRA,width={w},height={h},framerate=60/1"));
            let before = host.frames.load(Ordering::Relaxed);
            for _ in 0..40 {
                let mut buffer = gst::Buffer::with_size((w * h * 4) as usize).unwrap();
                gst_video::VideoMeta::add(buffer.get_mut().unwrap(), gst_video::VideoFrameFlags::empty(), gst_video::VideoFormat::Bgra, w, h).unwrap();
                let _: gst::FlowReturn = app.emit_by_name("push-buffer", &[&buffer]);
                tokio::time::sleep(Duration::from_millis(16)).await;
            }
            let got = host.frames.load(Ordering::Relaxed) - before;
            println!("{w}x{h}: {got} quadros");
            // Como o pipewiresrc: pede memória ao conversor só no primeiro formato.
            if w == 1600 { assert!(convert.query(&mut gst::query::Allocation::new(convert.current_caps().as_ref(), true))); }
            assert!(got > 25);
        }
        while let Ok(e) = rx.try_recv() { panic!("{e:?}"); }
    }
}
