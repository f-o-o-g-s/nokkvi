//! The server's play log as kept on disk, one file per account (server and
//! user) under `paths::get_history_dir`, so the History view opens with every
//! play at once and only asks the server what changed.
//!
//! A cache: a file that is missing, cut short or from another version reads as
//! nothing kept, and the log is fetched again. It says what somebody listened
//! to and when, so it is readable by its owner alone, and signing out or
//! removing the account deletes it. Work that a sign-out leaves running must
//! not write it back: [`HistoryStore::delete_and_close`] and
//! [`HistoryStore::save`] take turns, and nothing is saved after the first.

use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result};
use parking_lot::Mutex;

use crate::{
    services::{api::scrobble_log::Scrobble, queue::slots::QueueOwner},
    types::history::HistorySong,
};

/// Ahead of the version, so another program's file is never decoded.
const MAGIC: &[u8; 4] = b"NKHL";

/// Goes up with any change to [`KeptLog`]'s layout, `Song`'s included.
const VERSION: u8 = 1;

/// What one account's file holds.
#[derive(Debug, Clone, Default, bincode_next::Encode, bincode_next::Decode)]
pub struct KeptLog {
    /// Every row the server has for this user, in no promised order.
    pub scrobbles: Vec<Scrobble>,
    /// The songs those rows name, by id. Shared, so that a copy to write out
    /// costs no copy of the songs.
    pub songs: HashMap<String, Arc<HistorySong>>,
}

/// One account's kept log.
#[derive(Debug)]
pub struct HistoryStore {
    path: PathBuf,
    /// Set by [`Self::delete_and_close`]; held while the file is written.
    closed: Mutex<bool>,
}

impl HistoryStore {
    pub fn for_owner(owner: &QueueOwner) -> Result<Self> {
        Ok(Self::in_dir(
            &crate::utils::paths::get_history_dir()?,
            owner,
        ))
    }

    fn in_dir(dir: &Path, owner: &QueueOwner) -> Self {
        Self {
            path: dir.join(format!("{}.bin", crate::utils::hash::hex_md5(owner.key()))),
            closed: Mutex::new(false),
        }
    }

    /// The kept log, if there is one this version can read. Blocks.
    pub fn load(&self) -> Option<KeptLog> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!("Could not read the kept play log: {e}");
                }
                return None;
            }
        };
        let log = decode(&bytes);
        if log.is_none() {
            tracing::info!("The kept play log is from another version or damaged; fetching anew");
        }
        log
    }

    /// Replace the file. Blocks. Does nothing once the store is closed.
    pub fn save(&self, log: &KeptLog) -> Result<()> {
        let bytes = encode(log)?;
        let closed = self.closed.lock();
        if *closed {
            tracing::debug!("The account signed out; its play log is not kept");
            return Ok(());
        }
        let dir = self.path.parent().context("the play log has no folder")?;
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        let tmp = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        let written = write_private(&tmp, &bytes)
            .and_then(|()| std::fs::rename(&tmp, &self.path))
            .with_context(|| format!("write {}", self.path.display()));
        if written.is_err() {
            remove(&tmp)?;
        }
        written
    }

    /// Delete the file and keep any save still to come from bringing it back.
    pub fn delete_and_close(&self) -> Result<()> {
        let mut closed = self.closed.lock();
        *closed = true;
        remove(&self.path)
    }
}

/// Delete `path`; one that isn't there is as good.
fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("delete {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Write a file only its owner can read, from its first byte on.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(bytes)
}

fn encode(log: &KeptLog) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(1 << 20);
    bytes.extend_from_slice(MAGIC);
    bytes.push(VERSION);
    bincode_next::encode_into_std_write(log, &mut bytes, bincode_next::config::standard())
        .context("encode the play log")?;
    Ok(bytes)
}

fn decode(bytes: &[u8]) -> Option<KeptLog> {
    let body = bytes.strip_prefix(MAGIC)?.strip_prefix(&[VERSION])?;
    let (log, read) =
        bincode_next::decode_from_slice(body, bincode_next::config::standard()).ok()?;
    (read == body.len()).then_some(log)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::song::Song;

    fn log() -> KeptLog {
        let song = Song {
            id: "s1".to_owned(),
            title: "Night Bus".to_owned(),
            rating: Some(4),
            starred: true,
            ..Song::default()
        };
        let kept = HistorySong::new(song, true, Some("mbid-1".to_owned()));
        KeptLog {
            scrobbles: vec![Scrobble {
                id: 7,
                media_file_id: "s1".to_owned(),
                submission_time: 1_700_000_000,
            }],
            songs: HashMap::from([("s1".to_owned(), Arc::new(kept))]),
        }
    }

    fn store(dir: &Path, user: &str) -> HistoryStore {
        HistoryStore::in_dir(dir, &QueueOwner::new("http://music.test", user))
    }

    #[test]
    fn a_log_comes_back_as_it_was_kept_and_only_to_its_own_account() {
        let dir = tempfile::tempdir().unwrap();
        let mine = store(dir.path(), "ann");
        assert!(mine.load().is_none(), "nothing kept yet");
        mine.save(&log()).unwrap();

        let back = mine.load().expect("kept");
        assert_eq!(back.scrobbles, log().scrobbles);
        let song = &back.songs["s1"];
        assert_eq!(song.song.title, "Night Bus");
        assert_eq!((song.song.rating, song.song.starred), (Some(4), true));
        assert!(song.file_missing);
        assert_eq!(song.recording_mbid.as_deref(), Some("mbid-1"));
        assert_eq!(song.searchable_lower, log().songs["s1"].searchable_lower);

        assert!(store(dir.path(), "ben").load().is_none());
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            1,
            "no temp file is left beside it"
        );
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path(), "ann");
        store.save(&log()).unwrap();
        let mode = std::fs::metadata(&store.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_damaged_file_or_one_of_another_version_reads_as_nothing_kept() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path(), "ann");
        store.save(&log()).unwrap();
        let whole = std::fs::read(&store.path).unwrap();

        let mut other_version = whole.clone();
        other_version[MAGIC.len()] = VERSION + 1;
        let mut longer = whole.clone();
        longer.push(0);
        let cut = whole[..whole.len() - 3].to_vec();
        for bytes in [other_version, longer, cut, b"hello".to_vec(), Vec::new()] {
            std::fs::write(&store.path, bytes).unwrap();
            assert!(store.load().is_none());
        }
    }

    /// The join of a big log can outlive a sign-out: what it saves then must
    /// not put the deleted file back.
    #[test]
    fn nothing_is_saved_after_the_account_signed_out() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path(), "ann");
        store.save(&log()).unwrap();
        store.delete_and_close().unwrap();
        store.save(&log()).unwrap();
        assert!(!store.path.exists());
        store.delete_and_close().expect("nothing left to delete");
    }
}
