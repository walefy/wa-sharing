#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod bundled;
mod capture;
mod contacts;
mod diagnose;
mod friends;
mod identity;
mod player_window;
mod relay;
mod share;
mod signaling;
mod sound;
mod state;
mod update;
mod watch;

use contacts::Contacts;
use state::App;
use std::{path::PathBuf, time::Duration};
use tauri::{
    Manager, Window, WindowEvent,
    ipc::{Channel, Response},
};
use tokio::{task::spawn_blocking, time::timeout};

const THUMBNAIL_TIMEOUT: Duration = Duration::from_secs(2);

#[tauri::command]
async fn sources() -> Vec<capture::Source> {
    spawn_blocking(capture::sources).await.unwrap_or_default()
}

#[tauri::command]
async fn thumbnail(source: String) -> Response {
    let drawing = spawn_blocking(move || capture::thumbnail(&source));
    let image = match timeout(THUMBNAIL_TIMEOUT, drawing).await {
        Ok(Ok(Some(image))) => image,
        _ => vec![],
    };
    Response::new(image)
}

#[tauri::command]
async fn sound_programs() -> Option<sound::Programs> {
    spawn_blocking(sound::programs).await.ok()
}

#[tauri::command]
async fn diagnose(on_check: Channel<diagnose::Check>) {
    diagnose::run(|check| {
        let _ = on_check.send(check);
    })
    .await
}

fn quit_with_main_window(window: &Window, event: &WindowEvent) {
    if window.label() == state::MAIN_WINDOW && matches!(event, WindowEvent::Destroyed) {
        window.app_handle().exit(0);
    }
}

fn package_to_install() -> Option<PathBuf> {
    let mut arguments = std::env::args_os();
    arguments.find(|argument| argument == update::INSTALL_ARGUMENT)?;
    arguments.next().map(PathBuf::from)
}

fn main() {
    #[cfg(windows)]
    bundled::use_bundled_plugins();
    if let Err(error) = gst::init() {
        eprintln!("GStreamer: {error}");
        std::process::exit(1);
    }
    if std::env::args().any(|argument| argument == "--self-check") {
        let exit_code = if diagnose::self_check() { 0 } else { 1 };
        std::process::exit(exit_code);
    }
    if let Some(package) = package_to_install() {
        let installed = tauri::async_runtime::block_on(update::install(&package));
        if let Err(error) = &installed {
            eprintln!("{error:#}");
        }
        std::process::exit(if installed.is_ok() { 0 } else { 1 });
    }
    update::clean_leftovers();
    tauri::Builder::default()
        .setup(|app| {
            let folder = app.path().app_config_dir()?;
            app.manage(App::new(Contacts::load(&folder)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            sources,
            thumbnail,
            sound_programs,
            diagnose,
            share::start_share,
            share::switch_share,
            share::change_sound,
            share::stop_share,
            share::share_stats,
            share::answer_request,
            friends::friends,
            friends::forget_host,
            friends::stop_letting_watch,
            update::check_update,
            update::install_update,
            watch::join_room,
            watch::leave_room,
            watch::set_volume,
        ])
        .on_window_event(quit_with_main_window)
        .run(tauri::generate_context!())
        .expect("falha ao abrir o app");
}
