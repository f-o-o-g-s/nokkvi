//! The queue's one writer.
//!
//! The saved queue is two whole blobs: the order (every row's song id, the
//! play order, the cursor and the modes) and the song pool (every queued
//! song's metadata, about 400-750 bytes a song). A change marks what it
//! touched ([`QueueManager::mark_unsaved`]); one tracked task
//! ([`run_saver`]) saves everything marked [`SAVE_DELAY`] after the first
//! mark, so a Play All appending a page at a time, a scrobble and a track
//! change cost one write where each used to write the whole queue (forty
//! 7 MB pool writes for a 20,000-song Play All).
//!
//! - **Order and pool commit in one transaction** whenever the songs changed
//!   ([`Unsaved::All`]): a saved order naming songs the saved pool lacks
//!   would have its rows pruned at the next load.
//! - **The encode runs under the queue lock, the write outside it**, and
//!   one write slot ([`QueueService::write_slot`]) is held from the encode to
//!   the commit, so two saves never land out of order.
//! - **What a crash loses**: the changes of the last [`SAVE_DELAY`] plus one
//!   write's time (a SIGTERM too: nokkvi handles none). Everything that reads
//!   the saved blobs or ends their session flushes first: the login's queue
//!   claim (`slots::claim` parks the live blobs as stored; it holds every
//!   write from that flush to its reload, `QueueService::hold_writes`), the
//!   session teardown (first thing, before anything it waits on, and again
//!   before it retires the session's storage), and quit (`request_shutdown`
//!   flushes before it takes the engine lock, the writer flushes when the
//!   drain cancels it, and `request_shutdown` flushes once more after).
//! - A failed write puts its mark back without waking the writer, so the next
//!   save writes it too (and the songs with it, when it held them).
//!
//! [`QueueService::write_slot`]: crate::backend::queue::QueueService

use std::time::Duration;

use anyhow::{Context, Result};
use tokio::sync::{Mutex, Notify};
use tracing::debug;

use super::{KEY_QUEUE_ORDER, KEY_QUEUE_SONGS, QueueManager};
use crate::services::{state_storage::StateStorage, task_manager::CancellationToken};

/// How long after the first unsaved change the writer saves. The most a
/// crash can lose.
pub const SAVE_DELAY: Duration = Duration::from_secs(1);

/// What the queue holds in memory that storage doesn't, at most.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Unsaved {
    #[default]
    Nothing,
    /// The order blob only (a cursor move, a reorder, a mode toggle): the
    /// saved pool still holds every queued song.
    Order,
    /// The songs changed (an add, a removal, a rating, a play count): the
    /// pool and the order, together.
    All,
}

/// A save encoded under the queue lock, to be written with the lock released.
pub(crate) struct PendingSave {
    storage: StateStorage,
    level: Unsaved,
    order: Vec<u8>,
    /// `Some` for [`Unsaved::All`].
    pool: Option<Vec<u8>>,
}

impl PendingSave {
    /// Write the blobs in one transaction.
    pub(crate) fn write(&self) -> Result<()> {
        match &self.pool {
            Some(pool) => self.storage.save_binary_batch(&[
                (KEY_QUEUE_ORDER, self.order.as_slice()),
                (KEY_QUEUE_SONGS, pool.as_slice()),
            ]),
            None => self
                .storage
                .save_binary_batch(&[(KEY_QUEUE_ORDER, self.order.as_slice())]),
        }
    }

    pub(crate) const fn level(&self) -> Unsaved {
        self.level
    }
}

impl QueueManager {
    /// Note that `level` of the queue changed and wake the writer.
    pub(crate) fn mark_unsaved(&mut self, level: Unsaved) {
        self.unsaved = self.unsaved.max(level);
        self.save_wake.notify_one();
    }

    /// Encode what is unsaved and clear the mark; `None` when nothing is.
    /// An encode that fails keeps the mark (and is logged).
    pub(crate) fn take_unsaved(&mut self) -> Option<PendingSave> {
        let level = self.unsaved;
        if level == Unsaved::Nothing {
            return None;
        }
        let encoded = (|| -> Result<PendingSave> {
            let order = bincode_next::encode_to_vec(&self.queue, bincode_next::config::standard())
                .context("bincode encode (queue order)")?;
            let pool = match level {
                Unsaved::All => Some(
                    bincode_next::encode_to_vec(&self.pool, bincode_next::config::standard())
                        .context("bincode encode (song pool)")?,
                ),
                Unsaved::Order | Unsaved::Nothing => None,
            };
            Ok(PendingSave {
                storage: self.storage.clone(),
                level,
                order,
                pool,
            })
        })();
        match encoded {
            Ok(pending) => {
                self.unsaved = Unsaved::Nothing;
                Some(pending)
            }
            Err(e) => {
                super::warn_if_unsaved(Err(e), "a queue change");
                None
            }
        }
    }

    /// Put back the mark of a save whose write failed, without waking the
    /// writer: the next change's save carries it.
    pub(crate) fn restore_unsaved(&mut self, level: Unsaved) {
        self.unsaved = self.unsaved.max(level);
    }

    /// Encode and write what is unsaved right here, under the caller's
    /// borrow: for a caller with no writer (a test). The app goes through
    /// [`flush`].
    #[cfg(test)]
    pub(crate) fn save_unsaved_now(&mut self) -> Result<()> {
        let Some(pending) = self.take_unsaved() else {
            return Ok(());
        };
        let written = pending.write();
        if written.is_err() {
            self.restore_unsaved(pending.level());
        }
        written
    }
}

/// Save what the queue holds unsaved, now: encode under the queue lock,
/// write with it released, the whole of it inside `write_slot`.
pub(crate) async fn flush(queue: &Mutex<QueueManager>, write_slot: &Mutex<()>) {
    let writing = write_slot.lock().await;
    flush_holding(queue, &writing).await;
}

/// [`flush`] for a caller already holding the write slot (`_writing`).
pub(crate) async fn flush_holding(
    queue: &Mutex<QueueManager>,
    _writing: &tokio::sync::MutexGuard<'_, ()>,
) {
    let Some(pending) = queue.lock().await.take_unsaved() else {
        return;
    };
    if let Err(e) = pending.write() {
        super::warn_if_unsaved(Err(e), "a queue change");
        queue.lock().await.restore_unsaved(pending.level());
    }
}

/// The writer: wakes at a mark, waits [`SAVE_DELAY`] (marks meanwhile join
/// the same save), flushes, and goes back to waiting. When `token` fires
/// (logout, quit) it flushes at once and ends.
///
/// It holds the queue only while it saves (`queue` is weak), so a session
/// dropped without its teardown (a login attempt that failed) lets go of the
/// queue and its storage handle; the queue's drop wakes the writer
/// ([`QueueManager`]'s `Drop`), which then finds it gone and ends.
pub(crate) async fn run_saver(
    queue: std::sync::Weak<Mutex<QueueManager>>,
    write_slot: std::sync::Arc<Mutex<()>>,
    wake: std::sync::Arc<Notify>,
    token: CancellationToken,
) {
    loop {
        tokio::select! {
            () = token.cancelled() => break,
            () = wake.notified() => {}
        }
        tokio::select! {
            () = token.cancelled() => {}
            () = tokio::time::sleep(SAVE_DELAY) => {}
        }
        let Some(live) = queue.upgrade() else {
            debug!(" [QUEUE] Writer stopped: the queue is gone");
            return;
        };
        flush(&live, &write_slot).await;
        drop(live);
        if token.is_cancelled() {
            break;
        }
    }
    if let Some(live) = queue.upgrade() {
        flush(&live, &write_slot).await;
    }
    debug!(" [QUEUE] Writer stopped");
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tempfile::TempDir;

    use super::*;
    use crate::{
        backend::{auth::AuthGateway, queue::QueueService},
        services::task_manager::{TASK_DRAIN_BUDGET, TaskManager},
        types::{queue::RepeatMode, song::Song, stream_quality::StreamQuality},
    };

    struct Fixture {
        service: QueueService,
        storage: StateStorage,
        tasks: TaskManager,
        _temp: TempDir,
    }

    /// A queue service on an empty store, its writer running.
    fn fixture() -> Fixture {
        let temp = TempDir::new().expect("temp dir");
        let storage = StateStorage::new(temp.path().join("queue.redb")).expect("storage");
        let service = QueueService::new(
            AuthGateway::new().expect("auth gateway"),
            storage.clone(),
            StreamQuality::default(),
        )
        .expect("queue service");
        let tasks = TaskManager::new();
        service.start_saver(&tasks);
        Fixture {
            service,
            storage,
            tasks,
            _temp: temp,
        }
    }

    fn songs(ids: std::ops::Range<usize>) -> Vec<Song> {
        ids.map(|i| Song::test_default(&format!("s{i}"), &format!("Song {i}")))
            .collect()
    }

    fn pool_writes(storage: &StateStorage) -> usize {
        storage.writes_to_for_test(KEY_QUEUE_SONGS).writes
    }

    fn order_writes(storage: &StateStorage) -> usize {
        storage.writes_to_for_test(KEY_QUEUE_ORDER).writes
    }

    /// What a fresh load of the store finds: its rows and the cursor.
    fn stored(storage: &StateStorage) -> (Vec<String>, Option<usize>) {
        let loaded = QueueManager::new(storage.clone()).expect("reload");
        (loaded.song_ids_snapshot(), loaded.current_index())
    }

    /// A Play All appends a page at a time: the pool was written once per
    /// page (forty 7 MB writes for 20,000 songs). Now nothing is written
    /// while the pages arrive, and one save holds them all.
    #[tokio::test(start_paused = true)]
    async fn a_play_all_saves_the_pool_once_not_once_per_page() {
        let fx = fixture();
        for page in 0..40 {
            let effect = fx.service.add_songs(songs(page * 5..page * 5 + 5)).await;
            drop(effect);
            // The next page is on its way: the writer runs, and must wait.
            tokio::time::sleep(SAVE_DELAY / 50).await;
        }
        assert_eq!(pool_writes(&fx.storage), 0, "nothing written per page");

        tokio::time::sleep(SAVE_DELAY + Duration::from_millis(1)).await;

        assert_eq!(pool_writes(&fx.storage), 1);
        assert_eq!(order_writes(&fx.storage), 1);
        assert_eq!(stored(&fx.storage).0.len(), 200, "every page is saved");
    }

    /// A scrobble's play-count bump (and a rating, a love) wrote the whole
    /// pool at once; the writer saves it within the delay.
    #[tokio::test(start_paused = true)]
    async fn a_play_count_bump_is_saved_within_the_delay() {
        let fx = fixture();
        drop(fx.service.set_queue(songs(0..3), Some(0)).await);
        fx.service.flush().await;
        let before = pool_writes(&fx.storage);

        fx.service
            .queue_manager()
            .lock()
            .await
            .increment_song_play_count("s1");
        assert_eq!(pool_writes(&fx.storage), before, "not written at once");

        tokio::time::sleep(SAVE_DELAY + Duration::from_millis(1)).await;
        assert_eq!(pool_writes(&fx.storage), before + 1);
        let reloaded = QueueManager::new(fx.storage.clone()).expect("reload");
        assert_eq!(reloaded.get_song("s1").and_then(|s| s.play_count), Some(1));
    }

    /// A flush saves what is marked at once and writes nothing when nothing
    /// is; an order-only change writes the order alone.
    #[tokio::test(start_paused = true)]
    async fn a_flush_saves_at_once_and_only_what_is_unsaved() {
        let fx = fixture();
        drop(fx.service.set_queue(songs(0..3), Some(1)).await);
        fx.service.flush().await;
        assert_eq!(
            (pool_writes(&fx.storage), order_writes(&fx.storage)),
            (1, 1)
        );

        fx.service.flush().await;
        assert_eq!(
            (pool_writes(&fx.storage), order_writes(&fx.storage)),
            (1, 1)
        );

        drop(
            fx.service
                .queue_manager()
                .lock()
                .await
                .set_repeat(RepeatMode::Playlist),
        );
        fx.service.flush().await;
        assert_eq!(
            (pool_writes(&fx.storage), order_writes(&fx.storage)),
            (1, 2),
            "a mode toggle writes the order, not the pool"
        );
    }

    /// Songs added and then reordered before the writer runs: the save
    /// still holds the songs, with the order, in one transaction, so the
    /// next load prunes nothing.
    #[tokio::test(start_paused = true)]
    async fn an_order_change_after_new_songs_still_saves_the_songs() {
        let fx = fixture();
        drop(fx.service.add_songs(songs(0..4)).await);
        let ids = fx.service.queue_manager().lock().await.entry_ids();
        let last = crate::types::queue::MoveBatchTarget::BelowEntry(ids[3]);
        drop(fx.service.move_batch_by_entry_ids(&ids[..1], last).await);
        fx.service.flush().await;

        assert_eq!(
            (pool_writes(&fx.storage), order_writes(&fx.storage)),
            (1, 1)
        );
        assert_eq!(stored(&fx.storage).0, ["s1", "s2", "s3", "s0"]);
    }

    /// A failed write puts its mark back: the next save writes the songs
    /// too, though that change only touched the order.
    #[tokio::test(start_paused = true)]
    async fn a_failed_write_is_carried_by_the_next_save() {
        let fx = fixture();
        fx.storage.fail_writes_for_test(true);
        drop(fx.service.add_songs(songs(0..3)).await);
        fx.service.flush().await;
        fx.storage.fail_writes_for_test(false);
        assert!(
            stored(&fx.storage).0.is_empty(),
            "the failed write saved nothing"
        );

        drop(
            fx.service
                .queue_manager()
                .lock()
                .await
                .set_repeat(RepeatMode::Track),
        );
        fx.service.flush().await;

        assert_eq!(stored(&fx.storage).0, ["s0", "s1", "s2"]);
    }

    /// A session dropped without its teardown (a failed login's) lets go of
    /// its queue and storage: the writer holds the queue only while it saves,
    /// and ends once the queue is gone.
    #[tokio::test(start_paused = true)]
    async fn the_writer_ends_when_its_queue_is_dropped() {
        let fx = fixture();
        let Fixture {
            service,
            storage,
            tasks,
            _temp,
        } = fx;
        drop(service);
        drop(storage);
        tokio::time::sleep(SAVE_DELAY * 2).await;

        assert_eq!(
            tasks.shutdown_all(TASK_DRAIN_BUDGET).await,
            0,
            "no writer left running"
        );
    }

    /// The session's shutdown cancels the writer, which saves at once rather
    /// than waiting out the delay, then ends.
    #[tokio::test(start_paused = true)]
    async fn the_writer_saves_when_the_session_shuts_down() {
        let fx = fixture();
        drop(fx.service.set_queue(songs(0..2), Some(1)).await);

        let started = tokio::time::Instant::now();
        fx.tasks.shutdown_all(TASK_DRAIN_BUDGET).await;

        assert!(started.elapsed() < SAVE_DELAY, "{:?}", started.elapsed());
        assert_eq!(
            stored(&fx.storage),
            (vec!["s0".into(), "s1".into()], Some(1))
        );
    }
}
