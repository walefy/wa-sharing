use anyhow::{Context, Result};
use std::{
    env,
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

pub const ASSET: &str = "WA-Sharing-linux-x86_64.AppImage";
const DOWNLOAD: &str = ".wa-sharing-download";
const CANDIDATE: &str = ".wa-sharing-new";
const EXECUTABLE: u32 = 0o755;

pub fn location() -> Option<PathBuf> {
    let file = PathBuf::from(env::var_os("APPIMAGE")?);
    file.is_file().then(|| file.canonicalize().ok())?
}

pub fn download_path(location: &Path) -> PathBuf {
    location.with_file_name(DOWNLOAD)
}

pub fn prepare(downloaded: &Path, location: &Path) -> Result<PathBuf> {
    let candidate = location.with_file_name(CANDIDATE);
    fs::copy(downloaded, &candidate).context("Não foi possível gravar na pasta do app.")?;
    fs::set_permissions(&candidate, Permissions::from_mode(EXECUTABLE))?;
    Ok(candidate)
}

pub fn replace(candidate: &Path, location: &Path) -> Result<PathBuf> {
    fs::rename(candidate, location).context("Não foi possível trocar o arquivo do app.")?;
    Ok(location.to_owned())
}

pub fn clean(location: &Path) -> bool {
    [DOWNLOAD, CANDIDATE].into_iter().all(|name| {
        let leftover = location.with_file_name(name);
        !leftover.exists() || fs::remove_file(leftover).is_ok()
    })
}
