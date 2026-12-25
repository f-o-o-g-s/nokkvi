//! Shared collage artwork result handlers and loading helpers (genre / playlist).
//!
//! The result-handling side (`handle_collage_*_loaded`) was already unified.
//! This module also provides the _loading_ side so that `genres.rs` and
//! `playlists.rs` only need thin wrappers that supply the entity-specific
//! album-ID fetch closure.

use std::future::Future;

use iced::{Task, widget::image};

use crate::{
    Nokkvi,
    app_message::{ArtworkMessage, CollageIds, CollageTarget, Message},
    state::CollageArtworkCache,
};

/// Most collage album-id requests in flight at once, and the most ids one
/// landing message carries.
const COLLAGE_ID_REQUESTS: usize = 4;

impl Nokkvi {
    /// Returns a mutable reference to the collage artwork cache for the given target.
    pub(crate) fn collage_cache_mut(&mut self, target: CollageTarget) -> &mut CollageArtworkCache {
        match target {
            CollageTarget::Genre => &mut self.artwork.genre,
            CollageTarget::Playlist => &mut self.artwork.playlist,
        }
    }

    /// Prefetch the active playlist's "Playing From" strip cover (mini) when it
    /// isn't cached yet.
    ///
    /// On a fresh launch the playlist context is restored from settings but the
    /// collage cache is empty, so the strip has no cover until the user visits
    /// the Playlists view. This fetches a single mini keyed by the active
    /// playlist id; album ids resolve server-side (empty vec → the playlist
    /// fetcher), matching the cover the Playlists view shows. No-op when no
    /// playlist is active, its cover is already cached / in flight, or there's
    /// no live session.
    pub(crate) fn prefetch_active_playlist_cover(&mut self) -> Task<Message> {
        let Some(id) = self.active_playlist_info.as_ref().map(|ctx| ctx.id.clone()) else {
            return Task::none();
        };
        if self.artwork.playlist.mini.snapshot.contains_key(&id)
            || self.artwork.playlist.collage.snapshot.contains_key(&id)
            || self.artwork.playlist.pending.contains(&id)
        {
            return Task::none();
        }
        if self.app_service.is_none() {
            return Task::none();
        }
        // Mark in flight so a later viewport-driven load (or a second restore)
        // doesn't duplicate the fetch; cleared by `handle_collage_mini_loaded`.
        self.artwork.playlist.pending.insert(id.clone());
        self.shell_task(
            move |shell| async move {
                let (server_url, cred) = shell.auth().server_config().await;
                (id, server_url, cred)
            },
            |(id, server_url, cred)| {
                Message::Artwork(ArtworkMessage::LoadCollageMini(
                    CollageTarget::Playlist,
                    id,
                    server_url,
                    cred,
                    Vec::new(),
                ))
            },
        )
    }

    /// Viewport-window 80px prefetch for the slot rows' 2×2 quad tiles
    /// (playlists and genres — selected by `target`).
    ///
    /// Dispatched alongside the collage mini/tile loads on every
    /// viewport-driven `LoadArtwork`, and re-dispatched when album ids land
    /// late (`CollageAlbumIdsLoaded` / `CollageLoaded`) because the initial
    /// `LoadArtwork(0)` after a list load runs before the bulk id prefetch
    /// returns. Dedup-gated against `album_art` membership AND the
    /// `album_art_pending` in-flight set, so repeat dispatches over a warm or
    /// still-loading viewport add nothing.
    pub(crate) fn quad_prefetch_tasks(&mut self, target: CollageTarget) -> Vec<Task<Message>> {
        use std::collections::HashSet;

        use super::components::prefetch_quad_album_artwork_tasks;

        let Some(shell) = &self.app_service else {
            return Vec::new();
        };
        let albums_vm = shell.albums().clone();
        let cached: HashSet<&String> = self.artwork.album_art.iter().map(|(k, _)| k).collect();
        let (queued_ids, tasks) = match target {
            CollageTarget::Genre => prefetch_quad_album_artwork_tasks(
                &self.genres_page.common.slot_list,
                &self.library.genres,
                &cached,
                &self.artwork.failed_art,
                &self.artwork.album_art_pending,
                albums_vm,
                |g| g.artwork_album_ids.as_slice(),
            ),
            CollageTarget::Playlist => prefetch_quad_album_artwork_tasks(
                &self.playlists_page.common.slot_list,
                &self.library.playlists,
                &cached,
                &self.artwork.failed_art,
                &self.artwork.album_art_pending,
                albums_vm,
                |p| p.artwork_album_ids.as_slice(),
            ),
        };
        drop(cached);
        self.claim_minis(queued_ids);
        tasks
    }

    /// Snapshot the queue strip's quad identity: the first ≤4 distinct album
    /// ids of the current (unfiltered) queue, frozen into
    /// `strip_quad_album_ids`. Called when a playlist context is entered with
    /// its queue already loaded (save-queue-as-playlist, session restore with
    /// an early queue) and by `handle_queue_loaded` while the snapshot is
    /// still empty — at those moments queue order == playlist track order, so
    /// the frozen ids genuinely are the playlist's first albums. Later queue
    /// mutations (consume, sort, play-next) leave the snapshot untouched.
    /// No-op-to-empty when no playlist context is active.
    pub(crate) fn snapshot_strip_quad_ids(&mut self) {
        use crate::services::collage_artwork::first_distinct_album_ids;

        if self.active_playlist_info.is_none() {
            self.strip_quad_album_ids.clear();
            return;
        }
        self.strip_quad_album_ids =
            first_distinct_album_ids(self.library.queue_songs.iter().map(|s| s.album_id.as_str()))
                .into_iter()
                .map(str::to_string)
                .collect();
    }

    /// 80px prefetch for the queue strip's 2×2 quad tiles — the FROZEN
    /// `strip_quad_album_ids`, so prefetch and render agree on identity. Runs
    /// from `handle_queue_loaded` (after the snapshot pass): the restored
    /// viewport may sit far past the head of the queue, so the regular
    /// visible-row prefetch can miss exactly these albums. No-op when no
    /// snapshot exists or every tile is already warm / in flight.
    pub(crate) fn strip_quad_prefetch_tasks(&mut self) -> Vec<Task<Message>> {
        use super::components::expansion_album_artwork_tasks;

        if self.strip_quad_album_ids.is_empty() {
            return Vec::new();
        }
        let Some(shell) = &self.app_service else {
            return Vec::new();
        };
        let albums_vm = shell.albums().clone();

        // Reuse a contributing song's pre-built 80px URL (album-id keyed,
        // `build_song_artwork_url`) so the bytes land under the same cache
        // key the strip resolves. A frozen id whose songs have since left the
        // queue (consume mode) is skipped — its tile is either already warm
        // or the strip degrades to the single cover.
        let triples: Vec<(String, Option<String>, String)> = self
            .strip_quad_album_ids
            .iter()
            .filter(|id| {
                !self.artwork.album_art.contains(id)
                    && !self.artwork.album_art_pending.contains(*id)
            })
            .filter_map(|id| {
                self.library
                    .queue_songs
                    .iter()
                    .find(|s| &s.album_id == id)
                    .map(|s| (s.album_id.clone(), None, s.artwork_url.clone()))
            })
            .collect();

        let gate = crate::update::components::ArtworkGate::new(&self.artwork);
        let (queued, tasks) = expansion_album_artwork_tasks(&gate, albums_vm, triples);
        drop(gate);
        self.claim_minis(queued);
        tasks
    }

    /// Unified collage artwork loader for both genres and playlists.
    ///
    /// # Parameters
    /// - `target`: Genre or Playlist — determines which cache and message variant to use
    /// - `entity_id`: The genre/playlist ID to load artwork for
    /// - `server_url`, `subsonic_credential`: API auth context
    /// - `cached_album_ids`: Pre-resolved album IDs (empty → fetch via `fetch_album_ids_fn`)
    /// - `fetch_album_ids_fn`: Closure that fetches album IDs from the appropriate API service
    ///   when `cached_album_ids` is empty
    pub(crate) fn handle_load_collage_artwork<F, Fut>(
        &self,
        target: CollageTarget,
        entity_id: String,
        server_url: String,
        subsonic_credential: String,
        cached_album_ids: Vec<String>,
        fetch_album_ids_fn: F,
    ) -> Task<Message>
    where
        F: FnOnce(nokkvi_data::services::api::client::ApiClient, String, String, String) -> Fut
            + Send
            + 'static,
        Fut: Future<Output = Vec<String>> + Send,
    {
        let artwork_size = self.settings.artwork_resolution.to_size();

        self.shell_task(
            move |shell| async move {
                let auth_vm = shell.auth().clone();
                let albums_vm = shell.albums().clone();

                // Use cached album IDs if available, otherwise fetch from API
                let album_ids = if !cached_album_ids.is_empty() {
                    cached_album_ids
                } else {
                    let client = match auth_vm.get_client().await {
                        Some(c) => c,
                        None => return (entity_id, None, Vec::new(), Vec::new()),
                    };
                    fetch_album_ids_fn(
                        client,
                        server_url.clone(),
                        subsonic_credential.clone(),
                        entity_id.clone(),
                    )
                    .await
                };

                if album_ids.is_empty() {
                    return (entity_id, None, Vec::new(), Vec::new());
                }

                // Single-album special case: the 300px mini plus full-res
                // artwork as the sole tile. Every fetch uses the retry variant
                // so a single 429 from Navidrome's throttle (e.g. when a
                // scrollbar-drag settle fans out ~10× per visible item) doesn't
                // leave the slot permanently blank — see
                // `fetch_album_artwork_with_retry`.
                if album_ids.len() == 1 {
                    let full_size =
                        artwork_size.or(Some(nokkvi_data::utils::artwork_url::HIGH_RES_SIZE));
                    let only_id = album_ids[0].clone();
                    let mini_vm = albums_vm.clone();
                    let full_vm = albums_vm.clone();
                    let mini_id = only_id.clone();
                    let (mini_handle, full_res_bytes) = futures::join!(
                        async move {
                            mini_vm
                                .fetch_album_artwork_with_retry(&mini_id, Some(300), None)
                                .await
                                .ok()
                                .map(image::Handle::from_bytes)
                        },
                        async move {
                            full_vm
                                .fetch_album_artwork_with_retry(&only_id, full_size, None)
                                .await
                                .ok()
                        }
                    );

                    let mut collage_handles = Vec::new();
                    if let Some(bytes) = full_res_bytes {
                        collage_handles.push(image::Handle::from_bytes(bytes));
                    }

                    return (entity_id, mini_handle, collage_handles, album_ids);
                }

                // Multiple albums: fetch up to 9 tiles at 300px in parallel.
                // The first tile doubles as the row mini. Same retry rationale
                // as above — burst settle from one drag can dispatch ~117 tile
                // requests at once.
                let collage_tiles_futs: Vec<_> = album_ids
                    .iter()
                    .take(9)
                    .cloned()
                    .map(|id| {
                        let vm = albums_vm.clone();
                        async move {
                            vm.fetch_album_artwork_with_retry(&id, Some(300), None)
                                .await
                                .ok()
                        }
                    })
                    .collect();

                let collage_results = futures::future::join_all(collage_tiles_futs).await;
                let (mini_handle, collage_handles) = collage_handles_with_mini(collage_results);

                (entity_id, mini_handle, collage_handles, album_ids)
            },
            move |(entity_id, mini_handle, collage_handles, album_ids)| {
                Message::Artwork(ArtworkMessage::CollageLoaded(
                    target,
                    entity_id,
                    mini_handle,
                    collage_handles,
                    album_ids,
                ))
            },
        )
    }

    /// Mini-only counterpart to [`Self::handle_load_collage_artwork`] for
    /// non-centered viewport items, which only display the mini in their
    /// slot row (the 3×3 collage panel only renders for the centered
    /// item). Skipping the up-to-9 tile fetches per non-center slot drops
    /// a worst-case settle from ~250 to ~25 fetches and largely eliminates
    /// the burst that triggers Navidrome's `getCoverArt` throttle.
    pub(crate) fn handle_load_collage_mini_artwork<F, Fut>(
        &self,
        target: CollageTarget,
        entity_id: String,
        server_url: String,
        subsonic_credential: String,
        cached_album_ids: Vec<String>,
        fetch_album_ids_fn: F,
    ) -> Task<Message>
    where
        F: FnOnce(nokkvi_data::services::api::client::ApiClient, String, String, String) -> Fut
            + Send
            + 'static,
        Fut: Future<Output = Vec<String>> + Send,
    {
        self.shell_task(
            move |shell| async move {
                let auth_vm = shell.auth().clone();
                let albums_vm = shell.albums().clone();

                let album_ids = if !cached_album_ids.is_empty() {
                    cached_album_ids
                } else {
                    let client = match auth_vm.get_client().await {
                        Some(c) => c,
                        None => return (entity_id, None, Vec::new()),
                    };
                    fetch_album_ids_fn(client, server_url, subsonic_credential, entity_id.clone())
                        .await
                };

                if album_ids.is_empty() {
                    return (entity_id, None, album_ids);
                }

                let mini_handle = albums_vm
                    .fetch_album_artwork_with_retry(&album_ids[0], Some(300), None)
                    .await
                    .ok()
                    .map(image::Handle::from_bytes);

                (entity_id, mini_handle, album_ids)
            },
            move |(entity_id, mini_handle, album_ids)| {
                Message::Artwork(ArtworkMessage::CollageMiniLoaded(
                    target,
                    entity_id,
                    mini_handle,
                    album_ids,
                ))
            },
        )
    }

    /// Collage album-id prefetch for the Genres and Playlists views.
    ///
    /// Rows whose ids the cache still holds for their version get them at
    /// once; the rest are asked for nearest the centre row first (the rows on
    /// screen), [`COLLAGE_ID_REQUESTS`] at a time, and land as they arrive
    /// ([`Self::fetch_collage_ids`]). Once stored on the rows, the ids let
    /// the viewport-driven `LoadArtwork` path skip a per-item album-list
    /// roundtrip and the rows' 2x2 quads warm their tiles; mini and collage
    /// artwork itself is loaded lazily by that viewport path, not here, so
    /// the bounded mini LRU can't be thrashed by a fetch over every row.
    ///
    /// Until 2026-12-13 this asked for every row at once and showed nothing
    /// until the last answer (20 s against the demo server), and every
    /// reload (a search keystroke, a sort, a server event) asked again.
    pub(crate) fn start_collage_prefetch(&mut self, target: CollageTarget) -> Task<Message> {
        let centre = self.collage_centre_row(target);
        let plan = match target {
            CollageTarget::Genre => {
                plan_collage_ids(&self.library.genres, &self.artwork.genre, centre)
            }
            CollageTarget::Playlist => {
                plan_collage_ids(&self.library.playlists, &self.artwork.playlist, centre)
            }
        };
        let filled = !plan.fill.is_empty();
        for (id, album_ids) in plan.fill {
            self.set_collage_row_album_ids(target, &id, album_ids);
        }
        let mut tasks = Vec::new();
        if filled {
            tasks.extend(self.quad_prefetch_tasks(target));
        }
        if !plan.fetch.is_empty() && self.app_service.is_some() {
            let pending = &mut self.collage_cache_mut(target).ids_pending;
            pending.extend(plan.fetch.iter().map(|(id, _)| id.clone()));
            tasks.push(match target {
                CollageTarget::Genre => {
                    self.fetch_collage_ids(target, plan.fetch, super::artwork::load_genre_album_ids)
                }
                CollageTarget::Playlist => self.fetch_collage_ids(
                    target,
                    plan.fetch,
                    super::artwork::load_playlist_album_ids,
                ),
            });
        }
        Task::batch(tasks)
    }

    /// The parent row at the centre of the target's list (0 when nothing
    /// is centred), which the prefetch asks for first.
    fn collage_centre_row(&self, target: CollageTarget) -> usize {
        match target {
            CollageTarget::Genre => {
                let parents = &self.library.genres;
                let expansion = &self.genres_page.expansion;
                let total = expansion.flattened_len(parents);
                self.genres_page
                    .common
                    .get_center_item_index(total)
                    .and_then(|flat| expansion.owning_parent_index(flat, parents, |g| &g.id))
            }
            CollageTarget::Playlist => {
                let parents = &self.library.playlists;
                let expansion = &self.playlists_page.expansion;
                let total = expansion.flattened_len(parents);
                self.playlists_page
                    .common
                    .get_center_item_index(total)
                    .and_then(|flat| expansion.owning_parent_index(flat, parents, |p| &p.id))
            }
        }
        .unwrap_or(0)
    }

    /// Ask for `items`' album ids, [`COLLAGE_ID_REQUESTS`] at a time in the
    /// order given, each landing as soon as it (and whatever else is ready
    /// with it) arrives as one `CollageAlbumIdsLoaded`. Every item lands,
    /// with empty ids when its request failed or there was no client, so its
    /// `ids_pending` mark always clears.
    fn fetch_collage_ids<F, Fut>(
        &self,
        target: CollageTarget,
        items: Vec<(String, String)>,
        fetch_album_ids_fn: F,
    ) -> Task<Message>
    where
        F: Fn(nokkvi_data::services::api::client::ApiClient, String, String, String) -> Fut
            + Send
            + 'static,
        Fut: Future<Output = Vec<String>> + Send + 'static,
    {
        use futures::{StreamExt, stream};

        tracing::debug!(
            " Starting collage id prefetch for {} {:?} items",
            items.len(),
            target
        );
        self.shell_stream(
            move |shell| {
                stream::once(async move {
                    let auth = shell.auth().clone();
                    let (server_url, subsonic_credential) = auth.server_config().await;
                    let client = auth.get_client().await;
                    // Built up front, not in a `stream.map(closure)`: see
                    // `instant_mix::resolve_mix` (rust-lang/rust#102211).
                    let fetches: Vec<_> = items
                        .into_iter()
                        .map(|(id, version)| {
                            let request = client.clone().map(|client| {
                                fetch_album_ids_fn(
                                    client,
                                    server_url.clone(),
                                    subsonic_credential.clone(),
                                    id.clone(),
                                )
                            });
                            async move {
                                let album_ids = match request {
                                    Some(request) => request.await,
                                    None => Vec::new(),
                                };
                                CollageIds {
                                    id,
                                    version,
                                    album_ids,
                                }
                            }
                        })
                        .collect();
                    // Unordered: which row's ids come first changes nothing
                    // but how soon each shows.
                    stream::iter(fetches).buffer_unordered(COLLAGE_ID_REQUESTS)
                })
                .flatten()
                .ready_chunks(COLLAGE_ID_REQUESTS)
            },
            move |landed| Message::Artwork(ArtworkMessage::CollageAlbumIdsLoaded(target, landed)),
        )
    }

    /// The album ids the target list's row `item_id` has now, if it is listed.
    fn collage_row_album_ids(&self, target: CollageTarget, item_id: &str) -> Option<&[String]> {
        match target {
            CollageTarget::Genre => (self.library.genres.iter())
                .find(|g| g.id == item_id)
                .map(|g| g.artwork_album_ids.as_slice()),
            CollageTarget::Playlist => (self.library.playlists.iter())
                .find(|p| p.id == item_id)
                .map(|p| p.artwork_album_ids.as_slice()),
        }
    }

    /// Put `album_ids` on the target list's row `item_id`, if it is listed. The
    /// ones it has already change nothing: a list asks for the covers of
    /// changed rows, so one that fails would be asked for without end.
    fn set_collage_row_album_ids(
        &mut self,
        target: CollageTarget,
        item_id: &str,
        album_ids: Vec<String>,
    ) {
        if self.collage_row_album_ids(target, item_id) == Some(album_ids.as_slice()) {
            return;
        }
        match target {
            CollageTarget::Genre => {
                self.library
                    .genres
                    .update_by(|g| g.id == item_id, |g| g.artwork_album_ids = album_ids);
            }
            CollageTarget::Playlist => {
                self.library
                    .playlists
                    .update_by(|p| p.id == item_id, |p| p.artwork_album_ids = album_ids);
            }
        }
    }

    /// The version the target list's row `item_id` has now, if it is listed.
    fn collage_row_version(&self, target: CollageTarget, item_id: &str) -> Option<String> {
        use crate::services::collage_artwork::CollageArtworkItem;

        match target {
            CollageTarget::Genre => self
                .library
                .genres
                .iter()
                .find(|g| g.id == item_id)
                .map(CollageArtworkItem::collage_version),
            CollageTarget::Playlist => self
                .library
                .playlists
                .iter()
                .find(|p| p.id == item_id)
                .map(CollageArtworkItem::collage_version),
        }
    }

    // ---- Unified result handlers ----

    /// Handle a mini (single-album) artwork load result for a collage target.
    pub(crate) fn handle_collage_mini_loaded(
        &mut self,
        target: CollageTarget,
        item_id: String,
        handle_opt: Option<image::Handle>,
        album_ids: Vec<String>,
    ) -> Task<Message> {
        let cache = self.collage_cache_mut(target);
        cache.pending.remove(&item_id);
        if let Some(handle) = handle_opt {
            cache.mini.put(item_id.clone(), handle);
        }
        // The prefetch may have come back without them; a row that has its ids
        // keeps those.
        let bare = self.collage_row_album_ids(target, &item_id) == Some(&[]);
        if bare && !album_ids.is_empty() {
            self.set_collage_row_album_ids(target, &item_id, album_ids);
            return Task::batch(self.quad_prefetch_tasks(target));
        }
        Task::none()
    }

    /// Handle a full collage artwork load result (mini + collage tiles + album IDs).
    pub(crate) fn handle_collage_artwork_loaded(
        &mut self,
        target: CollageTarget,
        item_id: String,
        handle_opt: Option<image::Handle>,
        collage_handles: Vec<image::Handle>,
        album_ids: Vec<String>,
    ) -> Task<Message> {
        let cache = self.collage_cache_mut(target);
        cache.pending.remove(&item_id);

        if let Some(handle) = handle_opt {
            cache.mini.put(item_id.clone(), handle);
        }
        if !collage_handles.is_empty() {
            cache.collage.put(item_id.clone(), collage_handles);
        }

        if !album_ids.is_empty() {
            // On the row only, never the id cache: a centred load can carry
            // ids its row had before a reload changed it.
            self.set_collage_row_album_ids(target, &item_id, album_ids);
            // A centered item may have just resolved its ids for the first
            // time — warm its row's quad tiles without waiting for the next
            // scroll-driven `LoadArtwork`.
            return Task::batch(self.quad_prefetch_tasks(target));
        }
        Task::none()
    }

    /// Album ids landed from [`Self::fetch_collage_ids`]: clear each item's
    /// in-flight mark and keep a real answer in the cache under the version
    /// it was asked for. It goes on the row only while the row still has that
    /// version; a row that changed meanwhile (a playlist edited while its ids
    /// were on the way) is asked about again at its new version. An empty
    /// answer (a failed request, or an item with no album) is not kept, so
    /// the next prefetch asks again.
    pub(crate) fn handle_collage_album_ids_loaded(
        &mut self,
        target: CollageTarget,
        results: Vec<CollageIds>,
    ) -> Task<Message> {
        let empty = results.iter().filter(|it| it.album_ids.is_empty()).count();
        tracing::debug!(
            " Collage ids landed for {} {target:?} items, {empty} of them without any",
            results.len()
        );
        let (mut filled, mut changed) = (false, false);
        for CollageIds {
            id,
            version,
            album_ids,
        } in results
        {
            let current = self.collage_row_version(target, &id);
            let cache = self.collage_cache_mut(target);
            cache.ids_pending.remove(&id);
            if album_ids.is_empty() {
                continue;
            }
            cache
                .album_ids
                .insert(id.clone(), (version.clone(), album_ids.clone()));
            match current {
                Some(current) if current == version => {
                    self.set_collage_row_album_ids(target, &id, album_ids);
                    filled = true;
                }
                Some(_) => changed = true,
                None => {}
            }
        }
        let mut tasks = Vec::new();
        if filled {
            // The rows now know their albums: warm the viewport's quad tiles
            // (the post-load `LoadArtwork(0)` pass saw only empty id lists).
            tasks.extend(self.quad_prefetch_tasks(target));
        }
        if changed {
            tasks.push(Task::done(Message::Artwork(
                ArtworkMessage::StartCollagePrefetch(target),
            )));
        }
        Task::batch(tasks)
    }
}

/// Turn per-tile fetch results (in album order) into the collage handles and
/// reuse the first album's tile as the row mini, so a centered collage never
/// downloads its first cover twice. The mini is `None` when the first tile
/// failed; the next viewport pass then retries the item.
fn collage_handles_with_mini(
    tiles: Vec<Option<Vec<u8>>>,
) -> (Option<image::Handle>, Vec<image::Handle>) {
    let mut handles = Vec::with_capacity(tiles.len());
    let mut mini = None;
    for (i, bytes) in tiles.into_iter().enumerate() {
        let Some(bytes) = bytes else { continue };
        let handle = image::Handle::from_bytes(bytes);
        if i == 0 {
            mini = Some(handle.clone());
        }
        handles.push(handle);
    }
    (mini, handles)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first tile is the row mini (same handle, so one download and one
    /// texture); failed tiles drop out of the collage.
    #[test]
    fn first_collage_tile_doubles_as_the_mini() {
        let (mini, handles) = collage_handles_with_mini(vec![Some(vec![1]), None, Some(vec![3])]);
        assert_eq!(handles.len(), 2);
        let mini = mini.expect("first tile loaded, so the mini is set");
        assert_eq!(mini.id(), handles[0].id());
    }

    /// The prefetch order walks outward from the centre, one below then one
    /// above, and a centre past the end starts at the last row.
    #[test]
    fn nearest_first_walks_outward_from_the_centre() {
        let order = |len, centre| nearest_first(len, centre).collect::<Vec<_>>();
        assert_eq!(order(4, 1), [1, 2, 0, 3]);
        assert_eq!(order(5, 0), [0, 1, 2, 3, 4]);
        assert_eq!(order(5, 9), [4, 3, 2, 1, 0]);
        assert!(order(0, 0).is_empty());
    }

    /// A failed first tile leaves no mini, even when later tiles loaded.
    #[test]
    fn failed_first_tile_leaves_no_mini() {
        let (mini, handles) = collage_handles_with_mini(vec![None, Some(vec![2])]);
        assert!(mini.is_none());
        assert_eq!(handles.len(), 1);
    }
}

/// What one collage id prefetch does with a list's rows.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct CollageIdPlan {
    /// Rows whose ids the cache still holds for their version: (id, ids).
    pub fill: Vec<(String, Vec<String>)>,
    /// Rows to ask the server about, nearest the centre first: (id, version).
    pub fetch: Vec<(String, String)>,
}

/// Plan a collage id prefetch over `rows` around the `centre` row: rows
/// that have ids are done; rows the cache holds ids for at their version take
/// those; rows a prefetch is already asking about wait for it; the rest are
/// asked for, nearest the centre first.
pub(crate) fn plan_collage_ids<T: crate::services::collage_artwork::CollageArtworkItem>(
    rows: &[T],
    cache: &CollageArtworkCache,
    centre: usize,
) -> CollageIdPlan {
    let mut plan = CollageIdPlan::default();
    for row in nearest_first(rows.len(), centre).filter_map(|index| rows.get(index)) {
        if !row.artwork_album_ids().is_empty() || cache.ids_pending.contains(row.id()) {
            continue;
        }
        let version = row.collage_version();
        match cache.album_ids.get(row.id()) {
            Some((cached, album_ids)) if *cached == version => {
                plan.fill.push((row.id().to_owned(), album_ids.clone()));
            }
            Some(_) | None => plan.fetch.push((row.id().to_owned(), version)),
        }
    }
    plan
}

/// The indices `0..len` by their distance from `centre` (clamped into the
/// list): the centre, then one below and one above, and so on outward.
fn nearest_first(len: usize, centre: usize) -> impl Iterator<Item = usize> {
    let centre = centre.min(len.saturating_sub(1));
    (0..len)
        .flat_map(move |step| {
            let below = centre.checked_add(step).filter(|&i| i < len);
            let above = (step > 0).then(|| centre.checked_sub(step)).flatten();
            below.into_iter().chain(above)
        })
        .take(len)
}
