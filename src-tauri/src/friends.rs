use crate::{contacts::Friend, state::App};
use tauri::State;

#[tauri::command]
pub fn friends(state: State<App>) -> Vec<Friend> {
    state.contacts.list()
}

#[tauri::command]
pub fn forget_host(state: State<App>, id: String) {
    state.contacts.forget_host(&id);
}

#[tauri::command]
pub async fn stop_letting_watch(state: State<'_, App>, id: String) -> Result<(), ()> {
    state.contacts.stop_letting_watch(&id);
    if let Some(share) = state.share.lock().await.as_ref() {
        share.revoke(&id);
    }
    Ok(())
}
