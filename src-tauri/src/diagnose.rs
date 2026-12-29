//! Verificações reais do PC e da rede. Os resultados nunca incluem endereços IP.
use crate::relay;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::{net::{IpAddr, Ipv4Addr, SocketAddr}, time::Duration};
use tokio::{net::{UdpSocket, lookup_host}, time::timeout};

#[derive(Serialize, Clone, Debug)]
pub struct Check { area: &'static str, name: &'static str, level: &'static str, result: String, #[serde(skip_serializing_if = "Option::is_none")] fix: Option<&'static str> }
fn check(area: &'static str, name: &'static str, level: &'static str, result: impl Into<String>, fix: &'static str) -> Check {
    Check { area, name, level, result: result.into(), fix: (level != "ok").then_some(fix) }
}

pub async fn run(emit: impl Fn(Check) + Send + Sync) {
    tokio::join!(
        async { emit(system()); emit(files()); emit(capture().await); for c in tokio::task::spawn_blocking(video).await.unwrap_or_default() { emit(c); } },
        async { for c in network().await { emit(c); } },
        async { emit(rooms().await); },
    );
}

fn system() -> Check {
    #[cfg(target_os = "linux")]
    let name = std::fs::read_to_string("/etc/os-release").ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_owned()))).unwrap_or("Linux".into());
    #[cfg(windows)]
    let name = "Windows";
    check("Sistema", "Sistema operacional", "ok", name, "")
}
fn files() -> Check {
    let missing = ["webrtcbin", "nicesrc", "dtlssrtpenc", "srtpenc", "rtph264pay", "h264parse", "videorate"].iter().any(|e| gst::ElementFactory::find(e).is_none());
    if missing { check("Sistema", "Arquivos do app", "fail", "Incompletos", "Faltam componentes de vídeo. Extraia o app de novo, com todos os arquivos.") }
    else { check("Sistema", "Arquivos do app", "ok", "Completos", "") }
}
async fn capture() -> Check {
    #[cfg(target_os = "linux")]
    let ok = gst::ElementFactory::find("pipewiresrc").is_some() && async { ashpd::desktop::screencast::Screencast::new().await.ok()?.available_source_types().await.ok() }.await.is_some();
    #[cfg(windows)]
    let ok = gst::ElementFactory::find("d3d11screencapturesrc").is_some_and(|f| f.create().property_from_str("capture-api", "wgc").build().is_ok());
    if ok { check("Vídeo", "Captura de tela", "ok", "Disponível", "") }
    else { check("Vídeo", "Captura de tela", "fail", "Indisponível", "Atualize o sistema. No Linux, instale o portal de captura do seu ambiente.") }
}
fn video() -> Vec<Check> {
    let encoder = match wa_media::best_encoder() {
        None => check("Vídeo", "Codificação", "fail", "Nenhuma funcionou", "Atualize o driver da placa de vídeo."),
        Some(b) => {
            let text = format!("{}, {:.0} fps em 1080p", b.name, b.fps);
            if b.fps < 75.0 { check("Vídeo", "Codificação", "warn", text, "Pouca folga para 1080p60. Use 720p ou 30 quadros por segundo.") }
            else if !b.gpu { check("Vídeo", "Codificação", "warn", text, "Está usando o processador, o que pode pesar nos jogos. Atualize o driver da placa de vídeo.") }
            else { check("Vídeo", "Codificação", "ok", text, "") }
        }
    };
    let decoder = match wa_media::best_decoder() {
        None => check("Vídeo", "Reprodução", "fail", "Nenhuma funcionou", "Atualize o driver da placa de vídeo."),
        Some("avdec_h264") => check("Vídeo", "Reprodução", "warn", "Pelo processador", "Assistir vai usar mais processador. Atualize o driver da placa de vídeo."),
        Some(_) => check("Vídeo", "Reprodução", "ok", "Pela placa de vídeo", ""),
    };
    vec![encoder, decoder]
}
async fn rooms() -> Check {
    let total = relay::RELAYS.len();
    let opened = futures_util::future::join_all(relay::RELAYS.iter().map(|url| timeout(Duration::from_secs(8), tokio_tungstenite::connect_async(*url)))).await;
    match opened.iter().filter(|r| matches!(r, Ok(Ok(_)))).count() {
        0 => check("Rede", "Serviço das salas", "fail", "Sem acesso", "Não dá para criar nem entrar em salas. Confira a internet, o firewall e o relógio do PC."),
        1 => check("Rede", "Serviço das salas", "warn", format!("1 de {total} servidores"), "A sala funciona, mas pode cair se esse servidor sair do ar."),
        n => check("Rede", "Serviço das salas", "ok", format!("{n} de {total} servidores"), ""),
    }
}

/// Pergunta a um servidor STUN com qual endereço este socket aparece na internet.
async fn mapped(socket: &UdpSocket, server: &str, v6: bool) -> Result<SocketAddr> {
    let to = lookup_host(server).await?.find(|a| a.is_ipv6() == v6).context("sem endereço")?;
    let id: [u8; 12] = rand::random();
    let mut request = vec![0, 1, 0, 0, 0x21, 0x12, 0xA4, 0x42];
    request.extend(id);
    for _ in 0..3 {
        socket.send_to(&request, to).await?;
        let mut buf = [0u8; 1024];
        while let Ok(received) = timeout(Duration::from_millis(700), socket.recv_from(&mut buf)).await {
            let (n, _) = received?;
            if n >= 20 && buf[..2] == [1, 1] && buf[8..20] == id && let Some(a) = xor_mapped(&buf[..n]) { return Ok(a); }
        }
    }
    bail!("sem resposta")
}
fn xor_mapped(m: &[u8]) -> Option<SocketAddr> {
    let mut rest = &m[20..];
    while rest.len() >= 4 {
        let (kind, len) = (u16::from_be_bytes([rest[0], rest[1]]), u16::from_be_bytes([rest[2], rest[3]]) as usize);
        let v = rest.get(4..4 + len)?;
        if kind == 0x20 && len >= 8 {
            let port = u16::from_be_bytes([v[2], v[3]]) ^ 0x2112;
            let raw: Vec<u8> = v[4..].iter().zip(&m[4..20]).map(|(a, b)| a ^ b).collect();
            let ip: IpAddr = match v[1] { 1 => <[u8; 4]>::try_from(&raw[..4]).ok()?.into(), _ => <[u8; 16]>::try_from(raw.get(..16)?).ok()?.into() };
            return Some(SocketAddr::new(ip, port));
        }
        rest = rest.get(4 + len.next_multiple_of(4)..)?;
    }
    None
}

#[derive(Debug, PartialEq)]
enum Cgnat { No, Yes, Unknown }
fn cgnat(public: Option<Ipv4Addr>, router: Option<Ipv4Addr>, local: Option<Ipv4Addr>) -> Cgnat {
    let shared = |ip: Ipv4Addr| ip.octets()[0] == 100 && ip.octets()[1] & 0xC0 == 64;
    match (public, router) {
        (Some(p), _) if Some(p) == local => Cgnat::No,
        (Some(p), Some(r)) if p == r => Cgnat::No,
        (_, Some(r)) if r.is_unspecified() => Cgnat::Unknown,
        (_, Some(r)) if shared(r) || r.is_private() => Cgnat::Yes,
        (Some(_), Some(_)) => Cgnat::Yes,
        _ => Cgnat::Unknown,
    }
}
fn router_ip() -> Option<Ipv4Addr> {
    let options = igd_next::SearchOptions { timeout: Some(Duration::from_secs(3)), ..Default::default() };
    match igd_next::search_gateway(options).ok()?.get_external_ip().ok()? { IpAddr::V4(ip) => Some(ip), _ => None }
}
async fn network() -> Vec<Check> {
    let v4 = async {
        let socket = UdpSocket::bind("0.0.0.0:0").await.ok()?;
        let a = mapped(&socket, "stun.cloudflare.com:3478", false).await.ok();
        let b = mapped(&socket, "stun.l.google.com:19302", false).await.ok();
        Some((a, b))
    };
    let v6 = async { mapped(&UdpSocket::bind("[::]:0").await?, "stun.cloudflare.com:3478", true).await };
    let local = async {
        // connect() em UDP não envia nada; só revela qual interface seria usada.
        let s = UdpSocket::bind("0.0.0.0:0").await.ok()?;
        s.connect("1.1.1.1:53").await.ok()?;
        match s.local_addr().ok()?.ip() { IpAddr::V4(ip) => Some(ip), _ => None }
    };
    let (v4, v6, local, router) = tokio::join!(v4, v6, local, tokio::task::spawn_blocking(router_ip));
    let (a, b) = v4.unwrap_or_default();
    let public = a.or(b).and_then(|s| match s.ip() { IpAddr::V4(ip) => Some(ip), _ => None });
    let udp = match (a, b) {
        (None, None) => check("Rede", "Conexão direta", "fail", "UDP bloqueado", "A rede bloqueia o vídeo direto. Tente outra rede ou desligue a VPN."),
        (Some(a), Some(b)) if a.port() == b.port() => check("Rede", "Conexão direta", "ok", "NAT compatível", ""),
        (Some(_), Some(_)) => check("Rede", "Conexão direta", "warn", "NAT restrito", "Pode falhar com amigos que também têm NAT restrito. Teste com cada um."),
        _ => check("Rede", "Conexão direta", "warn", "NAT não confirmado", "Só um dos testes respondeu. Rode o diagnóstico de novo."),
    };
    let ipv6 = if v6.is_ok() { check("Rede", "IPv6", "ok", "Funcionando", "") }
        else { check("Rede", "IPv6", "warn", "Não encontrado", "Ative o IPv6 no roteador, se puder. Ele ajuda a conectar direto com seus amigos.") };
    let cg = match cgnat(public, router.unwrap_or_default(), local) {
        Cgnat::No => check("Rede", "CGNAT", "ok", "Não detectado", ""),
        Cgnat::Yes => check("Rede", "CGNAT", "warn", "Detectado", "A conexão direta ainda pode funcionar. Se falhar, peça um IP público à operadora."),
        Cgnat::Unknown => check("Rede", "CGNAT", "warn", "Não foi possível confirmar", "O roteador não informou o endereço dele. Ative o UPnP para confirmar."),
    };
    vec![udp, ipv6, cg]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_cgnat() {
        let ip = |s: &str| Some(s.parse().unwrap());
        assert_eq!(cgnat(ip("8.8.8.8"), ip("8.8.8.8"), ip("192.168.0.2")), Cgnat::No);
        assert_eq!(cgnat(ip("8.8.8.8"), ip("100.72.1.1"), ip("192.168.0.2")), Cgnat::Yes);
        assert_eq!(cgnat(ip("8.8.8.8"), None, ip("192.168.0.2")), Cgnat::Unknown);
        assert_eq!(cgnat(ip("8.8.8.8"), None, ip("8.8.8.8")), Cgnat::No);
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn prints_this_pc() {
        gst::init().unwrap();
        run(|c| println!("[{}] {} / {}: {}", c.level, c.area, c.name, c.result)).await;
    }
}
