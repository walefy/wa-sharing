use crate::{contacts::Contacts, share::Share, signaling::Decision, watch::Viewing};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tauri::{AppHandle, Emitter};
use tokio::sync::{Mutex as AsyncMutex, oneshot};

pub const MAIN_WINDOW: &str = "main";

pub type Reply<T> = Result<T, String>;

pub struct App {
    pub contacts: Arc<Contacts>,
    pub share: AsyncMutex<Option<Share>>,
    pub viewing: Mutex<Option<Viewing>>,
    pub pending_requests: Mutex<HashMap<u64, oneshot::Sender<Decision>>>,
    last_id: AtomicU64,
}

impl App {
    pub fn new(contacts: Contacts) -> Self {
        Self {
            contacts: Arc::new(contacts),
            share: AsyncMutex::default(),
            viewing: Mutex::default(),
            pending_requests: Mutex::default(),
            last_id: AtomicU64::default(),
        }
    }

    pub fn next_id(&self) -> u64 {
        self.last_id.fetch_add(1, Ordering::Relaxed)
    }
}

pub fn failure(error: impl Into<anyhow::Error>) -> String {
    let error = error.into();
    eprintln!("{error:#}");
    error.to_string()
}

pub fn notify_ui(app: &AppHandle, event: &str, payload: impl serde::Serialize + Clone) {
    let _ = app.emit_to(MAIN_WINDOW, event, payload);
}
