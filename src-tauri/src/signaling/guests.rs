use crate::relay::HostCard;
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
};

#[derive(Clone)]
pub enum Stage {
    Waiting,
    Offered { sdp: String, host: Option<HostCard> },
    Answered,
    Refused(String),
}

pub struct Guest {
    pub name: String,
    pub id: Option<String>,
    pub stage: Stage,
}

#[derive(Default)]
pub struct Guests {
    by_peer: Mutex<HashMap<u64, Guest>>,
    admitted: Mutex<HashMap<String, u64>>,
}

impl Guests {
    pub fn lock(&self) -> MutexGuard<'_, HashMap<u64, Guest>> {
        self.by_peer.lock().unwrap()
    }

    pub fn set_stage(&self, peer: u64, stage: Stage) {
        if let Some(guest) = self.lock().get_mut(&peer) {
            guest.stage = stage;
        }
    }

    pub fn waiting_count(&self) -> usize {
        let guests = self.lock();
        let waiting = guests
            .values()
            .filter(|guest| matches!(guest.stage, Stage::Waiting));
        waiting.count()
    }

    pub fn admit(&self, id: &str, peer: u64) -> Option<u64> {
        self.admitted.lock().unwrap().insert(id.into(), peer)
    }

    pub fn was_admitted(&self, id: &str) -> bool {
        self.admitted.lock().unwrap().contains_key(id)
    }

    pub fn revoke(&self, id: &str) {
        self.admitted.lock().unwrap().remove(id);
    }

    pub fn dismiss(&self, peer: u64) {
        self.lock().remove(&peer);
        self.admitted
            .lock()
            .unwrap()
            .retain(|_, last| *last != peer);
    }
}
