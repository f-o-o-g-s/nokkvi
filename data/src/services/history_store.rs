//! The server's play log as kept on disk, one file per account (server and
//! user) under `paths::get_history_dir`, so the History view opens with every
//! play at once and only asks the server what changed.

use std::{collections::HashMap, path::PathBuf};

use anyhow::{Result, bail};

use crate::{
    services::{api::scrobble_log::Scrobble, queue::slots::QueueOwner},
    types::history::HistorySong,
};

/// What one account's file holds.
#[derive(Debug, Clone, Default, bincode_next::Encode, bincode_next::Decode)]
pub struct KeptLog {
    /// Every row the server has for this user, highest id first.
    pub scrobbles: Vec<Scrobble>,
    /// The songs those rows name, by id.
    pub songs: HashMap<String, HistorySong>,
}

/// One account's kept log.
#[derive(Debug)]
pub struct HistoryStore {
    path: PathBuf,
}

impl HistoryStore {
    pub fn for_owner(_owner: &QueueOwner) -> Result<Self> {
        bail!("the kept play log is not written yet")
    }

    pub fn load(&self) -> Option<KeptLog> {
        None
    }

    pub fn save(&self, _log: &KeptLog) -> Result<()> {
        bail!("no kept play log at {}", self.path.display())
    }

    pub fn delete_and_close(&self) -> Result<()> {
        bail!("no kept play log at {}", self.path.display())
    }
}
