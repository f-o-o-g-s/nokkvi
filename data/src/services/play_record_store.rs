//! Where nokkvi's own play record is kept: app.redb, one row per play, keyed
//! by account and start. It can't be fetched again, so signing out leaves it.
//! Every call blocks; run them on a blocking thread
//! (`backend::play_record` does, and keeps the writes in order).

use anyhow::Result;
use tracing::warn;

use crate::{
    services::{
        queue::slots::QueueOwner,
        state_storage::{PlayRecordTable, StateStorage},
    },
    types::play_record::{PlayRow, RecordWrite},
};

/// One account's play record.
#[derive(Clone)]
pub struct PlayRecordStore {
    storage: StateStorage,
    owner: String,
}

impl std::fmt::Debug for PlayRecordStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayRecordStore").finish_non_exhaustive()
    }
}

impl PlayRecordStore {
    /// `storage` is a view of its own (`StateStorage::session_view`): the last
    /// play is written while its session ends.
    pub fn new(storage: StateStorage, owner: &QueueOwner) -> Self {
        Self {
            storage,
            owner: owner.key().to_owned(),
        }
    }

    /// Do `writes` in their order, all of them or none.
    pub fn apply(&self, writes: &[RecordWrite]) -> Result<()> {
        if writes.is_empty() {
            return Ok(());
        }
        let owner = self.owner.as_str();
        self.storage.write_play_record(|table| {
            for write in writes {
                match write {
                    RecordWrite::Put(row) => {
                        let bytes = serde_json::to_vec(row)?;
                        table.insert((owner, row.started_ms), bytes.as_slice())?;
                    }
                    RecordWrite::Delete(started_ms) => {
                        table.remove((owner, *started_ms))?;
                    }
                    RecordWrite::Clear => clear(table, owner)?,
                }
            }
            Ok(())
        })
    }

    /// Every row, the oldest first. One that can't be read (a newer nokkvi's,
    /// a damaged one) is left out here and left alone on disk.
    pub fn rows(&self) -> Result<Vec<PlayRow>> {
        let Some(table) = self.storage.play_record()? else {
            return Ok(Vec::new());
        };
        let owner = self.owner.as_str();
        let mut rows = Vec::new();
        let mut unreadable = 0_usize;
        for entry in table.range((owner, i64::MIN)..=(owner, i64::MAX))? {
            let (key, value) = entry?;
            match serde_json::from_slice::<PlayRow>(value.value()) {
                Ok(mut row) => {
                    row.started_ms = key.value().1;
                    rows.push(row);
                }
                Err(_) => unreadable += 1,
            }
        }
        if unreadable > 0 {
            warn!(" [PLAY RECORD] {unreadable} rows can't be read and are left out");
        }
        Ok(rows)
    }

    /// Delete this account's whole record.
    pub fn clear(&self) -> Result<()> {
        self.apply(&[RecordWrite::Clear])
    }
}

/// Every row of `owner` and nobody else's, the unreadable ones too.
fn clear(table: &mut PlayRecordTable<'_>, owner: &str) -> Result<()> {
    table.retain_in((owner, i64::MIN)..=(owner, i64::MAX), |_, _| false)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::play_record::{Heard, HowEnded};

    fn storage() -> (tempfile::TempDir, StateStorage) {
        let dir = tempfile::TempDir::new().unwrap();
        let storage = StateStorage::new(dir.path().join("app.redb")).unwrap();
        (dir, storage)
    }

    fn store(storage: &StateStorage, user: &str) -> PlayRecordStore {
        let owner = QueueOwner::new("http://music.example", user);
        PlayRecordStore::new(storage.session_view(), &owner)
    }

    fn row(started_ms: i64, seconds: u32) -> PlayRow {
        PlayRow {
            started_ms,
            what: Heard::Song {
                id: "s1".to_owned(),
                title: "Title".to_owned(),
                artist: "Artist".to_owned(),
                album: "Album".to_owned(),
                length: 240,
            },
            seconds,
            left_at: seconds + 3,
            ended: Some(HowEnded::Skipped),
        }
    }

    #[test]
    fn rows_come_back_oldest_first_and_a_later_state_replaces_an_earlier() {
        let (_dir, storage) = storage();
        let store = store(&storage, "alice");
        assert_eq!(store.rows().unwrap(), [], "before the first write");
        let put = |ms, seconds| RecordWrite::Put(row(ms, seconds));
        store.apply(&[put(2_000, 60), put(-1, 5)]).unwrap();
        store.apply(&[put(2_000, 90), put(1_000, 7)]).unwrap();
        assert_eq!(
            store.rows().unwrap(),
            [row(-1, 5), row(1_000, 7), row(2_000, 90)]
        );
        store.apply(&[RecordWrite::Delete(1_000)]).unwrap();
        assert_eq!(store.rows().unwrap(), [row(-1, 5), row(2_000, 90)]);
    }

    #[test]
    fn a_clear_takes_one_accounts_rows_and_keeps_its_place_among_the_writes() {
        let (_dir, storage) = storage();
        // One name the start of the other's.
        let (al, alice) = (store(&storage, "al"), store(&storage, "alice"));
        al.apply(&[RecordWrite::Put(row(1, 10))]).unwrap();
        alice.apply(&[RecordWrite::Put(row(1, 20))]).unwrap();
        al.apply(&[
            RecordWrite::Put(row(2, 11)),
            RecordWrite::Clear,
            RecordWrite::Put(row(3, 12)),
        ])
        .unwrap();
        assert_eq!(al.rows().unwrap(), [row(3, 12)]);
        assert_eq!(alice.rows().unwrap(), [row(1, 20)]);
        alice.clear().unwrap();
        assert_eq!(alice.rows().unwrap(), []);
        assert_eq!(al.rows().unwrap(), [row(3, 12)]);
    }

    #[test]
    fn an_unreadable_row_is_skipped_and_left_alone() {
        let (_dir, storage) = storage();
        let store = store(&storage, "alice");
        store.apply(&[RecordWrite::Put(row(1, 10))]).unwrap();
        let newer = br#"{"started_ms":2,"what":{"podcast":{}}}"#;
        storage
            .write_play_record(|table| {
                table.insert((store.owner.as_str(), 2), newer.as_slice())?;
                Ok(())
            })
            .unwrap();
        assert_eq!(store.rows().unwrap(), [row(1, 10)]);
        store.apply(&[RecordWrite::Put(row(3, 30))]).unwrap();
        let table = storage.play_record().unwrap().unwrap();
        let kept = table.get((store.owner.as_str(), 2)).unwrap().unwrap();
        assert_eq!(kept.value(), newer);
    }

    /// Rows out there have these words: a renamed one reads as a damaged row.
    #[test]
    fn the_rows_on_disk_keep_their_words() {
        let song = r#"{"started_ms":5,"what":{"song":{"id":"s1","title":"Title","artist":"Artist","album":"Album","length":240}},"seconds":9,"left_at":12,"ended":"skipped"}"#;
        assert_eq!(serde_json::to_string(&row(5, 9)).unwrap(), song);
        let read = |json: &str| serde_json::from_str::<PlayRow>(json).unwrap();
        assert_eq!(read(song), row(5, 9));
        let sitting = read(
            r#"{"started_ms":6,"what":{"radio":{"station":"Station"}},"seconds":70,"left_at":0,"ended":"stopped"}"#,
        );
        assert_eq!(
            (sitting.seconds, sitting.ended),
            (70, Some(HowEnded::Stopped))
        );
        // Fields that came later may be missing.
        let bare = read(r#"{"started_ms":7,"what":{"song":{"id":"s1"}},"ended":"finished"}"#);
        assert_eq!((bare.seconds, bare.ended), (0, Some(HowEnded::Finished)));
        assert_eq!(
            read(r#"{"started_ms":7,"what":{"song":{"id":"s1"}}}"#).ended,
            None
        );
    }

    /// The last play is written after its session's own storage has retired.
    #[test]
    fn a_retired_session_still_gets_its_last_play_written() {
        let (_dir, root) = storage();
        let session = root.session_view();
        let store = store(&session, "alice");
        session.retire();
        store.apply(&[RecordWrite::Put(row(1, 10))]).unwrap();
        assert_eq!(store.rows().unwrap(), [row(1, 10)]);
    }
}
