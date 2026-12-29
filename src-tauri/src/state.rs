use crate::{share::Share, watch::Viewing};
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tauri::{AppHandle, Emitter};
use tokio::sync::{Mutex as AsyncMutex, oneshot};

pub const MAIN_WINDOW: &str = "main";

pub type Reply<T> = Result<T, String>;

#[derive(Default)]
pub struct App {
    pub share: AsyncMutex<Option<Share>>,
    pub viewing: Mutex<Option<Viewing>>,
    pub pending_requests: Mutex<HashMap<u64, oneshot::Sender<bool>>>,
    pub viewer_names: Mutex<HashMap<u64, String>>,
    last_id: AtomicU64,
}

impl App {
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
