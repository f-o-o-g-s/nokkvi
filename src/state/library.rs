//! Loaded library data buffers + per-view counts.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// Stale-drop generation for the Songs view's progressive queue load. Clones
/// share one counter: the chain's page task holds a clone, so a page fetched
/// before a newer queue replacement is dropped before it is appended, not
/// only the pages after it.
#[derive(Debug, Clone, Default)]
pub struct ProgressiveQueueGeneration(Arc<AtomicU64>);

impl ProgressiveQueueGeneration {
    pub fn current(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }

    /// Invalidate every running chain; returns the new generation.
    pub fn bump(&self) -> u64 {
        self.0.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
    }

    pub fn is_current(&self, generation: u64) -> bool {
        self.current() == generation
    }
}

/// The Songs progressive load's final queue length, tagged with the chain
/// that set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueLoadingTarget {
    pub total: usize,
    pub generation: u64,
}

/// All loaded library data vectors + counts
///
/// Groups the 6 data vectors and their associated counts that were
/// previously individual fields on Nokkvi.
///
/// Albums, artists, songs, genres, and playlists use `PagedBuffer<T>` for
/// server-side pagination. Queue stays as `Vec<T>` since it's managed
/// locally by the queue service, not paginated from the API.
#[derive(Debug, Clone, Default)]
pub struct LibraryData {
    pub albums: nokkvi_data::types::paged_buffer::PagedBuffer<
        nokkvi_data::backend::albums::AlbumUIViewData,
    >,
    pub artists: nokkvi_data::types::paged_buffer::PagedBuffer<
        nokkvi_data::backend::artists::ArtistUIViewData,
    >,
    pub songs:
        nokkvi_data::types::paged_buffer::PagedBuffer<nokkvi_data::backend::songs::SongUIViewData>,
    pub genres: nokkvi_data::types::paged_buffer::PagedBuffer<
        nokkvi_data::backend::genres::GenreUIViewData,
    >,
    pub playlists: nokkvi_data::types::paged_buffer::PagedBuffer<
        nokkvi_data::backend::playlists::PlaylistUIViewData,
    >,
    pub queue_songs: QueueRows,
    pub radio_stations: RevisedRows<nokkvi_data::types::radio_station::RadioStation>,
    /// Target count during progressive queue loading (e.g., 12036 while
    /// loading). Read it through [`Self::queue_loading_total`].
    pub queue_loading_target: Option<QueueLoadingTarget>,
    /// Generation counter for progressive queue loading. Bumped each time
    /// play-from-songs starts a new chain; stale chains self-cancel by comparing
    /// their generation against this value.
    pub progressive_queue_generation: ProgressiveQueueGeneration,
    pub counts: LibraryCounts,
}

/// Total counts for library items (used in headers)
impl LibraryData {
    /// Start a progressive load toward `total` rows: bumps the generation
    /// (stopping any running chain) and tags the target with it. Returns the
    /// chain's generation.
    pub fn start_progressive_queue_load(&mut self, total: usize) -> u64 {
        let generation = self.progressive_queue_generation.bump();
        self.queue_loading_target = Some(QueueLoadingTarget { total, generation });
        generation
    }

    /// The total for the queue header's "X of Y songs" while a progressive
    /// load is running: `None` once its chain is no longer current, so a
    /// chain stopped from an async path (a server pull) drops its count
    /// without needing a message.
    pub fn queue_loading_total(&self) -> Option<usize> {
        self.queue_loading_target
            .filter(|target| {
                self.progressive_queue_generation
                    .is_current(target.generation)
            })
            .map(|target| target.total)
    }

    /// Logout: every buffer and count belongs to the old server. The
    /// progressive-load counter is shared with any chain still running, so it
    /// is kept and bumped, not replaced: that chain's in-flight page must find
    /// itself stale, and a fresh counter would leave its clone current.
    pub fn reset_for_session(&mut self) {
        self.progressive_queue_generation.bump();
        *self = Self {
            progressive_queue_generation: self.progressive_queue_generation.clone(),
            ..Self::default()
        };
    }
}

#[derive(Debug, Clone, Default)]
pub struct LibraryCounts {
    pub albums: usize,
    pub artists: usize,
    pub genres: usize,
    pub playlists: usize,
    pub songs: usize,
}

/// Rows with a number that changes whenever they may have: a list costs a walk
/// over every row to place, so it is built again when [`Self::revision`] moves
/// and not once per message. Any mutable access counts as a change, and each
/// number is used once in the program's life, so replaced rows never pass for
/// the old ones.
#[derive(Debug, Clone)]
pub struct RevisedRows<T> {
    rows: Vec<T>,
    revision: u64,
}

/// The queue's rows.
pub(crate) type QueueRows = RevisedRows<nokkvi_data::backend::queue::QueueSongUIViewData>;

impl<T> RevisedRows<T> {
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

fn next_revision() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl<T> Default for RevisedRows<T> {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            revision: 0,
        }
    }
}

impl<T> From<Vec<T>> for RevisedRows<T> {
    fn from(rows: Vec<T>) -> Self {
        Self {
            rows,
            revision: next_revision(),
        }
    }
}

impl<T> FromIterator<T> for RevisedRows<T> {
    fn from_iter<I: IntoIterator<Item = T>>(rows: I) -> Self {
        rows.into_iter().collect::<Vec<_>>().into()
    }
}

impl<T> crate::widgets::slot_list::SlotRows<T> for RevisedRows<T> {
    fn row_count(&self) -> usize {
        self.rows.len()
    }

    fn row(&self, index: usize) -> Option<&T> {
        self.rows.get(index)
    }
}

impl<T> std::ops::Deref for RevisedRows<T> {
    type Target = Vec<T>;

    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}

impl<'a, T> IntoIterator for &'a RevisedRows<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.rows.iter()
    }
}

impl<T> IntoIterator for RevisedRows<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;

    fn into_iter(self) -> Self::IntoIter {
        self.rows.into_iter()
    }
}

impl<T> std::ops::DerefMut for RevisedRows<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.revision = next_revision();
        &mut self.rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_for_session_clears_the_data_and_stops_a_running_chain() {
        let mut library = LibraryData::default();
        library
            .queue_songs
            .push(crate::test_helpers::make_queue_song("s1", "T", "A", "Al"));
        library.counts.albums = 12;
        let chain = library.start_progressive_queue_load(500);
        // The running chain's page task holds a clone of the counter.
        let held_by_chain = library.progressive_queue_generation.clone();

        library.reset_for_session();

        assert!(library.queue_songs.is_empty());
        assert_eq!(library.counts.albums, 0);
        assert_eq!(library.queue_loading_total(), None);
        assert!(
            !held_by_chain.is_current(chain),
            "the chain's own clone sees the bump, so its next page is dropped"
        );
        assert_eq!(library.progressive_queue_generation.current(), chain + 1);
    }

    #[test]
    fn queue_rows_change_their_revision_on_a_write_and_not_on_a_read() {
        let song = || crate::test_helpers::make_queue_song("s1", "T", "A", "Al");
        let mut rows = QueueRows::from(vec![song()]);
        let loaded = rows.revision();
        assert_eq!(rows.iter().count(), 1);
        assert_eq!(rows.revision(), loaded);
        rows.push(song());
        let pushed = rows.revision();
        assert_ne!(pushed, loaded);
        assert_ne!(QueueRows::from(rows.to_vec()).revision(), pushed);
    }
}
