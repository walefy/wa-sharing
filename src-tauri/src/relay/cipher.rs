use super::message::Envelope;
use anyhow::{Context, Result};
use base64::{Engine, prelude::BASE64_STANDARD};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce, aead::Aead};
use k256::schnorr::SigningKey;
use serde_json::json;
use sha2::{Digest, Sha256, digest::Output};
use std::time::{SystemTime, UNIX_EPOCH};

pub const EPHEMERAL_KIND: u32 = 25_519;
const NONCE_LENGTH: usize = 12;

pub struct RoomCipher {
    pub topic: String,
    cipher: ChaCha20Poly1305,
    throwaway_identity: SigningKey,
}

impl RoomCipher {
    pub fn new(code: &str) -> Result<Self> {
        Ok(Self {
            topic: hex(&derive(code, "topic")),
            cipher: ChaCha20Poly1305::new(&derive(code, "key")),
            throwaway_identity: SigningKey::from_bytes(&rand::random::<[u8; 32]>())?,
        })
    }

    pub fn seal(&self, envelope: &Envelope) -> Result<String> {
        let nonce: [u8; NONCE_LENGTH] = rand::random();
        let plain = serde_json::to_vec(envelope)?;
        let sealed = self
            .cipher
            .encrypt(Nonce::from_slice(&nonce), plain.as_slice())
            .ok()
            .context("cifra")?;
        let content = [nonce.as_slice(), &sealed].concat();
        self.signed_event(&BASE64_STANDARD.encode(content))
    }

    pub fn open(&self, content: &str) -> Option<Envelope> {
        let content = BASE64_STANDARD.decode(content).ok()?;
        let (nonce, sealed) = content.split_at_checked(NONCE_LENGTH)?;
        let plain = self.cipher.decrypt(Nonce::from_slice(nonce), sealed).ok()?;
        serde_json::from_slice(&plain).ok()
    }

    fn signed_event(&self, content: &str) -> Result<String> {
        let author = hex(&self.throwaway_identity.verifying_key().to_bytes());
        let created_at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let tags = json!([["t", self.topic]]);
        let signed_fields = json!([0, author, created_at, EPHEMERAL_KIND, tags, content]);
        let id = Sha256::digest(signed_fields.to_string());
        let signature = self.throwaway_identity.sign_raw(&id, &rand::random())?;
        let event = json!({
            "id": hex(&id),
            "pubkey": author,
            "created_at": created_at,
            "kind": EPHEMERAL_KIND,
            "tags": tags,
            "content": content,
            "sig": hex(&signature.to_bytes()),
        });
        Ok(json!(["EVENT", event]).to_string())
    }
}

fn derive(code: &str, purpose: &str) -> Output<Sha256> {
    Sha256::digest(format!("wa-sharing/1/{purpose}/{code}"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::{super::message::Body, *};
    use serde_json::Value;

    #[test]
    fn only_the_code_opens_a_message() {
        let sender = RoomCipher::new("A").unwrap();
        let same_room = RoomCipher::new("A").unwrap();
        let other_room = RoomCipher::new("B").unwrap();
        let envelope = Envelope {
            to_host: true,
            peer: 7,
            message_id: 1,
            body: Body::Ping,
        };
        let event: Value = serde_json::from_str(&sender.seal(&envelope).unwrap()).unwrap();
        let content = event[1]["content"].as_str().unwrap();
        assert_eq!(same_room.open(content).unwrap().peer, 7);
        assert!(other_room.open(content).is_none());
        assert_eq!(sender.topic, same_room.topic);
        assert_ne!(sender.topic, other_room.topic);
    }

    #[test]
    fn stays_compatible_with_previous_versions() {
        let cipher = RoomCipher::new("ABCDEFGHJKLMNPQR").unwrap();
        assert_eq!(
            cipher.topic,
            "4981a6daab999e6802ccfac6ba5ca0e7793149b85dd4d814acfd4eea439c2299"
        );
    }
}
