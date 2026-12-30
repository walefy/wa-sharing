mod admission;
mod entry;
mod guests;
mod proof;
mod room;
#[cfg(all(test, target_os = "linux"))]
mod tests;

pub use entry::{Accepted, Destination, NoEntry, Presence, Session, Visitor, request_entry};
pub use room::{Decision, JoinRequest, Room};

const MAX_NAME_LENGTH: usize = 24;

fn public_relays() -> Vec<String> {
    crate::relay::RELAYS
        .iter()
        .map(|url| url.to_string())
        .collect()
}

fn clean_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_LENGTH)
        .collect();
    match name.trim() {
        "" => "Sem nome".into(),
        name => name.into(),
    }
}
