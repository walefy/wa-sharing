use super::swap::replace_files;
use anyhow::{Context, Result, ensure};
use std::{
    env,
    fs::{self, File},
    io,
    path::{Component, Path, PathBuf},
};
use zip::ZipArchive;

pub const ASSET: &str = "WA-Sharing-windows-x86_64.zip";
const DOWNLOAD: &str = ".wa-sharing-download";
const CANDIDATE: &str = ".wa-sharing-new";
const RETIRED: &str = ".wa-sharing-old";
const PROGRAM: &str = "WA Sharing.exe";
const PLUGINS: &str = "gstreamer-plugins";

pub fn location() -> Option<PathBuf> {
    let program = env::current_exe().ok()?;
    let is_packaged = program.with_file_name(PLUGINS).is_dir();
    is_packaged.then_some(program)
}

pub fn download_path(location: &Path) -> PathBuf {
    location.with_file_name(DOWNLOAD)
}

pub fn prepare(downloaded: &Path, location: &Path) -> Result<PathBuf> {
    let folder = location.with_file_name(CANDIDATE);
    if folder.exists() {
        fs::remove_dir_all(&folder)?;
    }
    extract(downloaded, &folder)?;
    let program = folder.join(PROGRAM);
    ensure!(program.is_file(), "O arquivo baixado está incompleto.");
    let expected = folder.join(location.file_name().context("nome")?);
    fs::rename(program, &expected)?;
    Ok(expected)
}

fn extract(package: &Path, folder: &Path) -> Result<()> {
    let mut archive = ZipArchive::new(File::open(package)?)?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let name = entry
            .enclosed_name()
            .context("O arquivo baixado é inválido.")?;
        let inside_package: PathBuf = name.components().skip(1).collect();
        let is_plain = inside_package
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        ensure!(is_plain, "O arquivo baixado é inválido.");
        if entry.is_dir() || inside_package.as_os_str().is_empty() {
            continue;
        }
        let path = folder.join(inside_package);
        fs::create_dir_all(path.parent().context("pasta")?)
            .context("Não foi possível gravar na pasta do app.")?;
        io::copy(&mut entry, &mut File::create(path)?)?;
    }
    Ok(())
}

pub fn replace(candidate: &Path, location: &Path) -> Result<PathBuf> {
    let app = location.parent().context("pasta")?;
    let new = candidate.parent().context("pasta")?;
    let old = app.join(RETIRED);
    if old.exists() {
        fs::remove_dir_all(&old)?;
    }
    let program = location.file_name().context("nome")?;
    let is_ours = |path: &Path| {
        let is_library = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("dll"));
        path.starts_with(PLUGINS)
            || path == program
            || (is_library && path.components().count() == 1)
    };
    replace_files(app, new, &old, is_ours)
        .context("Não foi possível trocar os arquivos do app.")?;
    let _ = fs::remove_dir_all(new);
    Ok(location.to_owned())
}

pub fn clean(location: &Path) -> bool {
    let download = location.with_file_name(DOWNLOAD);
    let is_download_gone = !download.exists() || fs::remove_file(download).is_ok();
    let are_folders_gone = [CANDIDATE, RETIRED].into_iter().all(|name| {
        let leftover = location.with_file_name(name);
        !leftover.exists() || fs::remove_dir_all(leftover).is_ok()
    });
    is_download_gone && are_folders_gone
}
