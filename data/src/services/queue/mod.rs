//! Queue management service
//!
//! `QueueManager` owns the play queue (song IDs + order array), a `SongPool`
//! for O(1) song lookups, and playback history for previous-song navigation.
//!
//! Split into sub-modules:
//! - `order` — Order array manipulation (rebuild, shuffle, extend, remove)
//! - `navigation` — Song navigation (peek, transition, next, previous, history)

mod navigation;
mod order;
pub(crate) mod saver;
pub mod slots;
mod write_guard;

use std::collections::HashSet;

use anyhow::{Context, Result};
pub use navigation::{PreviousOutcome, PreviousSongResult, TransitionReason};
use rand::seq::SliceRandom;
pub use saver::SAVE_DELAY;
use saver::Unsaved;
use tracing::{debug, warn};

use crate::{
    services::state_storage::StateStorage,
    types::{
        NextTrackResetEffect,
        queue::{MoveBatchTarget, PlayOrder, Queue, QueueRow, RepeatMode},
        queue_sort_mode::QueueSortMode,
        song::Song,
        song_pool::SongPool,
    },
    utils::reorder::move_block_before,
};

/// For a caller with no one to hand a failed queue save to (an auto-advance,
/// a skip, a play, the navigator's own cursor saves): log it. The queue
/// changed in memory, so playback is right for this session; the change is
/// what a restart would lose.
pub(crate) fn warn_if_unsaved(saved: Result<()>, change: &str) {
    if let Err(e) = saved {
        warn!(" [QUEUE] Couldn't save the queue after {change}: {e:#}");
    }
}

/// One playback-history record. Keyed by the per-row `entry_id` (when known)
/// rather than `Song.id` so Previous lands on the exact physical row that
/// played — even when two adjacent rows share a song id. `entry_id` is `None`
/// only when the row context was unavailable at push time (consumed/removed
/// row, or a defensive missing-index path), in which case history falls back
/// to id-based dedup and first-match lookup.
///
/// Runtime-only — `playback_history` is never serialized, so this type has no
/// on-disk-compat surface.
#[derive(Debug, Clone)]
pub(crate) struct HistoryEntry {
    pub(crate) entry_id: Option<u64>,
    pub(crate) song: Song,
}

/// Outcome of [`QueueManager::keep_current_and_append`].
#[must_use = "an Appended outcome carries a NextTrackResetEffect to apply"]
pub enum KeepCurrentAppend {
    /// The cursor row stayed, every other row went, `added` songs were
    /// appended behind it. `effect` resets the gapless prep.
    Appended {
        added: usize,
        effect: NextTrackResetEffect,
    },
    /// No row is under the cursor; the queue is untouched and the songs
    /// come back for the caller to play instead.
    NoCurrentRow(Vec<Song>),
}

pub struct QueueManager {
    pub(crate) queue: Queue,
    pub(crate) pool: SongPool,
    pub(crate) storage: StateStorage,
    pub(crate) playback_history: Vec<HistoryEntry>,
    pub(crate) max_history_size: usize,
    /// Monotonic counter that hands out the next per-row `entry_id`
    /// (`QueueRow.entry_id`). Never reused within a process lifetime;
    /// entry ids reseed `0..len` on every `QueueManager::new()`.
    pub(crate) next_entry_id: u64,
    /// The `entry_id`s of the rows Autoplay added. Runtime only (never
    /// saved, lost on restart), cleared wherever the play history is (a
    /// queue replace, a reload). An id whose row was removed since stays
    /// behind harmlessly: `entry_id`s are never reused within a session.
    pub(crate) autoplay_entries: HashSet<u64>,
    /// The row that was playing when the queue last ran out
    /// ([`Self::run_out`]).
    ended_row: Option<u64>,
    /// What the queue holds that storage doesn't yet, for the writer
    /// ([`saver`]).
    pub(crate) unsaved: Unsaved,
    /// Wakes the writer at a mark ([`Self::mark_unsaved`]).
    pub(crate) save_wake: std::sync::Arc<tokio::sync::Notify>,
}

/// Outcome of [`QueueManager::append_autoplay_songs`].
#[must_use = "carries a NextTrackResetEffect to apply"]
pub struct AutoplayAppend {
    /// The new rows' `entry_id`s, in queue order.
    pub entry_ids: Vec<u64>,
    pub effect: NextTrackResetEffect,
}

/// Outcome of [`QueueManager::enqueue_songs`].
#[must_use = "carries a NextTrackResetEffect to apply"]
pub struct UserAppend {
    /// The first new row's `entry_id` (`None` when no songs were given).
    pub first_entry_id: Option<u64>,
    pub effect: NextTrackResetEffect,
}

/// A queue that goes wakes its writer, which then finds it gone and ends
/// (`saver::run_saver`).
impl Drop for QueueManager {
    fn drop(&mut self) {
        self.save_wake.notify_one();
    }
}

impl std::fmt::Debug for QueueManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueueManager")
            .field("queue_len", &self.queue.rows.len())
            .field("pool_len", &self.pool.len())
            .field("current_index", &self.queue.current_index())
            .field("current_order", &self.queue.current_order)
            .finish()
    }
}

// ── Persistence key constants ──
// Re-exported from `services::storage_keys`; see that module for the
// on-disk-compat invariant.
const KEY_QUEUE_ORDER: &str = crate::services::storage_keys::QUEUE_ORDER;
const KEY_QUEUE_SONGS: &str = crate::services::storage_keys::QUEUE_SONGS;

/// Cross-validate a freshly-loaded [`Queue`] against its [`SongPool`] and
/// repair any inconsistency in place. Returns `true` (`dirty`) when the
/// queue was changed, so the caller can persist the cleaned state.
///
/// Steps:
/// 1. Prune rows whose `song_id` is absent from `pool`, building an
///    old→new index remap.
/// 2. Rewrite `order` through the remap, dropping missing entries. If the
///    result is not a valid permutation of `0..new_len`, fall back to the
///    canonical identity order (matches `rebuild_order`) and drop
///    `current_order`.
/// 3. Remap the derived physical playhead through the old→new map; if its
///    row was pruned, clamp to the adjacent survivor (or `None` when the
///    queue is now empty).
/// 4. Re-anchor `current_order` onto the surviving physical row.
/// 5. ALWAYS clear `queued` — gapless-prep transient, never valid across a
///    relaunch.
///
/// Pure and non-panicking; unit-testable without redb.
fn reconcile_loaded_queue(queue: &mut Queue, pool: &SongPool) -> bool {
    let old_len = queue.rows.len();

    // (1) Prune rows whose id is missing, building an old→new index remap.
    let mut remap: Vec<Option<usize>> = Vec::with_capacity(old_len);
    let mut pruned_rows: Vec<QueueRow> = Vec::with_capacity(old_len);
    for row in &queue.rows {
        if pool.get(&row.song_id).is_some() {
            remap.push(Some(pruned_rows.len()));
            pruned_rows.push(row.clone());
        } else {
            remap.push(None);
        }
    }
    let new_len = pruned_rows.len();
    let pruned_any = new_len != old_len;

    // Always clear the transient gapless-prep field on restore.
    let had_queued = queue.queued.is_some();
    queue.queued = None;

    // Physical playhead reconstructed from the DECODED cursor state. For
    // any valid save this equals the legacy stored index (I3 held at save
    // time); for a corrupt order/cursor it degrades to None and the repair
    // below re-anchors deterministically.
    let old_phys = queue
        .current_order
        .and_then(|co| queue.order.get(co).copied());
    let decoded_cursor = queue.current_order;

    if !pruned_any {
        // No rows dropped: validate/repair the order array, clamp a stale
        // physical playhead, and re-anchor the cursor onto it.
        let order_was_valid = order_is_identity_permutation(&queue.order, old_len);
        if !order_was_valid {
            queue.order = PlayOrder::identity(old_len);
        }
        let clamped_phys = if old_len == 0 {
            None
        } else {
            old_phys.map(|p| p.min(old_len - 1))
        };
        queue.current_order =
            clamped_phys.and_then(|idx| queue.order.iter().position(|&o| o == idx));
        return had_queued || !order_was_valid || queue.current_order != decoded_cursor;
    }

    queue.rows = pruned_rows;

    // (2) Rewrite order through the remap, dropping pruned entries.
    let remapped_order: Vec<usize> = queue
        .order
        .iter()
        .filter_map(|&old_idx| remap.get(old_idx).copied().flatten())
        .collect();
    queue.order = if order_is_identity_permutation(&remapped_order, new_len) {
        // Just validated as a full permutation of 0..new_len.
        PlayOrder::from_raw_unvalidated(remapped_order)
    } else {
        // Canonical identity fallback (deterministic, matches rebuild_order).
        PlayOrder::identity(new_len)
    };

    // (3) Remap or clamp the physical playhead.
    let new_phys = match old_phys {
        Some(old) => match remap.get(old).copied().flatten() {
            Some(new) => Some(new),
            None if new_len == 0 => None,
            // Its row was pruned — clamp to the adjacent survivor
            // (stay-in-place), matching remove_from_order. NOTE: `old` is in
            // OLD row space, so when rows BEFORE the playhead are pruned in
            // the same reconcile this can overshoot the precise successor;
            // it is still never worse than the queue tail and never replays.
            None => Some(old.min(new_len - 1)),
        },
        None => None,
    };

    // (4) Re-anchor the cursor onto the surviving physical row; the
    // physical index is DERIVED from it everywhere else.
    queue.current_order = new_phys.and_then(|idx| queue.order.iter().position(|&o| o == idx));

    true
}

/// `true` when `order` is exactly a permutation of `0..len` (no out-of-range
/// entry, no duplicate, correct length). Delegates to the single validator
/// on `PlayOrder` so the load-repair path and the newtype cannot drift.
fn order_is_identity_permutation(order: &[usize], len: usize) -> bool {
    PlayOrder::is_full_permutation(order, len)
}

/// What a reorder of the whole queue does to a shuffled play order.
#[derive(Clone, Copy)]
enum PlayOrderAfter {
    Kept,
    Reshuffled,
}

impl QueueManager {
    pub fn new(storage: StateStorage) -> Result<Self> {
        let (queue, pool, dirty) = Self::load_persisted(&storage);
        let next_entry_id = queue.rows.len() as u64;

        let mgr = Self {
            queue,
            pool,
            storage,
            playback_history: Vec::new(),
            max_history_size: 100,
            next_entry_id,
            autoplay_entries: HashSet::new(),
            ended_row: None,
            unsaved: Unsaved::Nothing,
            save_wake: std::sync::Arc::default(),
        };

        // Persist the cleaned state so the repair is durable (best-effort: a
        // failed save must not abort login — the in-memory queue is already
        // consistent).
        if dirty && let Err(e) = mgr.save_all() {
            warn!(" [QUEUE] Failed to persist reconciled queue on load: {e}");
        }

        Ok(mgr)
    }

    /// Re-read the queue from storage after its live keys changed underneath
    /// (a login claimed another session's queue, see [`slots`]). The playback
    /// history goes with it: it named the previous session's songs.
    pub fn reload(&mut self) {
        let (queue, pool, dirty) = Self::load_persisted(&self.storage);
        self.next_entry_id = queue.rows.len() as u64;
        self.queue = queue;
        self.pool = pool;
        self.playback_history.clear();
        self.autoplay_entries.clear();
        self.ended_row = None;
        // What was unsaved belonged to the queue the claim replaced (the
        // claim flushed it first).
        self.unsaved = Unsaved::Nothing;
        if dirty && let Err(e) = self.save_all() {
            warn!(" [QUEUE] Failed to persist reconciled queue on reload: {e}");
        }
    }

    /// The persisted queue and pool, reconciled, with `entry_id`s seeded
    /// `0..len`, plus whether the repair changed anything worth saving.
    fn load_persisted(storage: &StateStorage) -> (Queue, SongPool, bool) {
        // A blob that can't be read must never abort AppService construction
        // (which would bounce the user to the login screen): the queue starts
        // empty. Both blobs are kept first, since the empty queue is saved
        // over them. With no copy made nothing is saved here, so the
        // originals stay until the queue next changes.
        let (mut queue, pool) = match Self::read_blobs(storage) {
            Ok(read) => read,
            Err(e) => {
                warn!(" [QUEUE] Couldn't read the saved queue, starting empty: {e:#}");
                let kept = slots::set_aside_unreadable(storage);
                if let Err(e) = &kept {
                    warn!(" [QUEUE] Couldn't keep a copy of the unreadable queue: {e:#}");
                }
                return (Queue::default(), SongPool::default(), kept.is_ok());
            }
        };

        // Reconcile the independently-loaded ORDER and POOL: prune queue rows
        // whose id is absent from the pool, remap the order array + playhead,
        // and always clear the transient `queued` field. A torn write (pre-fix
        // I28) or server-side id churn can otherwise leave current_index/order
        // pointing at ids the pool no longer holds. An unreadable pool never
        // gets here: read as an empty one, it pruned every row.
        let dirty = reconcile_loaded_queue(&mut queue, &pool);

        // Reseed runtime entry_ids over the (now pruned) rows, replacing
        // the Decode placeholders. The counter starts past the seeded range
        // so subsequent inserts cannot collide. MUST run AFTER reconcile so
        // ids stay dense `0..len` over exactly the surviving rows.
        for (i, row) in queue.rows.iter_mut().enumerate() {
            row.entry_id = i as u64;
        }

        (queue, pool, dirty)
    }

    /// The order and the pool as stored; empty where nothing is.
    fn read_blobs(storage: &StateStorage) -> Result<(Queue, SongPool)> {
        let Some(queue) = storage
            .load_binary::<Queue>(KEY_QUEUE_ORDER)
            .context("queue order")?
        else {
            return Ok((Queue::default(), SongPool::default()));
        };
        let pool = storage
            .load_binary::<SongPool>(KEY_QUEUE_SONGS)
            .context("queue songs")?;
        Ok((queue, pool.unwrap_or_default()))
    }

    // ── Song Pool Accessors ──

    /// Look up a song by ID from the pool (O(1)).
    pub fn get_song(&self, id: &str) -> Option<&Song> {
        self.pool.get(id)
    }

    /// O(n) scan to find the index of a song ID in the queue.
    /// Centralized here so all callers use the same lookup.
    fn index_of(&self, song_id: &str) -> Option<usize> {
        self.queue.rows.iter().position(|r| r.song_id == song_id)
    }

    /// Owned snapshot of every row's `entry_id`, in physical order. A test
    /// convenience since the QueueRow collapse — production projections
    /// iterate [`Self::rows`] directly.
    #[cfg(test)]
    pub(crate) fn entry_ids(&self) -> Vec<u64> {
        self.queue.rows.iter().map(|r| r.entry_id).collect()
    }

    /// Look up the `entry_id` for a queue position. `None` if `index` is
    /// out of bounds.
    pub fn entry_id_at(&self, index: usize) -> Option<u64> {
        self.queue.rows.get(index).map(|r| r.entry_id)
    }

    /// O(n) scan to find the queue position holding a given `entry_id`.
    pub fn index_of_entry(&self, entry_id: u64) -> Option<usize> {
        self.queue.rows.iter().position(|r| r.entry_id == entry_id)
    }

    /// Hand out `count` fresh, never-reused `entry_id`s.
    fn allocate_entry_ids(&mut self, count: usize) -> Vec<u64> {
        let start = self.next_entry_id;
        self.next_entry_id = self
            .next_entry_id
            .checked_add(count as u64)
            .expect("queue entry_id counter overflow");
        (start..start + count as u64).collect()
    }

    /// Test-only fast-path that replaces the queue rows from bare song ids,
    /// allocating fresh entry ids. Pool insertion is the caller's
    /// responsibility. Keeps the `(Vec<String>, Option<usize>)` signature so
    /// fixtures stay oblivious to the row representation.
    #[cfg(test)]
    pub(crate) fn replace_song_ids_for_test(
        &mut self,
        song_ids: Vec<String>,
        current_index: Option<usize>,
    ) {
        let count = song_ids.len();
        let fresh = self.allocate_entry_ids(count);
        self.queue.rows = song_ids
            .into_iter()
            .zip(fresh)
            .map(|(song_id, entry_id)| QueueRow { song_id, entry_id })
            .collect();
        self.rebuild_order_and_set_cursor(current_index);
    }

    /// Assign `original_position` to a batch of songs, continuing from the
    /// current maximum in the pool. Used by every "append" path so numbering
    /// is consistent regardless of insertion method.
    fn assign_original_positions(&self, songs: &mut [Song]) {
        let next_pos = self
            .queue
            .rows
            .iter()
            .filter_map(|row| self.pool.get(&row.song_id))
            .filter_map(|s| s.original_position)
            .max()
            .map_or(self.queue.rows.len() as u32, |m| m + 1);
        for (i, song) in songs.iter_mut().enumerate() {
            song.original_position = Some(next_pos + i as u32);
        }
    }

    // ══════════════════════════════════════════════════════════════════════
    //  Queue Mutations
    // ══════════════════════════════════════════════════════════════════════

    pub fn add_songs(&mut self, songs: Vec<Song>) -> NextTrackResetEffect {
        self.append_rows(songs, false)
    }

    /// [`Self::add_songs`]'s body. `tail_in_sequence` puts the new rows at
    /// the end of the play order in their own sequence even under shuffle
    /// (Autoplay's batch after the queue ran out); otherwise shuffle
    /// scatters them after the cursor.
    fn append_rows(
        &mut self,
        mut songs: Vec<Song>,
        tail_in_sequence: bool,
    ) -> NextTrackResetEffect {
        // Without shuffle the rows land at the end of the play order, so
        // when the cursor has a row after it the next song stays the same
        // and the prepared next track stays valid (a large play appends a
        // page at a time while its first song plays). On the last row (or
        // with nothing current) the append becomes, or can wrap to, the
        // next song; under shuffle it lands anywhere after the cursor.
        let changes_next_track = self.queue.shuffle
            || !self
                .queue
                .current_order
                .is_some_and(|cur| cur + 1 < self.queue.order.len());
        self.assign_original_positions(&mut songs);
        let count = songs.len();
        let fresh_entry_ids = self.allocate_entry_ids(count);
        let mut tx = self.write();
        let start_idx = tx.queue.rows.len();

        // Add rows to ordering, songs to pool
        for (song, entry_id) in songs.iter().zip(fresh_entry_ids) {
            tx.queue.rows.push(QueueRow {
                song_id: song.id.clone(),
                entry_id,
            });
        }
        tx.pool.insert_many(songs);

        // Extend order array with new indices
        if tail_in_sequence {
            tx.extend_order_in_sequence(start_idx..start_idx + count);
        } else {
            tx.extend_order(start_idx..start_idx + count);
        }
        tx.commit_save_all().only_if(changes_next_track)
    }

    pub fn set_queue(
        &mut self,
        mut songs: Vec<Song>,
        current_index: Option<usize>,
    ) -> NextTrackResetEffect {
        // Assign original_position to capture insertion order
        for (i, song) in songs.iter_mut().enumerate() {
            song.original_position = Some(i as u32);
        }
        let fresh_entry_ids = self.allocate_entry_ids(songs.len());
        let mut tx = self.write();
        tx.queue.rows = songs
            .iter()
            .zip(fresh_entry_ids)
            .map(|(s, entry_id)| QueueRow {
                song_id: s.id.clone(),
                entry_id,
            })
            .collect();
        // Clear and rebuild pool
        tx.pool.clear();
        tx.pool.insert_many(songs);
        // Clear history on context switch (new album/playlist) — Spotify behavior
        tx.playback_history.clear();
        tx.autoplay_entries.clear();
        // Rebuild order array and anchor the cursor on the requested row
        tx.rebuild_order_and_set_cursor(current_index);
        // If shuffle is on, shuffle the new order
        if tx.queue.shuffle {
            tx.shuffle_order();
        }
        tx.commit_save_all()
    }

    pub fn remove_song(&mut self, index: usize) -> NextTrackResetEffect {
        if index >= self.queue.rows.len() {
            return NextTrackResetEffect::new();
        }
        let mut tx = self.write();
        let removed_id = tx.queue.rows.remove(index).song_id;
        // Only drop the pool entry when no other queue row still references
        // this song_id — a duplicate add keeps the pool alive for survivors.
        if !tx.queue.rows.iter().any(|r| r.song_id == removed_id) {
            tx.pool.remove(&removed_id);
        }

        // Remove from order array and adjust indices. The physical playhead
        // needs NO separate bookkeeping anymore: current_index() derives
        // from order[current_order], and remove_from_order already moved the
        // cursor onto the play-order slot the next surviving song slid into
        // (removed-current case) or kept it on the same row (shifted-index
        // cases). The old hand-derivation of current_index — and the
        // shuffle-desync bug class it guarded against — is structurally
        // gone.
        tx.remove_from_order(index);

        tx.commit_save_all()
    }

    /// Test helper: remove every queue row matching a song_id. Production
    /// removal is per-row ([`Self::remove_entry_by_id`]), which is
    /// duplicate-aware.
    #[cfg(test)]
    pub fn remove_song_by_id(&mut self, id: &str) -> NextTrackResetEffect {
        let mut effect = NextTrackResetEffect::new();
        while let Some(idx) = self.index_of(id) {
            effect = effect.and(self.remove_song(idx));
        }
        effect
    }

    /// Test helper: remove every queue row matching any of the given
    /// song_ids.
    ///
    /// Each ID is resolved freshly between removals so cascading shifts can't
    /// desync the targets. Unknown IDs are skipped silently. As with
    /// [`Self::remove_song_by_id`], duplicate rows of a song all disappear;
    /// production removal is per-row ([`Self::remove_entries_by_ids`]).
    #[cfg(test)]
    pub fn remove_songs_by_ids(&mut self, ids: &[String]) -> NextTrackResetEffect {
        let mut effect = NextTrackResetEffect::new();
        for id in ids {
            while let Some(idx) = self.index_of(id) {
                effect = effect.and(self.remove_song(idx));
            }
        }
        effect
    }

    /// Remove a single queue row by its per-row `entry_id`.
    ///
    /// Drift-immune *and* duplicate-aware: two queue rows that share a
    /// `song_id` get distinct `entry_id`s, so right-click "Remove from
    /// queue" can target one row without taking the other with it.
    /// No-op if `entry_id` doesn't match any current row.
    pub fn remove_entry_by_id(&mut self, entry_id: u64) -> NextTrackResetEffect {
        match self.index_of_entry(entry_id) {
            Some(idx) => self.remove_song(idx),
            None => NextTrackResetEffect::new(),
        }
    }

    /// Remove a batch of queue rows by their `entry_id`s, in one pass.
    ///
    /// The order of `entry_ids` is irrelevant; unknown and repeated IDs are
    /// skipped. One scan flags the rows, one `extract_if` drops them, one
    /// sweep prunes the pool entries no surviving row references, one
    /// order pass renumbers the play order, and ONE durable save commits it
    /// all, where a row-at-a-time loop paid a scan, a `Vec::remove`, a pool
    /// check and an fsync'd save per row under the queue lock (Remove
    /// Duplicates makes thousands of rows one click). Rows, play order,
    /// cursor and pool end where that loop left them (proptest-pinned
    /// against it in `remove_entries_oracle`).
    pub fn remove_entries_by_ids(&mut self, entry_ids: &[u64]) -> NextTrackResetEffect {
        let targets: HashSet<u64> = entry_ids.iter().copied().collect();
        let removed_rows: Vec<bool> = self
            .queue
            .rows
            .iter()
            .map(|row| targets.contains(&row.entry_id))
            .collect();
        if !removed_rows.contains(&true) {
            return NextTrackResetEffect::new();
        }

        let mut tx = self.write();
        let removed_song_ids: Vec<String> = tx
            .queue
            .rows
            .extract_if(.., |row| targets.contains(&row.entry_id))
            .map(|row| row.song_id)
            .collect();
        // A song keeps its pool entry while any surviving row still plays it.
        let orphaned: Vec<String> = {
            let surviving: HashSet<&str> =
                tx.queue.rows.iter().map(|r| r.song_id.as_str()).collect();
            removed_song_ids
                .into_iter()
                .filter(|id| !surviving.contains(id.as_str()))
                .collect()
        };
        for id in &orphaned {
            tx.pool.remove(id);
        }
        tx.remove_rows_from_order(&removed_rows);

        tx.commit_save_all()
    }

    /// Remove Duplicates: drop every later copy of a song from the whole
    /// queue, keeping the row under the play cursor as its song's copy
    /// (`nokkvi_data::utils::dedupe::duplicate_entry_ids`). Decided here,
    /// under the caller's queue lock, from the AUTHORITATIVE cursor — a UI
    /// mirror of it lags a track change — so the playing row can never be
    /// among the dropped rows. Returns the dropped `entry_id`s (empty when
    /// the queue holds no duplicates, in which case nothing was written).
    pub fn remove_duplicates(&mut self) -> (Vec<u64>, NextTrackResetEffect) {
        let cursor_row = self
            .queue
            .current_index()
            .and_then(|idx| self.entry_id_at(idx));
        let dropped = crate::utils::dedupe::duplicate_entry_ids(
            self.queue
                .rows
                .iter()
                .map(|row| (row.song_id.as_str(), row.entry_id)),
            cursor_row,
        );
        let effect = self.remove_entries_by_ids(&dropped);
        (dropped, effect)
    }

    /// Keep the row under the play cursor, drop every other row, then append
    /// `songs` behind it, leaving out the kept row's song. Decided here,
    /// under the caller's queue lock, from the AUTHORITATIVE cursor (the
    /// [`Self::remove_duplicates`] rule): the track can change while a caller
    /// waits on the server, so the row kept is whatever plays NOW, and since
    /// it is never among the dropped rows, playback has nothing to follow.
    ///
    /// With no cursor row (an empty queue, or nothing current) nothing is
    /// written and the songs come back in [`KeepCurrentAppend::NoCurrentRow`].
    /// With nothing left to append after the kept song is left out, nothing
    /// is written either (`added == 0`).
    pub fn keep_current_and_append(&mut self, mut songs: Vec<Song>) -> KeepCurrentAppend {
        let Some((current_entry, current_song)) = self.queue.current_index().and_then(|idx| {
            self.queue
                .rows
                .get(idx)
                .map(|row| (row.entry_id, row.song_id.clone()))
        }) else {
            return KeepCurrentAppend::NoCurrentRow(songs);
        };
        songs.retain(|s| s.id != current_song);
        if songs.is_empty() {
            return KeepCurrentAppend::Appended {
                added: 0,
                effect: NextTrackResetEffect::new().only_if(false),
            };
        }
        let others: Vec<u64> = self
            .queue
            .rows
            .iter()
            .map(|row| row.entry_id)
            .filter(|&entry_id| entry_id != current_entry)
            .collect();
        let removed = self.remove_entries_by_ids(&others);
        let added = songs.len();
        let appended = self.add_songs(songs);
        KeepCurrentAppend::Appended {
            added,
            effect: removed.and(appended),
        }
    }

    // ── Autoplay ──

    /// Whether Autoplay added the row with this `entry_id`.
    pub fn is_autoplay_entry(&self, entry_id: u64) -> bool {
        self.autoplay_entries.contains(&entry_id)
    }

    /// How many songs follow the current one in PLAY order (the shuffled
    /// order under shuffle), or `None` when no row is current. Autoplay's
    /// low-water mark reads it (`types::autoplay::autoplay_wants_fill`).
    pub fn runway(&self) -> Option<usize> {
        let cursor = self.queue.current_order?;
        Some(self.queue.order.len().saturating_sub(cursor + 1))
    }

    /// Every song id the queue holds plus every song id in the play
    /// history: what Autoplay leaves out, so nothing just heard comes back
    /// (under Consume a played row is gone from the queue but not from the
    /// history).
    pub fn queued_or_heard_song_ids(&self) -> HashSet<String> {
        self.queue
            .rows
            .iter()
            .map(|row| row.song_id.clone())
            .chain(self.playback_history.iter().map(|h| h.song.id.clone()))
            .collect()
    }

    /// The listening trail Autoplay seeds from, oldest first: the play
    /// history, then the play order from the current song to the tail (the
    /// history alone with no current row), each song flagged when Autoplay
    /// added its row.
    pub fn autoplay_trail(&self) -> Vec<crate::types::autoplay::TrailSong<'_>> {
        use crate::types::autoplay::TrailSong;
        let history = self.playback_history.iter().map(|h| TrailSong {
            song: &h.song,
            autoplay: h.entry_id.is_some_and(|eid| self.is_autoplay_entry(eid)),
        });
        let ahead = self
            .queue
            .current_order
            .map_or(&[][..], |cursor| {
                self.queue.order.get(cursor..).unwrap_or_default()
            })
            .iter()
            .filter_map(|&row| self.queue.rows.get(row))
            .filter_map(|row| {
                self.pool.get(&row.song_id).map(|song| TrailSong {
                    song,
                    autoplay: self.is_autoplay_entry(row.entry_id),
                })
            });
        history.chain(ahead).collect()
    }

    /// The pending Autoplay rows: rows Autoplay added that come after the
    /// current one in play order, as `entry_id`s in play order. None with
    /// no current row. The current row is never among them.
    pub fn pending_autoplay_entries(&self) -> Vec<u64> {
        let Some(cursor) = self.queue.current_order else {
            return Vec::new();
        };
        self.queue
            .order
            .get(cursor + 1..)
            .unwrap_or_default()
            .iter()
            .filter_map(|&row| self.queue.rows.get(row))
            .map(|row| row.entry_id)
            .filter(|&eid| self.is_autoplay_entry(eid))
            .collect()
    }

    /// Append songs as Autoplay rows: the [`Self::add_songs`] row, pool and
    /// order work, then the new rows are marked. Never goes ahead of
    /// anything (that is [`Self::enqueue_songs`], for user appends). With no
    /// current row (the queue ran out) the rows go at the END of the play
    /// order in their own sequence, shuffle or not, so playing the first one
    /// without a re-anchor (`AppService::resume_into_autoplay`) continues
    /// into exactly the batch and the played rows stay behind.
    pub fn append_autoplay_songs(&mut self, songs: Vec<Song>) -> AutoplayAppend {
        let first = self.next_entry_id;
        let count = songs.len() as u64;
        let after_run_out = self.queue.current_order.is_none();
        let effect = self.append_rows(songs, after_run_out);
        let entry_ids: Vec<u64> = (first..first + count).collect();
        self.autoplay_entries.extend(entry_ids.iter().copied());
        AutoplayAppend { entry_ids, effect }
    }

    /// Remove the pending Autoplay rows ([`Self::pending_autoplay_entries`])
    /// in one pass through [`Self::remove_entries_by_ids`]. The current row
    /// is never among them, so playback has nothing to follow (like Remove
    /// Duplicates: only the gapless prep resets). Returns the removed
    /// `entry_id`s (empty when there were none, and nothing was written).
    pub fn clear_pending_autoplay(&mut self) -> (Vec<u64>, NextTrackResetEffect) {
        let pending = self.pending_autoplay_entries();
        if pending.is_empty() {
            return (pending, NextTrackResetEffect::new().only_if(false));
        }
        let effect = self.remove_entries_by_ids(&pending);
        for eid in &pending {
            self.autoplay_entries.remove(eid);
        }
        (pending, effect)
    }

    /// Where a user append lands: the start of the trailing run of
    /// Autoplay rows that lies after the current row, so the songs the user
    /// queues play before the ones Autoplay picked. `None` (a plain append)
    /// under shuffle, with no current row, or with no such run.
    fn user_append_position(&self) -> Option<usize> {
        if self.queue.shuffle {
            return None;
        }
        let cursor_row = self.queue.current_index()?;
        let len = self.queue.rows.len();
        let run_start = self
            .queue
            .rows
            .iter()
            .rposition(|row| !self.is_autoplay_entry(row.entry_id))
            .map_or(0, |last_user| last_user + 1);
        let at = run_start.max(cursor_row + 1);
        (at < len).then_some(at)
    }

    /// Append songs the user queued ("Add to Queue", a progressive page):
    /// ahead of the pending Autoplay rows at the tail when shuffle is off
    /// ([`Self::user_append_position`]), else at the end like
    /// [`Self::add_songs`]. Returns the first new row's `entry_id`.
    pub fn enqueue_songs(&mut self, songs: Vec<Song>) -> UserAppend {
        let first_entry_id = (!songs.is_empty()).then_some(self.next_entry_id);
        let effect = match self.user_append_position() {
            Some(at) => {
                // Behind the next song the prepared track stays valid, as
                // in `add_songs`.
                let changes_next_track = self
                    .queue
                    .current_index()
                    .is_none_or(|cursor_row| at <= cursor_row + 1);
                self.insert_songs_at(at, songs).only_if(changes_next_track)
            }
            None => self.add_songs(songs),
        };
        UserAppend {
            first_entry_id,
            effect,
        }
    }

    pub fn toggle_shuffle(&mut self) -> NextTrackResetEffect {
        let mut tx = self.write();
        tx.queue.shuffle = !tx.queue.shuffle;
        debug!(
            " [SHUFFLE] Shuffle mode: {}",
            if tx.queue.shuffle { "ON" } else { "OFF" }
        );
        if tx.queue.shuffle {
            tx.shuffle_order();
        } else {
            tx.unshuffle_order();
        }
        tx.commit_save_order()
    }

    /// Shuffle the queue order randomly.
    /// Preserves the currently playing song at its current index.
    pub fn shuffle_queue(&mut self) -> NextTrackResetEffect {
        if self.queue.rows.is_empty() {
            return NextTrackResetEffect::new();
        }

        let mut tx = self.write();
        let playing_row = tx
            .queue
            .current_index()
            .and_then(|idx| tx.queue.rows.get(idx))
            .map(|r| r.entry_id);

        // Shuffle whole rows — per-row identity (entry_id) follows the row
        // through the shuffle by construction.
        let mut rng = rand::rng();
        tx.queue.rows.shuffle(&mut rng);

        // Re-anchor the cursor on the playing row's new physical position (by
        // its entry id: the song can be queued twice) and rebuild the order
        // for the new physical layout.
        let new_row = playing_row.and_then(|entry_id| tx.index_of_entry(entry_id));
        tx.rebuild_order_and_set_cursor(new_row);
        if tx.queue.shuffle {
            tx.shuffle_order();
        }
        debug!(" [QUEUE] Queue shuffled, new order preserved");
        tx.commit_save_order()
    }

    /// Sort the queue by the given sort mode and direction.
    /// Physically reorders `queue.rows` so next/previous follows sorted order.
    /// Preserves the currently-playing song by re-anchoring the play cursor
    /// onto its new physical position.
    /// `Random` delegates to `shuffle_queue` and ignores `ascending`.
    pub fn sort_queue(&mut self, mode: QueueSortMode, ascending: bool) -> NextTrackResetEffect {
        if self.queue.rows.is_empty() {
            return NextTrackResetEffect::new();
        }

        if matches!(mode, QueueSortMode::Random) {
            return self.shuffle_queue();
        }

        debug!(
            " [QUEUE] Queue sorted by {:?} ({})",
            mode,
            if ascending { "ASC" } else { "DESC" }
        );
        // The key is the one the UI sorts its rows by at once
        // (`QueueSortMode::sort_key`), so the Queue view's order is the
        // order that plays and the view's next reload moves nothing. A row
        // whose song is missing from the pool (the projection never shows
        // it) keys as `None` and goes first.
        self.reorder_rows(PlayOrderAfter::Reshuffled, |rows, pool| {
            rows.sort_by_cached_key(|row| {
                pool.get(&row.song_id)
                    .map(|song| mode.sort_key(ascending, song))
            });
        })
    }

    /// Put the rows in `order` (their `entry_id`s), any it does not name after
    /// them. Under shuffle the songs still play in the order they had.
    pub fn arrange_rows(&mut self, order: &[u64]) -> NextTrackResetEffect {
        if self.queue.rows.is_empty() {
            return NextTrackResetEffect::new();
        }
        self.reorder_rows(PlayOrderAfter::Kept, |rows, _| {
            crate::utils::reorder::put_back(rows, order, |row| row.entry_id);
        })
    }

    /// Reorder the whole queue around the playing row, which stays current.
    fn reorder_rows(
        &mut self,
        play_order: PlayOrderAfter,
        reorder: impl FnOnce(&mut [QueueRow], &SongPool),
    ) -> NextTrackResetEffect {
        let mut tx = self.write();
        // The sort_by closure needs a disjoint borrow of `pool` and
        // `queue.rows`. Field-disjoint borrows work through a real
        // `&mut QueueManager`, but not through the guard's Deref/DerefMut
        // (which hide field structure). Reborrow once and operate via `qm`.
        let qm: &mut QueueManager = &mut tx;
        let playing_row = qm
            .queue
            .current_index()
            .and_then(|idx| qm.queue.rows.get(idx))
            .map(|r| r.entry_id);

        let shuffled = qm.queue.shuffle.then(|| qm.capture_play_order_entry_ids());

        // Sort whole rows — per-row identity (entry_id) follows the row
        // through the sort by construction. Take the backing storage out
        // via `mem::take` so the closure can borrow `pool` immutably
        // without overlapping these mutable accesses.
        let mut rows_buf = std::mem::take(&mut qm.queue.rows);
        reorder(&mut rows_buf, &qm.pool);
        qm.queue.rows = rows_buf;

        // Re-anchor the cursor on the playing row's new physical position (by
        // its entry id: the song can be queued twice) and rebuild the order
        // for the new physical layout.
        let new_row = playing_row.and_then(|entry_id| qm.index_of_entry(entry_id));
        match (shuffled, play_order) {
            (Some(played), PlayOrderAfter::Kept) => {
                qm.rebuild_order_from_play_sequence(&played, new_row);
            }
            (Some(_), PlayOrderAfter::Reshuffled) => {
                qm.rebuild_order_and_set_cursor(new_row);
                qm.shuffle_order();
            }
            (None, _) => qm.rebuild_order_and_set_cursor(new_row),
        }
        tx.commit_save_order()
    }

    pub fn set_repeat(&mut self, mode: RepeatMode) -> NextTrackResetEffect {
        let mut tx = self.write();
        tx.queue.repeat = mode;
        tx.commit_save_order()
    }

    pub fn toggle_consume(&mut self) -> NextTrackResetEffect {
        let mut tx = self.write();
        tx.queue.consume = !tx.queue.consume;
        tx.commit_save_order()
    }

    /// The song after the playing one in PLAY order (the shuffled order when
    /// shuffle is on), without wrapping at the end and without touching the
    /// navigation state — a read for prefetching, not a transition (that goes
    /// through `peek_next_song()` → `PeekedQueue::transition()`).
    pub fn next_in_play_order(&self) -> Option<Song> {
        let next = self.queue.current_order?.checked_add(1)?;
        let row = *self.queue.order.get(next)?;
        self.queue
            .rows
            .get(row)
            .and_then(|row| self.pool.get(&row.song_id))
            .cloned()
    }

    pub fn get_current_song(&self) -> Option<Song> {
        self.queue
            .current_index()
            .and_then(|idx| self.queue.rows.get(idx))
            .and_then(|row| self.pool.get(&row.song_id))
            .cloned()
    }

    // ── Persistence ──

    /// Save both queue ordering and song pool in ONE atomic redb
    /// transaction, at once: only for the load's repair (`new`, `reload`),
    /// where no writer can be in the middle of a save. Every change marks
    /// the queue for its writer instead ([`Self::mark_unsaved`], [`saver`]).
    ///
    /// Persisting both blobs in a single `save_binary_batch` commit closes
    /// the torn-write window the prior two-transaction version exposed: a
    /// crash/kill between the two commits could otherwise leave a new ORDER
    /// blob paired with a stale (or missing) SONG-POOL, silently dropping
    /// queue rows on the next load.
    pub(crate) fn save_all(&self) -> Result<()> {
        // Hold the encoded buffers in locals so the &[u8] slices passed to
        // `save_binary_batch` outlive the call. Mirror `save_binary`'s
        // bincode config + error mapping for on-disk compatibility.
        let order_bytes =
            bincode_next::encode_to_vec(&self.queue, bincode_next::config::standard())
                .map_err(|e| anyhow::anyhow!("bincode encode (queue order): {e}"))?;
        let pool_bytes = bincode_next::encode_to_vec(&self.pool, bincode_next::config::standard())
            .map_err(|e| anyhow::anyhow!("bincode encode (song pool): {e}"))?;
        self.storage.save_binary_batch(&[
            (KEY_QUEUE_ORDER, order_bytes.as_slice()),
            (KEY_QUEUE_SONGS, pool_bytes.as_slice()),
        ])?;
        Ok(())
    }

    // ── Queue Accessors ──

    pub fn get_queue(&self) -> &Queue {
        &self.queue
    }

    /// The physical queue rows, in order. The sanctioned external read path
    /// for per-row (song_id, entry_id) projections — keeps callers off the
    /// raw field so the storage layout can change underneath.
    pub fn rows(&self) -> &[QueueRow] {
        &self.queue.rows
    }

    /// The physical row index of the playing song (see
    /// [`Queue::current_index`]).
    pub fn current_index(&self) -> Option<usize> {
        self.queue.current_index()
    }

    /// The song id at physical queue position `index` (`None` when out of
    /// range). External callers use this instead of reaching into the
    /// queue's row storage, so the storage layout can change underneath.
    pub fn song_id_at(&self, index: usize) -> Option<&str> {
        self.queue.rows.get(index).map(|r| r.song_id.as_str())
    }

    /// Number of rows in the queue.
    pub fn queue_len(&self) -> usize {
        self.queue.rows.len()
    }

    /// Whether the queue has no rows.
    pub fn is_queue_empty(&self) -> bool {
        self.queue.rows.is_empty()
    }

    /// Owned snapshot of every row's song id, in physical order.
    pub fn song_ids_snapshot(&self) -> Vec<String> {
        self.queue.rows.iter().map(|r| r.song_id.clone()).collect()
    }

    /// Directly reposition the playhead to `index` without triggering a
    /// gapless transition. Use for play-from-here, stop, and shuffle resets.
    ///
    /// For gapless transitions, use `peek_next_song()` →
    /// `transition_to_queued_internal()` instead.
    pub fn reposition_to_index(&mut self, index: Option<usize>) -> NextTrackResetEffect {
        let mut tx = self.write();
        tx.set_cursor_to_row(index);
        tx.commit_no_save()
    }

    /// The queue ended with `ended`: no row is current. The row is kept for the
    /// next Play ([`Self::ended_row`]), named before Consume takes it.
    pub fn run_out(&mut self, ended: Option<u64>) -> NextTrackResetEffect {
        self.ended_row = ended;
        self.reposition_to_index(None)
    }

    /// The row the queue last ended with, while the queue still holds it.
    pub fn ended_row(&self) -> Option<u64> {
        self.ended_row
            .filter(|&entry_id| self.index_of_entry(entry_id).is_some())
    }

    /// "Play from here" that begins a NEW playback session: reposition onto
    /// `index` and, under shuffle, re-anchor the play order so the chosen
    /// track becomes the head of a fresh shuffle (every remaining track
    /// reshuffled behind it).
    ///
    /// A plain [`Self::reposition_to_index`] only moves the playhead inside
    /// the EXISTING order, so clicking a track that happens to sit at the
    /// tail of a spent shuffle plays once and stops (the dead-end the engine
    /// reports as "No next song available"). Re-anchoring guarantees a manual
    /// pick under shuffle can never strand the user at the end of the order.
    ///
    /// With shuffle OFF the order is identity and this is exactly
    /// [`Self::reposition_to_index`] — no reshuffle. Intended for the
    /// play-from-here path when the engine is stopped; mid-session jumps keep
    /// using `reposition_to_index` so the upcoming order isn't re-randomized
    /// out from under an active listen.
    pub fn reanchor_shuffle_to_index(&mut self, index: usize) -> NextTrackResetEffect {
        let mut tx = self.write();
        tx.set_cursor_to_row(Some(index));
        // A valid in-range `index` always resolves to an order slot (order[] is
        // a full permutation of 0..len), so current_order is Some here. If it
        // were None, shuffle_order would fall to its no-anchor branch and leave
        // the clicked track unanchored — re-creating the dead-end. Surface that
        // contract violation in tests rather than shipping a silent regression.
        debug_assert!(
            tx.queue.current_order.is_some() || tx.queue.rows.is_empty(),
            "reanchor_shuffle_to_index: index {index} absent from order[] — \
             current_order desynced; caller must pass an in-range row index"
        );
        if tx.queue.shuffle {
            // Re-anchor: `shuffle_order` moves `current_order` (now the
            // clicked track) to order[0] and Fisher-Yates shuffles the rest,
            // so the chosen track plays first and every other track follows in
            // a fresh random order. Identity orders (shuffle off) are left
            // untouched above — this branch is skipped.
            tx.shuffle_order();
        }
        tx.commit_no_save()
    }

    // ══════════════════════════════════════════════════════════════════════
    //  Queue Item Operations
    // ══════════════════════════════════════════════════════════════════════

    /// [`Self::move_batch_by_entry_ids`] for one row by its place, above the
    /// row at `to`. For tests: a caller outside the lock names rows by
    /// `entry_id`, since its places can be stale.
    #[cfg(test)]
    pub fn move_item(&mut self, from: usize, to: usize) -> NextTrackResetEffect {
        let len = self.queue.rows.len();
        if to > len || from == to {
            return NextTrackResetEffect::new();
        }
        let target = match self.entry_id_at(to) {
            Some(row) => MoveBatchTarget::AboveEntry(row),
            None => MoveBatchTarget::BelowEntry(self.entry_id_at(len - 1).expect("a last row")),
        };
        let moved: Vec<u64> = self.entry_id_at(from).into_iter().collect();
        self.move_batch_by_entry_ids(&moved, target)
    }

    /// Multi-row reorder addressed by per-row `entry_id`s. Drift-immune
    /// across the UI's optimistic-mutation window: the `entry_id` → current
    /// queue position resolution happens under the write guard, not at the
    /// dispatch site, so a stale UI snapshot cannot send a wrong raw index.
    ///
    /// The moved rows keep their `entry_id`s, so a follow-up action that addresses any
    /// of them by `entry_id` still resolves correctly before the projection
    /// catches up.
    ///
    /// Unknown `entry_id`s are silently skipped. Duplicate `entry_id`s in
    /// the input slice de-duplicate to a single move. If the target is itself
    /// in the move set, the moved block lands where that target sat
    /// pre-removal.
    pub fn move_batch_by_entry_ids(
        &mut self,
        entry_ids: &[u64],
        target: MoveBatchTarget,
    ) -> NextTrackResetEffect {
        // Resolve the entry_ids to their live positions in ONE pass
        // (ascending, each row once: an unknown id matches no row, a
        // repeated id collapses in the set).
        let picked: HashSet<u64> = entry_ids.iter().copied().collect();
        let indices: Vec<usize> = self
            .queue
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| picked.contains(&row.entry_id))
            .map(|(i, _)| i)
            .collect();
        if indices.is_empty() {
            return NextTrackResetEffect::new();
        }

        // Resolve target → raw position BEFORE any removal. A target row that
        // left the queue meanwhile (Consume, a removal) moves nothing: the
        // rows were not sent to the end.
        let (eid, below) = match target {
            MoveBatchTarget::AboveEntry(eid) => (eid, 0),
            MoveBatchTarget::BelowEntry(eid) => (eid, 1),
        };
        let Some(target_idx) = self.index_of_entry(eid).map(|idx| idx + below) else {
            return NextTrackResetEffect::new();
        };

        // Capture the playing row's `entry_id` so current_index can be
        // restored by identity (not by position arithmetic) after the
        // reorder.
        let current_entry_id = self
            .queue
            .current_index()
            .and_then(|i| self.queue.rows.get(i).map(|r| r.entry_id));

        let mut tx = self.write();

        // Under shuffle, snapshot the play-order as stable entry_ids BEFORE
        // the physical reorder so the upcoming random order can be reproduced
        // afterward: a move must not re-randomize next-up.
        let play_order_eids = if tx.queue.shuffle {
            Some(tx.capture_play_order_entry_ids())
        } else {
            None
        };

        // Move the rows as one block above the target row, keeping the
        // selection's top-to-bottom order: the shared pass the UI's
        // optimistic batch drop runs too (proptest-pinned against the
        // remove/insert loop this used to run).
        move_block_before(&mut tx.queue.rows, &indices, target_idx);

        // Locate the playing row by entry_id identity (duplicate-aware) so
        // the cursor re-anchors onto it after the order rebuild.
        let cur_after =
            current_entry_id.and_then(|eid| tx.queue.rows.iter().position(|r| r.entry_id == eid));

        // Order array depends on the physical positions. Under shuffle,
        // splice the moved rows inside the existing order (preserving the
        // random tail) instead of reshuffling; otherwise rebuild identity.
        match play_order_eids {
            Some(eids) => tx.rebuild_order_from_play_sequence(&eids, cur_after),
            None => tx.rebuild_order_and_set_cursor(cur_after),
        }

        debug!(
            "📦 [QUEUE] Moved batch of {} rows above position {} (target {:?})",
            indices.len(),
            target_idx,
            target,
        );
        tx.commit_save_order()
    }

    /// Play Next for rows of the queue: move them right after the current row,
    /// in the order given (to the end with no current row). The current row
    /// itself stays: taken out, the cursor would name the row after it while
    /// the engine plays on. An unknown `entry_id` is skipped and a repeated
    /// one counts once.
    ///
    /// The rows keep their `entry_id`s, as every move does: the UI's
    /// selection and its order from before a sort name them by it. An
    /// Autoplay row among them loses its mark, or Autoplay going off would
    /// take a song the user asked for.
    pub fn play_next(&mut self, entry_ids: &[u64]) -> NextTrackResetEffect {
        let current = self
            .queue
            .current_index()
            .and_then(|idx| self.entry_id_at(idx));
        let mut seen: HashSet<u64> = current.into_iter().collect();
        // The songs are read before the removal, which drops a song's pool
        // entry along with its last row.
        let moved: Vec<(u64, Song)> = entry_ids
            .iter()
            .filter(|&&entry_id| seen.insert(entry_id))
            .filter_map(|&entry_id| {
                let song_id = self.song_id_at(self.index_of_entry(entry_id)?)?;
                Some((entry_id, self.get_song(song_id)?.clone()))
            })
            .collect();
        if moved.is_empty() {
            return NextTrackResetEffect::new().only_if(false);
        }
        let count = moved.len();
        let taken: Vec<u64> = moved.iter().map(|(entry_id, _)| *entry_id).collect();
        let removed = self.remove_entries_by_ids(&taken);

        let mut tx = self.write();
        let at = tx
            .queue
            .current_index()
            .map_or(tx.queue.rows.len(), |idx| idx + 1);
        let mut rows = Vec::with_capacity(count);
        for (entry_id, song) in moved {
            tx.autoplay_entries.remove(&entry_id);
            rows.push(QueueRow {
                song_id: song.id.clone(),
                entry_id,
            });
            tx.pool.insert(song);
        }
        tx.queue.rows.splice(at..at, rows);
        tx.insert_into_order(at, count);

        debug!("📦 [QUEUE] Moved {count} rows after current (pos {at})");
        removed.and(tx.commit_save_all())
    }

    /// Insert a song at `index` and set it as the currently-playing song.
    /// Used to re-insert songs from history (consume mode).
    pub fn insert_song_and_make_current(
        &mut self,
        index: usize,
        song: Song,
    ) -> NextTrackResetEffect {
        let clamped = index.min(self.queue.rows.len());
        // One reset covers the insert and the reposition.
        let effect = self
            .insert_songs_at(clamped, vec![song])
            .and(self.reposition_to_index(Some(clamped)));
        self.mark_unsaved(Unsaved::Order);
        effect
    }

    /// Insert multiple songs at a specific index in the queue.
    /// Used for cross-pane drag-and-drop (browsing panel → queue at drop position).
    /// Does NOT change `current_index` to point at the inserted songs, but adjusts
    /// it forward if the insertion point is before the currently-playing song.
    /// See `insert_song_and_make_current` for the singular variant that sets the playhead.
    pub fn insert_songs_at(&mut self, index: usize, mut songs: Vec<Song>) -> NextTrackResetEffect {
        if songs.is_empty() {
            return NextTrackResetEffect::new();
        }
        self.assign_original_positions(&mut songs);
        let count = songs.len();
        let fresh_entry_ids = self.allocate_entry_ids(count);

        let mut tx = self.write();
        let clamped = index.min(tx.queue.rows.len());

        // Insert rows in reverse so they end up in order at `clamped`.
        for (song, entry_id) in songs.into_iter().zip(fresh_entry_ids).rev() {
            tx.queue.rows.insert(
                clamped,
                QueueRow {
                    song_id: song.id.clone(),
                    entry_id,
                },
            );
            tx.pool.insert(song);
        }

        // Update order array for the insertion (cursor adjustments happen
        // inside; the derived current_index follows automatically).
        tx.insert_into_order(clamped, count);

        debug!(
            "📦 [QUEUE] Inserted {} songs at position {}",
            count, clamped
        );
        tx.commit_save_all()
    }

    // The song-field writers mark the pool like every other queue write: the
    // field changed in memory either way, and the writer saves it.

    /// Update the rating for a song in the persisted queue by song ID (O(1)).
    pub fn update_song_rating(&mut self, song_id: &str, rating: Option<u32>) {
        if let Some(song) = self.pool.get_mut(song_id) {
            song.rating = rating;
            self.mark_unsaved(Unsaved::All);
        }
    }

    /// Update the starred status for a song in the persisted queue by song ID (O(1)).
    pub fn update_song_starred(&mut self, song_id: &str, starred: bool) {
        if let Some(song) = self.pool.get_mut(song_id) {
            song.starred = starred;
            self.mark_unsaved(Unsaved::All);
        }
    }

    /// Bump the play count for a song in the persisted queue by 1 (O(1)).
    /// `None` becomes `Some(1)`.
    pub fn increment_song_play_count(&mut self, song_id: &str) {
        if let Some(song) = self.pool.get_mut(song_id) {
            let next = song.play_count.unwrap_or(0).saturating_add(1);
            song.play_count = Some(next);
            self.mark_unsaved(Unsaved::All);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::types::song::Song;

    pub(crate) fn make_test_song(id: &str) -> Song {
        Song::test_default(id, &format!("Song {id}"))
    }

    fn below_the_last(qm: &QueueManager) -> MoveBatchTarget {
        MoveBatchTarget::BelowEntry(qm.entry_ids().last().copied().expect("a row"))
    }

    pub(crate) fn make_test_manager(
        songs: Vec<Song>,
        current_index: Option<usize>,
    ) -> (QueueManager, tempfile::TempDir) {
        let temp = tempfile::TempDir::new().expect("temp dir");
        let db_path = temp.path().join("queue.redb");
        let storage = StateStorage::new(db_path).expect("temp storage");
        let mut qm = QueueManager::new(storage).expect("queue manager");
        let ids: Vec<String> = songs.iter().map(|s| s.id.clone()).collect();
        qm.pool.insert_many(songs);
        qm.replace_song_ids_for_test(ids, current_index);
        (qm, temp)
    }

    /// The waveform prefetch reads the next song in PLAY order: the physical
    /// next row without shuffle, the shuffled order's next with it, nothing
    /// past the end — and the read leaves the navigation state alone.
    #[test]
    fn next_in_play_order_follows_the_play_order_without_wrapping() {
        let songs: Vec<Song> = ["a", "b", "c", "d"].map(make_test_song).into();
        let (mut qm, _tmp) = make_test_manager(songs, Some(1));
        assert_eq!(qm.next_in_play_order().map(|s| s.id), Some("c".into()));

        let _effect = qm.toggle_shuffle();
        let order = qm.queue.order.to_vec();
        let current_order = qm.queue.current_order.expect("playhead");
        let expected = order
            .get(current_order + 1)
            .map(|&row| qm.queue.rows[row].song_id.clone());
        let queued_before = qm.queue.queued;
        assert_eq!(qm.next_in_play_order().map(|s| s.id), expected);
        assert_eq!(qm.queue.queued, queued_before, "a read, not a peek");

        let (last, _tmp) = make_test_manager(["a", "b"].map(make_test_song).into(), Some(1));
        assert!(last.next_in_play_order().is_none());
    }

    // ── Wire-compat + row-identity characterization (pre-QueueRow lock) ──

    /// Snapshot the per-row `(song_id, entry_id)` pairs in physical order.
    fn row_pairs(qm: &QueueManager) -> Vec<(String, u64)> {
        qm.queue
            .rows
            .iter()
            .map(|r| (r.song_id.clone(), r.entry_id))
            .collect()
    }

    /// Bare song ids of a raw `Queue` (for reconcile tests that operate on
    /// a `Queue` without a manager).
    fn song_ids_of(q: &Queue) -> Vec<&str> {
        q.rows.iter().map(|r| r.song_id.as_str()).collect()
    }

    /// Invariants that must hold after ANY queue mutation: rows and entry
    /// ids stay length-aligned, `order` is a permutation of `0..len`, and
    /// the playhead coupling `order[current_order] == current_index` holds.
    pub(crate) fn assert_queue_invariants(qm: &QueueManager, label: &str) {
        let len = qm.queue.rows.len();
        assert_eq!(qm.queue.order.len(), len, "{label}: order length != len");
        let mut seen = vec![false; len];
        for &idx in qm.queue.order.iter() {
            assert!(idx < len, "{label}: order entry {idx} out of range {len}");
            assert!(!seen[idx], "{label}: order entry {idx} duplicated");
            seen[idx] = true;
        }
        if let Some(co) = qm.queue.current_order {
            assert!(co < len, "{label}: current_order {co} out of range");
            assert_eq!(
                qm.queue.current_index(),
                Some(qm.queue.order[co]),
                "{label}: order[current_order] != current_index"
            );
        }
        if let Some(ci) = qm.queue.current_index() {
            assert!(ci < len, "{label}: current_index {ci} out of range");
        }
    }

    /// Pulled-queue restore contract: `set_queue(entries, clamped)` must
    /// anchor the derived playhead on the requested physical row and keep
    /// duplicate song ids as distinct rows — the index-based server queue
    /// round-trip depends on both (playhead is a POSITION, not a track id).
    /// Playing another album forgets what was heard before it: Previous on
    /// its first song stays there, though a song of the old album is in it.
    #[test]
    fn a_new_play_leaves_the_old_history_behind() {
        let (mut qm, _tmp) = make_test_manager(songs_n(3), Some(0));
        let heard = make_test_song("s0");
        qm.add_to_history(heard.clone(), qm.entry_id_at(0));

        let _ = qm.set_queue(vec![make_test_song("x"), heard], Some(0));

        let previous = qm.get_previous_song(qm.current_index());
        assert!(
            matches!(previous, PreviousSongResult::None),
            "went back into the old album: {previous:?}"
        );
        assert_eq!(qm.current_index(), Some(0));
    }

    #[test]
    fn set_queue_anchors_cursor_and_preserves_duplicates() {
        let (mut qm, _tmp) = make_test_manager(vec![make_test_song("z")], Some(0));

        // Duplicate "a" twice around "b" — the same song as distinct rows.
        let pulled = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("a"),
        ];
        let _effect = qm.set_queue(pulled, Some(2));

        assert_eq!(
            qm.song_ids_snapshot(),
            vec!["a".to_string(), "b".to_string(), "a".to_string()],
            "duplicates survive as distinct physical rows"
        );
        assert_eq!(
            qm.current_index(),
            Some(2),
            "playhead anchors on the requested POSITION (the second 'a')"
        );
        let pairs = row_pairs(&qm);
        assert_ne!(
            pairs[0].1, pairs[2].1,
            "duplicate rows carry distinct entry_ids"
        );
        assert_queue_invariants(&qm, "after pulled set_queue");
    }

    /// M1 lock: the external-reader accessors must stay semantically glued
    /// to the queue's row storage — same ids, same length, same emptiness —
    /// so the M2 storage flip cannot silently change accessor behavior.
    #[test]
    fn accessors_match_get_queue_song_ids() {
        let songs: Vec<Song> = ["a", "b", "c"]
            .iter()
            .map(|id| make_test_song(id))
            .collect();
        let (mut qm, _temp) = make_test_manager(songs, Some(1));

        assert_eq!(qm.queue_len(), 3);
        assert!(!qm.is_queue_empty());
        for i in 0..3 {
            assert_eq!(
                qm.song_id_at(i),
                qm.get_queue().rows.get(i).map(|r| r.song_id.as_str())
            );
        }
        assert_eq!(qm.song_id_at(3), None);
        assert_eq!(qm.song_ids_snapshot(), song_ids_of(qm.get_queue()));

        let _ = qm.remove_song(0);
        assert_eq!(qm.queue_len(), 2);
        assert_eq!(qm.song_id_at(0), Some("b"));

        let _ = qm.remove_song(0);
        let _ = qm.remove_song(0);
        assert!(qm.is_queue_empty());
        assert_eq!(qm.queue_len(), 0);
        assert!(qm.song_ids_snapshot().is_empty());
    }

    /// C2: a `queue_order` blob written by the PRE-REFACTOR encoder (bytes
    /// captured from main @ 03eb6ea7, derived `Encode` on the 8-field
    /// `Queue`) must keep loading through both refactor phases: rows
    /// reconstructed, runtime `entry_id`s reseeded `0..len`, playhead and
    /// flags preserved, transient `queued` cleared.
    #[test]
    fn pre_refactor_queue_blob_still_loads() {
        // song_ids ["a","b","c","d"], current_index Some(2), current_order
        // Some(0), order [2,0,3,1], queued Some(1), shuffle true,
        // repeat Playlist, consume false. NEVER regenerate.
        const LEGACY_QUEUE_ORDER_BLOB: &[u8] = &[
            4, 1, 97, 1, 98, 1, 99, 1, 100, // song_ids: ["a","b","c","d"]
            1, 2, // current_index: Some(2)
            1, 0, // current_order: Some(0)
            4, 2, 0, 3, 1, // order: [2, 0, 3, 1]
            1, 1, // queued: Some(1)
            1, // shuffle: true
            2, // repeat: Playlist
            0, // consume: false
        ];

        let temp = tempfile::TempDir::new().expect("temp dir");
        let storage = StateStorage::new(temp.path().join("queue.redb")).expect("temp storage");

        // Matching pool blob. `Song`'s encode is untouched by this refactor
        // (locked by `song_pool_bincode_golden`), so encoding the pool at
        // runtime is legacy-faithful; only the QUEUE blob layout is at risk.
        let songs: Vec<Song> = ["a", "b", "c", "d"]
            .iter()
            .map(|id| make_test_song(id))
            .collect();
        let pool_blob = bincode_next::encode_to_vec(&songs, bincode_next::config::standard())
            .expect("encode pool blob");

        storage
            .save_binary_batch(&[
                (KEY_QUEUE_ORDER, LEGACY_QUEUE_ORDER_BLOB),
                (KEY_QUEUE_SONGS, pool_blob.as_slice()),
            ])
            .expect("write legacy blobs");

        let qm = QueueManager::new(storage).expect("legacy blob must load");

        let ids = qm.song_ids_snapshot();
        assert_eq!(ids, vec!["a", "b", "c", "d"]);
        assert_eq!(qm.queue.current_index(), Some(2));
        assert_eq!(qm.queue.order, vec![2, 0, 3, 1]);
        assert_eq!(qm.queue.current_order, Some(0));
        assert!(qm.queue.shuffle);
        assert_eq!(qm.queue.repeat, RepeatMode::Playlist);
        assert!(!qm.queue.consume);
        // Gapless-prep transient — always cleared on load.
        assert_eq!(qm.queue.queued, None);
        // Runtime entry ids reseed fresh per launch, counter past them.
        assert_eq!(qm.entry_ids(), vec![0, 1, 2, 3]);
        assert_eq!(qm.next_entry_id, 4);
        assert_queue_invariants(&qm, "legacy blob load");
    }

    /// M6 contract: the physical playhead is DERIVED — after any mutation,
    /// `current_index()` equals `order[current_order]` by definition.
    /// Tautological against the derived accessor (that is the point: there
    /// is no stored field left to disagree, and a reintroduced stored
    /// writer would fail to compile); kept as the executable statement of
    /// the I3 invariant.
    #[test]
    fn current_index_is_derived_from_order_cursor() {
        let songs: Vec<Song> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|id| make_test_song(id))
            .collect();
        let (mut qm, _temp) = make_test_manager(songs, Some(1));

        let assert_derived = |qm: &QueueManager, label: &str| {
            assert_eq!(
                qm.queue.current_index(),
                qm.queue
                    .current_order
                    .and_then(|co| qm.queue.order.get(co).copied()),
                "{label}: derivation contract broken"
            );
        };

        assert_derived(&qm, "seeded");
        // Concrete-value pins (independent of the accessor body): the
        // seeded identity order puts the cursor slot == physical index.
        assert_eq!(qm.current_index(), Some(1));
        let _ = qm.toggle_shuffle();
        assert_derived(&qm, "shuffle");
        // Anchored shuffle keeps the SAME physical row playing at order[0].
        assert_eq!(qm.current_index(), Some(1));
        assert_eq!(qm.queue.current_order, Some(0));
        let _ = qm.get_next_song();
        assert_derived(&qm, "next");
        let _ = qm.move_item(0, 4);
        assert_derived(&qm, "move");
        let _ = qm.remove_song(qm.current_index().expect("cur"));
        assert_derived(&qm, "remove current");
        let _ = qm.reposition_to_index(Some(0));
        assert_derived(&qm, "reposition");
        // Concrete pin: repositioning onto row 0 derives exactly Some(0).
        assert_eq!(qm.current_index(), Some(0));
    }

    /// I11 characterization (Phase-2 gate): `current_index` is `Some` IFF
    /// `current_order` is `Some`, across every mutator AND every navigation
    /// path (next, previous incl. order-walk, peek→transition, reanchor,
    /// reposition, drain-to-empty). This coupling is the precondition for
    /// deriving `current_index` from `order[current_order]` in M6 — if it
    /// ever splits, the derived encode of wire slot #2 would be lossy.
    /// (The commit-path sentinel asserts the same iff on every write;
    /// this test additionally covers the non-commit navigation setters.)
    #[test]
    fn playhead_coupling_holds_across_all_mutators() {
        let coupled = |qm: &QueueManager, label: &str| {
            assert_eq!(
                qm.get_queue().current_index().is_some(),
                qm.get_queue().current_order.is_some(),
                "{label}: current_index/current_order Some-ness split"
            );
            assert_queue_invariants(qm, label);
        };

        let songs: Vec<Song> = ["a", "b", "c", "d", "e", "f"]
            .iter()
            .map(|id| make_test_song(id))
            .collect();
        let (mut qm, _temp) = make_test_manager(songs, Some(0));
        coupled(&qm, "seeded");

        // Mutator script (M0-style) + navigation extensions.
        let _ = qm.add_songs(vec![make_test_song("g"), make_test_song("h")]);
        coupled(&qm, "add_songs");

        let _ = qm.toggle_shuffle();
        coupled(&qm, "toggle_shuffle on");

        let next = qm.get_next_song();
        assert!(next.is_some(), "next under shuffle");
        coupled(&qm, "get_next_song");

        // peek → transition (the gapless path).
        if let Some(peeked) = qm.peek_next_song() {
            let _ = peeked.transition();
        }
        coupled(&qm, "peek+transition");

        // peek → drop (abandoned prep).
        drop(qm.peek_next_song());
        coupled(&qm, "peek abandoned");

        let _ = qm.move_item(0, 3);
        coupled(&qm, "move_item");

        let _ = qm.sort_queue(QueueSortMode::Title, true);
        coupled(&qm, "sort_queue");

        // Previous via history.
        qm.add_to_history_by_song_id("a");
        let _ = qm.get_previous_song(qm.get_queue().current_index());
        coupled(&qm, "previous (history)");

        // Previous via order-walk (no history left).
        qm.playback_history.clear();
        let _ = qm.reposition_to_index(Some(3));
        coupled(&qm, "reposition");
        let _ = qm.get_previous_song(Some(3));
        coupled(&qm, "previous (order-walk)");

        let _ = qm.reanchor_shuffle_to_index(2);
        coupled(&qm, "reanchor");

        let _ = qm.toggle_shuffle();
        coupled(&qm, "toggle_shuffle off");

        let _ = qm.reposition_to_index(None);
        coupled(&qm, "reposition to None");
        let _ = qm.reposition_to_index(Some(1));
        coupled(&qm, "reposition to Some");

        // Consume-drain to empty: both halves must land on None together.
        let _ = qm.toggle_consume();
        coupled(&qm, "toggle_consume");
        while !qm.is_queue_empty() {
            let cur = qm.get_queue().current_index().unwrap_or(0);
            let _ = qm.remove_song(cur);
            coupled(&qm, "drain remove");
        }
        assert_eq!(qm.get_queue().current_index(), None);
        assert_eq!(qm.get_queue().current_order, None);

        // Refill after empty.
        let _ = qm.set_queue(vec![make_test_song("z1"), make_test_song("z2")], Some(1));
        coupled(&qm, "set_queue after drain");
    }

    /// B1 (release-safe): EVERY queue mutator must leave `order` a full
    /// permutation of `0..rows.len()` with the playhead coupling
    /// `order[current_order] == current_index` intact. Plain asserts, so
    /// this bites in `cargo test --release` too — the commit-path
    /// `assert_order_consistent` sentinel is debug-only.
    #[test]
    fn every_mutator_keeps_rows_order_consistent() {
        type Mutator = (&'static str, fn(&mut QueueManager));
        let mutators: &[Mutator] = &[
            ("add_songs", |qm| {
                let _ = qm.add_songs(vec![make_test_song("n1"), make_test_song("n2")]);
            }),
            ("set_queue", |qm| {
                let songs = vec![make_test_song("x"), make_test_song("y")];
                let _ = qm.set_queue(songs, Some(1));
            }),
            ("remove_song", |qm| {
                let _ = qm.remove_song(2);
            }),
            ("remove_song_current", |qm| {
                let cur = qm.get_queue().current_index().expect("current");
                let _ = qm.remove_song(cur);
            }),
            ("remove_song_by_id", |qm| {
                let _ = qm.remove_song_by_id("dup");
            }),
            ("remove_songs_by_ids", |qm| {
                let ids = vec!["a".to_string(), "dup".to_string()];
                let _ = qm.remove_songs_by_ids(&ids);
            }),
            ("remove_entry_by_id", |qm| {
                let eid = qm.entry_id_at(1).expect("entry at 1");
                let _ = qm.remove_entry_by_id(eid);
            }),
            ("remove_entries_by_ids", |qm| {
                let eids: Vec<u64> = [0usize, 3]
                    .iter()
                    .filter_map(|&i| qm.entry_id_at(i))
                    .collect();
                let _ = qm.remove_entries_by_ids(&eids);
            }),
            ("move_item", |qm| {
                let _ = qm.move_item(0, 4);
            }),
            ("move_batch_by_entry_ids", |qm| {
                let eids: Vec<u64> = [4usize, 1]
                    .iter()
                    .filter_map(|&i| qm.entry_id_at(i))
                    .collect();
                let last = below_the_last(qm);
                let _ = qm.move_batch_by_entry_ids(&eids, last);
            }),
            ("sort_queue", |qm| {
                let _ = qm.sort_queue(QueueSortMode::Title, false);
            }),
            ("sort_queue_random", |qm| {
                let _ = qm.sort_queue(QueueSortMode::Random, true);
            }),
            ("shuffle_queue", |qm| {
                let _ = qm.shuffle_queue();
            }),
            ("toggle_shuffle", |qm| {
                let _ = qm.toggle_shuffle();
            }),
            ("toggle_consume", |qm| {
                let _ = qm.toggle_consume();
            }),
            ("set_repeat", |qm| {
                let _ = qm.set_repeat(RepeatMode::Playlist);
            }),
            ("reposition_to_index", |qm| {
                let _ = qm.reposition_to_index(Some(3));
            }),
            ("reposition_to_none", |qm| {
                let _ = qm.reposition_to_index(None);
            }),
            ("reanchor_shuffle_to_index", |qm| {
                let _ = qm.reanchor_shuffle_to_index(4);
            }),
            ("play_next", |qm| {
                let moved = qm.entry_id_at(0).unwrap();
                let _ = qm.play_next(&[moved]);
            }),
            ("insert_songs_at", |qm| {
                let _ = qm.insert_songs_at(2, vec![make_test_song("i2"), make_test_song("i3")]);
            }),
            ("insert_song_and_make_current", |qm| {
                let _ = qm.insert_song_and_make_current(1, make_test_song("i4"));
            }),
        ];

        for shuffle in [false, true] {
            for &(name, op) in mutators {
                // 6 rows incl. a duplicated id so duplicate-aware paths run.
                let mut songs: Vec<Song> = ["a", "b", "c", "d", "e"]
                    .iter()
                    .map(|id| make_test_song(id))
                    .collect();
                songs.push(make_test_song("dup"));
                songs.push(make_test_song("dup"));
                let (mut qm, _temp) = make_test_manager(songs, Some(2));
                if shuffle {
                    let _ = qm.toggle_shuffle();
                    assert_queue_invariants(&qm, "preset shuffle");
                }
                op(&mut qm);
                let label = format!("{name} (shuffle={shuffle})");
                assert_queue_invariants(&qm, &label);
            }
        }
    }

    /// B2: the commit-path `assert_order_consistent` sentinel is
    /// unbypassable — corrupting `order` under a live write guard must
    /// panic the commit in debug builds.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "order length drifted from rows")]
    fn commit_paths_assert_order_consistency() {
        let songs = vec![make_test_song("a"), make_test_song("b")];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));
        let mut tx = qm.write();
        tx.queue.order.corrupt_push_for_test(0); // deliberate corruption: length drift
        let _ = tx.commit_no_save();
    }

    /// M2: the Decode placeholders (`entry_id = position` at decode time)
    /// must be RESEEDED after `reconcile_loaded_queue` prunes rows — the
    /// surviving rows carry dense `0..new_len` ids and the allocator starts
    /// past them. Without the reseed, pruning a middle row leaves a gap
    /// (ids 0,2) and a colliding allocator.
    #[test]
    fn decode_placeholder_entry_ids_are_reseeded_after_reconcile() {
        // Queue blob lists [a, b, c] but the pool only holds [a, c] — row b
        // is pruned by reconcile on load.
        const QUEUE_BLOB_ABC: &[u8] = &[
            3, 1, 97, 1, 98, 1, 99, // song_ids: ["a","b","c"]
            1, 0, // current_index: Some(0)
            1, 0, // current_order: Some(0)
            3, 0, 1, 2, // order: [0, 1, 2]
            0, // queued: None
            0, // shuffle: false
            0, // repeat: None
            0, // consume: false
        ];

        let temp = tempfile::TempDir::new().expect("temp dir");
        let storage = StateStorage::new(temp.path().join("queue.redb")).expect("temp storage");

        let songs: Vec<Song> = ["a", "c"].iter().map(|id| make_test_song(id)).collect();
        let pool_blob = bincode_next::encode_to_vec(&songs, bincode_next::config::standard())
            .expect("encode pool blob");

        storage
            .save_binary_batch(&[
                (KEY_QUEUE_ORDER, QUEUE_BLOB_ABC),
                (KEY_QUEUE_SONGS, pool_blob.as_slice()),
            ])
            .expect("write blobs");

        let qm = QueueManager::new(storage).expect("load");

        assert_eq!(
            row_pairs(&qm),
            vec![("a".to_string(), 0), ("c".to_string(), 1)],
            "surviving rows must carry dense reseeded entry ids, not decode placeholders"
        );
        assert_eq!(
            qm.next_entry_id, 2,
            "allocator starts past the reseeded range"
        );
        assert_queue_invariants(&qm, "reseed after reconcile");
    }

    /// A1: the behavior oracle for the whole QueueRow refactor. Chains every
    /// row-reordering mutator and asserts the surviving `(song_id, entry_id)`
    /// pairs after EACH step against hand-computed expectations. Physical row
    /// identity is deterministic even with shuffle on — shuffle only permutes
    /// the `order` array, never the rows.
    #[test]
    fn row_identity_survives_mutation_pipeline() {
        let songs: Vec<Song> = ["a", "b", "c", "d", "e", "f"]
            .iter()
            .map(|id| make_test_song(id))
            .collect();
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        let pairs_of = |ids: &[(&str, u64)]| -> Vec<(String, u64)> {
            ids.iter().map(|&(s, e)| (s.to_string(), e)).collect()
        };

        assert_eq!(
            row_pairs(&qm),
            pairs_of(&[("a", 0), ("b", 1), ("c", 2), ("d", 3), ("e", 4), ("f", 5)])
        );

        // 1. add_songs: fresh rows get fresh monotonic entry ids (6, 7).
        let _ = qm.add_songs(vec![make_test_song("g"), make_test_song("h")]);
        assert_eq!(
            row_pairs(&qm),
            pairs_of(&[
                ("a", 0),
                ("b", 1),
                ("c", 2),
                ("d", 3),
                ("e", 4),
                ("f", 5),
                ("g", 6),
                ("h", 7),
            ]),
            "after add_songs"
        );
        assert_queue_invariants(&qm, "after add_songs");

        // 2. toggle_shuffle: permutes `order` only — physical rows untouched.
        let _ = qm.toggle_shuffle();
        assert_eq!(
            row_pairs(&qm),
            pairs_of(&[
                ("a", 0),
                ("b", 1),
                ("c", 2),
                ("d", 3),
                ("e", 4),
                ("f", 5),
                ("g", 6),
                ("h", 7),
            ]),
            "after toggle_shuffle"
        );
        assert_queue_invariants(&qm, "after toggle_shuffle");

        // 3. move_item(0, 3): row a lands at index 2 (insert_at = to - 1).
        let _ = qm.move_item(0, 3);
        assert_eq!(
            row_pairs(&qm),
            pairs_of(&[
                ("b", 1),
                ("c", 2),
                ("a", 0),
                ("d", 3),
                ("e", 4),
                ("f", 5),
                ("g", 6),
                ("h", 7),
            ]),
            "after move_item"
        );
        assert_queue_invariants(&qm, "after move_item");

        // 4. move_batch_by_entry_ids([5, 1] → above entry 6): rows f and b
        // move as a block, ascending original order, above row g.
        let _ = qm.move_batch_by_entry_ids(&[5, 1], MoveBatchTarget::AboveEntry(6));
        assert_eq!(
            row_pairs(&qm),
            pairs_of(&[
                ("c", 2),
                ("a", 0),
                ("d", 3),
                ("e", 4),
                ("b", 1),
                ("f", 5),
                ("g", 6),
                ("h", 7),
            ]),
            "after move_batch_by_entry_ids"
        );
        assert_queue_invariants(&qm, "after move_batch_by_entry_ids");

        // 5. sort_queue(Title asc): titles are "Song {id}" so rows return to
        // alphabetical id order — entry ids ride along with their rows.
        let _ = qm.sort_queue(QueueSortMode::Title, true);
        assert_eq!(
            row_pairs(&qm),
            pairs_of(&[
                ("a", 0),
                ("b", 1),
                ("c", 2),
                ("d", 3),
                ("e", 4),
                ("f", 5),
                ("g", 6),
                ("h", 7),
            ]),
            "after sort_queue"
        );
        assert_queue_invariants(&qm, "after sort_queue");

        // 6. remove_entry_by_id(2): row c disappears; every other pair intact.
        let _ = qm.remove_entry_by_id(2);
        assert_eq!(
            row_pairs(&qm),
            pairs_of(&[
                ("a", 0),
                ("b", 1),
                ("d", 3),
                ("e", 4),
                ("f", 5),
                ("g", 6),
                ("h", 7),
            ]),
            "after remove_entry_by_id"
        );
        assert_queue_invariants(&qm, "after remove_entry_by_id");

        // 7. toggle_consume + a consume-style removal of the head row —
        // mode flags never disturb row identity.
        let _ = qm.toggle_consume();
        let _ = qm.remove_entry_by_id(0);
        assert_eq!(
            row_pairs(&qm),
            pairs_of(&[("b", 1), ("d", 3), ("e", 4), ("f", 5), ("g", 6), ("h", 7),]),
            "after consume removal"
        );
        assert_queue_invariants(&qm, "after consume removal");
    }

    /// A2: `order` keys rows by PHYSICAL POSITION, never by `entry_id`
    /// value. After churn pushes entry ids past `len`, `order` must remain a
    /// permutation of `0..len` while entry ids are large.
    #[test]
    fn order_indexes_rows_by_position_not_entry_id() {
        let songs: Vec<Song> = ["a", "b", "c"]
            .iter()
            .map(|id| make_test_song(id))
            .collect();
        let (mut qm, _temp) = make_test_manager(songs, None);

        // Churn: drop the first two rows, then append three fresh ones so
        // allocated entry ids (3, 4, 5) exceed every valid row index.
        let _ = qm.remove_song(0);
        let _ = qm.remove_song(0);
        let _ = qm.add_songs(vec![
            make_test_song("d"),
            make_test_song("e"),
            make_test_song("f"),
        ]);

        assert_eq!(
            row_pairs(&qm),
            vec![
                ("c".to_string(), 2),
                ("d".to_string(), 3),
                ("e".to_string(), 4),
                ("f".to_string(), 5),
            ]
        );
        let len = qm.queue.rows.len();
        let max_entry = qm.entry_ids().into_iter().max().expect("entries");
        assert!(
            max_entry >= len as u64,
            "churn must push entry ids past the index range for this test to bite"
        );

        // `order` stays a permutation of 0..len (positions), untouched by
        // the large entry-id VALUES living on the same rows.
        assert_queue_invariants(&qm, "after churn");
        let mut sorted = qm.queue.order.to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..len).collect::<Vec<_>>());

        // Position→entry and entry→position lookups agree on every row.
        for (pos, &(_, eid)) in row_pairs(&qm).iter().enumerate() {
            assert_eq!(qm.entry_id_at(pos), Some(eid));
            assert_eq!(qm.index_of_entry(eid), Some(pos));
        }
    }

    /// Firmium-trap guard (one-shot Shuffle Play): permuting the list with
    /// [`OneShotShuffle`] and handing it to `set_queue` must NEVER flip the
    /// persistent shuffle MODE flag (`queue.shuffle`) — in either preset state —
    /// and must preserve the exact song multiset. The one-shot directive operates
    /// only on a detached `Vec<Song>`; it has no access to the mode flag.
    #[test]
    fn one_shot_shuffle_into_set_queue_never_flips_mode_flag() {
        use std::collections::BTreeSet;

        use rand::{SeedableRng, rngs::StdRng};

        use crate::types::one_shot_shuffle::OneShotShuffle;

        let expected: BTreeSet<String> = ["a", "b", "c", "d", "e", "f", "g", "h"]
            .iter()
            .map(|s| s.to_string())
            .collect();

        for preset in [false, true] {
            let mut songs: Vec<Song> = expected.iter().map(|id| make_test_song(id)).collect();
            OneShotShuffle::Full.apply_with(&mut songs, &mut StdRng::seed_from_u64(11));

            let (mut qm, _t) = make_test_manager(Vec::new(), None);
            qm.queue.shuffle = preset;
            let _ = qm.set_queue(songs, Some(0));

            assert_eq!(
                qm.queue.shuffle, preset,
                "a one-shot shuffle must not write the persistent shuffle mode flag (preset={preset})"
            );
            let got: BTreeSet<String> = qm.song_ids_snapshot().iter().cloned().collect();
            assert_eq!(
                got, expected,
                "the shuffled queue preserves the song multiset"
            );
        }
    }

    // ── reanchor_shuffle_to_index (play-from-here under shuffle) ──

    /// Baseline / regression: a plain reposition onto the LAST slot of a
    /// shuffle order dead-ends — peek returns None. This is the exact bug the
    /// re-anchor fixes (Razrushitelniy Krug at order[15], repeat/consume off).
    #[test]
    fn reposition_onto_last_shuffle_slot_dead_ends() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
            make_test_song("d"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));
        qm.queue.shuffle = true;
        // song_ids[0] ("a") sits at the LAST order slot.
        qm.queue.order = vec![1, 2, 3, 0].into();

        let _ = qm.reposition_to_index(Some(0));
        assert_eq!(qm.queue.current_order, Some(3));
        assert!(
            qm.peek_next_song().is_none(),
            "last shuffle slot with repeat/consume off has no next track"
        );
    }

    /// Re-anchoring on play-from-here makes the clicked track the head of a
    /// fresh shuffle: it lands at order[0], current_order is 0, every track is
    /// still present, and there IS a next track (the dead-end is gone).
    #[test]
    fn reanchor_shuffle_makes_clicked_track_head_and_has_next() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
            make_test_song("d"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));
        qm.queue.shuffle = true;
        // Clicked song_ids[0] ("a") starts at the LAST order slot — the exact
        // dead-end position.
        qm.queue.order = vec![1, 2, 3, 0].into();

        let _ = qm.reanchor_shuffle_to_index(0);

        assert_eq!(qm.queue.current_index(), Some(0));
        assert_eq!(qm.queue.current_order, Some(0));
        assert_eq!(qm.queue.order[0], 0, "clicked track anchored at head");

        // Order is still a full permutation of every song index — no track
        // dropped, none duplicated.
        let mut sorted = qm.queue.order.to_vec();
        sorted.sort_unstable();
        assert_eq!(sorted, vec![0, 1, 2, 3]);

        // No dead-end: a next track now exists.
        assert!(
            qm.peek_next_song().is_some(),
            "re-anchored shuffle must have a next track"
        );
    }

    /// With shuffle OFF, re-anchor is a plain reposition: the identity order
    /// is untouched and no reshuffle happens.
    #[test]
    fn reanchor_with_shuffle_off_is_plain_reposition() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
            make_test_song("d"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));
        // shuffle stays off; order is identity [0, 1, 2, 3].

        let _ = qm.reanchor_shuffle_to_index(2);

        assert_eq!(qm.queue.current_index(), Some(2));
        assert_eq!(qm.queue.current_order, Some(2));
        assert_eq!(
            qm.queue.order,
            vec![0, 1, 2, 3],
            "identity order must be untouched when shuffle is off"
        );
    }

    #[test]
    fn move_item_forward() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, None);

        let _ = qm.move_item(0, 2);
        let ids = qm.song_ids_snapshot();
        assert_eq!(ids, vec!["b", "a", "c"]);
    }

    #[test]
    fn move_item_backward() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, None);

        let _ = qm.move_item(2, 0);
        let ids = qm.song_ids_snapshot();
        assert_eq!(ids, vec!["c", "a", "b"]);
    }

    #[test]
    fn move_item_same_position_is_noop() {
        let songs = vec![make_test_song("a"), make_test_song("b")];
        let (mut qm, _temp) = make_test_manager(songs, None);

        let _ = qm.move_item(1, 1);
        let ids = qm.song_ids_snapshot();
        assert_eq!(ids, vec!["a", "b"]);
    }

    #[test]
    fn move_item_out_of_bounds_is_noop() {
        let songs = vec![make_test_song("a"), make_test_song("b")];
        let (mut qm, _temp) = make_test_manager(songs, None);

        let _ = qm.move_item(5, 0);
        let ids = qm.song_ids_snapshot();
        assert_eq!(ids, vec!["a", "b"]);
    }

    #[test]
    fn move_item_updates_current_index_when_playing_song_moved_forward() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        let _ = qm.move_item(0, 2);
        assert_eq!(qm.queue.current_index(), Some(1));
        assert_eq!(qm.rows()[1].song_id, "a");
    }

    #[test]
    fn move_item_updates_current_index_when_playing_song_moved_backward() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(2));

        let _ = qm.move_item(2, 0);
        assert_eq!(qm.queue.current_index(), Some(0));
        assert_eq!(qm.rows()[0].song_id, "c");
    }

    #[test]
    fn move_item_shifts_current_index_when_item_moved_past_playing() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(1));

        let _ = qm.move_item(0, 2);
        assert_eq!(qm.queue.current_index(), Some(0));
        assert_eq!(qm.rows()[0].song_id, "b");
    }

    #[test]
    fn move_item_shifts_current_index_when_item_moved_before_playing() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(1));

        let _ = qm.move_item(2, 0);
        assert_eq!(qm.queue.current_index(), Some(2));
        assert_eq!(qm.rows()[2].song_id, "b");
    }

    #[test]
    fn move_item_to_end_of_two_item_queue() {
        let songs = vec![make_test_song("a"), make_test_song("b")];
        let (mut qm, _temp) = make_test_manager(songs, None);

        // from=0, to=2 (== len) means "place after the last item"
        let _ = qm.move_item(0, 2);
        let ids = qm.song_ids_snapshot();
        assert_eq!(ids, vec!["b", "a"]);
    }

    // ── move_batch_by_entry_ids tests ──

    fn songs_n(n: usize) -> Vec<Song> {
        (0..n).map(|i| make_test_song(&format!("s{i}"))).collect()
    }

    #[test]
    fn move_batch_by_entry_ids_above_target_collects_block() {
        let (mut qm, _t) = make_test_manager(songs_n(5), None);
        let eids = qm.entry_ids();

        // Move s0, s2, s4 to above s1 → block lands at position 0
        // (s1's index 1 minus 1 row removed before it = 0).
        let _: NextTrackResetEffect = qm.move_batch_by_entry_ids(
            &[eids[0], eids[2], eids[4]],
            MoveBatchTarget::AboveEntry(eids[1]),
        );

        let ids = qm.song_ids_snapshot();
        assert_eq!(ids, vec!["s0", "s2", "s4", "s1", "s3"]);
        assert_eq!(
            qm.entry_ids(),
            &[eids[0], eids[2], eids[4], eids[1], eids[3]],
            "entry_ids must ride with their songs through a batch move",
        );
    }

    #[test]
    fn move_batch_by_entry_ids_to_end_appends_block() {
        let (mut qm, _t) = make_test_manager(songs_n(4), None);
        let eids = qm.entry_ids();

        let _ = qm.move_batch_by_entry_ids(&[eids[0], eids[2]], below_the_last(&qm));

        let ids = qm.song_ids_snapshot();
        assert_eq!(ids, vec!["s1", "s3", "s0", "s2"]);
        assert_eq!(qm.entry_ids(), &[eids[1], eids[3], eids[0], eids[2]]);
    }

    #[test]
    fn move_batch_by_entry_ids_unknown_ids_silently_skipped() {
        let (mut qm, _t) = make_test_manager(songs_n(3), None);
        let eids = qm.entry_ids();

        // 9999 is a fresh u64 that hasn't been handed out.
        let _ = qm.move_batch_by_entry_ids(&[eids[0], 9999, eids[2]], below_the_last(&qm));

        let ids = qm.song_ids_snapshot();
        assert_eq!(ids, vec!["s1", "s0", "s2"]);
    }

    /// The row named as the target can be gone by the time the move arrives
    /// (Consume took it, a removal went first): the end is not where the rows
    /// were sent.
    #[test]
    fn move_batch_by_entry_ids_stays_put_when_the_target_is_gone() {
        let (mut qm, _temp) = make_test_manager(songs_n(5), Some(0));
        let before = row_pairs(&qm);
        let moved = [qm.entry_id_at(1).unwrap(), qm.entry_id_at(2).unwrap()];
        let _ = qm.move_batch_by_entry_ids(&moved, MoveBatchTarget::AboveEntry(u64::MAX));
        assert_eq!(row_pairs(&qm), before);
    }

    #[test]
    fn move_batch_by_entry_ids_empty_is_noop() {
        let (mut qm, _t) = make_test_manager(songs_n(3), None);
        let before_ids = qm.song_ids_snapshot();
        let before_eids = qm.entry_ids();

        let _ = qm.move_batch_by_entry_ids(&[], below_the_last(&qm));

        assert_eq!(qm.song_ids_snapshot(), before_ids);
        assert_eq!(qm.entry_ids(), before_eids.as_slice());
    }

    #[test]
    fn move_batch_by_entry_ids_dedups_repeated_input() {
        let (mut qm, _t) = make_test_manager(songs_n(3), None);
        let eids = qm.entry_ids();

        // Same entry_id passed twice → resolves to one move.
        let _ = qm.move_batch_by_entry_ids(&[eids[0], eids[0]], below_the_last(&qm));

        let ids = qm.song_ids_snapshot();
        assert_eq!(ids, vec!["s1", "s2", "s0"]);
    }

    #[test]
    fn move_batch_by_entry_ids_preserves_current_song_through_shift() {
        // s1 playing; move s0 to end → s1 shifts to index 0 but stays current.
        let (mut qm, _t) = make_test_manager(songs_n(4), Some(1));
        let eids = qm.entry_ids();

        let _ = qm.move_batch_by_entry_ids(&[eids[0]], below_the_last(&qm));

        assert_eq!(qm.song_ids_snapshot(), vec!["s1", "s2", "s3", "s0"]);
        assert_eq!(qm.queue.current_index(), Some(0));
        assert_eq!(qm.entry_id_at(0), Some(eids[1]));
    }

    #[test]
    fn move_batch_by_entry_ids_preserves_current_when_current_is_moved() {
        // s2 playing; move s1, s2 to end → s2 still current at new position.
        let (mut qm, _t) = make_test_manager(songs_n(4), Some(2));
        let eids = qm.entry_ids();

        let _ = qm.move_batch_by_entry_ids(&[eids[1], eids[2]], below_the_last(&qm));

        assert_eq!(qm.song_ids_snapshot(), vec!["s0", "s3", "s1", "s2"]);
        assert_eq!(qm.queue.current_index(), Some(3));
        assert_eq!(qm.entry_id_at(3), Some(eids[2]));
    }

    #[test]
    fn move_batch_by_entry_ids_disambiguates_duplicates() {
        // Two rows share song_id "a" but have distinct entry_ids.
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("a"),
        ];
        let (mut qm, _t) = make_test_manager(songs, None);
        let eids = qm.entry_ids();

        // Move only the FIRST "a" to end; the second "a" stays put.
        let _ = qm.move_batch_by_entry_ids(&[eids[0]], below_the_last(&qm));

        assert_eq!(qm.song_ids_snapshot(), vec!["b", "a", "a"]);
        assert_eq!(
            qm.entry_ids(),
            &[eids[1], eids[2], eids[0]],
            "the SPECIFIC duplicate moved, identified by entry_id",
        );
    }

    #[test]
    fn move_batch_by_entry_ids_drift_immune_against_external_insert() {
        // Models the drift window: UI captured eids before some other
        // mutation shifted positions. The batch move resolves entry_ids
        // freshly under its own lock and lands rows correctly.
        let (mut qm, _t) = make_test_manager(songs_n(5), None);
        let eids = qm.entry_ids();
        let target_eid = eids[2];

        // External insert shifts s2 from index 2 to index 3.
        let _ = qm.insert_songs_at(0, vec![make_test_song("X")]);
        assert_eq!(qm.rows()[3].song_id, "s2");

        // The pre-shift entry_id still resolves to s2.
        let _ = qm.move_batch_by_entry_ids(&[target_eid], below_the_last(&qm));

        assert_eq!(qm.song_ids_snapshot().last(), Some(&"s2".to_string()));
    }

    #[test]
    fn move_batch_by_entry_ids_target_in_move_set_lands_contiguous() {
        // Move s1, s2, s3 above s2. s2 is in the move set; the block
        // lands where s2 originally sat (index 2), minus the removed
        // count before it (1 → s1), so insert_at = 1. Result is the
        // original order (effectively a no-op for a contiguous run).
        let (mut qm, _t) = make_test_manager(songs_n(5), None);
        let eids = qm.entry_ids();

        let _ = qm.move_batch_by_entry_ids(
            &[eids[1], eids[2], eids[3]],
            MoveBatchTarget::AboveEntry(eids[2]),
        );

        let ids = qm.song_ids_snapshot();
        assert_eq!(ids, vec!["s0", "s1", "s2", "s3", "s4"]);
    }

    // ── N7: shuffle-aware move preserves upcoming play order ──

    #[test]
    fn move_item_under_shuffle_preserves_upcoming_order() {
        let songs: Vec<Song> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|s| make_test_song(s))
            .collect();
        let (mut qm, _t) = make_test_manager(songs, Some(0));
        let _ = qm.toggle_shuffle();

        // The play-order sequence of stable row identities before the move.
        let before_play_eids = qm.capture_play_order_entry_ids();
        let before_order = qm.queue.order.clone();

        // Move a non-current physical row.
        let _ = qm.move_item(3, 1);

        // The play-order is the SAME multiset of row indices (a permutation).
        let mut sorted_before = before_order.to_vec();
        let mut sorted_after = qm.queue.order.to_vec();
        sorted_before.sort();
        sorted_after.sort();
        assert_eq!(sorted_before, sorted_after, "order must stay a permutation");

        // The entire play-order sequence of rows is preserved (tail NOT
        // re-randomized) — each row, moved or not, keeps its play position.
        let after_play_eids = qm.capture_play_order_entry_ids();
        assert_eq!(
            after_play_eids, before_play_eids,
            "a move under shuffle must not re-randomize the upcoming order",
        );

        // next-up is deterministic across a repeated identical move sequence.
        let next1 = qm
            .queue
            .order
            .get(qm.queue.current_order.unwrap() + 1)
            .copied();
        let songs2: Vec<Song> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|s| make_test_song(s))
            .collect();
        let (mut qm2, _t2) = make_test_manager(songs2, Some(0));
        qm2.queue.shuffle = true;
        // Force qm2 to the same initial shuffled order as qm BEFORE its move,
        // then apply the identical move.
        qm2.queue.order = before_order;
        qm2.set_cursor_to_row(Some(0));
        let _ = qm2.move_item(3, 1);
        let next2 = qm2
            .queue
            .order
            .get(qm2.queue.current_order.unwrap() + 1)
            .copied();
        assert_eq!(
            next1, next2,
            "identical move on identical order is deterministic"
        );
    }

    #[test]
    fn move_batch_under_shuffle_preserves_upcoming_order() {
        let songs: Vec<Song> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|s| make_test_song(s))
            .collect();
        let (mut qm, _t) = make_test_manager(songs, Some(0));
        let _ = qm.toggle_shuffle();
        let eids = qm.entry_ids();

        let before_play_eids = qm.capture_play_order_entry_ids();
        let before_order = qm.queue.order.clone();

        // Move two non-current rows to the end.
        let _ = qm.move_batch_by_entry_ids(&[eids[3], eids[4]], below_the_last(&qm));

        // Still a valid permutation.
        let mut sorted_before = before_order.to_vec();
        let mut sorted_after = qm.queue.order.to_vec();
        sorted_before.sort();
        sorted_after.sort();
        assert_eq!(sorted_before, sorted_after);

        // Play-order of rows fully preserved (no tail re-randomization).
        assert_eq!(qm.capture_play_order_entry_ids(), before_play_eids);
    }

    /// The current song must stay anchored at play-order position 0 through a
    /// shuffle-aware move (shuffle invariant: current at order[0]).
    #[test]
    fn move_item_under_shuffle_keeps_current_anchored() {
        let songs: Vec<Song> = (0..6).map(|i| make_test_song(&i.to_string())).collect();
        let (mut qm, _t) = make_test_manager(songs, Some(2));
        let _ = qm.toggle_shuffle();
        // After toggle_shuffle, current is anchored at order[0].
        assert_eq!(qm.queue.current_order, Some(0));

        let _ = qm.move_item(4, 1);

        assert_eq!(
            qm.queue.current_order,
            Some(0),
            "current must remain anchored at the head of the play order",
        );
        // current_index still resolves the same song.
        let ci = qm.queue.current_index().unwrap();
        assert_eq!(qm.queue.order[qm.queue.current_order.unwrap()], ci);
    }

    // remove_song current_index tracking tests

    #[test]
    fn remove_song_before_current_decrements_index() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(2)); // playing "c"

        let _ = qm.remove_song(0); // remove "a"
        assert_eq!(qm.queue.current_index(), Some(1)); // "c" shifted from 2→1
        assert_eq!(qm.rows()[1].song_id, "c");
    }

    #[test]
    fn remove_song_after_current_no_change() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0)); // playing "a"

        let _ = qm.remove_song(2); // remove "c"
        assert_eq!(qm.queue.current_index(), Some(0)); // unchanged
        assert_eq!(qm.rows()[0].song_id, "a");
    }

    #[test]
    fn remove_song_at_current_clamps_index() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(2)); // playing "c" (last)

        let _ = qm.remove_song(2); // remove "c"
        assert_eq!(qm.queue.current_index(), Some(1)); // clamped to last valid
    }

    #[test]
    fn remove_song_until_empty_clears_index() {
        let songs = vec![make_test_song("a")];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        let _ = qm.remove_song(0);
        assert_eq!(qm.queue.current_index(), None);
        assert!(qm.song_ids_snapshot().is_empty());
    }

    #[test]
    fn remove_multiple_songs_before_current_tracks_correctly() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
            make_test_song("d"),
            make_test_song("e"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(4)); // playing "e" at index 4

        let _ = qm.remove_song(0); // remove "a" → current becomes 3
        let _ = qm.remove_song(0); // remove "b" → current becomes 2
        let _ = qm.remove_song(0); // remove "c" → current becomes 1

        assert_eq!(qm.queue.current_index(), Some(1));
        assert_eq!(qm.rows()[1].song_id, "e");
    }

    // SongPool integration tests

    #[test]
    fn pool_get_returns_song_data() {
        let songs = vec![make_test_song("a"), make_test_song("b")];
        let (qm, _temp) = make_test_manager(songs, None);

        assert_eq!(qm.get_song("a").unwrap().title, "Song a");
        assert_eq!(qm.get_song("b").unwrap().title, "Song b");
        assert!(qm.get_song("nonexistent").is_none());
    }

    // ── reconcile_loaded_queue (I30) ──

    fn pool_with(ids: &[&str]) -> SongPool {
        let mut pool = SongPool::default();
        pool.insert_many(ids.iter().map(|id| make_test_song(id)).collect());
        pool
    }

    fn queue_with(song_ids: &[&str], current_index: Option<usize>) -> Queue {
        let mut q = Queue::default();
        q.rows = song_ids
            .iter()
            .enumerate()
            .map(|(i, s)| QueueRow {
                song_id: s.to_string(),
                entry_id: i as u64,
            })
            .collect();
        q.order = PlayOrder::identity(song_ids.len());
        // Identity order: the cursor slot equals the physical index, and
        // current_index() derives from it.
        q.current_order = current_index;
        q
    }

    #[test]
    fn reconcile_prunes_missing_id_and_remaps_index() {
        // song_ids [A,B,C,D], current=Some(2) (=C), pool drops B.
        let mut q = queue_with(&["A", "B", "C", "D"], Some(2));
        let pool = pool_with(&["A", "C", "D"]);

        let dirty = reconcile_loaded_queue(&mut q, &pool);
        assert!(dirty);
        assert_eq!(song_ids_of(&q), vec!["A", "C", "D"]);
        // C followed by remap: was index 2, now index 1 (NOT clamped/None).
        assert_eq!(q.current_index(), Some(1));
        // order is a valid permutation of 0..3 with no entry >= 3.
        assert!(order_is_identity_permutation(&q.order, 3));
        assert!(q.order.iter().all(|&i| i < 3));
    }

    #[test]
    fn reconcile_pruned_current_clamps_to_adjacent_survivor() {
        // song_ids [A,B,C,D,E], identity order, current=Some(2) (=C).
        // Pool drops C (the currently-playing row). The surviving playhead
        // must stay in place at the adjacent survivor (D), NOT jump to the
        // queue tail (E), so the unplayed middle isn't silently skipped.
        let mut q = queue_with(&["A", "B", "C", "D", "E"], Some(2));
        let pool = pool_with(&["A", "B", "D", "E"]);

        let dirty = reconcile_loaded_queue(&mut q, &pool);
        assert!(dirty);
        assert_eq!(song_ids_of(&q), vec!["A", "B", "D", "E"]);
        // Adjacent survivor, NOT Some(3) (the tail).
        assert_eq!(q.current_index(), Some(2));
        // Resolves to D, not E.
        assert_eq!(q.rows[q.current_index().unwrap()].song_id, "D");
        // Invariant + sync: order[current_order] == current_index.
        assert_eq!(q.current_order, Some(2));
        assert_eq!(
            q.order[q.current_order.unwrap()],
            q.current_index().unwrap()
        );
        // Forward reachability of the tail: order=[0,1,2,3] so the next
        // forward step (order[current_order+1]) maps to song_ids[3] == "E".
        assert_eq!(q.order, vec![0, 1, 2, 3]);
        assert_eq!(q.rows[q.order[q.current_order.unwrap() + 1]].song_id, "E");
    }

    #[test]
    fn reconcile_clamps_out_of_range_index() {
        let mut q = queue_with(&["A", "B"], Some(7));
        let pool = pool_with(&["A", "B"]);

        let dirty = reconcile_loaded_queue(&mut q, &pool);
        // Cursor 7 is out of range for the 2-row order: the repair drops the
        // playhead entirely (cursor-anchored model — there is no stored
        // physical index to salvage) and flags the queue dirty. A regression
        // that leaves the stale out-of-range cursor in place must fail HERE,
        // not later at a write-guard commit assert.
        assert!(dirty);
        assert_eq!(q.current_order, None, "out-of-range cursor must be dropped");
        assert_eq!(q.current_index(), None);
    }

    #[test]
    fn reconcile_empty_pool_normalizes() {
        let mut q = queue_with(&["A", "B", "C"], Some(1));
        let pool = SongPool::default();

        let dirty = reconcile_loaded_queue(&mut q, &pool);
        assert!(dirty);
        assert!(q.rows.is_empty());
        assert_eq!(q.current_index(), None);
        assert!(q.order.is_empty());
        assert_eq!(q.current_order, None);
    }

    #[test]
    fn reconcile_clears_transient_queued() {
        let mut q = queue_with(&["A", "B", "C"], Some(0));
        q.queued = Some(1);
        let pool = pool_with(&["A", "B", "C"]);

        let dirty = reconcile_loaded_queue(&mut q, &pool);
        assert_eq!(q.queued, None);
        assert!(dirty, "clearing a set queued marks the queue dirty");
    }

    #[test]
    fn reconcile_clean_queue_is_not_dirty() {
        // Consistent order + pool with nothing to clear → no spurious save.
        let mut q = queue_with(&["A", "B", "C"], Some(1));
        let pool = pool_with(&["A", "B", "C"]);

        let dirty = reconcile_loaded_queue(&mut q, &pool);
        assert!(!dirty);
        assert_eq!(song_ids_of(&q), vec!["A", "B", "C"]);
        assert_eq!(q.current_index(), Some(1));
    }

    #[test]
    fn new_recovers_from_corrupt_order_blob() {
        let temp = tempfile::TempDir::new().expect("temp dir");
        let db_path = temp.path().join("queue.redb");
        let storage = StateStorage::new(db_path).expect("temp storage");

        // Write a payload under the ORDER key whose bincode layout cannot
        // decode as a Queue (a tuple of unrelated shape).
        storage
            .save_binary(KEY_QUEUE_ORDER, &("garbage", 123u64, vec![1u8, 2, 3]))
            .expect("write garbage");

        // new() must recover (Ok) rather than propagate Err.
        let qm = QueueManager::new(storage).expect("new must degrade to empty, not abort");
        assert!(qm.is_queue_empty());
        assert_eq!(qm.get_queue().current_index(), None);
    }

    #[test]
    fn new_restores_valid_order_blob() {
        let temp = tempfile::TempDir::new().expect("temp dir");
        let db_path = temp.path().join("queue.redb");
        let storage = StateStorage::new(db_path).expect("temp storage");

        // Round-trip a real, populated queue.
        {
            let mut qm = QueueManager::new(storage.clone()).expect("queue manager");
            qm.pool
                .insert_many(vec![make_test_song("a"), make_test_song("b")]);
            qm.replace_song_ids_for_test(vec!["a".to_string(), "b".to_string()], Some(0));
            qm.save_all().unwrap();
        }

        let qm2 = QueueManager::new(storage).expect("reload");
        assert_eq!(qm2.song_ids_snapshot(), vec!["a", "b"]);
        assert_eq!(qm2.get_queue().current_index(), Some(0));
    }

    #[test]
    fn save_all_persists_an_order_whose_songs_all_resolve() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (qm, _temp) = make_test_manager(songs, Some(0));

        qm.save_all().unwrap();

        // Reconstruct a fresh QueueManager on the SAME StateStorage (clone
        // shares the underlying redb Arc) and confirm a consistent snapshot.
        let storage = qm.storage.clone();
        let qm2 = QueueManager::new(storage).unwrap();
        assert!(
            qm2.get_current_song().is_some(),
            "current song must resolve from the persisted pool",
        );
        let rows = &qm2.get_queue().rows;
        assert_eq!(rows.len(), 3);
        assert!(
            rows.iter().all(|r| qm2.get_song(&r.song_id).is_some()),
            "every persisted row must resolve from the persisted pool",
        );
    }

    /// The order and the songs are one write, whoever saves them: with a
    /// second one failing (a crash between the two) an order would name songs
    /// the store does not hold, and the next load drops those rows.
    #[test]
    fn order_and_songs_are_saved_in_one_write() {
        type Save = fn(&mut QueueManager) -> Result<()>;
        let saves: [(&str, Save); 2] = [
            ("the load's repair", |qm| qm.save_all()),
            ("the writer", |qm| {
                qm.mark_unsaved(Unsaved::All);
                qm.save_unsaved_now()
            }),
        ];
        for (who, save) in saves {
            let (mut qm, _temp) = make_test_manager(songs_n(3), Some(0));
            qm.storage.fail_these_writes_for_test(1..usize::MAX);
            save(&mut qm).unwrap_or_else(|e| panic!("{who} needed a second write: {e:#}"));
            let loaded = QueueManager::new(qm.storage.clone()).expect("reload");
            assert_eq!(loaded.song_ids_snapshot(), qm.song_ids_snapshot(), "{who}");
        }
    }

    /// A failed save never fails or undoes the mutation: the rows change in
    /// memory and the failure is only logged at the commit. The reset the
    /// engine is owed is the mutator's return type, so no `Err` can lose it.
    #[test]
    fn a_failed_save_keeps_the_change_in_memory() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));
        qm.storage.fail_writes_for_test(true);

        let _ = qm.remove_song(2);
        assert_eq!(qm.song_ids_snapshot(), vec!["a", "b"]);

        // An order-only commit and a mode toggle land the same way.
        let _ = qm.move_item(0, 2);
        assert_eq!(qm.song_ids_snapshot(), vec!["b", "a"]);
        let _ = qm.toggle_consume();
        assert!(qm.get_queue().consume);
    }

    #[test]
    fn an_order_save_does_not_include_song_data() {
        let songs = vec![make_test_song("x"), make_test_song("y")];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        // Save order only
        qm.mark_unsaved(Unsaved::Order);
        qm.save_unsaved_now().unwrap();

        // Load via bincode
        let raw_order: Option<Queue> = qm.storage.load_binary(KEY_QUEUE_ORDER).unwrap();
        let queue = raw_order.unwrap();
        assert_eq!(song_ids_of(&queue), vec!["x", "y"]);
        assert_eq!(queue.current_index(), Some(0));
        assert_eq!(qm.storage.writes_to_for_test(KEY_QUEUE_SONGS).writes, 0);
    }

    // ── Order Array Tests ──

    #[test]
    fn order_array_identity_when_shuffle_off() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (qm, _temp) = make_test_manager(songs, Some(0));

        assert_eq!(qm.queue.order, vec![0, 1, 2]);
        assert_eq!(qm.queue.current_order, Some(0));
    }

    #[test]
    fn order_array_shuffled_preserves_current() {
        let songs: Vec<Song> = (0..10).map(|i| make_test_song(&i.to_string())).collect();
        let (mut qm, _temp) = make_test_manager(songs, Some(3));

        // Toggle shuffle on
        let _ = qm.toggle_shuffle();

        // current_order should point to the same song
        let cur_order = qm.queue.current_order.unwrap();
        let cur_song_idx = qm.queue.order[cur_order];
        assert_eq!(cur_song_idx, 3); // still points to song at index 3
    }

    #[test]
    fn peek_next_returns_order_sequence() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
            make_test_song("d"),
            make_test_song("e"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        // Peek should return song at index 1 (next in order)
        let peeked = qm.peek_next_song().unwrap();
        assert_eq!(peeked.index(), 1);
        assert_eq!(peeked.song().id, "b");
    }

    #[test]
    fn peek_next_shuffle_returns_order_array_entry() {
        let songs: Vec<Song> = (0..10).map(|i| make_test_song(&i.to_string())).collect();
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        let _ = qm.toggle_shuffle();

        // Capture expected index BEFORE peek to avoid the guard's borrow on qm.
        let expected_idx = qm.queue.order[1];
        let peeked = qm.peek_next_song().unwrap();
        // Should return order[1] (whatever that maps to after shuffle)
        assert_eq!(peeked.index(), expected_idx);
    }

    #[test]
    fn transition_to_queued_advances_current() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        // Peek + transition via the guard
        let peeked = qm.peek_next_song().unwrap();
        let result = peeked.transition();
        assert_eq!(result.new_index, 1);
        assert_eq!(result.old_index, Some(0));
        assert_eq!(qm.queue.current_index(), Some(1));
        assert_eq!(qm.queue.current_order, Some(1));
    }

    /// Under Shuffle a row and its place in the play order are two numbers:
    /// the row left and the row reached are what a transition names, since
    /// Consume removes the one and the UI shows the other.
    #[test]
    fn a_transition_under_shuffle_names_rows_not_places_in_the_order() {
        let (mut qm, _temp) = make_test_manager(songs_n(3), Some(2));
        let _ = qm.toggle_shuffle();
        assert_eq!(qm.queue.current_order, Some(0), "row 2 is played first");

        let next_row = qm.queue.order[1];
        let result = qm.peek_next_song().unwrap().transition();
        assert_eq!(result.old_index, Some(2));
        assert_eq!(result.new_index, next_row);
        assert_eq!(result.song.id, format!("s{next_row}"));
    }

    #[test]
    fn transition_consumes_queued() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        let peeked = qm.peek_next_song().unwrap();
        // peeked's existence implies queued is set (guard invariant).
        peeked.transition();
        assert!(qm.queue.queued.is_none());
    }

    #[test]
    fn queue_mutation_clears_queued() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        // Set queued directly (the guard's drop semantics would otherwise
        // clear it before we can observe the mutation's effect).
        qm.queue.queued = Some(1);
        assert!(qm.queue.queued.is_some());

        // Add a song — should clear queued
        let _ = qm.add_songs(vec![make_test_song("d")]);
        assert!(qm.queue.queued.is_none());
    }

    #[test]
    fn set_repeat_clears_queued() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        // Set queued directly (the guard's drop semantics would otherwise
        // clear it before we can observe the mutation's effect).
        qm.queue.queued = Some(1);
        assert!(qm.queue.queued.is_some());

        let _ = qm.set_repeat(RepeatMode::Track);
        assert!(
            qm.queue.queued.is_none(),
            "set_repeat must clear queued (IG-5)"
        );
    }

    #[test]
    fn toggle_consume_clears_queued() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        // Set queued directly (the guard's drop semantics would otherwise
        // clear it before we can observe the mutation's effect).
        qm.queue.queued = Some(1);
        assert!(qm.queue.queued.is_some());

        let _ = qm.toggle_consume();
        assert!(
            qm.queue.queued.is_none(),
            "toggle_consume must clear queued (IG-5)"
        );
    }

    #[test]
    fn remove_song_adjusts_order_indices() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
            make_test_song("d"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        // Order is [0, 1, 2, 3]. Remove song at index 1 ("b")
        let _ = qm.remove_song(1);

        // Order should now be [0, 1, 2] (indices adjusted)
        assert_eq!(qm.queue.order, vec![0, 1, 2]);
        assert_eq!(qm.song_ids_snapshot(), vec!["a", "c", "d"]);
    }

    // ── QUEUE-1: removing the playing row under shuffle must keep the
    //    invariant order[current_order] == current_index AND reach every
    //    still-upcoming survivor exactly once before stopping (no replay,
    //    no strand). These tests drain via get_next_song() and assert the
    //    EXACT play sequence so a bare first-match row re-sync (the
    //    historically rejected fix, which strands / over-plays) cannot pass.

    /// Drain the queue from the current song: push the current song id, then
    /// repeatedly call get_next_song() collecting each id until None (capped to
    /// avoid spinning under repeat modes). Returns the full play sequence.
    fn drain_play_sequence(qm: &mut QueueManager, cap: usize) -> Vec<String> {
        let mut seq = Vec::new();
        if let Some(idx) = qm.queue.current_index()
            && let Some(id) = qm.song_id_at(idx)
        {
            seq.push(id.to_owned());
        }
        for _ in 0..cap {
            match qm.get_next_song() {
                Some(next) => seq.push(next.song.id),
                None => break,
            }
        }
        seq
    }

    fn assert_no_repeats(seq: &[String]) {
        let mut sorted = seq.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            seq.len(),
            "play sequence replays/over-plays a song: {seq:?}"
        );
    }

    /// STRANDING DISCRIMINATOR. order=[0,2,1], playing s0 (current_order=0).
    /// Upcoming survivors after removing s0 are s2 (order pos 1) then s1
    /// (order pos 2). The correct derive fix drains to exactly [s2, s1]. The
    /// historically rejected bare first-match row re-sync STRANDS s2 and
    /// drains to only [s1]. This is the test that enforces the spec's
    /// acceptance bar "do NOT ship the bare one-liner alone". (Post-M6 the
    /// derive IS the only possible behavior — this pins it forever.)
    #[test]
    fn remove_current_under_shuffle_strands_with_bare_oneliner() {
        let songs = vec![
            make_test_song("s0"),
            make_test_song("s1"),
            make_test_song("s2"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));
        qm.queue.shuffle = true;
        qm.queue.consume = false;
        qm.queue.repeat = RepeatMode::None;
        qm.queue.order = vec![0, 2, 1].into();
        qm.queue.current_order = Some(0); // order[0] == 0 == s0 playing

        let _ = qm.remove_song(0); // remove playing s0
        // song_ids after removal: [s1, s2]
        assert_eq!(qm.song_ids_snapshot(), vec!["s1", "s2"]);

        // (a) invariant restored
        let co = qm.queue.current_order.expect("current_order set");
        let ci = qm.queue.current_index().expect("current_index set");
        assert_eq!(qm.queue.order[co], ci, "invariant order[co]==ci broken");

        // (b) no immediate replay of the removed/current song
        let cur_id = qm.rows()[ci].song_id.clone();
        if let Some(peek) = qm.peek_next_song() {
            assert_ne!(peek.song().id, cur_id, "peek replays the current song");
        }

        // (c) exact reachability: both upcoming survivors reached, in order,
        //     with no repeats. Bare one-liner strands s2 → drains to [s1].
        let seq = drain_play_sequence(&mut qm, 8);
        assert_no_repeats(&seq);
        assert_eq!(
            seq,
            vec!["s2".to_string(), "s1".to_string()],
            "drain must reach both upcoming survivors s2 then s1"
        );
    }

    /// MID-ORDER placement. order=[2,1,0,3], playing s1 (current_order=1).
    /// Upcoming survivors are order[2]=s0 then order[3]=s3; s2 sits at the
    /// already-played order pos 0 and must NOT be revisited. Correct fix
    /// drains to exactly [s0, s3]. Bare one-liner yields [s2, s0, s3]
    /// (over-plays already-played s2) which the exact-sequence assert rejects.
    #[test]
    fn remove_current_under_shuffle_mid_order_reaches_all_survivors() {
        let songs = vec![
            make_test_song("s0"),
            make_test_song("s1"),
            make_test_song("s2"),
            make_test_song("s3"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(1));
        qm.queue.shuffle = true;
        qm.queue.consume = false;
        qm.queue.repeat = RepeatMode::None;
        qm.queue.order = vec![2, 1, 0, 3].into();
        qm.queue.current_order = Some(1); // order[1] == 1 == s1 playing

        let _ = qm.remove_song(1); // remove playing s1
        // song_ids after removal: [s0, s2, s3]
        assert_eq!(qm.song_ids_snapshot(), vec!["s0", "s2", "s3"]);

        // (a) invariant restored
        let co = qm.queue.current_order.expect("current_order set");
        let ci = qm.queue.current_index().expect("current_index set");
        assert_eq!(qm.queue.order[co], ci, "invariant order[co]==ci broken");

        // (b) no immediate replay
        let cur_id = qm.rows()[ci].song_id.clone();
        if let Some(peek) = qm.peek_next_song() {
            assert_ne!(peek.song().id, cur_id, "peek replays the current song");
        }

        // (c) exact play sequence [s0, s3], no repeats, s2 not over-played.
        let seq = drain_play_sequence(&mut qm, 8);
        assert_no_repeats(&seq);
        assert_eq!(
            seq,
            vec!["s0".to_string(), "s3".to_string()],
            "drain must be exactly [s0, s3]"
        );
    }

    /// LAST-ORDER-SLOT placement. order=[2,0,1], playing s1 (current_order=2,
    /// the last order slot). Nothing sits after the last order position, so the
    /// upcoming set is empty. After removal the play-order survivor that slid
    /// into the slot (s0) is the new current and a clean None stop is correct.
    /// Correct fix drains to exactly [s0] with no replay; s2 (already-played at
    /// order pos 0) is correctly not revisited.
    #[test]
    fn remove_current_under_shuffle_last_order_slot_no_replay_no_strand() {
        let songs = vec![
            make_test_song("s0"),
            make_test_song("s1"),
            make_test_song("s2"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(1));
        qm.queue.shuffle = true;
        qm.queue.consume = false;
        qm.queue.repeat = RepeatMode::None;
        qm.queue.order = vec![2, 0, 1].into();
        qm.queue.current_order = Some(2); // order[2] == 1 == s1 playing

        let _ = qm.remove_song(1); // remove playing s1
        // song_ids after removal: [s0, s2]
        assert_eq!(qm.song_ids_snapshot(), vec!["s0", "s2"]);

        // (a) invariant restored
        let co = qm.queue.current_order.expect("current_order set");
        let ci = qm.queue.current_index().expect("current_index set");
        assert_eq!(qm.queue.order[co], ci, "invariant order[co]==ci broken");

        // (b) no replay of the current song
        let cur_id = qm.rows()[ci].song_id.clone();
        if let Some(peek) = qm.peek_next_song() {
            assert_ne!(peek.song().id, cur_id, "peek replays the current song");
        }

        // (c) exact play sequence [s0], no repeats, clean stop, no strand.
        let seq = drain_play_sequence(&mut qm, 8);
        assert_no_repeats(&seq);
        assert_eq!(seq, vec!["s0".to_string()], "drain must be exactly [s0]");
    }

    #[test]
    fn add_songs_extends_order() {
        let songs = vec![make_test_song("a"), make_test_song("b")];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        assert_eq!(qm.queue.order, vec![0, 1]);

        let _ = qm.add_songs(vec![make_test_song("c"), make_test_song("d")]);

        // Order should include new entries
        assert_eq!(qm.queue.order.len(), 4);
        // All indices [0, 1, 2, 3] should be present
        let mut sorted_order = qm.queue.order.to_vec();
        sorted_order.sort();
        assert_eq!(sorted_order, vec![0, 1, 2, 3]);
    }

    #[test]
    fn unshuffle_restores_identity() {
        let songs: Vec<Song> = (0..10).map(|i| make_test_song(&i.to_string())).collect();
        let (mut qm, _temp) = make_test_manager(songs, Some(3));

        // Shuffle
        let _ = qm.toggle_shuffle();
        assert!(qm.queue.shuffle);

        // Unshuffle
        let _ = qm.toggle_shuffle();
        assert!(!qm.queue.shuffle);
        assert_eq!(qm.queue.order, (0..10).collect::<Vec<_>>());
        assert_eq!(qm.current_index(), Some(3), "the same song is playing");
    }

    // ══════════════════════════════════════════════════════════════════════
    //  Sort / Shuffle / Insert current_index Tracking
    // ══════════════════════════════════════════════════════════════════════

    #[test]
    fn sort_queue_preserves_current_song_identity() {
        use crate::types::queue_sort_mode::QueueSortMode;

        let mut songs: Vec<Song> = ["c", "a", "b"]
            .iter()
            .map(|t| {
                let mut s = make_test_song(t);
                s.title = t.to_string();
                s
            })
            .collect();
        // Give them different titles so sort actually reorders
        songs[0].title = "Charlie".to_string();
        songs[1].title = "Alpha".to_string();
        songs[2].title = "Bravo".to_string();

        let (mut qm, _temp) = make_test_manager(songs, Some(0)); // playing "c" = "Charlie"
        let _ = qm.sort_queue(QueueSortMode::Title, true);

        // After title sort ascending: Alpha, Bravo, Charlie
        // "c" (Charlie) should now be at index 2
        assert_eq!(qm.queue.current_index(), Some(2));
        assert_eq!(qm.rows()[2].song_id, "c");
    }

    /// A song queued twice: a sort or a shuffle stays on the row that plays,
    /// not on the first row holding the same song.
    #[test]
    fn sort_and_shuffle_keep_the_playing_row_of_a_song_queued_twice() {
        use crate::types::queue_sort_mode::QueueSortMode;

        for mode in [QueueSortMode::Title, QueueSortMode::Random] {
            // Random may put the playing row first by luck, so try often.
            for _ in 0..20 {
                let songs = ["a", "b", "a", "c"].map(make_test_song).to_vec();
                let (mut qm, _temp) = make_test_manager(songs, Some(2));
                let playing = qm.entry_id_at(2);
                assert!(playing.is_some());

                let _ = qm.sort_queue(mode, true);

                let current = qm.queue.current_index().and_then(|i| qm.entry_id_at(i));
                assert_eq!(current, playing, "{mode:?}");
            }
        }
    }

    /// Moving rows about under shuffle leaves what plays next alone.
    #[test]
    fn arranging_the_rows_keeps_a_shuffled_play_order() {
        let (mut qm, _temp) = make_test_manager(songs_n(30), Some(4));
        let _ = qm.toggle_shuffle();
        let playing = qm.capture_play_order_entry_ids();
        let mut order = qm.entry_ids();
        order.reverse();
        let _ = qm.arrange_rows(&order);
        assert_eq!(qm.entry_ids(), order);
        assert_eq!(qm.capture_play_order_entry_ids(), playing);
        let current = qm.current_index().and_then(|row| qm.entry_id_at(row));
        assert_eq!(current, Some(order[25]), "the same song plays");
    }

    /// Undoing a sort puts the rows back, keeps the playing row current and
    /// leaves a song queued after the sort last.
    #[test]
    fn restore_order_undoes_a_sort() {
        let songs = ["c", "a", "b"].map(|id| Song::test_default(id, id));
        let (mut qm, _temp) = make_test_manager(songs.to_vec(), Some(0));
        let before: Vec<u64> = qm.rows().iter().map(|row| row.entry_id).collect();
        let _ = qm.sort_queue(QueueSortMode::Title, true);
        let _ = qm.add_songs(vec![Song::test_default("new", "new")]);
        let _ = qm.arrange_rows(&before);
        let ids: Vec<_> = qm.rows().iter().map(|row| row.song_id.clone()).collect();
        assert_eq!(ids, ["c", "a", "b", "new"]);
        assert_eq!(qm.current_index(), Some(0), "c still plays");
    }

    /// The backend's physical sort and the UI's sort of the projected rows
    /// put every row in the same place, ties included, for every
    /// deterministic mode in both directions. The Queue view shows its own
    /// sort at once and takes the backend's rows only at the next reload (a
    /// track change, Enter on a row), so any disagreement moves rows under
    /// the user: an unrated block sorted Rating descending once came back
    /// reversed, and the song just played jumped from the top of the block
    /// to its bottom. Every field ties across two interleaved groups: titles
    /// differ in case only, and a missing genre, rating or play count must
    /// read like an empty or zero one on both sides.
    #[test]
    fn sort_queue_orders_rows_like_the_ui() {
        use crate::{
            backend::queue::build_queue_song_ui_view_data, types::queue_sort_mode::QueueSortMode,
        };

        let songs: Vec<Song> = (0..8)
            .map(|i| {
                let mut s = make_test_song(&format!("s{i}"));
                let pick_a = i % 2 == 0;
                let blank = i % 4 < 2;
                s.title = if pick_a {
                    ["Same", "SAME", "same", "sAmE"][i / 2].to_string()
                } else {
                    "Other".to_string()
                };
                s.artist = if pick_a { "Xavier" } else { "Yara" }.to_string();
                s.album = if pick_a { "One" } else { "Two" }.to_string();
                s.duration = if pick_a { 200 } else { 100 };
                if pick_a {
                    s.genre = Some("Rock".to_string());
                    s.rating = (!blank).then_some(0);
                    s.play_count = (!blank).then_some(0);
                } else {
                    s.genre = (!blank).then(String::new);
                    s.rating = Some(3);
                    s.play_count = Some(5);
                }
                s
            })
            .collect();

        let deterministic = [
            QueueSortMode::Title,
            QueueSortMode::Artist,
            QueueSortMode::Album,
            QueueSortMode::Genre,
            QueueSortMode::Duration,
            QueueSortMode::Rating,
            QueueSortMode::MostPlayed,
        ];
        for mode in deterministic {
            for ascending in [true, false] {
                let (mut qm, _temp) = make_test_manager(songs.clone(), Some(0));
                let _ = qm.sort_queue(mode, ascending);
                let backend = qm.song_ids_snapshot();

                let mut rows: Vec<_> = songs
                    .iter()
                    .enumerate()
                    .map(|(i, song)| {
                        build_queue_song_ui_view_data(song, i, i as u64, false, "", "")
                    })
                    .collect();
                mode.sort_songs(ascending, &mut rows);
                let ui: Vec<String> = rows.into_iter().map(|row| row.id).collect();

                assert_eq!(backend, ui, "{mode:?} ascending={ascending}");
                let group = |members: &[&str]| -> Vec<&str> {
                    backend
                        .iter()
                        .map(String::as_str)
                        .filter(|id| members.contains(id))
                        .collect()
                };
                assert_eq!(
                    group(&["s0", "s2", "s4", "s6"]),
                    ["s0", "s2", "s4", "s6"],
                    "{mode:?} ascending={ascending}: tied rows left queue order"
                );
                assert_eq!(
                    group(&["s1", "s3", "s5", "s7"]),
                    ["s1", "s3", "s5", "s7"],
                    "{mode:?} ascending={ascending}: tied rows left queue order"
                );
            }
        }
    }

    #[test]
    fn sort_queue_empty_is_noop() {
        use crate::types::queue_sort_mode::QueueSortMode;

        let (mut qm, _temp) = make_test_manager(vec![], None);
        let _ = qm.sort_queue(QueueSortMode::Title, true);
        assert!(qm.song_ids_snapshot().is_empty());
        assert_eq!(qm.queue.current_index(), None);
    }

    #[test]
    fn sort_queue_by_most_played_orders_highest_first() {
        use crate::types::queue_sort_mode::QueueSortMode;

        let mut songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        songs[0].play_count = Some(5);
        songs[1].play_count = Some(20);
        songs[2].play_count = Some(10);
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        // ascending=true mirrors Rating's pre-flip convention: highest first.
        let _ = qm.sort_queue(QueueSortMode::MostPlayed, true);
        assert_eq!(qm.song_ids_snapshot(), vec!["b", "c", "a"]);
    }

    #[test]
    fn sort_queue_by_most_played_treats_none_as_zero() {
        use crate::types::queue_sort_mode::QueueSortMode;

        let mut songs = vec![make_test_song("a"), make_test_song("b")];
        songs[0].play_count = None;
        songs[1].play_count = Some(3);
        let (mut qm, _temp) = make_test_manager(songs, None);

        let _ = qm.sort_queue(QueueSortMode::MostPlayed, true);
        assert_eq!(qm.song_ids_snapshot(), vec!["b", "a"]);
    }

    #[test]
    fn shuffle_queue_preserves_current_song_identity() {
        let songs: Vec<Song> = (0..20).map(|i| make_test_song(&i.to_string())).collect();
        let (mut qm, _temp) = make_test_manager(songs, Some(7)); // playing "7"

        let _ = qm.shuffle_queue();

        // current_index should point to "7" wherever it ended up
        let idx = qm.queue.current_index().unwrap();
        assert_eq!(
            qm.rows()[idx].song_id,
            "7",
            "playing song identity lost after shuffle"
        );
    }

    /// Play Next moves rows, so they keep their `entry_id`s: the UI's order from
    /// before a sort names them by it. A pending Autoplay row the user asks for
    /// is theirs from then on, and Autoplay going off leaves it.
    #[test]
    fn play_next_moves_the_rows_and_keeps_their_ids() {
        let songs: Vec<Song> = ["a", "b", "c", "d"].map(make_test_song).into();
        let (mut qm, _temp) = make_test_manager(songs, Some(0));
        let auto = qm
            .append_autoplay_songs(vec![make_test_song("x")])
            .entry_ids[0];
        let d = qm.entry_id_at(3).unwrap();

        // An id twice, and one no row has.
        let _ = qm.play_next(&[d, auto, d, u64::MAX]);

        let ids = song_ids_of(&qm.queue);
        assert_eq!(ids, ["a", "d", "x", "b", "c"]);
        assert_eq!(qm.entry_id_at(1), Some(d));
        assert_eq!(qm.entry_id_at(2), Some(auto));
        assert!(qm.get_song("d").is_some(), "its song stays in the pool");
        assert_eq!(qm.queue.current_index(), Some(0));
        assert!(qm.pending_autoplay_entries().is_empty());
        assert_queue_invariants(&qm, "play_next");

        // The playing row stays where it is and stays current: an album
        // picked by its header has it among its songs.
        let a = qm.entry_id_at(0).unwrap();
        let c = qm.entry_id_at(4).unwrap();
        let _ = qm.play_next(&[a, c]);
        assert_eq!(song_ids_of(&qm.queue), ["a", "c", "d", "x", "b"]);
        assert_eq!(qm.queue.current_index(), Some(0));
        let _ = qm.play_next(&[a]);
        assert_eq!(song_ids_of(&qm.queue), ["a", "c", "d", "x", "b"]);
        assert_eq!(qm.queue.current_index(), Some(0));
    }

    #[test]
    fn play_next_with_nothing_playing_moves_to_the_end() {
        let songs = vec![make_test_song("a"), make_test_song("b")];
        let (mut qm, _temp) = make_test_manager(songs, None);
        let a = qm.entry_id_at(0).unwrap();
        let _ = qm.play_next(&[a]);
        assert_eq!(song_ids_of(&qm.queue), ["b", "a"]);
        assert_eq!(qm.queue.current_index(), None);
    }

    #[test]
    fn insert_songs_at_before_current_shifts_index() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
            make_test_song("d"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(3)); // playing "d" at 3

        let new_songs = vec![make_test_song("x"), make_test_song("y")];
        let _ = qm.insert_songs_at(1, new_songs);

        // Inserted 2 songs at index 1 (before current=3)
        // current_index should shift to 5
        assert_eq!(qm.queue.current_index(), Some(5));
        assert_eq!(qm.rows()[5].song_id, "d");
    }

    #[test]
    fn insert_songs_at_after_current_no_shift() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(1)); // playing "b" at 1

        let new_songs = vec![make_test_song("x")];
        let _ = qm.insert_songs_at(3, new_songs); // insert after end

        assert_eq!(qm.queue.current_index(), Some(1)); // unchanged
        assert_eq!(qm.rows()[1].song_id, "b");
    }

    #[test]
    fn add_songs_does_not_affect_current_index() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(2)); // playing "c" at 2

        let new_songs = vec![
            make_test_song("x"),
            make_test_song("y"),
            make_test_song("z"),
        ];
        let _ = qm.add_songs(new_songs);

        assert_eq!(qm.queue.current_index(), Some(2)); // unchanged
        assert_eq!(qm.rows()[2].song_id, "c");
        assert_eq!(qm.queue_len(), 6);
    }

    #[test]
    fn increment_song_play_count_bumps_existing_value() {
        let mut song = make_test_song("a");
        song.play_count = Some(3);
        let (mut qm, _temp) = make_test_manager(vec![song], Some(0));

        qm.increment_song_play_count("a");
        assert_eq!(qm.pool.get("a").unwrap().play_count, Some(4));
    }

    #[test]
    fn increment_song_play_count_starts_from_none() {
        let mut song = make_test_song("a");
        song.play_count = None;
        let (mut qm, _temp) = make_test_manager(vec![song], Some(0));

        qm.increment_song_play_count("a");
        assert_eq!(qm.pool.get("a").unwrap().play_count, Some(1));
    }

    #[test]
    fn increment_song_play_count_unknown_id_is_noop() {
        let mut song = make_test_song("a");
        song.play_count = Some(2);
        let (mut qm, _temp) = make_test_manager(vec![song], Some(0));

        qm.increment_song_play_count("nonexistent");
        assert_eq!(qm.pool.get("a").unwrap().play_count, Some(2));
    }

    /// The song-field writers follow the queue's one save rule: a failed save
    /// is logged and the field keeps its new value in memory.
    #[test]
    fn a_failed_annotation_save_keeps_the_field_in_memory() {
        let (mut qm, _temp) = make_test_manager(vec![make_test_song("a")], Some(0));
        qm.storage.fail_writes_for_test(true);

        qm.update_song_rating("a", Some(4));
        qm.update_song_starred("a", true);
        qm.increment_song_play_count("a");

        let song = qm.pool.get("a").unwrap();
        assert_eq!(song.rating, Some(4));
        assert!(song.starred);
        assert_eq!(song.play_count, Some(1));
    }

    // ══════════════════════════════════════════════════════════════════════
    //  ID-Based Removal (immune to index drift)
    // ══════════════════════════════════════════════════════════════════════

    #[test]
    fn remove_song_by_id_removes_correct_song() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
            make_test_song("d"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        let _ = qm.remove_song_by_id("c");

        assert_eq!(qm.song_ids_snapshot(), vec!["a", "b", "d"]);
        assert!(qm.pool.get("c").is_none());
    }

    #[test]
    fn remove_song_by_id_unknown_id_is_noop() {
        let songs = vec![make_test_song("a"), make_test_song("b")];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        let _ = qm.remove_song_by_id("nonexistent");

        assert_eq!(qm.song_ids_snapshot(), vec!["a", "b"]);
        assert_eq!(qm.queue.current_index(), Some(0));
    }

    #[test]
    fn remove_song_by_id_adjusts_current_index() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(2)); // playing "c"

        // Remove "a" (before current) — current should shift back
        let _ = qm.remove_song_by_id("a");
        assert_eq!(qm.song_ids_snapshot(), vec!["b", "c"]);
        assert_eq!(qm.queue.current_index(), Some(1)); // still points at "c"
    }

    #[test]
    fn remove_songs_by_ids_removes_all_specified() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
            make_test_song("d"),
            make_test_song("e"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        let _ = qm.remove_songs_by_ids(&["b".to_string(), "d".to_string()]);

        assert_eq!(qm.song_ids_snapshot(), vec!["a", "c", "e"]);
        assert!(qm.pool.get("b").is_none());
        assert!(qm.pool.get("d").is_none());
        assert!(qm.pool.get("a").is_some());
    }

    #[test]
    fn remove_songs_by_ids_handles_partial_unknown() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        let _ =
            qm.remove_songs_by_ids(&["b".to_string(), "nonexistent".to_string(), "c".to_string()]);

        assert_eq!(qm.song_ids_snapshot(), vec!["a"]);
    }

    #[test]
    fn remove_songs_by_ids_resolves_indices_per_step() {
        // Regression: a naive impl that snapshots indices upfront and removes
        // ascending would shift later positions and remove the wrong songs.
        // ID-based resolution must look up each ID against the current state.
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
            make_test_song("d"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        // IDs deliberately given in ascending-index order — the buggy version
        // (snapshot indices, remove ascending) would mistakenly remove "b" and "d".
        let _ = qm.remove_songs_by_ids(&["a".to_string(), "c".to_string()]);

        assert_eq!(qm.song_ids_snapshot(), vec!["b", "d"]);
    }

    #[test]
    fn remove_songs_by_ids_empty_is_noop() {
        let songs = vec![make_test_song("a"), make_test_song("b")];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        let _ = qm.remove_songs_by_ids(&[]);

        assert_eq!(qm.song_ids_snapshot(), vec!["a", "b"]);
        assert_eq!(qm.queue.current_index(), Some(0));
    }

    // ══════════════════════════════════════════════════════════════════════
    //  Per-Row entry_id Removal (duplicate-aware)
    // ══════════════════════════════════════════════════════════════════════

    /// Regression: two queue rows of the same song_id must each be removable
    /// without taking the other with them. The legacy `remove_songs_by_ids`
    /// path tore both rows out because the queue identifier was the
    /// `song_id`, which collided across duplicate adds.
    #[test]
    fn remove_entry_by_id_removes_only_targeted_duplicate() {
        let song = make_test_song("dup");
        let (mut qm, _temp) = make_test_manager(vec![song.clone(), song], Some(0));

        assert_eq!(qm.song_ids_snapshot(), vec!["dup", "dup"]);
        let entry_ids = qm.entry_ids();
        assert_eq!(entry_ids.len(), 2, "two rows should have two entry_ids");
        assert_ne!(
            entry_ids[0], entry_ids[1],
            "duplicate rows must get distinct entry_ids",
        );

        let target = entry_ids[1];
        let _ = qm.remove_entry_by_id(target);

        assert_eq!(
            qm.song_ids_snapshot(),
            vec!["dup"],
            "second row should remain"
        );
        assert_eq!(qm.entry_ids(), &[entry_ids[0]]);
        // The pool entry survives because another row still references it.
        assert!(
            qm.get_song("dup").is_some(),
            "pool entry must survive while at least one duplicate row remains",
        );
    }

    #[test]
    fn remove_entry_by_id_unknown_is_noop() {
        let songs = vec![make_test_song("a"), make_test_song("b")];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        let _ = qm.remove_entry_by_id(99_999);

        assert_eq!(qm.song_ids_snapshot(), vec!["a", "b"]);
        assert_eq!(qm.entry_ids().len(), 2);
    }

    #[test]
    fn remove_entries_by_ids_removes_each_targeted_row() {
        let song = make_test_song("dup");
        let unique = make_test_song("uniq");
        let (mut qm, _temp) = make_test_manager(vec![song.clone(), unique, song], Some(0));
        let entry_ids = qm.entry_ids();

        // Remove the two duplicate rows, leave the unique row.
        let _ = qm.remove_entries_by_ids(&[entry_ids[0], entry_ids[2]]);

        assert_eq!(qm.song_ids_snapshot(), vec!["uniq"]);
        // Pool drops "dup" only because no row references it anymore.
        assert!(qm.get_song("dup").is_none());
        assert!(qm.get_song("uniq").is_some());
    }

    fn appended(outcome: KeepCurrentAppend) -> usize {
        match outcome {
            KeepCurrentAppend::Appended { added, .. } => added,
            KeepCurrentAppend::NoCurrentRow(_) => panic!("expected a kept row"),
        }
    }

    #[test]
    fn keep_current_and_append_keeps_the_cursor_row_and_replaces_the_rest() {
        let songs: Vec<Song> = ["a", "b", "c", "d"].map(make_test_song).into();
        let (mut qm, _temp) = make_test_manager(songs, Some(2));
        let cursor_entry = qm.entry_ids()[2];

        let mix: Vec<Song> = ["x", "c", "a", "y"].map(make_test_song).into();
        let added = appended(qm.keep_current_and_append(mix));

        assert_eq!(added, 3, "the playing song is left out of the mix");
        assert_eq!(qm.song_ids_snapshot(), vec!["c", "x", "a", "y"]);
        assert_eq!(qm.entry_ids()[0], cursor_entry, "the very row, not a copy");
        assert_eq!(qm.current_index(), Some(0), "the cursor stays on it");
        assert!(qm.get_song("b").is_none(), "dropped rows leave the pool");
    }

    #[test]
    fn keep_current_and_append_without_a_cursor_hands_the_songs_back() {
        let (mut qm, _temp) = make_test_manager(vec![make_test_song("a")], None);
        let mix: Vec<Song> = ["x", "y"].map(make_test_song).into();
        match qm.keep_current_and_append(mix) {
            KeepCurrentAppend::NoCurrentRow(back) => {
                assert_eq!(back.len(), 2);
            }
            KeepCurrentAppend::Appended { .. } => panic!("nothing is current"),
        }
        assert_eq!(qm.song_ids_snapshot(), vec!["a"], "queue untouched");

        let (mut empty, _temp) = make_test_manager(Vec::new(), None);
        assert!(matches!(
            empty.keep_current_and_append(vec![make_test_song("x")]),
            KeepCurrentAppend::NoCurrentRow(_)
        ));
    }

    #[test]
    fn keep_current_and_append_with_only_the_playing_song_writes_nothing() {
        let songs: Vec<Song> = ["a", "b"].map(make_test_song).into();
        let (mut qm, _temp) = make_test_manager(songs, Some(0));
        let added = appended(qm.keep_current_and_append(vec![make_test_song("a")]));
        assert_eq!(added, 0);
        assert_eq!(qm.song_ids_snapshot(), vec!["a", "b"], "queue untouched");
    }

    #[test]
    fn keep_current_and_append_keeps_the_cursor_row_under_shuffle() {
        let songs: Vec<Song> = ["a", "b", "c", "d", "e"].map(make_test_song).into();
        let (mut qm, _temp) = make_test_manager(songs, Some(3));
        let _ = qm.toggle_shuffle();
        let playing = qm
            .current_index()
            .and_then(|i| qm.song_id_at(i).map(str::to_owned));
        assert_eq!(playing.as_deref(), Some("d"));

        let mix: Vec<Song> = ["x", "y", "z"].map(make_test_song).into();
        assert_eq!(appended(qm.keep_current_and_append(mix)), 3);
        let now = qm
            .current_index()
            .and_then(|i| qm.song_id_at(i).map(str::to_owned));
        assert_eq!(now.as_deref(), Some("d"), "still on the playing song");
        let mut rest = qm.song_ids_snapshot();
        rest.sort_unstable();
        assert_eq!(rest, vec!["d", "x", "y", "z"]);
    }

    /// The one-row-at-a-time loop `remove_entries_by_ids` ran before the
    /// single pass (one scan, one `Vec::remove`, one pool check and one
    /// durable save per row), kept as the reference the proptest below
    /// checks the single pass against.
    fn remove_entries_by_ids_reference(qm: &mut QueueManager, entry_ids: &[u64]) {
        for &eid in entry_ids {
            if let Some(idx) = qm.index_of_entry(eid) {
                let _ = qm.remove_song(idx);
            }
        }
    }

    mod remove_entries_oracle {
        use proptest::prelude::*;

        use super::*;

        /// Two managers holding the same queue: `songs` (ids from a small
        /// alphabet, so duplicates are common) plus an orphan pool entry no
        /// row references, shuffled or not, with the cursor and the queued
        /// slot on any order slot or none.
        fn twin_managers(
            songs: &[u8],
            shuffle: bool,
            cursor: Option<usize>,
            queued: Option<usize>,
        ) -> [(QueueManager, tempfile::TempDir); 2] {
            let songs: Vec<Song> = songs
                .iter()
                .map(|s| make_test_song(&format!("s{s}")))
                .collect();
            let len = songs.len();
            let (mut first, first_temp) = make_test_manager(songs, None);
            first.pool.insert(make_test_song("orphan"));
            if shuffle {
                let _ = first.toggle_shuffle();
            }
            first.queue.current_order = cursor.filter(|&c| c < len);
            first.queue.queued = queued.filter(|&q| q < len);

            let (mut second, second_temp) = make_test_manager(Vec::new(), None);
            second.queue = first.queue.clone();
            second.pool = first.pool.clone();
            second.next_entry_id = first.next_entry_id;
            [(first, first_temp), (second, second_temp)]
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(256))]

            /// The single pass leaves rows, play order, cursor, queued slot
            /// and pool exactly where the row-at-a-time loop does, for any
            /// subset of rows (in any order, with repeats) plus unknown ids.
            #[test]
            fn single_pass_matches_the_row_loop(
                songs in proptest::collection::vec(0u8..6, 0..24),
                shuffle in any::<bool>(),
                cursor in proptest::option::of(0usize..24),
                queued in proptest::option::of(0usize..24),
                picks in proptest::collection::vec(any::<proptest::sample::Index>(), 0..30),
                unknown in proptest::collection::vec(1_000u64..1_010, 0..3),
            ) {
                let [(mut fast, _fast_temp), (mut slow, _slow_temp)] =
                    twin_managers(&songs, shuffle, cursor, queued);
                let mut entry_ids: Vec<u64> = if fast.queue.rows.is_empty() {
                    Vec::new()
                } else {
                    picks
                        .iter()
                        .map(|i| fast.queue.rows[i.index(fast.queue.rows.len())].entry_id)
                        .collect()
                };
                entry_ids.extend(unknown);

                let _ = fast.remove_entries_by_ids(&entry_ids);
                remove_entries_by_ids_reference(&mut slow, &entry_ids);

                prop_assert_eq!(row_pairs(&fast), row_pairs(&slow));
                prop_assert_eq!(fast.queue.order.as_slice(), slow.queue.order.as_slice());
                prop_assert_eq!(fast.queue.current_order, slow.queue.current_order);
                prop_assert_eq!(fast.queue.current_index(), slow.queue.current_index());
                prop_assert_eq!(fast.queue.queued, slow.queue.queued);
                for id in (0..6).map(|s| format!("s{s}")).chain(["orphan".to_string()]) {
                    prop_assert_eq!(
                        fast.get_song(&id).is_some(),
                        slow.get_song(&id).is_some(),
                        "pool membership of {}", id
                    );
                }
                assert_queue_invariants(&fast, "single pass");
            }

            /// Remove Duplicates keeps the cursor row AND the cursor on it,
            /// wherever the cursor sits in any play order, and leaves every
            /// song exactly once.
            #[test]
            fn remove_duplicates_keeps_the_cursor_row(
                songs in proptest::collection::vec(0u8..6, 0..24),
                shuffle in any::<bool>(),
                cursor in proptest::option::of(0usize..24),
            ) {
                let [(mut qm, _temp), _] = twin_managers(&songs, shuffle, cursor, None);
                let playing = qm
                    .get_queue()
                    .current_index()
                    .and_then(|idx| qm.entry_id_at(idx));
                let distinct: std::collections::HashSet<String> =
                    qm.song_ids_snapshot().into_iter().collect();

                let (dropped, _effect) = qm.remove_duplicates();

                if let Some(playing) = playing {
                    prop_assert!(!dropped.contains(&playing));
                    let now = qm.get_queue().current_index().and_then(|idx| qm.entry_id_at(idx));
                    prop_assert_eq!(now, Some(playing), "the cursor stays on the playing row");
                }
                let after = qm.song_ids_snapshot();
                let unique: std::collections::HashSet<String> = after.iter().cloned().collect();
                prop_assert_eq!(unique.len(), after.len(), "every song once");
                prop_assert_eq!(unique, distinct, "no song lost");
                assert_queue_invariants(&qm, "remove_duplicates");
            }
        }
    }

    #[test]
    fn remove_duplicates_drops_an_earlier_copy_of_the_playing_song() {
        let songs = ["a", "b", "a", "c"].map(make_test_song).to_vec();
        let (mut qm, _temp) = make_test_manager(songs, Some(2));
        let entry_ids = qm.entry_ids();

        let (dropped, _effect) = qm.remove_duplicates();

        assert_eq!(
            dropped,
            [entry_ids[0]],
            "the first a goes, the playing one stays"
        );
        assert_eq!(qm.song_ids_snapshot(), ["b", "a", "c"]);
        assert_eq!(qm.get_queue().current_index(), Some(1));
    }

    #[test]
    fn remove_duplicates_without_a_cursor_keeps_first_copies() {
        let songs = ["a", "b", "a", "c", "b"].map(make_test_song).to_vec();
        let (mut qm, _temp) = make_test_manager(songs, None);
        let entry_ids = qm.entry_ids();

        let (dropped, _effect) = qm.remove_duplicates();

        assert_eq!(dropped, [entry_ids[2], entry_ids[4]]);
        assert_eq!(qm.song_ids_snapshot(), ["a", "b", "c"]);
    }

    #[test]
    fn remove_duplicates_with_none_found_changes_nothing() {
        let songs = ["a", "b", "c"].map(make_test_song).to_vec();
        let (mut qm, _temp) = make_test_manager(songs, Some(1));
        qm.queue.queued = Some(2);

        let (dropped, _effect) = qm.remove_duplicates();

        assert!(dropped.is_empty());
        assert_eq!(qm.song_ids_snapshot(), ["a", "b", "c"]);
        assert_eq!(
            qm.queue.queued,
            Some(2),
            "no write, so the gapless slot stays"
        );
    }

    /// The single-pass removal is durable once saved: a manager reopened on
    /// the same file loads the queue it left, cursor included.
    #[test]
    fn remove_entries_by_ids_persists_the_result() {
        let songs = ["a", "b", "a", "c", "b"].map(make_test_song).to_vec();
        let (mut qm, temp) = make_test_manager(songs, Some(2));
        let entry_ids = qm.entry_ids();

        let _ = qm.remove_entries_by_ids(&[entry_ids[0], entry_ids[4]]);
        qm.save_unsaved_now().unwrap();
        let expected_ids = qm.song_ids_snapshot();
        let expected_index = qm.get_queue().current_index();
        drop(qm);

        let storage = StateStorage::new(temp.path().join("queue.redb")).unwrap();
        let reopened = QueueManager::new(storage).unwrap();
        assert_eq!(expected_ids, vec!["b", "a", "c"]);
        assert_eq!(reopened.song_ids_snapshot(), expected_ids);
        assert_eq!(reopened.get_queue().current_index(), expected_index);
        assert_eq!(expected_index, Some(1), "the cursor stays on the kept a");
        assert!(reopened.get_song("a").is_some() && reopened.get_song("b").is_some());
    }

    /// `n` probe songs carrying the id-like fields a real Navidrome song
    /// persists, so the per-save encode costs what it does in the app.
    fn probe_songs(n: usize) -> Vec<Song> {
        (0..n)
            .map(|i| {
                let mut song =
                    Song::test_default(&format!("0f4c2a9e7b{i:012}"), &format!("Title {i}"));
                song.album_id = Some(format!("al-7d1e3b{i:010}"));
                song.artist_id = Some(format!("ar-5c9a0f{i:010}"));
                song.cover_art = Some(format!("mf-0f4c2a9e7b{i:012}_6650d0b1"));
                song.path = format!("/music/Library/Artist {i}/Album {i}/{i:02} - Title {i}.flac");
                song.created_at = Some("2026-07-01T12:34:56.789Z".to_string());
                song
            })
            .collect()
    }

    /// Manual perf probe for a large batch removal (Remove Duplicates turns
    /// thousands of rows into one click): 20,000 rows, every fourth one
    /// (5,000) removed by entry_id, timed through `remove_entries_by_ids` and
    /// through the reference loop, each on its own fresh manager. The redb
    /// file lives under `target/` rather than the tmpfs `/tmp`, so each
    /// durable commit pays a real fsync as it does in `~/.local/state`.
    /// Asserts nothing about time (wall-clock thresholds stay out of CI).
    ///
    /// `cargo test -p nokkvi-data --release remove_entries_perf_probe -- --ignored --nocapture`
    #[test]
    #[ignore = "manual perf probe"]
    fn remove_entries_perf_probe() {
        const ROWS: usize = 20_000;
        const STEP: usize = 4;
        let probe_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target");
        let fresh_manager = || {
            let temp = tempfile::TempDir::new_in(&probe_dir).expect("probe dir");
            let storage = StateStorage::new(temp.path().join("queue.redb")).expect("storage");
            let mut qm = QueueManager::new(storage).expect("queue manager");
            let songs = probe_songs(ROWS);
            let _ = qm.set_queue(songs, Some(ROWS / 2));
            let doomed: Vec<u64> = qm
                .queue
                .rows
                .iter()
                .step_by(STEP)
                .map(|r| r.entry_id)
                .collect();
            (qm, doomed, temp)
        };

        let (mut qm, doomed, _temp) = fresh_manager();
        let start = std::time::Instant::now();
        let _ = qm.remove_entries_by_ids(&doomed);
        let batch = start.elapsed();
        assert_eq!(qm.queue.rows.len(), ROWS - doomed.len());
        eprintln!(
            "[remove_entries_perf_probe] remove_entries_by_ids {batch:>12.2?} ({} of {ROWS} rows)",
            doomed.len()
        );

        let (mut qm, doomed, _temp) = fresh_manager();
        let start = std::time::Instant::now();
        remove_entries_by_ids_reference(&mut qm, &doomed);
        let reference = start.elapsed();
        assert_eq!(qm.queue.rows.len(), ROWS - doomed.len());
        eprintln!(
            "[remove_entries_perf_probe] reference loop        {reference:>12.2?} ({} of {ROWS} rows)",
            doomed.len()
        );
    }

    /// `remove_song_by_id` on a duplicate must clear *every* row of that
    /// song_id (the "drop everywhere" semantics that batch flows still want).
    /// Distinct from the per-row `remove_entry_by_id` path above.
    #[test]
    fn remove_song_by_id_drops_all_duplicates() {
        let song = make_test_song("dup");
        let unique = make_test_song("uniq");
        let (mut qm, _temp) = make_test_manager(vec![song.clone(), unique, song], Some(0));

        let _ = qm.remove_song_by_id("dup");

        assert_eq!(qm.song_ids_snapshot(), vec!["uniq"]);
        assert!(qm.get_song("dup").is_none());
    }

    /// End-to-end mimic of `QueueNavigator::record_and_consume` on a
    /// duplicate-row queue: peek → transition (advances current_index) →
    /// remove the just-finished row (consume). The surviving duplicate must
    /// stay in the queue AND in the pool, with its `entry_id` preserved.
    ///
    /// This is the path the user reports as buggy ("seeking through one
    /// duplicate drops both"). If this test passes, the QueueManager layer
    /// is innocent and the bug lives in the UI projection.
    #[test]
    fn consume_on_duplicate_keeps_survivor() {
        let song = make_test_song("A");
        let other = make_test_song("B");
        let (mut qm, _temp) = make_test_manager(vec![song.clone(), song, other], Some(0));
        qm.queue.consume = true;
        let original_entry_ids = qm.entry_ids();
        assert_eq!(original_entry_ids.len(), 3);

        // Mimic `on_track_finished`'s decide_transition: peek + transition
        // bumps current_index from 0 → 1.
        let peeked = qm.peek_next_song().expect("peek next song");
        let transition = peeked.transition();
        assert_eq!(transition.old_index, Some(0));
        assert_eq!(transition.new_index, 1);
        assert_eq!(qm.queue.current_index(), Some(1));

        // Then `record_and_consume` runs `remove_song(prev_index)` where
        // prev_index is the captured `transition.old_index`.
        let _ = qm.remove_song(0);

        assert_eq!(
            qm.song_ids_snapshot(),
            vec!["A", "B"],
            "first duplicate consumed; the survivor and B remain",
        );
        assert_eq!(
            qm.entry_ids(),
            &[original_entry_ids[1], original_entry_ids[2]],
            "entry_ids ride with their rows through consume",
        );
        assert!(
            qm.get_song("A").is_some(),
            "pool must keep A while the duplicate survives — losing it here would drop both rows from the UI projection",
        );
        assert!(qm.get_song("B").is_some());
        assert_eq!(
            qm.queue.current_index(),
            Some(0),
            "current_index shifts back from 1 → 0 after the index-0 removal",
        );
    }

    /// Two consecutive consume cycles on adjacent duplicates: simulates the
    /// user playing through both copies of "A" with consume on. Each cycle
    /// must independently consume one row. The pool entry for "A" sticks
    /// around until the *second* cycle drops the last copy.
    #[test]
    fn consume_through_both_duplicates_drops_pool_only_on_last() {
        let song = make_test_song("A");
        let other = make_test_song("B");
        let (mut qm, _temp) = make_test_manager(vec![song.clone(), song, other], Some(0));
        qm.queue.consume = true;

        // ── First cycle: A1 finishes, consume removes idx 0 ──
        let peeked = qm.peek_next_song().expect("peek 1");
        let transition = peeked.transition();
        assert_eq!(transition.old_index, Some(0));
        assert_eq!(transition.new_index, 1);
        let _ = qm.remove_song(0);
        assert_eq!(qm.song_ids_snapshot(), vec!["A", "B"]);
        assert_eq!(qm.queue.current_index(), Some(0));
        assert!(
            qm.get_song("A").is_some(),
            "pool keeps A after first cycle — survivor row still references it",
        );

        // ── Second cycle: A2 (the survivor) finishes, consume removes idx 0 ──
        let peeked = qm.peek_next_song().expect("peek 2");
        let transition = peeked.transition();
        assert_eq!(transition.old_index, Some(0));
        assert_eq!(transition.new_index, 1);
        let _ = qm.remove_song(0);
        assert_eq!(qm.song_ids_snapshot(), vec!["B"]);
        assert_eq!(qm.queue.current_index(), Some(0));
        assert!(
            qm.get_song("A").is_none(),
            "pool finally drops A — no row references it anymore",
        );
        assert!(qm.get_song("B").is_some());
    }

    #[test]
    fn entry_ids_survive_a_sort() {
        use crate::types::queue_sort_mode::QueueSortMode;

        let mut songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        songs[0].title = "Charlie".into();
        songs[1].title = "Alpha".into();
        songs[2].title = "Bravo".into();
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        let original = qm.entry_ids();
        let _ = qm.sort_queue(QueueSortMode::Title, true);

        // After ascending title sort: Alpha (b), Bravo (c), Charlie (a).
        assert_eq!(qm.song_ids_snapshot(), vec!["b", "c", "a"]);
        // entry_ids ride with their songs through the sort.
        assert_eq!(
            qm.entry_ids(),
            &[original[1], original[2], original[0]],
            "entry_ids must follow their song through sort",
        );
    }

    /// Pins the drift-immunity contract that play_next/play_previous's
    /// consume removal must honor: anchoring by entry_id survives a
    /// concurrent shift, where a raw index captured before it would remove
    /// the row that slid into its place.
    #[test]
    fn consume_by_entry_id_is_drift_immune() {
        let songs = vec![
            make_test_song("A"),
            make_test_song("B"),
            make_test_song("C"),
            make_test_song("D"),
        ];
        let (mut qm, _t) = make_test_manager(songs, Some(1)); // current = B
        let b_eid = qm.entry_id_at(1).expect("entry_id for B");

        // Concurrent shift: an earlier row is removed → [B, C, D].
        let _ = qm.remove_song(0);
        assert_eq!(qm.song_ids_snapshot(), vec!["B", "C", "D"]);

        let _ = qm.remove_entry_by_id(b_eid);
        assert_eq!(
            qm.song_ids_snapshot(),
            vec!["C", "D"],
            "B removed by identity"
        );
    }

    /// Sibling of [`entry_ids_survive_a_sort`] for the single-row reorder.
    #[test]
    fn entry_ids_survive_move_item() {
        let (mut qm, _temp) = make_test_manager(songs_n(3), None);
        let eids = qm.entry_ids();

        // Move s0 to position 3 (end). entry_ids must travel with the row.
        let _ = qm.move_item(0, 3);

        assert_eq!(qm.song_ids_snapshot(), vec!["s1", "s2", "s0"]);
        assert_eq!(
            qm.entry_ids(),
            &[eids[1], eids[2], eids[0]],
            "move_item must keep each row's entry_id riding with its song through the reorder",
        );
    }

    // ══════════════════════════════════════════════════════════════════════
    //  `NextTrackResetEffect` contract
    // ══════════════════════════════════════════════════════════════════════

    /// Regression net for the queue/engine desync bug: when the queue
    /// is reordered while shuffle + crossfade are active, the audio
    /// engine's pre-buffered next-track decoder is stale. The fix is
    /// to make every queue mutation return a
    /// [`NextTrackResetEffect`] obligation. Each binding below is a
    /// compile-time pin — a future contributor who regresses one of
    /// these methods to `Result<()>` (or `()`) breaks this test
    /// instead of silently re-introducing the desync.
    #[test]
    fn reorder_mutators_return_next_track_reset_effect() {
        let songs = vec![
            make_test_song("a"),
            make_test_song("b"),
            make_test_song("c"),
        ];
        let (mut qm, _temp) = make_test_manager(songs, Some(0));

        let _: NextTrackResetEffect = qm.move_item(0, 2);
        let _: NextTrackResetEffect = qm.add_songs(vec![make_test_song("d")]);
        let _: NextTrackResetEffect = qm.insert_songs_at(0, vec![make_test_song("e")]);
        let _: NextTrackResetEffect = qm.play_next(&[0]);
        let _: NextTrackResetEffect = qm.remove_song(0);
        let _: NextTrackResetEffect = qm.insert_song_and_make_current(0, make_test_song("g"));
        let _: NextTrackResetEffect = qm.remove_song_by_id("a");
        let _: NextTrackResetEffect = qm.remove_songs_by_ids(&["b".into()]);
        let _: NextTrackResetEffect = qm.remove_entry_by_id(0);
        let _: NextTrackResetEffect = qm.remove_entries_by_ids(&[]);
        let _: NextTrackResetEffect = qm.sort_queue(QueueSortMode::Title, true);
        let _: NextTrackResetEffect = qm.shuffle_queue();
        let _: NextTrackResetEffect = qm.toggle_shuffle();
        let _: NextTrackResetEffect = qm.toggle_consume();
        let _: NextTrackResetEffect = qm.set_repeat(RepeatMode::Track);
        let _: NextTrackResetEffect = qm.reposition_to_index(Some(0));
        let _: NextTrackResetEffect = qm.set_queue(vec![make_test_song("h")], Some(0));
        let _: NextTrackResetEffect = qm.move_batch_by_entry_ids(&[], below_the_last(&qm));
    }

    /// Whether applying a queue mutation's effect threw the engine's
    /// prepared next track away (the next-track epoch moved).
    async fn effect_resets_the_next_track(effect: NextTrackResetEffect) -> bool {
        let engine = tokio::sync::Mutex::new(crate::audio::engine::CustomAudioEngine::new());
        let before = engine.lock().await.next_track_epoch();
        effect.apply_to(&engine).await;
        let after = engine.lock().await.next_track_epoch();
        before != after
    }

    /// Bug 4 follow-up: a large play appends its pages while the first song
    /// plays. Without shuffle, rows appended behind a cursor that is not on
    /// the last row land after the next song, so the prepared next track is
    /// still right: discarding it on every page re-prepared it page after
    /// page. On the last row (or under shuffle) the next song does change.
    #[tokio::test]
    async fn an_append_behind_the_next_song_keeps_the_prepared_track() {
        let songs = || vec![make_test_song("a"), make_test_song("b")];

        let (mut qm, _t) = make_test_manager(songs(), Some(0));
        let effect = qm.add_songs(vec![make_test_song("c")]);
        assert!(
            !effect_resets_the_next_track(effect).await,
            "the next song is still b"
        );

        let (mut qm, _t) = make_test_manager(songs(), Some(1));
        let effect = qm.add_songs(vec![make_test_song("c")]);
        assert!(
            effect_resets_the_next_track(effect).await,
            "on the last row the append becomes the next song"
        );

        let (mut qm, _t) = make_test_manager(songs(), Some(0));
        qm.queue.shuffle = true;
        let effect = qm.add_songs(vec![make_test_song("c")]);
        assert!(
            effect_resets_the_next_track(effect).await,
            "under shuffle the append can land next"
        );
    }

    // ── Autoplay ──

    fn ids_of(qm: &QueueManager) -> Vec<String> {
        qm.song_ids_snapshot()
    }

    fn autoplay(qm: &mut QueueManager, ids: &[&str]) -> Vec<u64> {
        let songs = ids.iter().map(|id| make_test_song(id)).collect();
        qm.append_autoplay_songs(songs).entry_ids
    }

    fn user_add(qm: &mut QueueManager, ids: &[&str]) -> Option<u64> {
        let songs = ids.iter().map(|id| make_test_song(id)).collect();
        qm.enqueue_songs(songs).first_entry_id
    }

    #[test]
    fn autoplay_marks_follow_rows_through_reorders_and_clear_on_replace() {
        let (mut qm, _t) =
            make_test_manager(vec![make_test_song("a"), make_test_song("b")], Some(0));
        let marked = autoplay(&mut qm, &["x", "y"]);
        assert_eq!(marked.len(), 2);
        assert_eq!(ids_of(&qm), vec!["a", "b", "x", "y"]);
        assert_eq!(qm.entry_id_at(2), Some(marked[0]), "the first new row");

        let _ = qm.move_item(3, 0);
        let _ = qm.sort_queue(QueueSortMode::Title, false);
        for eid in &marked {
            let row = qm.index_of_entry(*eid).expect("still queued");
            assert!(qm.is_autoplay_entry(*eid), "row {row} keeps its mark");
        }
        let unmarked = qm
            .rows()
            .iter()
            .filter(|r| !qm.is_autoplay_entry(r.entry_id))
            .count();
        assert_eq!(unmarked, 2, "a and b stay unmarked");

        let _ = qm.set_queue(vec![make_test_song("x")], Some(0));
        assert!(qm.autoplay_entries.is_empty(), "a replace clears the marks");
        let marked = autoplay(&mut qm, &["z"]);
        qm.reload();
        assert!(!qm.is_autoplay_entry(marked[0]), "a reload clears them too");
    }

    #[test]
    fn runway_counts_songs_after_the_cursor_in_play_order() {
        let songs = || ["a", "b", "c", "d"].map(make_test_song).into();
        let (qm, _t) = make_test_manager(songs(), Some(1));
        assert_eq!(qm.runway(), Some(2));
        let (qm, _t) = make_test_manager(songs(), Some(3));
        assert_eq!(qm.runway(), Some(0), "on the last row");
        let (qm, _t) = make_test_manager(songs(), None);
        assert_eq!(qm.runway(), None, "no current row");

        // Shuffle anchors the playing song first in play order, so every
        // other song is still ahead whatever its physical row.
        let (mut qm, _t) = make_test_manager(songs(), Some(3));
        let _ = qm.toggle_shuffle();
        assert_eq!(qm.runway(), Some(3));
    }

    #[test]
    fn pending_autoplay_rows_are_the_marked_rows_after_the_cursor() {
        let (mut qm, _t) =
            make_test_manager(vec![make_test_song("a"), make_test_song("b")], Some(0));
        let marked = autoplay(&mut qm, &["x", "y"]);
        assert_eq!(qm.pending_autoplay_entries(), marked);

        let _ = qm.reposition_to_index(Some(2));
        assert_eq!(
            qm.pending_autoplay_entries(),
            vec![marked[1]],
            "the playing autoplay row is not pending"
        );
        let _ = qm.reposition_to_index(None);
        assert!(
            qm.pending_autoplay_entries().is_empty(),
            "none with no current row"
        );
    }

    #[test]
    fn clear_pending_autoplay_keeps_the_cursor_row_and_played_rows() {
        let (mut qm, _t) = make_test_manager(vec![make_test_song("a")], Some(0));
        let played = autoplay(&mut qm, &["p"]);
        let current = autoplay(&mut qm, &["x"]);
        let pending = autoplay(&mut qm, &["y", "z"]);
        let _ = qm.reposition_to_index(Some(2));

        let (removed, _effect) = qm.clear_pending_autoplay();

        assert_eq!(removed, pending);
        assert_eq!(ids_of(&qm), vec!["a", "p", "x"]);
        assert_eq!(qm.current_index(), Some(2), "x still plays");
        assert_eq!(qm.entry_id_at(2), Some(current[0]));
        assert!(
            qm.is_autoplay_entry(played[0]),
            "a played row keeps its mark"
        );
        assert_queue_invariants(&qm, "after clearing pending autoplay rows");

        let (removed, _effect) = qm.clear_pending_autoplay();
        assert!(removed.is_empty(), "nothing left to clear");
    }

    #[test]
    fn a_user_append_goes_ahead_of_the_pending_autoplay_rows() {
        let (mut qm, _t) =
            make_test_manager(vec![make_test_song("a"), make_test_song("b")], Some(0));
        let marked = autoplay(&mut qm, &["x", "y"]);

        let first = user_add(&mut qm, &["u1", "u2"]);
        assert_eq!(ids_of(&qm), vec!["a", "b", "u1", "u2", "x", "y"]);
        assert_eq!(first, qm.entry_id_at(2), "the first new row's id");
        let _ = user_add(&mut qm, &["v"]);
        assert_eq!(
            ids_of(&qm),
            vec!["a", "b", "u1", "u2", "v", "x", "y"],
            "in order"
        );
        assert_eq!(qm.pending_autoplay_entries(), marked, "still pending, last");
        assert_eq!(qm.current_index(), Some(0), "the cursor stays on a");
        assert_queue_invariants(&qm, "after a user append ahead of autoplay rows");

        // Playing an autoplay row: what the user adds plays right after it.
        let _ = qm.reposition_to_index(Some(5));
        let _ = user_add(&mut qm, &["w"]);
        assert_eq!(ids_of(&qm), vec!["a", "b", "u1", "u2", "v", "x", "w", "y"]);
    }

    #[test]
    fn a_user_append_lands_at_the_end_without_a_pending_tail_or_under_shuffle() {
        // No autoplay rows.
        let (mut qm, _t) =
            make_test_manager(vec![make_test_song("a"), make_test_song("b")], Some(0));
        let _ = user_add(&mut qm, &["u"]);
        assert_eq!(ids_of(&qm), vec!["a", "b", "u"]);

        // The autoplay rows are not the tail: a user row follows them.
        let (mut qm, _t) = make_test_manager(vec![make_test_song("a")], Some(0));
        let _ = autoplay(&mut qm, &["x"]);
        qm.queue.shuffle = true;
        let _ = user_add(&mut qm, &["u"]);
        qm.queue.shuffle = false;
        let _ = user_add(&mut qm, &["v"]);
        assert_eq!(ids_of(&qm), vec!["a", "x", "u", "v"]);

        // Under shuffle, with a pending tail: a plain append.
        let (mut qm, _t) =
            make_test_manager(vec![make_test_song("a"), make_test_song("b")], Some(0));
        let _ = autoplay(&mut qm, &["x", "y"]);
        let _ = qm.toggle_shuffle();
        let _ = user_add(&mut qm, &["u"]);
        assert_eq!(ids_of(&qm).last().map(String::as_str), Some("u"));

        // No current row: a plain append.
        let (mut qm, _t) = make_test_manager(vec![make_test_song("a")], None);
        let _ = autoplay(&mut qm, &["x"]);
        let _ = user_add(&mut qm, &["u"]);
        assert_eq!(ids_of(&qm), vec!["a", "x", "u"]);

        // The cursor on the last autoplay row: nothing pending, so the end.
        let (mut qm, _t) = make_test_manager(vec![make_test_song("a")], Some(0));
        let _ = autoplay(&mut qm, &["x"]);
        let _ = qm.reposition_to_index(Some(1));
        let _ = user_add(&mut qm, &["u"]);
        assert_eq!(ids_of(&qm), vec!["a", "x", "u"]);
    }

    #[tokio::test]
    async fn a_user_append_behind_the_next_song_keeps_the_prepared_track() {
        let (mut qm, _t) =
            make_test_manager(vec![make_test_song("a"), make_test_song("b")], Some(0));
        let _ = autoplay(&mut qm, &["x"]);
        let effect = qm.enqueue_songs(vec![make_test_song("u")]).effect;
        assert!(
            !effect_resets_the_next_track(effect).await,
            "b is still next"
        );

        let (mut qm, _t) = make_test_manager(vec![make_test_song("a")], Some(0));
        let _ = autoplay(&mut qm, &["x"]);
        let effect = qm.enqueue_songs(vec![make_test_song("u")]).effect;
        assert!(
            effect_resets_the_next_track(effect).await,
            "u goes in right after the playing row, ahead of x"
        );
    }

    #[test]
    fn the_autoplay_trail_is_the_history_then_the_play_order_from_the_cursor() {
        let (mut qm, _t) = make_test_manager(["a", "b", "c"].map(make_test_song).into(), Some(1));
        qm.add_to_history(make_test_song("h"), None);
        let marked = autoplay(&mut qm, &["x"]);
        let trail: Vec<(&str, bool)> = qm
            .autoplay_trail()
            .iter()
            .map(|t| (t.song.id.as_str(), t.autoplay))
            .collect();
        assert_eq!(
            trail,
            vec![("h", false), ("b", false), ("c", false), ("x", true)],
            "a sits before the cursor and is not in the history"
        );
        let _ = qm.reposition_to_index(Some(3));
        qm.add_to_history(make_test_song("x"), Some(marked[0]));
        let _ = qm.reposition_to_index(None);
        let trail: Vec<(&str, bool)> = qm
            .autoplay_trail()
            .iter()
            .map(|t| (t.song.id.as_str(), t.autoplay))
            .collect();
        assert_eq!(trail, vec![("h", false), ("x", true)], "history alone");
        let heard = qm.queued_or_heard_song_ids();
        assert!(heard.contains("h") && heard.contains("a") && heard.contains("x"));
    }

    /// After the queue ran out (no current row), a batch goes at the end of
    /// the play order in its own sequence, shuffle or not; with a current
    /// row under shuffle it still lands at random slots after the cursor.
    #[test]
    fn a_batch_after_a_run_out_sits_at_the_tail_of_the_play_order_in_sequence() {
        for shuffle in [false, true] {
            let songs: Vec<Song> = (0..8).map(|i| make_test_song(&format!("p{i}"))).collect();
            let (mut qm, _t) = make_test_manager(songs, Some(0));
            if shuffle {
                let _ = qm.toggle_shuffle();
            }
            let _ = qm.reposition_to_index(None);
            let played_order: Vec<usize> = qm.get_queue().order.to_vec();

            let marked = autoplay(&mut qm, &["x", "y", "z"]);

            let order = qm.get_queue().order.to_vec();
            assert_eq!(
                &order[..8],
                &played_order[..],
                "the played order is untouched"
            );
            let tail: Vec<u64> = order[8..]
                .iter()
                .filter_map(|&row| qm.entry_id_at(row))
                .collect();
            assert_eq!(
                tail, marked,
                "the batch, in its own sequence (shuffle {shuffle})"
            );
            assert_queue_invariants(&qm, "after a batch with no current row");
        }
    }
}
