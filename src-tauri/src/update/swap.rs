use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub fn replace_files(
    app: &Path,
    new: &Path,
    old: &Path,
    is_ours: impl Fn(&Path) -> bool,
) -> io::Result<()> {
    let mut retired = files_in(app)?;
    retired.retain(|file| is_ours(file));
    let arriving = files_in(new)?;

    let mut moves = Moves::default();
    let retiring = retired.iter().map(|file| (app, old, file));
    let installing = arriving.iter().map(|file| (new, app, file));
    for (from, to, file) in retiring.chain(installing) {
        if let Err(error) = moves.run(from.join(file), to.join(file)) {
            moves.undo();
            return Err(error);
        }
    }
    Ok(())
}

#[derive(Default)]
struct Moves(Vec<(PathBuf, PathBuf)>);

impl Moves {
    fn run(&mut self, from: PathBuf, to: PathBuf) -> io::Result<()> {
        if to.exists() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::rename(&from, &to)?;
        self.0.push((from, to));
        Ok(())
    }

    fn undo(self) {
        for (from, to) in self.0.into_iter().rev() {
            if let Err(error) = fs::rename(&to, &from) {
                eprintln!("{}: {error}", from.display());
            }
        }
    }
}

fn files_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = vec![];
    let mut pending = vec![PathBuf::new()];
    while let Some(current) = pending.pop() {
        for entry in fs::read_dir(folder.join(&current))? {
            let entry = entry?;
            let path = current.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folders(PathBuf);

    impl Folders {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("wa-troca-{}", rand::random::<u64>()));
            let folders = Self(root);
            folders.write("app/app.exe", "1");
            folders.write("app/plugins/removed.dll", "1");
            folders.write("app/notes.txt", "do usuário");
            folders.write("app/.new/app.exe", "2");
            folders.write("app/.new/plugins/added.dll", "2");
            folders
        }

        fn write(&self, name: &str, content: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }

        fn read(&self, name: &str) -> Option<String> {
            fs::read_to_string(self.0.join(name)).ok()
        }

        fn swap(&self) -> io::Result<()> {
            let app = self.0.join("app");
            replace_files(&app, &app.join(".new"), &app.join(".old"), |file| {
                file.starts_with("plugins") || file == Path::new("app.exe")
            })
        }
    }

    impl Drop for Folders {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn replaces_the_app_and_keeps_the_files_of_the_user() {
        let folders = Folders::new();
        folders.swap().unwrap();
        assert_eq!(folders.read("app/app.exe").unwrap(), "2");
        assert_eq!(folders.read("app/plugins/added.dll").unwrap(), "2");
        assert_eq!(folders.read("app/plugins/removed.dll"), None);
        assert_eq!(folders.read("app/notes.txt").unwrap(), "do usuário");
        assert_eq!(folders.read("app/.old/app.exe").unwrap(), "1");
    }

    #[test]
    fn a_failure_brings_everything_back() {
        let folders = Folders::new();
        folders.write("app/.new/notes.txt", "do pacote");
        assert!(folders.swap().is_err());
        assert_eq!(folders.read("app/app.exe").unwrap(), "1");
        assert_eq!(folders.read("app/plugins/removed.dll").unwrap(), "1");
        assert_eq!(folders.read("app/notes.txt").unwrap(), "do usuário");
        assert_eq!(folders.read("app/plugins/added.dll"), None);
    }
}
