//! Canonical artwork-prefetch helpers shared by the per-view update handlers.
//!
//! Extracted from `components` as the one cohesive, path-reached unit in that
//! module (its other helpers are `Nokkvi` methods that resolve by type, not
//! path). These are the single authoritative implementation of slot-list
//! artwork prefetch — views call them via the `components::` re-export instead
//! of inline loops. The version-aware [`should_refetch`] gate (N17) is the
//! shared dedup core every surface routes through, and every planner also
//! skips the ids in `album_art_pending` (the in-flight set): the viewport
//! prefetch re-runs on every scroll step, and a gate on arrived thumbnails
//! alone re-requested every thumbnail still on its way per step. The
//! planners return `(queued_ids, tasks)`; the caller inserts the ids into
//! `album_art_pending`, and the loaded handlers release them on every
//! outcome.
use std::collections::{HashMap, HashSet};

use iced::Task;
use nokkvi_data::{
    backend::{
        albums::{AlbumUIViewData, AlbumsService},
        queue::QueueSongUIViewData,
    },
    types::{
        image_info::{ArtistMini, artwork_version},
        player_settings::TrackArtwork,
        song::SongCover,
    },
    utils::artwork_url::THUMBNAIL_SIZE,
};

use crate::{
    app_message::{ArtworkMessage, Message, MiniArt},
    state::ArtworkState,
    views::expansion::{ExpansionState, SlotListEntry},
    widgets::{SlotListView, slot_list::SlotRows},
};

/// The read side of the thumbnail dedup, borrowed from [`ArtworkState`] for
/// one planning pass: what is warm (and at which version), what failed, and
/// what is on its way. The planners return the ids they queue; the caller
/// drops the gate (it borrows `album_art`) and claims them in
/// `album_art_pending`.
pub(crate) struct ArtworkGate<'a> {
    cached: HashSet<&'a String>,
    versions: &'a HashMap<String, Option<String>>,
    failed: &'a HashMap<String, Option<String>>,
    pending: &'a HashSet<String>,
}

impl<'a> ArtworkGate<'a> {
    pub(crate) fn new(artwork: &'a ArtworkState) -> Self {
        Self {
            cached: artwork.album_art.iter().map(|(k, _)| k).collect(),
            versions: &artwork.album_art_versions,
            failed: &artwork.failed_art,
            pending: &artwork.album_art_pending,
        }
    }

    /// Whether `id` at `version` needs a fetch: a version-aware miss
    /// ([`should_refetch`]) that no earlier pass already has on its way.
    pub(crate) fn needs_fetch(&self, id: &String, version: &Option<String>) -> bool {
        should_refetch(&self.cached, self.versions, self.failed, id, version)
            && !self.pending.contains(id)
    }
}

/// Version-aware prefetch dedup gate (N17) with a negative-cache short-circuit.
///
/// The version is opaque: the album-coherent surfaces pass
/// `artwork_version` (the image hash on Navidrome 0.64+, else `updated_at`);
/// "`updated_at`" below stands for whichever it is.
///
/// Returns `true` when an album's 80px thumbnail should be (re-)fetched:
/// - the slot is warmed but the recorded `updated_at` differs from the one the
///   current URL carries — i.e. the server-side cover changed; OR
/// - the slot was never warmed (`id` absent from `album_art`) AND `id` is not in
///   the negative cache at the current version.
///
/// `cached_ids` are the live `album_art` keys; `versions` is the sibling
/// `album_art_versions` map; `failed` is the `failed_art` negative cache
/// (`id -> the updated_at that returned no image`). Checking `album_art`
/// membership (not just the version map) guards the documented eviction skew:
/// `album_art` evicts silently at capacity, so a stale version entry whose
/// handle is gone must still count as a miss. The negative-cache check is
/// version-aware too: a changed `updated_at` re-attempts a previously-dead id.
pub(crate) fn should_refetch(
    cached_ids: &HashSet<&String>,
    versions: &HashMap<String, Option<String>>,
    failed: &HashMap<String, Option<String>>,
    id: &String,
    updated_at: &Option<String>,
) -> bool {
    // A caller with no version to offer (the passive surfaces' constant `None`,
    // [`passive_artwork_version`]) cannot say the cover changed, so whatever is
    // on record stands: a warm slot stays warm and a recorded failure stays
    // failed. Comparing its `None` against the hash an album view recorded
    // made the two disagree on every pass, and each switch between Albums and
    // the Queue fetched every shared thumbnail again.
    let Some(version) = updated_at else {
        return !cached_ids.contains(id) && !failed.contains_key(id);
    };
    if cached_ids.contains(id) {
        // Warmed: refetch only when the recorded version no longer matches.
        return versions.get(id).and_then(Option::as_ref) != Some(version);
    }
    // Handle absent (never warmed, or evicted). Re-fetch UNLESS this id already
    // failed at THIS exact version — a known-dead cover must not be re-queued on
    // every scroll/resize. A changed updated_at (server cover added) bypasses the
    // negative entry, mirroring the version branch; logout and a user "Refresh
    // Artwork" also drop the entry.
    failed.get(id).and_then(Option::as_ref) != Some(version)
}

/// The album-coherent version that the PASSIVE 80px-thumbnail surfaces (queue,
/// song-mini, similar, playlist editor) feed into the album_id-keyed
/// [`should_refetch`] gate.
///
/// Those rows only carry a PER-SONG `updated_at` (`Song.updated_at`, a
/// per-mediafile timestamp) — not an album cover version. Feeding that per-song
/// value into the album_id-keyed `album_art_versions` map makes the recorded
/// version oscillate across a single album's tracks, so the gate keeps missing
/// and re-puts identical bytes (a fresh `Handle::from_bytes` texture → flicker).
///
/// Returning a constant `None` makes the recorded version album-coherent: every
/// track of one album maps to the same value, so once an album slot is warm the
/// gate stays warm (until `album_art` evicts, where the membership branch still
/// forces a correct re-warm). The argument is taken (and ignored) so the call
/// sites read as "we deliberately drop the per-song timestamp here".
///
/// N17 (server cover-change invalidation) is retained on the Albums view and
/// the Artists/Genres expansion paths, which pass the album's artwork version
/// ([`album_prefetch_entry`]) and do not route through this helper.
pub(crate) fn passive_artwork_version(_per_song_updated_at: &Option<String>) -> Option<String> {
    None
}

/// Generate artwork prefetch tasks for a slot list viewport.
///
/// This is the single authoritative implementation of artwork prefetching.
/// All slot-list-based views should use this instead of inline loops.
///
/// The `extract_id_url` closure returns `(album_id, version, url)`: the
/// `version` feeds the version-aware [`should_refetch`] gate so a changed
/// server cover re-fetches even when the bare id is already cached (N17).
/// Returns `(queued_ids, tasks)`; the caller inserts the ids into
/// `album_art_pending` (`handle_artwork_loaded` releases them).
///
/// The album-coherent surfaces (Albums view, Artists/Genres expansion) pass the
/// album's artwork version here ([`album_prefetch_entry`]: the image hash on
/// Navidrome 0.64+, else `updated_at`), keeping live cover invalidation. The PASSIVE
/// surfaces (queue, playlist editor) only carry a per-song `updated_at`, which
/// would oscillate this album_id-keyed gate; they pass
/// [`passive_artwork_version`] (a constant `None`) instead, so they use id-only
/// dedup and re-warm the current cover on the next cold load.
pub(crate) fn prefetch_album_artwork_tasks<F, T>(
    slot_list: &SlotListView,
    items: &[T],
    gate: &ArtworkGate<'_>,
    albums_vm: AlbumsService,
    extract_id_url: F,
) -> (Vec<String>, Vec<Task<Message>>)
where
    F: Fn(&T) -> (String, Option<String>, String),
{
    let planned = plan_album_artwork_fetches(slot_list, items, gate, extract_id_url);
    let queued_ids = planned.iter().map(|(id, _, _)| id.clone()).collect();
    let tasks = planned
        .into_iter()
        .map(|(id, updated_at, url)| {
            let vm = albums_vm.clone();
            Task::perform(
                async move {
                    let art = MiniArt::from_fetch(vm.fetch_artwork_by_url(&url).await);
                    (id, updated_at, art)
                },
                |(id, updated_at, art)| {
                    Message::Artwork(ArtworkMessage::Loaded(id, updated_at, art))
                },
            )
        })
        .collect();
    (queued_ids, tasks)
}

/// The `(id, version, url)` fetches [`prefetch_album_artwork_tasks`] would
/// dispatch for this viewport, in prefetch order: the pure planning half,
/// so the gate is testable without an `AlbumsService`.
pub(crate) fn plan_album_artwork_fetches<F, T>(
    slot_list: &SlotListView,
    items: &(impl SlotRows<T> + ?Sized),
    gate: &ArtworkGate<'_>,
    extract_id_url: F,
) -> Vec<(String, Option<String>, String)>
where
    F: Fn(&T) -> (String, Option<String>, String),
{
    let total = items.row_count();
    if total == 0 {
        return Vec::new();
    }

    let mut already_queued = HashSet::new();

    slot_list
        .cover_indices(total)
        .filter_map(|idx| items.row(idx))
        .filter_map(|item| {
            let (id, updated_at, url) = extract_id_url(item);
            // Nothing to fetch for an empty id/URL (e.g. a queue song with no
            // album_id). Skip the no-op fetch — matches the quad path's
            // id.is_empty() guard and the song variant's None-skip. Otherwise
            // fetch_artwork_by_url returns a deterministic "empty url" error that
            // classifies as Transient (not a NonImageResponse), so it is never
            // negatively cached and re-queues on every viewport pass.
            if id.is_empty() || url.is_empty() {
                return None;
            }
            // Skip if version-warm (id cached AND recorded version matches),
            // still on its way from an earlier pass, or already queued in
            // this batch; a changed updated_at is a miss.
            if !gate.needs_fetch(&id, &updated_at) || already_queued.contains(&id) {
                None
            } else {
                already_queued.insert(id.clone());
                Some((id, updated_at, url))
            }
        })
        .collect()
}

/// The `(id, version, url)` prefetch entry for one album row, shared by the
/// Albums view, expansion children and Harbour's album shelves. The version
/// is the album's image hash when the server sends one, else `updated_at`
/// (`artwork_version`), matching the version in its `artwork_url`.
pub(crate) fn album_prefetch_entry(album: &AlbumUIViewData) -> (String, Option<String>, String) {
    (
        album.id.clone(),
        artwork_version(&album.image, album.updated_at.as_deref()),
        album.artwork_url.clone(),
    )
}

/// Fetch one artist's 80px thumbnail into `album_art[id]`, recording the
/// entry's version beside it: the server's `ar-{id}` cover, or the poster
/// for an artist with no image of its own, shrunk to thumbnail size off the
/// UI thread ([`shrink_poster`]). Shared by every artist surface (the
/// Artists view, Harbour, the search rows), so all of them request the same
/// picture and record the same version.
pub(crate) fn artist_mini_task(albums_vm: AlbumsService, mini: ArtistMini) -> Task<Message> {
    Task::perform(
        async move {
            let ArtistMini {
                id,
                version,
                poster,
            } = mini;
            let art = match poster {
                // The poster link passes through the URL builder untouched.
                Some(link) => match albums_vm
                    .fetch_album_artwork(&link, Some(THUMBNAIL_SIZE), None)
                    .await
                {
                    Ok(bytes) => tokio::task::spawn_blocking(move || shrink_poster(&bytes))
                        .await
                        .ok()
                        .flatten()
                        .map_or(MiniArt::Missing, MiniArt::Loaded),
                    Err(e) => MiniArt::from_fetch(Err(e)),
                },
                None => MiniArt::from_fetch(
                    albums_vm
                        .fetch_album_artwork(
                            &format!("ar-{id}"),
                            Some(THUMBNAIL_SIZE),
                            version.as_deref(),
                        )
                        .await,
                ),
            };
            (id, version, art)
        },
        |(id, version, art)| Message::Artwork(ArtworkMessage::Loaded(id, version, art)),
    )
}

/// An artist's outside poster (250 px to full size) shrunk to fit the 80px
/// thumbnail square, so it costs what every other thumbnail costs on the
/// GPU (about 25 KB) instead of up to a few MB for a 46 px square. `None`
/// when the bytes don't decode, which the caller negative-caches at the
/// poster's link. Runs on a blocking thread.
pub(crate) fn shrink_poster(bytes: &[u8]) -> Option<iced::widget::image::Handle> {
    let shrunk = image::load_from_memory(bytes)
        .ok()?
        .thumbnail(THUMBNAIL_SIZE, THUMBNAIL_SIZE)
        .to_rgba8();
    let (width, height) = shrunk.dimensions();
    Some(iced::widget::image::Handle::from_rgba(
        width,
        height,
        shrunk.into_raw(),
    ))
}

/// Generate song artwork prefetch tasks for a slot list viewport.
///
/// Variant of `prefetch_album_artwork_tasks` for rows fetched by their cover
/// key rather than a prebuilt URL. Generic over the slice element type —
/// Songs page passes `SongUIViewData`, Similar page passes raw `Song`. The
/// `cover_key` closure returns `(key, version)`: the song's
/// [`SongCover::cover_key`] (its album id, or its own `mf-` cover under
/// Track Artwork's Own Cover), and `version` feeds both the dedup gate and
/// the fetch URL's `_u=` cache-buster.
///
/// These are PASSIVE song-mini surfaces (Songs page, Similar page): their rows
/// carry only a per-song `updated_at`, which would oscillate an album-keyed
/// gate, so they pass [`passive_artwork_version`] (a constant `None`) for the
/// version. Id-only dedup is used here; the current cover is re-warmed on the
/// next cold load. A `None` version also yields the documented empty-`_u=` URL
/// shape, which still returns the current cover (there is no client-side
/// artwork response cache). Dispatches
/// `Message::Artwork(ArtworkMessage::SongMiniLoaded)`, which releases the
/// `album_art_pending` claim the caller makes with the returned ids.
pub(crate) fn prefetch_song_artwork_tasks<T, F>(
    slot_list: &SlotListView,
    songs: &[T],
    gate: &ArtworkGate<'_>,
    albums_vm: AlbumsService,
    cover_key: F,
) -> (Vec<String>, Vec<Task<Message>>)
where
    F: Fn(&T) -> Option<(&str, Option<String>)>,
{
    song_mini_tasks(
        plan_song_artwork_fetches(slot_list, songs, gate, cover_key),
        albums_vm,
    )
}

/// [`prefetch_song_artwork_tasks`] for `songs` alone, wherever they stand: those
/// on show under an open playlist ([`children_on_show`]).
pub(crate) fn song_cover_tasks<'s, T: 's, F>(
    songs: impl IntoIterator<Item = &'s T>,
    gate: &ArtworkGate<'_>,
    albums_vm: AlbumsService,
    cover_key: F,
) -> (Vec<String>, Vec<Task<Message>>)
where
    F: Fn(&T) -> Option<(&str, Option<String>)>,
{
    song_mini_tasks(plan_song_covers(songs, gate, cover_key), albums_vm)
}

/// The open parent's own rows that a list has on show, and as many again on
/// either side: those whose covers are worth asking for, however many there are
/// (a playlist can hold 10 000 songs). None in slots, or with nothing open.
pub(crate) fn children_on_show<'a, P, C: Clone>(
    slot_list: &SlotListView,
    expansion: &'a ExpansionState<C>,
    parents: &'a [P],
    id: impl Fn(&P) -> &str + 'a,
) -> impl Iterator<Item = &'a C> + 'a {
    let shown = slot_list
        .list()
        .map_or(0..0, |list| list.viewport().visible_items());
    let more = shown.len();
    let window = shown.start.saturating_sub(more)..shown.end + more;
    expansion
        .rows_at(window, parents, id)
        .filter_map(|row| match row {
            SlotListEntry::Child(child, _) => Some(child),
            SlotListEntry::Parent(_) => None,
        })
}

/// The `(cover key, version)` fetches [`prefetch_song_artwork_tasks`] would
/// dispatch for this viewport, in prefetch order: the pure planning half.
pub(crate) fn plan_song_artwork_fetches<T, F>(
    slot_list: &SlotListView,
    songs: &(impl SlotRows<T> + ?Sized),
    gate: &ArtworkGate<'_>,
    cover_key: F,
) -> Vec<(String, Option<String>)>
where
    F: Fn(&T) -> Option<(&str, Option<String>)>,
{
    let total = songs.row_count();
    if total == 0 {
        return Vec::new();
    }
    let shown = slot_list
        .cover_indices(total)
        .filter_map(|idx| songs.row(idx));
    plan_song_covers(shown, gate, cover_key)
}

/// The fetches for the covers of `songs`, each key once.
fn plan_song_covers<'s, T: 's, F>(
    songs: impl IntoIterator<Item = &'s T>,
    gate: &ArtworkGate<'_>,
    cover_key: F,
) -> Vec<(String, Option<String>)>
where
    F: Fn(&T) -> Option<(&str, Option<String>)>,
{
    let mut already_queued = HashSet::new();

    songs
        .into_iter()
        .filter_map(|song| {
            cover_key(song).and_then(|(id, updated_at)| {
                let id = id.to_owned();
                if id.is_empty()
                    || !gate.needs_fetch(&id, &updated_at)
                    || already_queued.contains(&id)
                {
                    None
                } else {
                    already_queued.insert(id.clone());
                    Some((id, updated_at))
                }
            })
        })
        .collect()
}

/// The `(cover key, version)` a song row's thumbnail is planned under in
/// [`prefetch_song_artwork_tasks`]: its [`SongCover::cover_key`] for `mode`,
/// at the passive surfaces' id-only version ([`passive_artwork_version`] of
/// the row's per-song `updated_at`).
pub(crate) fn song_cover_entry<'a, S: SongCover>(
    song: &'a S,
    updated_at: &Option<String>,
    mode: TrackArtwork,
) -> Option<(&'a str, Option<String>)> {
    song.cover_key(mode)
        .map(|key| (key, passive_artwork_version(updated_at)))
}

/// Dispatch planned `(cover key, version)` 80px fetches by key: an album id
/// (`fetch_album_artwork` adds the `al-` prefix) or a song's own `mf-` cover.
/// Each lands as `SongMiniLoaded`, which releases the claim the caller makes
/// with the returned ids.
fn song_mini_tasks(
    planned: Vec<(String, Option<String>)>,
    albums_vm: AlbumsService,
) -> (Vec<String>, Vec<Task<Message>>) {
    let queued_ids = planned.iter().map(|(id, _)| id.clone()).collect();
    let tasks = planned
        .into_iter()
        .map(|(id, updated_at)| {
            let vm = albums_vm.clone();
            Task::perform(
                async move {
                    let art = MiniArt::from_fetch(
                        vm.fetch_album_artwork(&id, Some(THUMBNAIL_SIZE), updated_at.as_deref())
                            .await,
                    );
                    (id, updated_at, art)
                },
                |(id, updated_at, art)| {
                    Message::Artwork(ArtworkMessage::SongMiniLoaded(id, updated_at, art))
                },
            )
        })
        .collect();
    (queued_ids, tasks)
}

/// The queue's and the playlist editor's row thumbnails for one viewport,
/// planned ([`plan_queue_row_minis`]) and dispatched. Returns
/// `(queued_ids, tasks)` like the other planners.
pub(crate) fn queue_row_artwork_tasks(
    slot_list: &SlotListView,
    rows: &(impl SlotRows<QueueSongUIViewData> + ?Sized),
    gate: &ArtworkGate<'_>,
    albums_vm: AlbumsService,
    mode: TrackArtwork,
) -> (Vec<String>, Vec<Task<Message>>) {
    let QueueRowMinis { by_url, by_key } = plan_queue_row_minis(slot_list, rows, gate, mode);
    let mut queued: Vec<String> = by_url.iter().map(|(id, _, _)| id.clone()).collect();
    let mut tasks: Vec<Task<Message>> = by_url
        .into_iter()
        .map(|(id, updated_at, url)| {
            let vm = albums_vm.clone();
            Task::perform(
                async move {
                    let art = MiniArt::from_fetch(vm.fetch_artwork_by_url(&url).await);
                    (id, updated_at, art)
                },
                |(id, updated_at, art)| {
                    Message::Artwork(ArtworkMessage::Loaded(id, updated_at, art))
                },
            )
        })
        .collect();
    let (own_queued, own_tasks) = song_mini_tasks(by_key, albums_vm);
    queued.extend(own_queued);
    tasks.extend(own_tasks);
    (queued, tasks)
}

/// A queue or playlist-editor viewport's thumbnail fetches, split by how
/// each is fetched ([`plan_queue_row_minis`]).
#[derive(Debug)]
pub(crate) struct QueueRowMinis {
    /// `(album id, version, url)`: rows keyed by their album, through the
    /// row's prebuilt `artwork_url`.
    pub by_url: Vec<(String, Option<String>, String)>,
    /// `(own cover key, version)`: rows keyed by their own `mf-` cover,
    /// fetched by that key.
    pub by_key: Vec<(String, Option<String>)>,
}

/// Plan the queue's or the playlist editor's row thumbnails under `mode`.
/// A row keyed by its album (every row under Album Cover, one without its
/// own art under Own Cover) goes through its prebuilt URL, exactly as before
/// Track Artwork; a row keyed by its own cover goes by that key. The two key
/// spaces never meet (album ids vs `mf-` ids), so the halves can't plan one
/// cover twice. Every version is [`passive_artwork_version`]'s `None`.
pub(crate) fn plan_queue_row_minis(
    slot_list: &SlotListView,
    rows: &(impl SlotRows<QueueSongUIViewData> + ?Sized),
    gate: &ArtworkGate<'_>,
    mode: TrackArtwork,
) -> QueueRowMinis {
    // The row's own cover when `mode` shows it; `None` keys it by album.
    fn own_key(row: &QueueSongUIViewData, mode: TrackArtwork) -> Option<&str> {
        row.own_cover().filter(|_| mode == TrackArtwork::OwnCover)
    }
    let by_url = plan_album_artwork_fetches(slot_list, rows, gate, |row| {
        if own_key(row, mode).is_some() {
            // Fetched by key below; an empty id plans nothing here.
            (String::new(), None, String::new())
        } else {
            (
                row.album_id.clone(),
                passive_artwork_version(&row.updated_at),
                row.artwork_url.clone(),
            )
        }
    });
    let by_key = plan_song_artwork_fetches(slot_list, rows, gate, |row| {
        own_key(row, mode).map(|key| (key, passive_artwork_version(&row.updated_at)))
    });
    QueueRowMinis { by_url, by_key }
}

/// Generate 80px quad-tile prefetch tasks for a slot list viewport.
///
/// Variant of [`prefetch_album_artwork_tasks`] for rows that render a 2×2
/// quad of album covers (playlists, genres): each viewport item contributes
/// its first `QUAD_TILE_COUNT` distinct `artwork_album_ids` instead of a
/// single id.
/// Tiles are fetched by bare album id at `THUMBNAIL_SIZE` — the same
/// album-id-keyed URL shape the queue's song minis use — and land via
/// `ArtworkMessage::Loaded` in the shared `album_art` LRU, so tiles warmed by
/// any other surface are reused for free.
///
/// Dedup is strictly membership-based, on purpose:
/// - `cached_ids` membership (never the version map — a quad re-dispatch must
///   not treat an album-coherent `Some(updated_at)` entry as a miss and stomp
///   it back to `None`, which would ping-pong fetches against the Albums
///   view's version-aware gate);
/// - `pending_ids` in-flight gate (this prefetch re-fires on every scroll
///   step and collage event, so without it a cold viewport would duplicate
///   every still-loading request per step). Returned queued ids must be
///   inserted into that set by the caller; `handle_artwork_loaded` releases
///   them.
///
/// Fetches go through the retry wrapper: quad tiles have no scroll-refetch
/// guarantee on a stationary viewport, so a single throttled request must
/// not pin a row to its single-mini fallback until the next dispatch.
///
/// Items whose `artwork_album_ids` are still unresolved contribute nothing;
/// the `CollageAlbumIdsLoaded` / `CollageLoaded` handlers re-dispatch this
/// prefetch once ids land.
///
/// Returns `(queued_ids, tasks)` — the collage-loader convention.
pub(crate) fn prefetch_quad_album_artwork_tasks<T, F>(
    slot_list: &SlotListView,
    items: &[T],
    cached_ids: &HashSet<&String>,
    failed: &HashMap<String, Option<String>>,
    pending_ids: &HashSet<String>,
    albums_vm: AlbumsService,
    extract_album_ids: F,
) -> (Vec<String>, Vec<Task<Message>>)
where
    F: Fn(&T) -> &[String],
{
    use crate::services::collage_artwork::QUAD_TILE_COUNT;

    let total = items.len();
    if total == 0 {
        return (Vec::new(), Vec::new());
    }

    let mut queued_ids: Vec<String> = Vec::new();
    let mut already_queued: HashSet<String> = HashSet::new();
    let mut tasks: Vec<Task<Message>> = Vec::new();

    for idx in slot_list.prefetch_indices(total) {
        let Some(item) = items.get(idx) else { continue };
        for id in extract_album_ids(item).iter().take(QUAD_TILE_COUNT) {
            if id.is_empty()
                || already_queued.contains(id)
                || cached_ids.contains(id)
                || pending_ids.contains(id)
                || failed.contains_key(id)
            {
                continue;
            }
            already_queued.insert(id.clone());
            queued_ids.push(id.clone());
            let vm = albums_vm.clone();
            let id = id.clone();
            tasks.push(Task::perform(
                async move {
                    let art = MiniArt::from_fetch(
                        vm.fetch_album_artwork_with_retry(&id, Some(THUMBNAIL_SIZE), None)
                            .await,
                    );
                    (id, art)
                },
                |(id, art)| Message::Artwork(ArtworkMessage::Loaded(id, None, art)),
            ));
        }
    }

    (queued_ids, tasks)
}

/// Non-slot-list sibling of [`prefetch_quad_album_artwork_tasks`]: fetch quad
/// tiles for a flat set of album ids that is NOT viewport-driven (the Harbour
/// playlist shelf has no `SlotListView`). Same membership-based dedup
/// (`cached_ids` / `pending_ids` / `failed`), same retry-wrapped
/// `fetch_album_artwork_with_retry` at `THUMBNAIL_SIZE`, same `(queued_ids,
/// tasks)` return convention — the caller inserts `queued_ids` into
/// `album_art_pending` and `handle_artwork_loaded` releases them.
///
/// `album_ids_per_item` yields each item's ordered album ids; only the first
/// `QUAD_TILE_COUNT` of each are taken (a quad needs at most four).
pub(crate) fn quad_album_artwork_tasks_for_ids<'a, I>(
    cached_ids: &HashSet<&String>,
    failed: &HashMap<String, Option<String>>,
    pending_ids: &HashSet<String>,
    albums_vm: AlbumsService,
    album_ids_per_item: I,
) -> (Vec<String>, Vec<Task<Message>>)
where
    I: IntoIterator<Item = &'a [String]>,
{
    use crate::services::collage_artwork::QUAD_TILE_COUNT;

    let mut queued_ids: Vec<String> = Vec::new();
    let mut already_queued: HashSet<String> = HashSet::new();
    let mut tasks: Vec<Task<Message>> = Vec::new();

    for ids in album_ids_per_item {
        for id in ids.iter().take(QUAD_TILE_COUNT) {
            if id.is_empty()
                || already_queued.contains(id)
                || cached_ids.contains(id)
                || pending_ids.contains(id)
                || failed.contains_key(id)
            {
                continue;
            }
            already_queued.insert(id.clone());
            queued_ids.push(id.clone());
            let vm = albums_vm.clone();
            let id = id.clone();
            tasks.push(Task::perform(
                async move {
                    let art = MiniArt::from_fetch(
                        vm.fetch_album_artwork_with_retry(&id, Some(THUMBNAIL_SIZE), None)
                            .await,
                    );
                    (id, art)
                },
                |(id, art)| Message::Artwork(ArtworkMessage::Loaded(id, None, art)),
            ));
        }
    }

    (queued_ids, tasks)
}

/// Fan-out 80px album artwork fetches for albums newly delivered into a
/// view's expansion children (Artists→Album, Genres→Album). Skips ids
/// already in the cache; each surviving id dispatches an
/// `ArtworkMessage::Loaded` so the centralized `handle_artwork_loaded`
/// arm puts the handle into `album_art` exactly the way Albums view does.
///
/// Callers pass [`album_prefetch_entry`] triples `(id, version, artwork_url)` —
/// the URL is pre-built by `AlbumUIViewData::from_album` from `album.cover_art`
/// (with `album.id` as fallback). For albums whose artwork lives on a
/// media file (`cover_art = "mf-…"`) this matters — passing only the
/// album id would build the wrong URL and the fetch would return empty. The
/// version is forwarded into the `Loaded` message so the recorded
/// `album_art_versions` entry matches the URL's version (N17).
///
/// Each fetch goes through `fetch_artwork_by_url_with_retry` (3 attempts,
/// 100 ms / 200 ms backoff). Without retries, large expansions (e.g. a
/// genre with 150+ albums) reliably drop 1–2 thumbnails because
/// Navidrome's `getCoverArt` throttle middleware rejects requests that
/// exceed its in-flight backlog cap. Genre/artist expansions have no
/// scroll-triggered re-fetch path, so a single dropped fetch leaves a
/// permanently-blank slot until the next expansion.
///
/// The gate's in-flight set matters here: a genre's expansion children lead
/// with the SAME albums its row quad is warming (both derive from the
/// name-ASC `/api/album` listing), and FocusAndExpand fires the quad dispatch
/// and the expansion fan-out in the same event cluster — without it the
/// fan-out duplicates every quad fetch still in flight. Returns
/// `(queued_ids, tasks)`; the caller inserts the ids into that set so the
/// next pass (a Harbour re-entry, a second expansion) holds them too.
pub(crate) fn expansion_album_artwork_tasks(
    gate: &ArtworkGate<'_>,
    albums_vm: AlbumsService,
    album_ids_urls: Vec<(String, Option<String>, String)>,
) -> (Vec<String>, Vec<Task<Message>>) {
    let planned: Vec<(String, Option<String>, String)> = album_ids_urls
        .into_iter()
        .filter(|(id, updated_at, url)| {
            // An empty URL (no id, or art the server marked absent) has
            // nothing to fetch; fetching it would error Transient and
            // re-queue on every pass.
            !id.is_empty() && !url.is_empty() && gate.needs_fetch(id, updated_at)
        })
        .collect();
    let queued_ids = planned.iter().map(|(id, _, _)| id.clone()).collect();
    let tasks = planned
        .into_iter()
        .map(|(id, updated_at, url)| {
            let vm = albums_vm.clone();
            Task::perform(
                async move {
                    let art = MiniArt::from_fetch(vm.fetch_artwork_by_url_with_retry(&url).await);
                    (id, updated_at, art)
                },
                |(id, updated_at, art)| {
                    Message::Artwork(ArtworkMessage::Loaded(id, updated_at, art))
                },
            )
        })
        .collect();
    (queued_ids, tasks)
}

/// Project newly-loaded expansion children into the
/// `(id, version, artwork_url)` triples [`expansion_album_artwork_tasks`]
/// consumes (the doc comment above documents the triple contract). Shared by
/// the Artists and Genres handler prologues, which capture the triples from
/// the `AlbumsLoaded` message before the page update consumes it.
pub(crate) fn expansion_child_album_ids(
    albums: &[AlbumUIViewData],
) -> Vec<(String, Option<String>, String)> {
    albums
        .iter()
        .filter(|a| !a.artwork_url.is_empty())
        .map(album_prefetch_entry)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::expansion_child_album_ids;
    use crate::test_helpers::make_album;

    #[test]
    fn expansion_child_album_ids_maps_id_version_url_triples() {
        let mut a1 = make_album("a1", "Alpha", "Artist");
        a1.updated_at = Some("2026-01-01".to_string());
        a1.artwork_url = "http://server/art/a1".to_string();
        let mut a2 = make_album("a2", "Beta", "Artist");
        a2.artwork_url = "http://server/art/a2".to_string();

        let triples = expansion_child_album_ids(&[a1, a2]);

        assert_eq!(
            triples,
            vec![
                (
                    "a1".to_string(),
                    Some("2026-01-01".to_string()),
                    "http://server/art/a1".to_string()
                ),
                ("a2".to_string(), None, "http://server/art/a2".to_string()),
            ]
        );
    }
}
