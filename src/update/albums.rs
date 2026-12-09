//! Album data loading and component message handlers

use iced::{Task, widget::image};
use nokkvi_data::{
    backend::albums::AlbumUIViewData,
    types::{ItemKind, album::AlbumInfo, paged_buffer::PageSlot},
};
use tracing::debug;

use crate::{
    Nokkvi, View,
    app_message::{ArtworkMessage, FindMessage, Message, MiniArt, NavigationMessage},
    state::CENTRE_SETTLE,
    update::{AlbumsTarget, PagedLoad, Reload},
    views::{self, AlbumsAction, AlbumsMessage, HasCommonAction},
};

/// Whether each ask about a centred row is wanted
/// ([`Nokkvi::centred_asks_wanted`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CentredAsks {
    /// The Albums view's album notes ([`Nokkvi::album_notes_wanted`]).
    album_notes: bool,
    /// The Artists view's biography and similar artists
    /// ([`Nokkvi::artist_info_wanted`]).
    artist_info: bool,
}

impl Nokkvi {
    /// The album whose cover the Albums view's panel shows: the effective
    /// centre (a clicked row's highlight, else the viewport centre), with a
    /// track row of an expanded album resolving to that album. The slot
    /// indices are flattened, so they never index the album list directly.
    pub(crate) fn centred_album_id(&self) -> Option<String> {
        let albums = &self.library.albums;
        let page = &self.albums_page;
        let idx = page
            .common
            .get_center_item_index(page.expansion.flattened_len(albums))?;
        match page.expansion.get_entry_at(idx, albums, |a| &a.id)? {
            views::expansion::SlotListEntry::Parent(album) => Some(album.id.clone()),
            views::expansion::SlotListEntry::Child(_, parent_id) => Some(parent_id),
        }
    }

    /// Fetch the centred album's info (`getAlbumInfo2`) unless it is cached
    /// or already in flight. Navidrome asks its agents for an album's notes
    /// only on this call, so without it the notes stay blank on a server no
    /// other client browses.
    ///
    /// The in-flight mark is set before the `app_service` check, like the
    /// artist info's: it is the observable side effect tests use. In the app
    /// it is never left behind without a request: `InfoSettled` only comes
    /// from a timer `album_info_settle_task` starts with a service, and
    /// logout (which drops the service) clears the marks.
    pub(crate) fn album_info_task(&mut self, album_id: String) -> Task<Message> {
        let Some(generation) = self.album_info.begin(&album_id) else {
            return Task::none();
        };
        let id = album_id.clone();
        self.shell_task(
            move |shell| async move { shell.album_info_api().await?.get_album_info(&id).await },
            move |result| Self::album_info_result_message(generation, album_id, result),
        )
    }

    /// Whether the row `view`'s list centres may be asked about on the
    /// server now: the part of the gate the Albums and Artists views share
    /// ([`Self::album_notes_wanted`], [`Self::artist_info_wanted`]). An ask
    /// makes the server run its metadata agents and tell every client, which
    /// reloads their lists, so it is made only for a row someone is looking
    /// at and has stopped on:
    ///
    /// - the list is on screen: the current view, or the split view's active
    ///   tab, and not behind Theater Mode. It also loads at login behind the
    ///   start view and reloads in the background under any view;
    /// - its artwork panel, the one place the answer shows, has a place to
    ///   draw: with the pane layout's Browsing Art pane up, only the view that
    ///   pane follows has one (`view_artwork_shown`);
    /// - no roulette spin is sweeping it, and no find-and-expand chain is
    ///   paging through it: either centres rows in passing, and the reload
    ///   an answer's broadcast triggers would feed a spin its next row or
    ///   throw away the pages a chain has loaded.
    ///
    /// A new reason to hold these asks back goes here.
    pub(crate) fn centred_ask_allowed(&self, view: View) -> bool {
        !self.theater.active
            && self.panel_art_steered(Some(view))
            && self.view_artwork_shown(view)
            && self.roulette.is_none()
            && self.pending_expand.target.is_none()
    }

    /// Which of the centred-row asks are wanted now. The root `update` reads
    /// it before and after every message ([`Self::newly_wanted_asks_task`]).
    pub(crate) fn centred_asks_wanted(&self) -> CentredAsks {
        CentredAsks {
            album_notes: self.album_notes_wanted(),
            artist_info: self.artist_info_wanted(),
        }
    }

    /// Centre the album and the artist whose ask turned from unwanted
    /// (`before`) to wanted during a message: the view or the browsing tab
    /// switched to its list, the split view opened on it, Theater Mode
    /// ended, a spin or a find chain finished, the Albums text overlay was
    /// switched on. The row was not asked about while it could not be, and
    /// nothing else centres it again, so no such route needs a hook of its
    /// own. `None` when neither turned on.
    pub(crate) fn newly_wanted_asks_task(&mut self, before: CentredAsks) -> Option<Task<Message>> {
        let now = self.centred_asks_wanted();
        let albums =
            (now.album_notes && !before.album_notes).then(|| self.album_notes_now_wanted_task());
        let artists =
            (now.artist_info && !before.artist_info).then(|| self.artist_info_now_wanted_task());
        match (albums, artists) {
            (None, None) => None,
            (albums, artists) => Some(Task::batch(albums.into_iter().chain(artists))),
        }
    }

    /// Whether the centred album's notes are wanted now, the one gate on
    /// asking the server about it: the Albums panel shows text (Text Overlay
    /// On Artwork), so there is somewhere to read them, and the album is on
    /// screen and stopped on ([`Self::centred_ask_allowed`]).
    pub(crate) fn album_notes_wanted(&self) -> bool {
        self.settings.albums_artwork_overlay && self.centred_ask_allowed(View::Albums)
    }

    /// The centred album's notes just became wanted
    /// ([`Self::newly_wanted_asks_task`]): start its settle timer.
    pub(crate) fn album_notes_now_wanted_task(&mut self) -> Task<Message> {
        match self.centred_album_id() {
            Some(album_id) => self.album_info_settle_task(album_id),
            None => Task::none(),
        }
    }

    /// Start the settle timer for the album the Albums view just centred,
    /// when its notes are wanted ([`Self::album_notes_wanted`]) and still to
    /// be asked for. Every centring path calls this beside its large-artwork
    /// load, so the notes follow the same trigger as the artwork panel they
    /// sit on. The info is asked for only once the album has stayed centred
    /// for [`CENTRE_SETTLE`]: a first ask makes the server run its agents
    /// and broadcast a library refresh, too much to do for every row a held
    /// arrow key scrolls past.
    pub(crate) fn album_info_settle_task(&mut self, album_id: String) -> Task<Message> {
        if !self.album_notes_wanted() {
            return Task::none();
        }
        if self.album_info.centre(&album_id) && self.app_service.is_some() {
            Task::perform(
                // The timer is made when the task first runs, inside the
                // runtime, not here.
                async { tokio::time::sleep(CENTRE_SETTLE).await },
                move |()| {
                    Message::AlbumsLoader(crate::app_message::AlbumsLoaderMessage::InfoSettled(
                        album_id,
                    ))
                },
            )
        } else {
            Task::none()
        }
    }

    /// An album's settle timer fired: ask for its info if it is still the
    /// album centred last and its notes are still wanted (when they are
    /// wanted again, the root `update` centres it again:
    /// [`Self::newly_wanted_asks_task`]).
    pub(crate) fn handle_album_info_settled(&mut self, album_id: String) -> Task<Message> {
        if self.album_info.settled(&album_id) && self.album_notes_wanted() {
            self.album_info_task(album_id)
        } else {
            Task::none()
        }
    }

    /// The message a finished `getAlbumInfo2` fetch sends: a rejected
    /// session goes to the login screen, anything else lands in
    /// [`Self::handle_album_info_loaded`].
    pub(crate) fn album_info_result_message(
        generation: u64,
        album_id: String,
        result: anyhow::Result<AlbumInfo>,
    ) -> Message {
        if let Err(e) = &result
            && let Some(msg) = super::components::session_expired_message(e)
        {
            return msg;
        }
        Message::AlbumsLoader(crate::app_message::AlbumsLoaderMessage::InfoLoaded {
            generation,
            album_id,
            result: result.map_err(|e| format!("{e:#}")),
        })
    }

    /// Land a `getAlbumInfo2` answer: cache it, or on failure release the
    /// album so the next centring asks again. An answer with nothing in it
    /// is cached too: most albums have no notes, and that is worth
    /// remembering.
    ///
    /// A failure is logged and not toasted: the notes are a garnish, and a
    /// toast per centred album would bury the view while the server is
    /// unreachable. The native row's notes still show.
    pub(crate) fn handle_album_info_loaded(
        &mut self,
        generation: u64,
        album_id: &str,
        result: Result<AlbumInfo, String>,
    ) -> Task<Message> {
        let info = match result {
            Ok(info) => Some(info),
            Err(e) => {
                debug!("getAlbumInfo2 for {album_id} failed (asked again on next centring): {e}");
                None
            }
        };
        if !self.album_info.finish(generation, album_id, info) {
            debug!("getAlbumInfo2 for {album_id} landed after logout; dropped");
            return Task::none();
        }
        // Get Info opened on this album before the answer was back.
        self.refresh_open_album_info(album_id);
        Task::none()
    }

    /// Per-entity fetch closure for `Nokkvi::load_paged::<AlbumsTarget>`.
    ///
    /// The shared invariant body (page_size, defensive gate, `PaginatedFetch`,
    /// debug log, `set_loading(true)`) lives in `loader_target.rs`; this
    /// closure owns only the per-entity backend call and the UI projection.
    async fn fetch_albums_page(
        shell: nokkvi_data::backend::app_service::AppService,
        params: super::components::PaginatedFetch,
    ) -> (Result<Vec<AlbumUIViewData>, String>, usize) {
        let albums_vm = shell.albums().clone();
        let library_ids = shell.active_library_ids_vec();
        match albums_vm
            .load_raw_albums_page_with_libraries(
                &params.query(&library_ids),
                params.offset,
                params.page_size,
            )
            .await
        {
            Ok(albums) => {
                let (url, cred) = albums_vm.get_server_config().await;
                let ui_albums: Vec<AlbumUIViewData> = albums
                    .iter()
                    .map(|album| AlbumUIViewData::from_album(album, &url, &cred))
                    .collect();
                (Ok(ui_albums), albums_vm.get_total_count() as usize)
            }
            Err(e) => (Err(format!("{e:#}")), 0),
        }
    }

    pub(crate) fn handle_load_albums(&mut self, reload: Option<Reload>) -> Task<Message> {
        let background = reload.is_some();
        let (load, anchor_id) = Reload::first_rows(reload);
        self.load_paged::<AlbumsTarget, _, _, _>(
            load,
            move |outcome| {
                Message::AlbumsLoader(crate::app_message::AlbumsLoaderMessage::Loaded {
                    result: outcome.result,
                    total_count: outcome.total_count,
                    background,
                    anchor_id,
                    replace: outcome.replace,
                })
            },
            Self::fetch_albums_page,
        )
    }

    /// Load a subsequent page of albums (triggered by scroll near edge of loaded data)
    pub(crate) fn handle_albums_load_page(&mut self, offset: usize) -> Task<Message> {
        let slot = self.library.albums.page_slot(offset);
        self.load_paged::<AlbumsTarget, _, _, _>(
            PagedLoad::Page(offset),
            move |outcome| {
                Message::AlbumsLoader(crate::app_message::AlbumsLoaderMessage::PageLoaded {
                    slot,
                    result: outcome.result,
                    total_count: outcome.total_count,
                })
            },
            Self::fetch_albums_page,
        )
    }

    /// Force-load an albums page regardless of the scroll-edge `needs_fetch`
    /// gate. Used by the find-and-expand chain to page through the full
    /// library while the viewport stays at 0 (the user hasn't scrolled
    /// because they're waiting for the target to appear).
    pub(crate) fn force_load_albums_page(&mut self, offset: usize) -> Task<Message> {
        let slot = self.library.albums.page_slot(offset);
        self.load_paged::<AlbumsTarget, _, _, _>(
            PagedLoad::ForcedPage(offset),
            move |outcome| {
                Message::AlbumsLoader(crate::app_message::AlbumsLoaderMessage::PageLoaded {
                    slot,
                    result: outcome.result,
                    total_count: outcome.total_count,
                })
            },
            Self::fetch_albums_page,
        )
    }

    pub(crate) fn handle_albums_page_loaded(
        &mut self,
        slot: PageSlot,
        result: Result<Vec<AlbumUIViewData>, String>,
        total_count: usize,
    ) -> Task<Message> {
        self.handle_page_loaded_with::<AlbumsTarget>(slot, result, total_count)
    }

    pub(crate) fn handle_albums_loaded(
        &mut self,
        result: Result<Vec<AlbumUIViewData>, String>,
        total_count: usize,
        background: bool,
        anchor_id: Option<String>,
        replace: Option<nokkvi_data::types::paged_buffer::ReplaceTicket>,
    ) -> Task<Message> {
        self.handle_loaded_with::<AlbumsTarget>(result, total_count, background, anchor_id, replace)
    }

    pub(crate) fn handle_artwork_loaded(
        &mut self,
        id: String,
        updated_at: Option<String>,
        art: MiniArt,
    ) -> Task<Message> {
        // Navidrome 0.64+: the cover changed under the cached large art. Drop
        // it and reload the centered row's.
        if self.record_mini_art(&id, &updated_at, art)
            && self.large_art_is_stale(&id, updated_at.as_deref())
        {
            self.artwork.drop_large_cover(&id);
            self.artwork.large_artwork_hashes.remove(&id);
            // Whichever view on screen centres it.
            let tasks: Vec<Task<Message>> = self
                .views_on_screen()
                .into_iter()
                .filter_map(|view| self.center_large_artwork_load_task(view))
                .collect();
            return Task::batch(tasks);
        }
        Task::none()
    }

    /// Record an arrived 80px thumbnail for `id` (album or `ar-` artist id),
    /// fetched at `version`, into the shared `album_art` cache and its gate
    /// bookkeeping. The one body behind `handle_artwork_loaded` and
    /// `handle_song_artwork_loaded`. Returns whether an image landed.
    pub(crate) fn record_mini_art(
        &mut self,
        id: &str,
        version: &Option<String>,
        art: MiniArt,
    ) -> bool {
        // Release the in-flight claim on every outcome, so a throttled or
        // failed fetch is re-attempted by the next prefetch pass instead of
        // staying blocked.
        self.artwork.album_art_pending.remove(id);
        match art {
            MiniArt::Loaded(h) => {
                // Record the version the URL carried, in lockstep with the
                // handle, so a later server cover change is a version-aware miss
                // (N17). album_art evicts at capacity; `should_refetch` guards the
                // skew by also checking album_art membership.
                self.artwork.failed_art.remove(id);
                self.record_mini_version(id, version);
                self.artwork.album_art.put(id.to_owned(), h);
                true
            }
            MiniArt::Missing => {
                // Deterministic: the server has no art for this id. Negatively
                // cache it (keyed by the version that failed; the passive
                // surfaces feed None) so the membership-based prefetch gates stop
                // re-queuing it on every scroll/resize. A changed version, a
                // later success, a user Refresh Artwork, or logout all re-enable
                // it. Logged once (then suppressed).
                debug!(" Mini artwork not found on server for: {}", id);
                match version {
                    Some(_) => {
                        self.artwork
                            .failed_art
                            .insert(id.to_owned(), version.clone());
                    }
                    // A versionless miss keeps the version an album view's
                    // miss recorded, as `record_mini_version` does.
                    None => {
                        self.artwork.failed_art.entry(id.to_owned()).or_insert(None);
                    }
                }
                false
            }
            MiniArt::Transient => {
                // Throttle/timeout/empty — record NOTHING so the next prefetch
                // revisit re-attempts (the documented throttle-recovery path).
                // Negative-caching here would blank a cover that actually exists.
                // Silent on purpose: expected under throttle and self-healing;
                // the retry wrapper already logs a give-up for the retry surfaces.
                false
            }
        }
    }

    /// Record the version a landed thumbnail was fetched at. A fetch that
    /// carried none (a passive surface, `passive_artwork_version`) keeps the
    /// version an album view recorded for the slot: the bytes are at least as
    /// new, so that view's next pass still matches an unchanged cover and
    /// still misses a changed one.
    fn record_mini_version(&mut self, id: &str, version: &Option<String>) {
        let versions = &mut self.artwork.album_art_versions;
        match version {
            Some(_) => {
                versions.insert(id.to_owned(), version.clone());
            }
            None => {
                versions.entry(id.to_owned()).or_insert(None);
            }
        }
    }

    /// Claim the 80px fetches a planner just queued: `album_art_pending`
    /// holds them until the loaded handlers release them on every outcome.
    /// Each one's ThumbHash (Navidrome 0.64+) is decoded into
    /// `placeholders` on the way, so the row, and the big panel over it, draw
    /// a blurred stand-in until the cover lands. Every 80px path claims
    /// through here (`every_mini_claim_goes_through_claim_minis`).
    pub(crate) fn claim_minis(&mut self, ids: impl IntoIterator<Item = String>) {
        let ids: Vec<String> = ids.into_iter().collect();
        if ids.is_empty() {
            return;
        }
        // One walk over the rows for the whole batch: a refill claims tens of
        // ids, and a library paged deep holds tens of thousands of rows.
        let fresh: Vec<(String, String)> = self
            .thumb_hashes_of(&ids)
            .into_iter()
            .filter(|(id, hash)| {
                !self
                    .artwork
                    .placeholders
                    .peek(id)
                    .is_some_and(|cached| &cached.thumb_hash == hash)
            })
            .collect();
        // A decode is a 32 px picture, tens of microseconds, and only for a
        // cover that is about to be fetched.
        for (id, thumb_hash) in fresh {
            if let Some(picture) = nokkvi_data::utils::thumbhash::decode_thumb_hash(&thumb_hash) {
                let handle = image::Handle::from_rgba(picture.width, picture.height, picture.rgba);
                self.artwork
                    .placeholders
                    .put(id, crate::state::Placeholder { thumb_hash, handle });
            }
        }
        self.artwork.album_art_pending.extend(ids);
    }

    /// The ThumbHash the rows nokkvi holds give each of `ids`: the albums of
    /// [`Self::held_albums`], then the artists of [`Self::held_artists`] (the
    /// first row with an id wins). Rows the server marked absent give none,
    /// so absent art keeps its plain square. One pass, stopping once every id
    /// is found.
    pub(crate) fn thumb_hashes_of(&self, ids: &[String]) -> Vec<(String, String)> {
        use nokkvi_data::types::image_info::ImageInfo;

        fn take<'a>(
            rows: impl Iterator<Item = (&'a str, &'a ImageInfo)>,
            wanted: &mut std::collections::HashSet<&str>,
            found: &mut Vec<(String, String)>,
        ) {
            for (id, image) in rows {
                if wanted.is_empty() {
                    return;
                }
                if !wanted.contains(id) {
                    continue;
                }
                // The first row with the id decides, as in `album_image`.
                wanted.remove(id);
                if let Some(hash) = image.thumb_hash.as_deref()
                    && !image.image_absent
                {
                    found.push((id.to_owned(), hash.to_owned()));
                }
            }
        }

        let mut wanted: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
        let mut found = Vec::new();
        take(self.held_albums(), &mut wanted, &mut found);
        take(
            self.held_artists().map(|(id, image, _)| (id, image)),
            &mut wanted,
            &mut found,
        );
        found
    }

    /// The album rows nokkvi holds, as `(id, image info)`, in lookup order:
    /// the Albums view, Harbour's shelves and random pick, Harbour's search
    /// results, then the albums an expanded artist or genre lists. The one
    /// list behind [`Self::album_image`] (absent art, versions, the
    /// stale-large-art check) and the placeholder decode
    /// ([`Self::thumb_hashes_of`]), so a surface that holds albums joins it
    /// here and nowhere else (`every_held_list_answers_the_shared_lookups`).
    pub(crate) fn held_albums(
        &self,
    ) -> impl Iterator<Item = (&str, &nokkvi_data::types::image_info::ImageInfo)> {
        let harbour = &self.harbour;
        self.library
            .albums
            .iter()
            .chain(harbour.recently_added.iter())
            .chain(harbour.most_played_albums.iter())
            .chain(harbour.random_album.iter())
            .map(|a| (a.id.as_str(), &a.image))
            .chain(
                // Harbour's search rows are raw `Album`s.
                harbour
                    .search_results
                    .iter()
                    .flat_map(|r| r.albums.iter())
                    .map(|a| (a.id.as_str(), &a.image)),
            )
            .chain(
                self.artists_page
                    .expanded_albums()
                    .chain(self.genres_page.expansion.children.iter())
                    .map(|a| (a.id.as_str(), &a.image)),
            )
    }

    /// The image info (Navidrome 0.64+) of an album row nokkvi holds
    /// ([`Self::held_albums`]). `None` for an unknown id; the default on
    /// older servers.
    pub(crate) fn album_image(
        &self,
        album_id: &str,
    ) -> Option<&nokkvi_data::types::image_info::ImageInfo> {
        self.held_albums()
            .find(|(id, _)| *id == album_id)
            .map(|(_, image)| image)
    }

    /// The valid image hash the rows nokkvi holds currently give `id`, an
    /// album or an artist (Navidrome 0.64+). `None` on older servers.
    fn current_art_hash(&self, id: &str) -> Option<&str> {
        self.album_image(id)
            .or_else(|| self.artist_image(id))
            .and_then(|image| image.valid_hash())
    }

    /// Whether a mini arriving at `arriving` shows the cached large art for
    /// `id` is stale: the large art was requested at a different hash, and
    /// the arriving hash is the one the rows give now. Comparing with the
    /// large art's own recorded hash (not the mini's previous version) keeps
    /// the passive surfaces' `None` versions from hiding a change, and the
    /// current-row check keeps a surface refetching an OLD hash (Harbour's
    /// previous-visit shelves) from dropping the correct large art. Never
    /// true on an older server, which sends no hashes.
    fn large_art_is_stale(&self, id: &str, arriving: Option<&str>) -> bool {
        let Some(arriving) = arriving else {
            return false;
        };
        self.artwork.large_artwork.contains(&id.to_owned())
            && self
                .artwork
                .large_artwork_hashes
                .get(id)
                .is_some_and(|large| large != arriving)
            && self.current_art_hash(id) == Some(arriving)
    }

    /// Record the hash a large-art request for `id` carries, or clear a
    /// stale record when it carries none.
    pub(crate) fn record_large_art_hash(&mut self, id: &str, version: Option<&str>) {
        match version.filter(|v| nokkvi_data::types::image_info::is_valid_image_hash(v)) {
            Some(hash) => {
                self.artwork
                    .large_artwork_hashes
                    .insert(id.to_owned(), hash.to_owned());
            }
            None => {
                self.artwork.large_artwork_hashes.remove(id);
            }
        }
    }

    /// Whether the server marked this album's art absent (Navidrome 0.64+).
    /// Unknown ids and older servers read as not absent.
    pub(crate) fn album_image_absent(&self, album_id: &str) -> bool {
        self.album_image(album_id)
            .is_some_and(|image| image.image_absent)
    }

    /// The version for a large-art or Refresh fetch of `album_id`: its image
    /// hash when a row carries one (Navidrome 0.64+), else the Albums view
    /// row's `updated_at`, which is exactly what these fetches used before.
    pub(crate) fn album_art_version(&self, album_id: &str) -> Option<String> {
        let updated_at = self
            .library
            .albums
            .iter()
            .find(|a| a.id == album_id)
            .and_then(|a| a.updated_at.as_deref());
        match self.album_image(album_id) {
            Some(image) => nokkvi_data::types::image_info::artwork_version(image, updated_at),
            None => updated_at.map(str::to_owned),
        }
    }

    pub(crate) fn handle_load_large_artwork(&mut self, album_id: String) -> Task<Message> {
        // Skip fetching if already cached - makes back-navigation instant
        if self.artwork.large_artwork.peek(&album_id).is_some() {
            let handle = self.artwork.large_artwork.peek(&album_id).cloned();
            return Task::done(Message::Artwork(ArtworkMessage::LargeLoaded(
                album_id, handle,
            )));
        }
        // On its way onto the GPU (`large_staging`): the bytes are here.
        if self.artwork.large_staging.contains_key(&album_id) {
            return Task::none();
        }
        // Absent art: no request, and the panel keeps its blank placeholder.
        if self.album_image_absent(&album_id) {
            return Task::none();
        }

        self.artwork.loading_large_artwork = Some(album_id.clone());
        let version = self.album_art_version(&album_id);
        // Already on its way at this version: the completion lands in the
        // cache, where the panel picks it up. A held arrow key re-centers the
        // same row on every repeat, and without this a slow server stacked a
        // full-size request per repeat.
        if self
            .artwork
            .large_artwork_pending
            .holds(&album_id, &version)
        {
            return Task::none();
        }
        self.record_large_art_hash(&album_id, version.as_deref());

        if let Some(shell) = &self.app_service {
            let albums_vm = shell.albums().clone();
            let artwork_size = self.settings.artwork_resolution.to_size();
            // The bare album_id, which `fetch_album_artwork` normalizes with
            // the `al-` prefix, plus its version (hash on 0.64+, else the
            // Albums view row's `updated_at`, else none).
            let art_id = album_id.clone();
            self.artwork
                .large_artwork_pending
                .claim(album_id, version.clone());

            return Task::perform(
                async move {
                    let bytes = albums_vm
                        .fetch_album_artwork(&art_id, artwork_size, version.as_deref())
                        .await
                        .ok();
                    (art_id, bytes.map(image::Handle::from_bytes))
                },
                |(id, handle)| Message::Artwork(ArtworkMessage::LargeLoaded(id, handle)),
            );
        }
        Task::none()
    }

    /// Whether a step in `source`'s list (`None`: the Similar tab) steers the
    /// big panel: a list on screen (the current view's, or any pane's), and
    /// the browsing panel's active tab while the split view is up. The pointer scrolls either pane;
    /// keyboard focus (`current_target_view`) names only one of them, and
    /// stays on the Queue while the mouse works a browsing tab.
    pub(crate) fn panel_art_steered(&self, source: Option<View>) -> bool {
        source.is_some_and(|view| self.view_on_screen(view)) || self.browsing_tab_shows(source)
    }

    /// A navigation step in `source`'s list (`None`: the Similar tab, as in
    /// [`Self::current_target_view`]) centred `target`. A step in a list
    /// the user is steering ([`Self::panel_art_steered`]) goes through the big
    /// panel's gate, unless the other pane of the split view has a row
    /// waiting there (then it loads directly and leaves that row alone)
    /// ([`crate::state::PanelArtGate`]): it loads now when no full-size cover
    /// is on its way or its own is cached, else it waits as the newest row
    /// until that cover lands. A step in any other list (a shelf or a buffer
    /// landing behind another view) loads directly and leaves the gate
    /// alone, so it can neither replace nor clear the waiting row. A step
    /// in a list with no artwork panel to draw (`view_artwork_shown`)
    /// loads nothing. A load with another trigger (a view switch, an
    /// expand, a page landing, the playing song) calls its loader directly.
    pub(crate) fn panel_art_step(
        &mut self,
        source: Option<View>,
        target: crate::state::PanelArt,
    ) -> Task<Message> {
        use crate::state::{PANEL_ART_OVERDUE, PanelArtStep};

        // A list whose artwork panel is drawn nowhere (the pane layout's
        // Browsing Art pane is every view's column and follows another view) has
        // no panel to load a cover for. The pane loads the centred row's
        // when it comes to follow this list (`artwork_subject_changed_task`).
        if source.is_some_and(|view| !self.view_artwork_shown(view)) {
            return Task::none();
        }
        if !self.panel_art_steered(source) || self.artwork.panel_gate.another_list_waits(source) {
            return self.load_panel_art(target);
        }
        let cached = self.artwork.large_artwork.contains(&target.id().to_owned());
        let (target, wait) = match self.artwork.panel_gate.step(source, target, cached) {
            PanelArtStep::Now(target) => return self.send_panel_art(target),
            PanelArtStep::Wait(target) => (target, PANEL_ART_OVERDUE),
            PanelArtStep::Paced { target, after } => (target, after),
        };
        // The timer is made when the task first runs, inside the runtime,
        // not here.
        Task::perform(async move { tokio::time::sleep(wait).await }, move |()| {
            Message::Artwork(ArtworkMessage::PanelArtOverdue { source, target })
        })
    }

    /// Load `target` through the gate: when its loader sends a fetch (a claim
    /// in `large_artwork_pending`, also when one was already out), that fetch
    /// is the cover on its way. A cached, absent or sessionless load sends
    /// none, so nothing waits behind it.
    fn send_panel_art(&mut self, target: crate::state::PanelArt) -> Task<Message> {
        let task = self.load_panel_art(target.clone());
        if self.artwork.large_artwork_pending.contains(target.id()) {
            self.artwork.panel_gate.sent(target);
        }
        task
    }

    /// A waiting row's timer fired: the cover it trusted to land is overdue,
    /// or the paced run it was a step of has stopped on it. Fetch the row,
    /// past any cover still on its way, when it is still the newest waiting
    /// and its list is still steered.
    pub(crate) fn handle_panel_art_overdue(
        &mut self,
        source: Option<View>,
        target: crate::state::PanelArt,
    ) -> Task<Message> {
        if self.artwork.panel_gate.overdue(&target) && self.panel_art_steered(source) {
            self.send_panel_art(target)
        } else {
            Task::none()
        }
    }

    /// A key was released, so a held key's run of steps is over: the row a
    /// paced run stopped on is fetched now. Its timer covers a run with no
    /// release to go by (a wheel flick, the `nav-down` CLI verb in a loop).
    pub(crate) fn handle_key_released(&mut self) -> Task<Message> {
        match self.artwork.panel_gate.run_stopped() {
            Some((source, target)) if self.panel_art_steered(source) => self.send_panel_art(target),
            Some(_) | None => Task::none(),
        }
    }

    fn load_panel_art(&mut self, target: crate::state::PanelArt) -> Task<Message> {
        match target {
            crate::state::PanelArt::Album(id) => self.handle_load_large_artwork(id),
            crate::state::PanelArt::Artist(id) => self.handle_load_artist_large_artwork(id),
        }
    }

    /// Force-refresh a specific album's artwork (user-initiated, with toasts).
    /// A changed cover also refreshes on its own on Navidrome 0.64+: the
    /// image hash is the prefetch version, and `handle_artwork_loaded` drops
    /// the stale large art when the hash changes.
    pub(crate) fn handle_refresh_album_artwork(&mut self, album_id: String) -> Task<Message> {
        use tracing::info;

        info!(" [REFRESH] Refreshing artwork for album {}", album_id);

        // The server marked this album's art absent: a refetch would only
        // cache its placeholder picture.
        if self.album_image_absent(&album_id) {
            self.toast_warn("No artwork found on server for this album");
            return Task::none();
        }

        // Only evict large artwork so the panel shows a placeholder during refresh.
        // Do NOT evict from album_art — that would gray out every slot list row
        // sharing this album_id. The old mini thumbnail stays visible until
        // RefreshComplete replaces it atomically.
        self.artwork.drop_large_cover(&album_id);

        let Some(shell) = &self.app_service else {
            return Task::none();
        };
        let albums_vm = shell.albums().clone();
        let id = album_id.clone();
        let artwork_size = self.settings.artwork_resolution.to_size();
        let updated_at = self.album_art_version(&album_id);

        let refresh_task = Task::perform(
            async move {
                use nokkvi_data::utils::artwork_url::THUMBNAIL_SIZE;

                // No client cache to evict — go straight to the server. The
                // server's `Cache-Control: max-age=315360000` is irrelevant on
                // our side now; Navidrome's own ImageCacheSize keeps the
                // response fast.
                let thumb_bytes = albums_vm
                    .fetch_album_artwork(&id, Some(THUMBNAIL_SIZE), updated_at.as_deref())
                    .await
                    .ok();
                let large_bytes = albums_vm
                    .fetch_album_artwork(&id, artwork_size, updated_at.as_deref())
                    .await
                    .ok();

                // `Handle::from_bytes` derives a unique Id per call, busting Iced's
                // GPU texture cache so the new bytes upload (refresh path requires this).
                let thumb_handle = thumb_bytes.map(image::Handle::from_bytes);
                let large_handle = large_bytes.map(image::Handle::from_bytes);

                (id, thumb_handle, large_handle)
            },
            move |(id, thumb, large)| {
                Message::Artwork(ArtworkMessage::RefreshComplete(id, thumb, large))
            },
        );

        let toast_task = Task::done(Message::Toast(crate::app_message::ToastMessage::Push(
            nokkvi_data::types::toast::Toast::new(
                "Refreshing artwork…".to_string(),
                nokkvi_data::types::toast::ToastLevel::Info,
            ),
        )));
        Task::batch([toast_task, refresh_task])
    }

    /// Handle the result of an artwork refresh — cache both mini and large atomically.
    pub(crate) fn handle_refresh_complete(
        &mut self,
        album_id: String,
        thumb: Option<image::Handle>,
        large: Option<image::Handle>,
    ) -> Task<Message> {
        // A refresh is an explicit re-attempt signal: drop any negative-cache
        // entry so the next prefetch re-fetches even if the recorded failed
        // version still matches (the user may have fixed the cover server-side).
        self.artwork.failed_art.remove(&album_id);
        if thumb.is_none() && large.is_none() {
            self.toast_warn("No artwork found on server for this album");
            return Task::none();
        }
        if let Some(h) = thumb {
            // Re-sync the recorded version to the album's current version (the
            // same one the Albums view prefetch records) so a prefetch tick
            // right after a manual refresh doesn't see a phantom mismatch and
            // re-fetch (N17). Falls back to None when no row knows the album.
            let version = self.album_art_version(&album_id);
            self.artwork
                .album_art_versions
                .insert(album_id.clone(), version);
            self.artwork.album_art.put(album_id.clone(), h);
        }
        // The new picture goes onto the GPU before the panel is given it,
        // like any cover that just arrived.
        let staged = match large {
            Some(h) => {
                let version = self.album_art_version(&album_id);
                self.record_large_art_hash(&album_id, version.as_deref());
                self.stage_large_cover(album_id, h)
            }
            None => Task::none(),
        };
        self.toast_success("Artwork refreshed");
        staged
    }

    /// Ask the renderer to decode `handle` onto the GPU. The answer is a
    /// [`ArtworkMessage::LargeStaged`] with the allocation that keeps it
    /// there, or `None` for a picture it could not decode. It always
    /// arrives: `collect` yields when the request ends, empty when no window
    /// could take it (closed to the tray), as for the lyrics backdrop
    /// (`hold_lyrics_covers`).
    fn allocate_large_cover(id: String, handle: image::Handle) -> Task<Message> {
        let handle_id = handle.id();
        image::allocate(handle).collect().map(move |answers| {
            Message::Artwork(ArtworkMessage::LargeStaged {
                id: id.clone(),
                handle_id,
                allocation: answers.into_iter().next().and_then(Result::ok),
            })
        })
    }

    /// A full-size cover for `id` arrived: keep it out of the panel's cache
    /// until it is on the GPU (`ArtworkState::large_staging`), so the panel
    /// goes from the thumbnail straight to the cover with no empty frame
    /// between them. `handle_large_staged` shows it when the renderer
    /// answers.
    pub(crate) fn stage_large_cover(&mut self, id: String, handle: image::Handle) -> Task<Message> {
        self.artwork
            .large_staging
            .insert(id.clone(), handle.clone());
        Self::allocate_large_cover(id, handle)
    }

    /// The cover `handle_id` staged for `id` is on the GPU (`allocation`
    /// holds it there), or could not be put there (`None`: a decode error,
    /// no window open): the panel is given it now. An answer for a cover
    /// that is no longer the one staged shows nothing: a newer cover
    /// replaced it, or a refresh or a logout dropped it.
    ///
    /// The allocation is held for as long as that very cover is the one
    /// shown and the pixel budget allows (`ArtworkState::large_on_gpu`), so
    /// stepping back onto it draws at once.
    pub(crate) fn handle_large_staged(
        &mut self,
        id: String,
        handle_id: iced::advanced::image::Id,
        allocation: Option<image::Allocation>,
    ) -> Task<Message> {
        let is = |handle: Option<&image::Handle>| handle.map(image::Handle::id) == Some(handle_id);
        if is(self.artwork.large_staging.get(&id))
            && let Some(handle) = self.artwork.large_staging.remove(&id)
        {
            self.cache_large_cover(id.clone(), handle);
        }
        if let Some(allocation) = allocation
            && is(self.artwork.large_artwork.peek(&id))
        {
            let size = allocation.size();
            let pixels = u64::from(size.width) * u64::from(size.height);
            self.artwork.large_on_gpu.hold(id, pixels, allocation);
        }
        Task::none()
    }

    /// Put the full-size cover of `id` in the panel's cache, which keeps
    /// the playing song's cover whatever else it lets go of
    /// (`ArtworkState::cache_large_cover`).
    fn cache_large_cover(&mut self, id: String, cover: image::Handle) {
        let playing = self.current_queue_song_cover_key().map(str::to_owned);
        self.artwork
            .cache_large_cover(id, cover, playing.as_deref());
    }

    /// A full-size cover for `id` is here: fetched just now, or answered
    /// from the cache by its loader, which does that at every centring.
    fn take_large_cover(&mut self, id: String, handle: image::Handle) -> Task<Message> {
        let shown = self.artwork.large_artwork.peek(&id).map(image::Handle::id);
        if shown != Some(handle.id()) {
            return self.stage_large_cover(id, handle);
        }
        // The cover the panel already draws stays where it is: taking it
        // out to stage it would swap the panel back to the thumbnail. The
        // put only marks it as used.
        self.cache_large_cover(id.clone(), handle.clone());
        if self.artwork.large_on_gpu.touch(&id) {
            return Task::none();
        }
        // Shown, but no longer held on the GPU (other covers took the
        // budget since): the renderer may have let it go, in which case it
        // decodes it again as it is drawn, as it always did. Hold it again.
        Self::allocate_large_cover(id, handle)
    }

    pub(crate) fn handle_large_artwork_loaded(
        &mut self,
        id: String,
        handle: Option<image::Handle>,
    ) -> Task<Message> {
        // Release on every outcome so a failed fetch can be retried.
        self.artwork.large_artwork_pending.release(&id);
        // Always keep artwork that arrives (even if user navigated away)
        // This fixes the bug where rapid navigation discarded completed loads
        let taken = match handle {
            Some(h) => self.take_large_cover(id.clone(), h),
            None => Task::none(),
        };
        // Clear loading_large_artwork if this was the most recent request
        if self.artwork.loading_large_artwork.as_ref() == Some(&id) {
            self.artwork.loading_large_artwork = None;
        }
        // The big panel's cover on its way landed (on any outcome): the
        // newest row that waited for it goes next (a cached cover shows at
        // once), while its list is still the one being steered; after a
        // view switch or a pane change it is dropped. It is sent, not
        // stepped: the gate times the user's steps, and this is not one.
        let next = match self.artwork.panel_gate.landed(&id) {
            Some((source, next)) if self.panel_art_steered(source) => self.send_panel_art(next),
            Some(_) | None => Task::none(),
        };
        Task::batch([taken, next])
    }

    pub(crate) fn handle_albums(&mut self, msg: views::AlbumsMessage) -> Task<Message> {
        if let Some(task) = crate::update::dispatch_view_chrome(self, &msg, crate::View::Albums) {
            return task;
        }
        if let AlbumsMessage::OpenExternalUrl(url) = msg {
            super::components::open_external_url(&url);
            return Task::none();
        }
        // The page's `update` calls `set_children` for `TracksLoaded`, which
        // wipes `selected_offset` to clamp the viewport into the post-
        // expansion flat list. For find-chain navigations we want the
        // highlight to stay on the target, so pre-extract the album_id and
        // re-pin afterwards. Cloned because `msg` moves into the page update.
        let pin_after_tracks = if let AlbumsMessage::TracksLoaded(ref id, _) = msg {
            Some(id.clone())
        } else {
            None
        };
        let (cmd, action) =
            self.albums_page
                .update(msg, self.library.albums.len(), &self.library.albums);

        if let Some(loaded_id) = pin_after_tracks {
            self.pin_after_load(
                &loaded_id,
                |pin, id| matches!(pin, crate::state::PendingTopPin::Album(p) if p == id),
                |app, id| app.library.albums.iter().position(|a| a.id == id),
                |app, idx| {
                    let total = app.albums_page.expansion.flattened_len(&app.library.albums);
                    app.albums_page.common.slot_list.pin_selected(idx, total);
                },
            );
        }

        // User-driven changes (search edit, sort, refresh) supersede any
        // in-flight find-and-expand chain. FocusAndExpand dispatched by the
        // chain itself produces ExpandAlbum, which is not in this list.
        if matches!(
            action,
            AlbumsAction::SearchChanged(_)
                | AlbumsAction::SortModeChanged(_)
                | AlbumsAction::SortOrderChanged(_)
                | AlbumsAction::RefreshViewData
        ) {
            self.cancel_pending_expand();
        }

        // Handle common actions (SearchChanged, SortModeChanged, SortOrderChanged)
        if let Some(task) = self.handle_common_view_action(
            action.as_common(),
            Message::LoadAlbums,
            "persist_albums_prefs",
            self.albums_page.common.current_sort_mode,
            self.albums_page.common.sort_ascending,
            |shell, vt, asc| async move { shell.settings().set_albums_prefs(vt, asc).await },
        ) {
            return task;
        }

        match action {
            AlbumsAction::PlayAlbum(album_id_str, force) => {
                // Browsing panel: redirect play → add to queue (insert at
                // drag-drop position when one is pending, else append). An
                // add, so it runs before the play prologue.
                let id_ref = album_id_str.as_str();
                if let Some(task) = self.redirect_play_to_queue_in_browsing_panel(
                    crate::View::Albums,
                    |app| {
                        app.add_entity_to_queue_task(
                            &app.library.albums,
                            id_ref,
                            "album",
                            |a| a.id.clone(),
                            |a| a.name.clone(),
                            |shell, id| async move { shell.add_album_to_queue(&id).await },
                        )
                    },
                    |app, pos| {
                        app.insert_entity_to_queue_at_position_task(
                            &app.library.albums,
                            id_ref,
                            "album",
                            pos,
                            |a| a.id.clone(),
                            |a| a.name.clone(),
                            |shell, id, position| async move {
                                shell.insert_album_at_position(&id, position).await
                            },
                        )
                    },
                ) {
                    return task;
                }
                // Each branch runs its own play prologue once it has a row to
                // play: Append and Play only guards (it keeps the queue and
                // anything still filling it); `play_entity_task` guards and
                // enters a new playback context.
                // AppendAndPlay: append album songs to queue and start playing
                use nokkvi_data::types::player_settings::EnterBehavior;
                if self.settings.enter_behavior == EnterBehavior::AppendAndPlay
                    && let Ok(index) = album_id_str.parse::<usize>()
                    && let Some(album) = self.library.albums.get(index)
                {
                    let id = album.id.clone();
                    let name = album.name.clone();
                    let shuffle = self.activate_shuffle_directive(force, false);
                    self.guard_play_action();
                    self.clear_active_playlist();
                    return self.shell_fire_and_forget_task(
                        move |shell| async move { shell.add_album_and_play(&id, shuffle).await },
                        format!("Playing '{name}'"),
                        "append album and play",
                    );
                }
                // PlayAll / PlaySingle: replace queue with album (PlaySingle = PlayAll for albums)
                let shuffle = self.activate_shuffle_directive(force, false);
                return self.play_entity_task(
                    |app| &app.library.albums,
                    &album_id_str,
                    "album",
                    |a| a.id.clone(),
                    move |shell, id| async move { shell.play_album(&id, shuffle).await },
                );
            }
            AlbumsAction::AddBatchToQueue(payload) => {
                return self.add_or_insert_batch_to_queue_task(payload);
            }
            AlbumsAction::PlayBatch(payload, force) => {
                self.albums_page
                    .common
                    .slot_list
                    .clear_selection_indices_only();
                return self.play_batch_task(payload, force);
            }
            AlbumsAction::PlaySelection(payload, force) => {
                self.albums_page
                    .common
                    .slot_list
                    .clear_selection_indices_only();
                return self.play_selection_task(crate::View::Albums, payload, force);
            }
            AlbumsAction::LoadLargeArtwork(album_id_str) => {
                if let Ok(index) = album_id_str.parse::<usize>() {
                    // Resolve the actual album ID using the expansion state and
                    // the passed index. Drop the borrow before calling &mut self
                    // methods below. Albums uses expansion-aware lookup; the
                    // other paged views (Artists, Songs) use direct lookups.
                    let resolved_album_id = self
                        .albums_page
                        .expansion
                        .get_entry_at(index, &self.library.albums, |a| &a.id)
                        .map(|entry| match entry {
                            crate::views::expansion::SlotListEntry::Parent(album) => {
                                album.id.clone()
                            }
                            crate::views::expansion::SlotListEntry::Child(_song, parent_id) => {
                                parent_id
                            }
                        });

                    let mut tasks = Vec::new();
                    // Direct call (rather than dispatching Message::Artwork(LoadLarge))
                    // so the load starts in the same tick as the action; a step
                    // behind a cover still on its way waits for it (`panel_art_step`).
                    if let Some(album_id) = resolved_album_id {
                        tasks.push(self.panel_art_step(
                            Some(View::Albums),
                            crate::state::PanelArt::Album(album_id.clone()),
                        ));
                        // The panel's notes follow the same centring.
                        tasks.push(self.album_info_settle_task(album_id));
                    }

                    // Prefetch viewport mini artwork + chain a page-load if
                    // scrolling near the loaded edge.
                    tasks.extend(self.prefetch_and_maybe_load_next_page::<AlbumsTarget>(
                        Self::handle_albums_load_page,
                    ));

                    if !tasks.is_empty() {
                        return Task::batch(tasks);
                    }
                }
            }
            AlbumsAction::LoadPage(offset) => {
                return self.handle_albums_load_page(offset);
            }
            AlbumsAction::ExpandAlbum(album_id) => {
                // Load tracks for the album and send them back to the view
                let id = album_id.clone();

                // CRITICAL FIX: Ensure large artwork is fetched when expanding an album via mouse click.
                // Standard navigation triggers this automatically, but FocusAndExpand skips standard focus.
                let artwork_task = self.handle_load_large_artwork(id.clone());
                // Same for the panel's notes: a "N songs" click or a link's
                // find-and-expand centres the album without a scroll step.
                let info_task = self.album_info_settle_task(id.clone());

                let tracks_task = self.expand_load_children_task(
                    move |shell| async move {
                        let albums_vm = shell.albums().clone();
                        albums_vm.load_album_songs(&id).await
                    },
                    move |songs: Vec<nokkvi_data::types::song::Song>| {
                        let tracks: Vec<nokkvi_data::backend::songs::SongUIViewData> =
                            songs.into_iter().map(Into::into).collect();
                        Message::Albums(AlbumsMessage::TracksLoaded(album_id, tracks))
                    },
                    "load album tracks",
                );

                return Task::batch([artwork_task, info_task, tracks_task]);
            }
            AlbumsAction::PlayAlbumFromTrack(album_id, track_idx, force) => {
                // Browsing panel: redirect play → add song to queue, before
                // the play prologue since it is an add.
                if self.library_play_adds_to_queue(crate::View::Albums) {
                    let song_id = self
                        .albums_page
                        .expansion
                        .children
                        .get(track_idx)
                        .map(|s| s.id.clone());
                    if let Some(sid) = song_id {
                        let title = self
                            .albums_page
                            .expansion
                            .children
                            .get(track_idx)
                            .map_or_else(|| "song".to_string(), |s| s.title.clone());
                        return self.shell_fire_and_forget_task(
                            move |shell| async move {
                                shell.add_song_to_queue_by_id(&sid, &album_id).await
                            },
                            format!("Added '{title}' to queue"),
                            "add song to queue",
                        );
                    }
                    return Task::none();
                }
                let shuffle = self.activate_shuffle_directive(force, true);
                return self.queue_play_task(
                    move |shell| async move {
                        shell
                            .play_album_from_track(&album_id, track_idx, shuffle)
                            .await
                    },
                    || Message::Navigation(NavigationMessage::QueueAfterPlay),
                    "Failed to play album from track".into(),
                );
            }

            AlbumsAction::SetRating(item_id, kind, new_rating) => {
                let current = if matches!(kind, ItemKind::Album) {
                    Self::find_current_rating(
                        &self.library.albums,
                        &item_id,
                        |a| &a.id,
                        |a| a.rating,
                    )
                } else {
                    // Song within expanded album
                    Self::find_current_rating(
                        &self.albums_page.expansion.children,
                        &item_id,
                        |s| &s.id,
                        |s| s.rating,
                    )
                };
                return self.set_item_rating_task(item_id, kind, new_rating, current);
            }
            AlbumsAction::ToggleStar(item_id, kind, star) => {
                return self.toggle_star_with_revert_task(item_id, kind, star);
            }
            AlbumsAction::AddBatchToMix(seeds) => {
                return self.add_seeds_to_mix(seeds);
            }
            AlbumsAction::InstantMix(request) => {
                return self.start_instant_mix(request);
            }
            AlbumsAction::AddBatchToPlaylist(payload) => {
                return self.handle_add_batch_to_playlist(payload);
            }
            AlbumsAction::PlayNext(id) => {
                use nokkvi_data::types::batch::{BatchItem, BatchPayload};
                let payload = BatchPayload::new().with_item(BatchItem::Album(id));
                return self.play_next_batch_task(payload);
            }
            AlbumsAction::ShowInfo(item) => {
                return self.update(Message::InfoModal(
                    crate::widgets::info_modal::InfoModalMessage::Open(item),
                ));
            }
            AlbumsAction::ShowInFolder(album_id) => {
                return self.show_album_in_folder_task(album_id);
            }
            AlbumsAction::ShowSongInFolder(path) => {
                return self.handle_show_in_folder(path);
            }
            AlbumsAction::RefreshArtwork(album_id) => {
                return self.update(Message::Artwork(ArtworkMessage::RefreshAlbumArtwork(
                    album_id,
                )));
            }
            AlbumsAction::FindSimilar(id, seed_name) => {
                return Task::done(Message::Find(FindMessage::Similar { id, seed_name }));
            }
            AlbumsAction::TopSongs(artist_name, artist_id) => {
                return Task::done(Message::Find(FindMessage::TopSongs {
                    artist_name,
                    artist_id,
                }));
            }
            AlbumsAction::ColumnVisibilityChanged(col, value) => {
                return self.persist_column_visibility(col, value);
            }
            // Common actions: `handle_common_view_action` above returned early for
            // each of these. `None` has nothing to do.
            AlbumsAction::SearchChanged(_)
            | AlbumsAction::SortModeChanged(_)
            | AlbumsAction::SortOrderChanged(_)
            | AlbumsAction::RefreshViewData
            | AlbumsAction::CenterOnPlaying
            | AlbumsAction::NavigateAndFilter(..)
            | AlbumsAction::NavigateAndExpandArtist(_)
            | AlbumsAction::SimilarArtists(_)
            | AlbumsAction::NavigateAndExpandGenre(_)
            | AlbumsAction::None => {}
        }

        cmd.map(Message::Albums)
    }

    /// Routes `Message::AlbumsLoader(...)` arrivals to the existing
    /// `handle_albums_loaded` / `handle_albums_page_loaded` handlers.
    /// Mirrors the Genres dispatcher; the paged shape adds a second
    /// variant for `PageLoaded`.
    pub(crate) fn dispatch_albums_loader(
        &mut self,
        msg: crate::app_message::AlbumsLoaderMessage,
    ) -> Task<Message> {
        use crate::app_message::AlbumsLoaderMessage;
        match msg {
            AlbumsLoaderMessage::Loaded {
                result,
                total_count,
                background,
                anchor_id,
                replace,
            } => self.handle_albums_loaded(result, total_count, background, anchor_id, replace),
            AlbumsLoaderMessage::PageLoaded {
                slot,
                result,
                total_count,
            } => self.handle_albums_page_loaded(slot, result, total_count),
            AlbumsLoaderMessage::InfoLoaded {
                generation,
                album_id,
                result,
            } => self.handle_album_info_loaded(generation, &album_id, result),
            AlbumsLoaderMessage::InfoSettled(album_id) => self.handle_album_info_settled(album_id),
        }
    }
}
