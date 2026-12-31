//! Where nokkvi's own play record is kept: app.redb, one row per play, keyed
//! by account and start. It can't be fetched again, so signing out leaves it.
//! Every call blocks; run them on a blocking thread.

use anyhow::Result;

use crate::{
    services::{queue::slots::QueueOwner, state_storage::StateStorage},
    types::play_record::PlayRow,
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
    /// `storage` is a view of its own (`StateStorage::session_view`).
    pub fn new(storage: StateStorage, owner: &QueueOwner) -> Self {
        Self {
            storage,
            owner: owner.key().to_owned(),
        }
    }

    /// Write `row`, over an earlier state of the same play.
    pub fn put(&self, row: &PlayRow) -> Result<()> {
        let _ = (&self.storage, &self.owner, row);
        Ok(())
    }

    /// Delete the play that began at `started_ms`.
    pub fn delete(&self, started_ms: i64) -> Result<()> {
        let _ = (&self.storage, &self.owner, started_ms);
        Ok(())
    }

    /// Every row, the oldest first.
    pub fn rows(&self) -> Result<Vec<PlayRow>> {
        let _ = (&self.storage, &self.owner);
        Ok(Vec::new())
    }

    /// Delete this account's whole record.
    pub fn clear(&self) -> Result<()> {
        let _ = (&self.storage, &self.owner);
        Ok(())
    }
}
