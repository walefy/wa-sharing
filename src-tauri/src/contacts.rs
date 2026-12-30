use crate::identity::Identity;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

const FILE_NAME: &str = "contacts.json";
const SECONDS_PER_DAY: u64 = 86_400;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Friend {
    pub id: String,
    pub name: String,
    pub may_watch_me: bool,
    pub lets_me_watch: bool,
}

impl Friend {
    fn is_useful(&self) -> bool {
        self.may_watch_me || self.lets_me_watch
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    secret: String,
    friends: Vec<Friend>,
}

pub struct Contacts {
    pub identity: Identity,
    friends: Mutex<Vec<Friend>>,
    file: Option<PathBuf>,
}

impl Contacts {
    pub fn load(folder: &Path) -> Self {
        let file = folder.join(FILE_NAME);
        let (identity, friends) = match read(&file) {
            Ok(saved) => saved,
            Err(error) => {
                eprintln!("contatos: {error:#}");
                let _ = fs::rename(&file, file.with_extension("damaged"));
                (Identity::generate(), vec![])
            }
        };
        let contacts = Self {
            identity,
            friends: Mutex::new(friends),
            file: Some(file),
        };
        contacts.save();
        contacts
    }

    #[cfg(test)]
    pub fn temporary() -> Self {
        Self {
            identity: Identity::generate(),
            friends: Mutex::default(),
            file: None,
        }
    }

    pub fn list(&self) -> Vec<Friend> {
        self.friends.lock().unwrap().clone()
    }

    pub fn name_of(&self, id: &str) -> Option<String> {
        let friends = self.friends.lock().unwrap();
        let friend = friends.iter().find(|friend| friend.id == id)?;
        Some(friend.name.clone())
    }

    pub fn may_watch_me(&self, id: &str) -> bool {
        let friends = self.friends.lock().unwrap();
        friends
            .iter()
            .any(|friend| friend.id == id && friend.may_watch_me)
    }

    pub fn let_watch_me(&self, id: &str, name: &str) {
        self.update(id, name, |friend| friend.may_watch_me = true);
    }

    pub fn remember_host(&self, id: &str, name: &str, lets_me_watch: bool) {
        self.update(id, name, |friend| friend.lets_me_watch = lets_me_watch);
    }

    pub fn stop_letting_watch(&self, id: &str) {
        self.change(id, |friend| friend.may_watch_me = false);
    }

    pub fn forget_host(&self, id: &str) {
        self.change(id, |friend| friend.lets_me_watch = false);
    }

    fn change(&self, id: &str, change: impl FnOnce(&mut Friend)) {
        let mut friends = self.friends.lock().unwrap();
        if let Some(friend) = friends.iter_mut().find(|friend| friend.id == id) {
            change(friend);
        }
        friends.retain(Friend::is_useful);
        drop(friends);
        self.save();
    }

    pub fn rooms_open_to(&self, friend: &str) -> Vec<String> {
        let today = today();
        (today - 1..=today + 1)
            .filter_map(|day| self.identity.room_secret(friend, &self.identity.id(), day))
            .collect()
    }

    pub fn room_of(&self, host: &str) -> Option<String> {
        self.identity.room_secret(host, host, today())
    }

    fn update(&self, id: &str, name: &str, change: impl FnOnce(&mut Friend)) {
        let mut friends = self.friends.lock().unwrap();
        let position = friends.iter().position(|friend| friend.id == id);
        let position = position.unwrap_or_else(|| {
            friends.push(Friend {
                id: id.into(),
                name: name.into(),
                may_watch_me: false,
                lets_me_watch: false,
            });
            friends.len() - 1
        });
        friends[position].name = name.into();
        change(&mut friends[position]);
        friends.retain(Friend::is_useful);
        drop(friends);
        self.save();
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let saved = Saved {
            secret: self.identity.secret(),
            friends: self.list(),
        };
        if let Err(error) = write(file, &saved) {
            eprintln!("contatos: {error:#}");
        }
    }
}

fn today() -> u64 {
    let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH);
    since_epoch
        .map_or(1, |time| time.as_secs() / SECONDS_PER_DAY)
        .max(1)
}

fn read(file: &Path) -> Result<(Identity, Vec<Friend>)> {
    if !file.exists() {
        return Ok((Identity::generate(), vec![]));
    }
    let saved: Saved = serde_json::from_slice(&fs::read(file)?)?;
    Ok((Identity::from_secret(&saved.secret)?, saved.friends))
}

fn write(file: &Path, saved: &Saved) -> Result<()> {
    fs::create_dir_all(file.parent().context("pasta")?)?;
    let unfinished = file.with_extension("new");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    serde_json::to_writer_pretty(options.open(&unfinished)?, saved)?;
    fs::rename(unfinished, file)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_identity_and_friends_between_runs() {
        let folder = std::env::temp_dir().join(format!("wa-contatos-{}", rand::random::<u64>()));
        let first = Contacts::load(&folder);
        first.let_watch_me("aa", "Bia");
        first.remember_host("aa", "Bia S.", true);
        first.remember_host("bb", "Teco", true);
        first.forget_host("bb");
        first.remember_host("cc", "Nando", false);
        first.forget_host("aa");

        let second = Contacts::load(&folder);
        assert_eq!(first.identity.id(), second.identity.id());
        assert_eq!(second.list(), first.list());
        assert_eq!(second.list().len(), 1);
        assert_eq!(second.list()[0].name, "Bia S.");
        assert!(second.may_watch_me("aa") && !second.may_watch_me("bb"));

        fs::write(folder.join(FILE_NAME), "estragado").unwrap();
        assert!(Contacts::load(&folder).list().is_empty());
        assert!(folder.join("contacts.damaged").exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_friend_finds_the_room_of_the_host() {
        let (host, guest) = (Contacts::temporary(), Contacts::temporary());
        let room = guest.room_of(&host.identity.id()).unwrap();
        assert!(host.rooms_open_to(&guest.identity.id()).contains(&room));
        assert!(!guest.rooms_open_to(&host.identity.id()).contains(&room));
    }
}
