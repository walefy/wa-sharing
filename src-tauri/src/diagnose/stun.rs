use anyhow::{Context, Result, bail};
use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use tokio::{
    net::{UdpSocket, lookup_host},
    time::timeout,
};

const HEADER_LENGTH: usize = 20;
const BINDING_REQUEST: [u8; 4] = [0, 1, 0, 0];
const BINDING_SUCCESS: [u8; 2] = [1, 1];
const MAGIC_COOKIE: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];
const XOR_MAPPED_ADDRESS: u16 = 0x20;
const IPV4_FAMILY: u8 = 1;
const ATTEMPTS: u32 = 3;
const REPLY_TIMEOUT: Duration = Duration::from_millis(700);

pub async fn public_address(socket: &UdpSocket, server: &str) -> Result<SocketAddr> {
    let wants_ipv6 = socket.local_addr()?.is_ipv6();
    let server = lookup_host(server)
        .await?
        .find(|address| address.is_ipv6() == wants_ipv6)
        .context("sem endereço")?;
    let transaction: [u8; 12] = rand::random();
    let request = [&BINDING_REQUEST[..], &MAGIC_COOKIE, &transaction].concat();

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

fn parse_reply(message: &[u8], transaction: &[u8]) -> Option<SocketAddr> {
    let (header, mut attributes) = message.split_at_checked(HEADER_LENGTH)?;
    if header[..2] != BINDING_SUCCESS || header[8..] != *transaction {
        return None;
    }
    while attributes.len() >= 4 {
        let kind = u16::from_be_bytes([attributes[0], attributes[1]]);
        let length = u16::from_be_bytes([attributes[2], attributes[3]]) as usize;
        let value = attributes.get(4..4 + length)?;
        if kind == XOR_MAPPED_ADDRESS && length >= 8 {
            return unmask_address(value, &header[4..]);
        }
        attributes = attributes.get(4 + length.next_multiple_of(4)..)?;
    }
    None
}

fn unmask_address(value: &[u8], mask: &[u8]) -> Option<SocketAddr> {
    let port = u16::from_be_bytes([value[2] ^ mask[0], value[3] ^ mask[1]]);
    let address: Vec<u8> = value[4..].iter().zip(mask).map(|(a, b)| a ^ b).collect();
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
    fn reads_the_masked_address() {
        let transaction = [7; 12];
        let attribute = [0, 0x20, 0, 8, 0, 1, 0x32, 0x46, 0xEA, 0x12, 0xD5, 0x43];
        let message = [&[1, 1, 0, 12][..], &MAGIC_COOKIE, &transaction, &attribute].concat();
        let address = parse_reply(&message, &transaction).unwrap();
        assert_eq!(address.to_string(), "203.0.113.1:4948");
        assert!(parse_reply(&message, &[8; 12]).is_none());
    }
}
