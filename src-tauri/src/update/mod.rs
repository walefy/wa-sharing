mod release;
#[cfg(any(windows, test))]
mod swap;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod package;
#[cfg(windows)]
#[path = "windows.rs"]
mod package;

use crate::state::{App, Reply, failure};
use anyhow::{Context, Result, bail};
use release::Release;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    thread,
    time::Duration,
};
use tauri::{AppHandle, State, ipc::Channel};
use tokio::{process::Command, task::spawn_blocking, time::timeout};

pub const INSTALL_ARGUMENT: &str = "--install-package";
const SELF_CHECK_TIMEOUT: Duration = Duration::from_secs(90);
const CLEANING_ATTEMPTS: u32 = 20;
const CLEANING_INTERVAL: Duration = Duration::from_secs(1);

#[tauri::command]
pub async fn check_update() -> Reply<Option<String>> {
    if package::location().is_none() {
        return Ok(None);
    }
    let release = Release::newer_than_this().await.map_err(failure)?;
    Ok(release.map(|release| release.version.to_string()))
}

#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    state: State<'_, App>,
    on_progress: Channel<u64>,
) -> Reply<()> {
    let is_busy = state.share.lock().await.is_some() || state.viewing.lock().unwrap().is_some();
    if is_busy {
        return Err("Termine a transmissão antes de atualizar.".into());
    }
    let program = download_and_install(|percent| {
        let _ = on_progress.send(percent);
    })
    .await
    .map_err(failure)?;
    app.cleanup_before_exit();
    start(&program).map_err(failure)?;
    app.exit(0);
    Ok(())
}

async fn download_and_install(on_progress: impl Fn(u64)) -> Result<PathBuf> {
    let location = package::location().context("Esta cópia do app não se atualiza sozinha.")?;
    let release = Release::newer_than_this()
        .await?
        .context("Você já está na versão mais recente.")?;
    let download = package::download_path(&location);
    let installed = async {
        release.download(&download, on_progress).await?;
        install(&download).await
    }
    .await;
    let _ = tokio::fs::remove_file(&download).await;
    installed
}

pub async fn install(downloaded: &Path) -> Result<PathBuf> {
    let location = package::location().context("Esta cópia do app não se atualiza sozinha.")?;
    let package = downloaded.to_owned();
    let target = location.clone();
    let candidate = spawn_blocking(move || package::prepare(&package, &target)).await??;
    if !works_on_this_pc(&candidate).await {
        package::clean(&location);
        bail!("A versão nova não funcionou neste PC. O app continua na versão atual.");
    }
    spawn_blocking(move || package::replace(&candidate, &location)).await?
}

async fn works_on_this_pc(program: &Path) -> bool {
    let check = Command::new(program)
        .arg("--self-check")
        .stdout(Stdio::null())
        .kill_on_drop(true)
        .status();
    matches!(timeout(SELF_CHECK_TIMEOUT, check).await, Ok(Ok(status)) if status.success())
}

fn start(program: &Path) -> Result<()> {
    let folder = program.parent().context("pasta")?;
    std::process::Command::new(program)
        .current_dir(folder)
        .spawn()
        .context("A atualização terminou. Abra o app de novo.")?;
    Ok(())
}

pub fn clean_leftovers() {
    let Some(location) = package::location() else {
        return;
    };
    thread::spawn(move || {
        for _ in 0..CLEANING_ATTEMPTS {
            if package::clean(&location) {
                return;
            }
            thread::sleep(CLEANING_INTERVAL);
        }
    });
}
