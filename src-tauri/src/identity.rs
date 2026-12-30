use anyhow::{Context, Result};
use k256::{
    ecdh::diffie_hellman,
    schnorr::{Signature, SigningKey, VerifyingKey},
};
use sha2::{Digest, Sha256};

const KEY_LENGTH: usize = 32;
const SIGNATURE_LENGTH: usize = 64;

pub struct Identity(SigningKey);

impl Identity {
    pub fn generate() -> Self {
        loop {
            if let Ok(key) = SigningKey::from_bytes(&rand::random::<[u8; 32]>()) {
                return Self(key);
            }
        }
    }

    pub fn from_secret(secret: &str) -> Result<Self> {
        let bytes: [u8; KEY_LENGTH] = from_hex(secret).context("chave inválida")?;
        Ok(Self(SigningKey::from_bytes(&bytes)?))
    }

    pub fn secret(&self) -> String {
        to_hex(&self.0.to_bytes())
    }

    pub fn id(&self) -> String {
        to_hex(&self.0.verifying_key().to_bytes())
    }

    pub fn sign(&self, parts: &[&str]) -> Result<String> {
        let signature = self.0.sign_raw(&digest(parts), &rand::random())?;
        Ok(to_hex(&signature.to_bytes()))
    }

    pub fn room_secret(&self, friend: &str, host: &str, day: u64) -> Option<String> {
        let friend = public_key(friend)?;
        let shared = diffie_hellman(self.0.as_nonzero_scalar(), friend.as_affine());
        let shared = to_hex(shared.raw_secret_bytes());
        let secret = digest(&["friend-room", &shared, host, &day.to_string()]);
        Some(to_hex(&secret))
    }
}

pub fn is_signed_by(id: &str, parts: &[&str], signature: &str) -> bool {
    let signature = from_hex::<SIGNATURE_LENGTH>(signature)
        .and_then(|bytes| Signature::try_from(&bytes[..]).ok());
    let (Some(key), Some(signature)) = (public_key(id), signature) else {
        return false;
    };
    key.verify_raw(&digest(parts), &signature).is_ok()
}

fn public_key(id: &str) -> Option<VerifyingKey> {
    VerifyingKey::from_bytes(&from_hex::<KEY_LENGTH>(id)?).ok()
}

fn digest(parts: &[&str]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    hasher.finalize().into()
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn from_hex<const LENGTH: usize>(text: &str) -> Option<[u8; LENGTH]> {
    let is_hex = text.len() == LENGTH * 2 && text.bytes().all(|b| b.is_ascii_hexdigit());
    if !is_hex {
        return None;
    }
    let mut bytes = [0; LENGTH];
    for (position, byte) in bytes.iter_mut().enumerate() {
        let start = position * 2;
        *byte = u8::from_str_radix(&text[start..start + 2], 16).ok()?;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_owner_signs_and_every_part_counts() {
        let (owner, stranger) = (Identity::generate(), Identity::generate());
        let signature = owner.sign(&["join", "sala", "7"]).unwrap();
        assert!(is_signed_by(
            &owner.id(),
            &["join", "sala", "7"],
            &signature
        ));
        assert!(!is_signed_by(
            &stranger.id(),
            &["join", "sala", "7"],
            &signature
        ));
        assert!(!is_signed_by(
            &owner.id(),
            &["join", "sala", "8"],
            &signature
        ));
        assert!(!is_signed_by(
            &owner.id(),
            &["join", "sala7", ""],
            &signature
        ));
        let not_a_key = "ff".repeat(KEY_LENGTH);
        let accents = "é".repeat(KEY_LENGTH);
        for broken in ["", "zz", "é", "00", &not_a_key, &accents] {
            assert!(!is_signed_by(&owner.id(), &["join"], broken));
            assert!(!is_signed_by(broken, &["join"], &signature));
        }
    }

    #[test]
    fn friends_reach_the_same_room_and_strangers_do_not() {
        let (host, guest) = (Identity::generate(), Identity::generate());
        let stranger = Identity::generate();
        let from_host = host.room_secret(&guest.id(), &host.id(), 5).unwrap();
        assert_eq!(
            guest.room_secret(&host.id(), &host.id(), 5),
            Some(from_host.clone())
        );
        assert_ne!(
            guest.room_secret(&host.id(), &guest.id(), 5),
            Some(from_host.clone())
        );
        assert_ne!(
            guest.room_secret(&host.id(), &host.id(), 6),
            Some(from_host.clone())
        );
        assert_ne!(
            stranger.room_secret(&host.id(), &host.id(), 5),
            Some(from_host)
        );
    }

    #[test]
    fn survives_being_saved() {
        let identity = Identity::generate();
        let restored = Identity::from_secret(&identity.secret()).unwrap();
        assert_eq!(identity.id(), restored.id());
    }
}
