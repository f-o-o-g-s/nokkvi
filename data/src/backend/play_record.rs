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

use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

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
    /// A clear was given up since [`Self::flush_clear`] last asked. Set while
    /// `applying` is held, so a flush that waited for that one sees it.
    clear_failed: Arc<AtomicBool>,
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
            clear_failed: Arc::default(),
        }
    }

    /// Queue `write`; the next [`Self::flush`] does it.
    pub fn note(&self, write: RecordWrite) {
        self.pending.lock().push_back(write);
    }

    /// Do every write noted so far. One that fails (a full disk) stays queued
    /// for the next flush, except a clear: that is told to whoever asked
    /// ([`Self::flush_clear`]), and must not come true later on its own.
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
        let clear_failed = Arc::clone(&self.clear_failed);
        tokio::task::spawn_blocking(move || {
            let _applying = applying.lock();
            let writes: Vec<RecordWrite> = pending.lock().drain(..).collect();
            store.apply(&writes).inspect_err(|_| {
                let mut pending = pending.lock();
                for write in writes.into_iter().rev() {
                    if write == RecordWrite::Clear {
                        clear_failed.store(true, Ordering::Release);
                    } else {
                        pending.push_front(write);
                    }
                }
            })
        })
        .await
        .context("the play record's writer")?
    }

    /// [`Self::flush`] for whoever noted a clear: an error when that came to
    /// nothing, also in another flush, a tick's, that got to it first. A play
    /// that can't be written is none, and is logged.
    pub async fn flush_clear(&self) -> Result<()> {
        let flushed = self.flush().await;
        if self.clear_failed.swap(false, Ordering::AcqRel) {
            return Err(match flushed {
                Err(e) => e,
                Ok(()) => anyhow::anyhow!("an earlier write failed, and the clear with it"),
            });
        }
        if let Err(e) = flushed {
            warn!(" [PLAY RECORD] Not written yet: {e:#}");
        }
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::play_record::{Heard, PlayRow};

    fn service() -> (tempfile::TempDir, StateStorage, PlayRecordService) {
        let dir = tempfile::TempDir::new().expect("a folder");
        let storage = StateStorage::new(dir.path().join("app.redb")).expect("a database");
        let auth = AuthGateway::new().expect("a gateway");
        let service = PlayRecordService::new(auth, &storage);
        (dir, storage, service)
    }

    fn put(started_ms: i64) -> RecordWrite {
        RecordWrite::Put(PlayRow {
            started_ms,
            what: Heard::Radio {
                station: "Station".to_owned(),
            },
            seconds: 9,
            left_at: 0,
            ended: None,
        })
    }

    async fn starts(service: &PlayRecordService) -> Vec<i64> {
        let rows = service.store().await.rows().expect("readable");
        rows.iter().map(|row| row.started_ms).collect()
    }

    /// A tick's flush can take the clear: when that one fails, the rows are all
    /// there, and whoever asked for the clear has to hear it.
    #[tokio::test]
    async fn a_clear_another_flush_failed_at_is_not_called_done() {
        let (_dir, storage, service) = service();
        service.note(put(1));
        service.flush().await.expect("written");

        storage.fail_writes_for_test(true);
        service.note(RecordWrite::Clear);
        service.note(put(2));
        service.flush_or_log().await;
        storage.fail_writes_for_test(false);
        assert!(service.flush_clear().await.is_err());
        assert_eq!(starts(&service).await, [1, 2], "the play is kept");

        // Said once: the next clear is one of its own.
        service.note(RecordWrite::Clear);
        assert!(service.flush_clear().await.is_ok());
        assert_eq!(starts(&service).await, [0_i64; 0]);

        // Done by another flush, a play that can't be written is no failed clear.
        service.note(put(3));
        service.note(RecordWrite::Clear);
        service.flush().await.expect("cleared");
        storage.fail_writes_for_test(true);
        service.note(put(4));
        assert!(service.flush_clear().await.is_ok());
        storage.fail_writes_for_test(false);
        assert_eq!(starts(&service).await, [0_i64; 0]);

        // And its own flush says so as before.
        service.flush().await.expect("written");
        storage.fail_writes_for_test(true);
        service.note(RecordWrite::Clear);
        assert!(service.flush_clear().await.is_err());
        storage.fail_writes_for_test(false);
        assert_eq!(starts(&service).await, [4]);
    }
}
