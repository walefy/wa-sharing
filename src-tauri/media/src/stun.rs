use anyhow::{Context, Result, bail};
use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use tokio::{
    net::{UdpSocket, lookup_host},
    task::JoinSet,
    time::timeout,
};

pub const SERVERS: [&str; 3] = [
    "stun.l.google.com:19302",
    "global.stun.twilio.com:3478",
    "stun.nextcloud.com:3478",
];

const HEADER_LENGTH: usize = 20;
const BINDING_REQUEST: [u8; 4] = [0, 1, 0, 0];
const BINDING_SUCCESS: [u8; 2] = [1, 1];
const MAPPED_ADDRESS: u16 = 0x01;
const IPV4_FAMILY: u8 = 1;
const ATTEMPTS: u32 = 3;
const REPLY_TIMEOUT: Duration = Duration::from_millis(700);

pub async fn first_to_answer() -> Option<&'static str> {
    let mut attempts = JoinSet::new();
    for server in SERVERS {
        attempts.spawn(async move {
            let socket = UdpSocket::bind("0.0.0.0:0").await?;
            public_address(&socket, server).await?;
            anyhow::Ok(server)
        });
    }
    while let Some(attempt) = attempts.join_next().await {
        if let Ok(Ok(server)) = attempt {
            return Some(server);
        }
    }
    None
}

pub async fn public_address(socket: &UdpSocket, server: &str) -> Result<SocketAddr> {
    let wants_ipv6 = socket.local_addr()?.is_ipv6();
    let server = lookup_host(server)
        .await?
        .find(|address| address.is_ipv6() == wants_ipv6)
        .context("sem endereço")?;
    let transaction = classic_transaction();
    let request = [&BINDING_REQUEST[..], &transaction].concat();

    for _ in 0..ATTEMPTS {
        socket.send_to(&request, server).await?;
        let mut buffer = [0; 1024];
        while let Ok(received) = timeout(REPLY_TIMEOUT, socket.recv_from(&mut buffer)).await {
            let (length, _) = received?;
            if let Some(address) = parse_reply(&buffer[..length], &transaction) {
                return Ok(address);
            }
        }
    }
    bail!("sem resposta")
}

fn classic_transaction() -> [u8; 16] {
    let mut transaction: [u8; 16] = rand::random();
    transaction[0] = 0;
    transaction
}

fn parse_reply(message: &[u8], transaction: &[u8]) -> Option<SocketAddr> {
    let (header, mut attributes) = message.split_at_checked(HEADER_LENGTH)?;
    if header[..2] != BINDING_SUCCESS || header[4..] != *transaction {
        return None;
    }
    while attributes.len() >= 4 {
        let kind = u16::from_be_bytes([attributes[0], attributes[1]]);
        let length = u16::from_be_bytes([attributes[2], attributes[3]]) as usize;
        let value = attributes.get(4..4 + length)?;
        if kind == MAPPED_ADDRESS && length >= 8 {
            return read_address(value);
        }
        attributes = attributes.get(4 + length.next_multiple_of(4)..)?;
    }
    None
}

fn read_address(value: &[u8]) -> Option<SocketAddr> {
    let port = u16::from_be_bytes([value[2], value[3]]);
    let address = &value[4..];
    let ip: IpAddr = if value[1] == IPV4_FAMILY {
        <[u8; 4]>::try_from(address.get(..4)?).ok()?.into()
    } else {
        <[u8; 16]>::try_from(address.get(..16)?).ok()?.into()
    };
    Some(SocketAddr::new(ip, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_public_address() {
        let transaction = [7; 16];
        let attribute = [0, 0x01, 0, 8, 0, 1, 0x13, 0x54, 203, 0, 113, 1];
        let message = [&[1, 1, 0, 12][..], &transaction, &attribute].concat();
        let address = parse_reply(&message, &transaction).unwrap();
        assert_eq!(address.to_string(), "203.0.113.1:4948");
        assert!(parse_reply(&message, &[8; 16]).is_none());
    }

    #[tokio::test]
    #[ignore = "usa a internet"]
    async fn every_server_answers() {
        for server in SERVERS {
            let socket = UdpSocket::bind("0.0.0.0:0").await.unwrap();
            let answer = public_address(&socket, server).await;
            assert!(answer.is_ok(), "{server} não respondeu");
        }
    }
}
