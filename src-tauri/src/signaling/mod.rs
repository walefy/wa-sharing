mod entry;
mod room;
#[cfg(all(test, target_os = "linux"))]
mod tests;

pub use entry::{Accepted, Session, request_entry};
pub use room::{JoinRequest, Room};

fn public_relays() -> Vec<String> {
    crate::relay::RELAYS
        .iter()
        .map(|url| url.to_string())
        .collect()
}
