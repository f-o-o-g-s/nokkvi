//! The session's way to nokkvi's own play record
//! (`services::play_record_store`): writes in the order they were noted, off
//! the UI thread.
//!
//! [`PlayRecordService::note`] only queues, so it runs right where a play ends
//! or a record is cleared, and that order is the order on disk: a clear is
//! never undone by a write that was already on its way. [`flush`] does what is
//! queued, by whoever comes first.
//!
//! [`flush`]: PlayRecordService::flush

use std::{collections::VecDeque, sync::Arc};

use anyhow::{Context, Result};
use parking_lot::Mutex;
use tracing::warn;

use crate::{
    backend::auth::AuthGateway,
    services::{
        play_record_store::PlayRecordStore, queue::slots::QueueOwner, state_storage::StateStorage,
    },
    types::{
        history::Day,
        play_record::{RecordStats, RecordWrite, record_stats},
    },
};

/// The signed-in account's play record.
#[derive(Clone)]
pub struct PlayRecordService {
    auth: AuthGateway,
    storage: StateStorage,
    pending: Arc<Mutex<VecDeque<RecordWrite>>>,
    /// Held while the queued writes are taken and done, so that two flushes
    /// can't swap theirs.
    applying: Arc<Mutex<()>>,
}

impl PlayRecordService {
    /// Takes a view of `storage` of its own: the last play is written while
    /// the session's is being retired.
    pub(crate) fn new(auth: AuthGateway, storage: &StateStorage) -> Self {
        Self {
            auth,
            storage: storage.session_view(),
            pending: Arc::default(),
            applying: Arc::default(),
        }
    }

    /// Queue `write`; the next [`Self::flush`] does it.
    pub fn note(&self, write: RecordWrite) {
        self.pending.lock().push_back(write);
    }

    /// Do every write noted so far. One that fails (a full disk) stays queued
    /// for the next flush, except a clear: that is told to whoever asked, and
    /// must not come true later on its own.
    pub async fn flush(&self) -> Result<()> {
        if self.pending.lock().is_empty() {
            // Another flush may be doing the last of them.
            let applying = Arc::clone(&self.applying);
            return tokio::task::spawn_blocking(move || drop(applying.lock()))
                .await
                .context("the play record's writer");
        }
        let store = self.store().await;
        let (pending, applying) = (Arc::clone(&self.pending), Arc::clone(&self.applying));
        tokio::task::spawn_blocking(move || {
            let _applying = applying.lock();
            let writes: Vec<RecordWrite> = pending.lock().drain(..).collect();
            store.apply(&writes).inspect_err(|_| {
                let mut pending = pending.lock();
                for write in writes.into_iter().rev() {
                    if write != RecordWrite::Clear {
                        pending.push_front(write);
                    }
                }
            })
        })
        .await
        .context("the play record's writer")?
    }

    /// [`Self::flush`], for a caller with nobody to tell: a failure is logged.
    pub async fn flush_or_log(&self) {
        if let Err(e) = self.flush().await {
            warn!(" [PLAY RECORD] Not written yet: {e:#}");
        }
    }

    /// What the record adds up to, over the plays that began on one of `days`
    /// (both ends among them) or all.
    pub async fn stats(&self, days: Option<(Day, Day)>) -> Result<RecordStats> {
        self.flush_or_log().await;
        let store = self.store().await;
        tokio::task::spawn_blocking(move || Ok(record_stats(&store.rows()?, days)))
            .await
            .context("the play record's reader")?
    }

    /// The account's store; the session stays one account's to its end.
    async fn store(&self) -> PlayRecordStore {
        let owner = QueueOwner::new(
            &self.auth.get_server_url().await,
            &self.auth.username().await,
        );
        PlayRecordStore::new(self.storage.clone(), &owner)
    }
}
