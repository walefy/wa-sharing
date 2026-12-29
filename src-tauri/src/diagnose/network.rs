use super::{
    Check, Subject,
    cgnat::{self, Cgnat},
    stun::public_address,
};
use crate::relay::RELAYS;
use anyhow::Result;
use futures_util::future::join_all;
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Duration,
};
use tokio::{net::UdpSocket, task::spawn_blocking, time::timeout};
use tokio_tungstenite::connect_async;

const FIRST_STUN: &str = "stun.cloudflare.com:3478";
const SECOND_STUN: &str = "stun.l.google.com:19302";
const OUTSIDE_ADDRESS: &str = "1.1.1.1:53";
const RELAY_TIMEOUT: Duration = Duration::from_secs(8);
const ROUTER_TIMEOUT: Duration = Duration::from_secs(3);

pub async fn rooms() -> Check {
    let subject = Subject {
        area: "Rede",
        name: "Serviço das salas",
    };
    let attempts = RELAYS
        .iter()
        .map(|url| timeout(RELAY_TIMEOUT, connect_async(*url)));
    let reached = join_all(attempts)
        .await
        .iter()
        .filter(|attempt| matches!(attempt, Ok(Ok(_))))
        .count();
    let result = format!("{reached} de {} servidores", RELAYS.len());
    match reached {
        0 => subject.fail(
            "Sem acesso",
            "Não dá para criar nem entrar em salas. Confira a internet, o firewall e o relógio do PC.",
        ),
        1 => subject.warn(
            result,
            "A sala funciona, mas pode cair se esse servidor sair do ar.",
        ),
        _ => subject.ok(result),
    }
}

pub async fn connection() -> [Check; 3] {
    let ((first, second), has_ipv6, local, router) = tokio::join!(
        public_ipv4_addresses(),
        has_ipv6(),
        local_ipv4(),
        spawn_blocking(router_ipv4),
    );
    let public = first.or(second).and_then(|address| ipv4(address.ip()));
    let router = router.unwrap_or_default();
    [
        direct_connection(first, second),
        ipv6(has_ipv6),
        carrier_nat(cgnat::detect(public, router, local)),
    ]
}

fn direct_connection(first: Option<SocketAddr>, second: Option<SocketAddr>) -> Check {
    let subject = Subject {
        area: "Rede",
        name: "Conexão direta",
    };
    match (first, second) {
        (None, None) => subject.fail(
            "UDP bloqueado",
            "A rede bloqueia o vídeo direto. Tente outra rede ou desligue a VPN.",
        ),
        (Some(first), Some(second)) if first.port() == second.port() => {
            subject.ok("NAT compatível")
        }
        (Some(_), Some(_)) => subject.warn(
            "NAT restrito",
            "Pode falhar com amigos que também têm NAT restrito. Teste com cada um.",
        ),
        _ => subject.warn(
            "NAT não confirmado",
            "Só um dos testes respondeu. Rode o diagnóstico de novo.",
        ),
    }
}

fn ipv6(is_working: bool) -> Check {
    let subject = Subject {
        area: "Rede",
        name: "IPv6",
    };
    if is_working {
        subject.ok("Funcionando")
    } else {
        subject.warn(
            "Não encontrado",
            "Ative o IPv6 no roteador, se puder. Ele ajuda a conectar direto com seus amigos.",
        )
    }
}

fn carrier_nat(cgnat: Cgnat) -> Check {
    let subject = Subject {
        area: "Rede",
        name: "CGNAT",
    };
    match cgnat {
        Cgnat::No => subject.ok("Não detectado"),
        Cgnat::Yes => subject.warn(
            "Detectado",
            "A conexão direta ainda pode funcionar. Se falhar, peça um IP público à operadora.",
        ),
        Cgnat::Unknown => subject.warn(
            "Não foi possível confirmar",
            "O roteador não informou o endereço dele. Ative o UPnP para confirmar.",
        ),
    }
}

async fn public_ipv4_addresses() -> (Option<SocketAddr>, Option<SocketAddr>) {
    let Ok(socket) = UdpSocket::bind("0.0.0.0:0").await else {
        return (None, None);
    };
    let first = public_address(&socket, FIRST_STUN).await.ok();
    let second = public_address(&socket, SECOND_STUN).await.ok();
    (first, second)
}

async fn has_ipv6() -> bool {
    let address: Result<SocketAddr> = async {
        let socket = UdpSocket::bind("[::]:0").await?;
        public_address(&socket, FIRST_STUN).await
    }
    .await;
    address.is_ok()
}

async fn local_ipv4() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    socket.connect(OUTSIDE_ADDRESS).await.ok()?;
    ipv4(socket.local_addr().ok()?.ip())
}

fn router_ipv4() -> Option<Ipv4Addr> {
    let options = igd_next::SearchOptions {
        timeout: Some(ROUTER_TIMEOUT),
        ..Default::default()
    };
    let gateway = igd_next::search_gateway(options).ok()?;
    ipv4(gateway.get_external_ip().ok()?)
}

fn ipv4(ip: IpAddr) -> Option<Ipv4Addr> {
    match ip {
        IpAddr::V4(ip) => Some(ip),
        IpAddr::V6(_) => None,
    }
}
