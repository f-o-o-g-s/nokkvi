//! Window event handlers

use iced::Task;
use nokkvi_data::{audio, types::song::SongCover};

use super::{
    GenresTarget, PlaylistsTarget,
    components::{
        ArtworkGate, prefetch_album_artwork_tasks, prefetch_song_artwork_tasks,
        queue_row_artwork_tasks, song_cover_entry,
    },
    editor::EditorTarget,
    list_target::ListTarget,
    nav_line::NavLine,
    queue::QueueTarget,
};
use crate::{
    Nokkvi, View,
    app_message::{ArtworkMessage, Message},
    app_view::LibraryPage,
};

impl Nokkvi {
    pub(crate) fn handle_window_resized(&mut self, width: f32, height: f32) -> Task<Message> {
        // A window that grows back to the pane layout's size uncovers its
        // panes (`layout_fits`), and their views load like any that come on
        // screen (in the settle after this message).
        self.window.width = width;
        self.window.height = height;
        // The panes are read below: fit them to their minimums at this size.
        // What the player is drawn as follows the window's height, and the
        // lists keep their cursors' rows clear of it: settled after the fit,
        // which its hosts are read through (a cover pane kept at its width
        // read as too small for the lifted card, and brought it up).
        self.fit_panes();
        let dock = self.layout.player_dock;
        self.sync_pane_hosts();
        self.show_a_player_the_window_lifted(dock);
        // Anchored overlays (context menus, checkbox dropdowns) point at
        // pixel positions captured pre-resize; close them so they don't end
        // up in the wrong spot.
        self.open_menu = None;

        // Recompute the player bar's responsive layout with per-mode
        // hysteresis. Done here (not in view()) so view() stays pure — it
        // just reads the already-computed layout off self.
        self.player_bar_layout = crate::widgets::player_bar::compute_layout(
            self.bar_fold_width(width),
            self.player_bar_layout,
        );

        // Recompute dynamic slot count for the new window size and sync it
        // to every view's SlotListView. Without this, prefetch_indices() uses
        // a stale slot_count (default 9) and under-fetches artwork for tall windows.
        self.resync_slot_counts_on_the_cursors();

        // Re-prefetch mini artwork for the views on screen since more slots
        // may now be visible.
        // The layout rules read the new size once it has stopped changing.
        let ruled = self.auto_layout_timer();
        Task::batch([self.prefetch_on_screen_artwork(), ruled])
    }

    /// [`Self::resync_slot_counts`] where the lists may have got shorter: one
    /// that did keeps its cursor's row in view, as the slots do. One scrolled
    /// away from it, or that lost no height, stays where it is.
    pub(crate) fn resync_slot_counts_on_the_cursors(&mut self) {
        let cursors = self
            .all_slot_list_commons_mut()
            .map(|common| common.slot_list.cursor_and_height());
        let editor = self.playlist_editor.as_ref();
        let edited = editor.and_then(|editor| editor.common.slot_list.cursor_and_height());
        self.resync_slot_counts();
        if cursors.iter().any(Option::is_some) || edited.is_some() {
            for (common, cursor) in self.all_slot_list_commons_mut().into_iter().zip(cursors) {
                if let Some(cursor) = cursor {
                    common.slot_list.keep_on_show(cursor);
                }
            }
            if let (Some(editor), Some(cursor)) = (self.playlist_editor.as_mut(), edited) {
                editor.common.slot_list.keep_on_show(cursor);
            }
            self.resync_slot_counts();
        }
    }

    /// Recompute every page's stored `slot_count` so it equals the count the
    /// page's view renders. Each page's count comes from the SAME chrome
    /// helper and inputs its view reads: `library_page_chrome` for the pooled
    /// library pages, `queue_chrome_inputs` for the queue, and
    /// `editor_effective_chrome` for the playlist editor. The inputs cover
    /// the header's auto-hide collapse (held expanded by an open header menu),
    /// the select-all bar, the queue's playlist detail block, and the pane the
    /// page renders in, which sizes any artwork stacked above the list.
    ///
    /// The stored count is read between renders by the within-list drag
    /// mappers (queue, editor), find-and-expand landing (`idx + slot_count /
    /// 2`), the scrollbar thumb, `get_center_item_index`, and the prefetch
    /// radius; a drift lands drags and found rows off by one or two.
    ///
    /// The lists some views show instead of slots are kept current here too
    /// ([`Self::sync_list`]).
    pub(crate) fn resync_slot_counts(&mut self) {
        use crate::widgets::slot_list::SlotListConfig;

        let window_height = self.window.height;
        // What the top navigation is drawn as, asked once for every page.
        let line = self.nav_line();

        // `LibraryPage::ALL` plus the queue name every page in
        // `all_slot_list_commons_mut` (pinned by
        // `library_pages_and_the_queue_cover_every_pooled_page`).
        for page in LibraryPage::ALL {
            self.resync_library_page(page, line);
        }

        // The queue stacks its own bars above the list (the playing playlist's
        // detail block and its hairline, the select-all bar), renders
        // at the split view's pane width while the browsing panel is open, and
        // holds its header expanded while a header menu is open. Size it from
        // the SAME chrome helper and inputs its view() reads, so the stored
        // count its within-list drag maps slots→rows against equals the
        // rendered count: otherwise a pick grabs the row above the one under
        // the cursor (two above near the end of the list).
        let queue_chrome =
            crate::views::queue::view::queue_effective_chrome(&self.queue_chrome_inputs_on(line));
        let queue_height = self.queue_pane_height();
        self.queue_page.common.slot_list.slot_count =
            SlotListConfig::with_dynamic_slots(queue_height, queue_chrome).slot_count;
        self.sync_list::<QueueTarget>(queue_height - queue_chrome);

        // The playlist editor is NOT one of the pooled pages: it renders in
        // place of the view header (its edit bar instead) at the narrower
        // queue-pane width, so its footprint differs from every page above.
        // Size it from its OWN view() chrome so the within-list drag maps
        // slots→items against the real rendered count — otherwise the stored
        // count stays at the SlotListView default and every drag off a >N-track
        // (or scrolled) playlist grabs/drops the wrong row.
        if self.playlist_editor.is_some() {
            let width = self.content_pane_width() * crate::app_view::QUEUE_PANE_FRACTION;
            if let Some(editor) = self.playlist_editor.as_mut()
                // Tracks sessions only — a Rules session renders its evaluated
                // preview through its own state, not `editor.common.slot_list`,
                // and at a different pane width, so the Tracks chrome would set a
                // wrong (and unused) count there.
                && editor.rules_session().is_none()
            {
                let chrome = crate::views::playlist_editor::view::editor_effective_chrome(
                    width,
                    window_height,
                    editor.columns.select,
                );
                editor.common.slot_list.slot_count =
                    SlotListConfig::with_dynamic_slots(window_height, chrome).slot_count;
                self.sync_list::<EditorTarget>(window_height - chrome);
            }
        }
    }

    fn resync_library_page(&mut self, page: LibraryPage, line: NavLine) {
        let chrome = self.library_page_chrome_on(page, line);
        self.library_page_common_mut(page).slot_list.slot_count = chrome.slot_count();
        // As tall as the pane it is in, the browsing panel's or its own.
        self.sync_view_list(page.view(), chrome.pane_height - chrome.effective());
    }

    /// [`Self::resync_slot_counts`] for the two pages that settle at the end of
    /// an update (`settle_history`, `settle_stats`), whose rows can be others
    /// since: drawn in the old heights they jumped until the next message.
    pub(crate) fn resync_settled_pages(&mut self) {
        let line = self.nav_line();
        for page in [LibraryPage::History, LibraryPage::Stats] {
            self.resync_library_page(page, line);
        }
    }

    /// [`Self::prefetch_view_artwork`] for every view on screen: the one
    /// filling the content area, or each pane's. For the edges that resize
    /// them all at once (the window, the pane layout).
    pub(crate) fn prefetch_on_screen_artwork(&mut self) -> Task<Message> {
        let tasks: Vec<Task<Message>> = self
            .views_on_screen()
            .into_iter()
            .map(|view| self.prefetch_view_artwork(view))
            .collect();
        Task::batch(tasks)
    }

    /// Prefetch mini artwork for whatever slots are currently visible in
    /// `view`, plus the centered slot's large artwork. Called on window
    /// resize (slot_count change), on view switch, and on every roulette tick
    /// once the spin advances to a new offset (throttled at the call site).
    ///
    /// The center-large dispatch matches the per-view tab/click flow so
    /// scroll-driven offset changes (window resize, roulette) keep the
    /// right-side panel updating in step with the wheel — without it,
    /// Albums/Artists/Songs/Queue would show whatever was cached when the
    /// spin started, since their normal-flow `LoadLargeArtwork` is wired to
    /// `NavigateUp/Down`/`SetOffset` actions, not to viewport prefetch.
    pub(crate) fn prefetch_view_artwork(&mut self, view: View) -> Task<Message> {
        let shell = match &self.app_service {
            Some(s) => s,
            None => return Task::none(),
        };

        match view {
            View::Albums => {
                let albums_vm = shell.albums().clone();
                let gate = ArtworkGate::new(&self.artwork);
                let (queued, mut tasks) = prefetch_album_artwork_tasks(
                    &self.albums_page.common.slot_list,
                    &self.library.albums,
                    &gate,
                    albums_vm,
                    crate::update::components::album_prefetch_entry,
                );
                drop(gate);
                self.claim_minis(queued);
                if let Some(task) = self.center_large_artwork_load_task(View::Albums) {
                    tasks.push(task);
                }
                Task::batch(tasks)
            }
            View::Queue => {
                let albums_vm = shell.albums().clone();
                let gate = ArtworkGate::new(&self.artwork);
                let items = self.filter_queue_songs();
                let (queued, mut tasks) = queue_row_artwork_tasks(
                    &self.queue_page.common.slot_list,
                    &items,
                    &gate,
                    albums_vm,
                    self.settings.track_artwork,
                );
                drop(items);
                drop(gate);
                self.claim_minis(queued);
                if let Some(task) = self.center_large_artwork_load_task(View::Queue) {
                    tasks.push(task);
                }
                Task::batch(tasks)
            }
            View::Songs => {
                let albums_vm = shell.albums().clone();
                let mode = self.settings.track_artwork;
                let gate = ArtworkGate::new(&self.artwork);
                let (queued, mut tasks) = prefetch_song_artwork_tasks(
                    &self.songs_page.common.slot_list,
                    &self.library.songs,
                    &gate,
                    albums_vm,
                    |s| song_cover_entry(s, &s.updated_at, mode),
                );
                drop(gate);
                self.claim_minis(queued);
                if let Some(task) = self.center_large_artwork_load_task(View::Songs) {
                    tasks.push(task);
                }
                Task::batch(tasks)
            }
            View::History => {
                let mut tasks = vec![self.prefetch_history_covers()];
                if let Some(task) = self.center_large_artwork_load_task(View::History) {
                    tasks.push(task);
                }
                Task::batch(tasks)
            }
            // A list always, whose thumbnails go with its rows
            // (`StatsTarget::on_show`).
            View::Stats => {
                (self.center_large_artwork_load_task(View::Stats)).unwrap_or_else(Task::none)
            }
            View::Artists => {
                let mut tasks = vec![self.prefetch_artist_mini_artwork_tasks()];
                if let Some(task) = self.center_large_artwork_load_task(View::Artists) {
                    tasks.push(task);
                }
                Task::batch(tasks)
            }
            // Asked for without a click, which would drop the ticked rows and
            // move the highlight.
            View::Genres => GenresTarget::on_show(self),
            View::Playlists => PlaylistsTarget::on_show(self),
            View::Radios => {
                let mut tasks = vec![self.prefetch_radio_logo_tasks()];
                if let Some(task) = self.center_large_artwork_load_task(View::Radios) {
                    tasks.push(task);
                }
                Task::batch(tasks)
            }
            View::PlaylistEditor => self.editor_artwork_prefetch_tasks(),
            // Harbour warms its shelf artwork through the Harbour loader,
            // not the slot-list viewport prefetch.
            View::Harbour | View::Settings => Task::none(),
        }
    }

    pub(crate) fn handle_scale_factor_changed(&mut self, scale_factor: f32) -> Task<Message> {
        self.window.scale_factor = scale_factor;
        Task::none()
    }

    pub(crate) fn handle_play_sfx(&self, sfx_type: audio::SfxType) -> Task<Message> {
        self.sfx_engine.play(sfx_type);
        Task::none()
    }

    /// Dispatch the per-view "load large artwork for the centered slot"
    /// task, mirroring what each view's normal `NavigateUp`/`NavigateDown`/
    /// `SetOffset` action emits. Returns `None` when the view doesn't have
    /// a per-slot large-artwork concept (Genres/Playlists drive their
    /// collage panel through a separate `LoadArtwork` action, and
    /// `prefetch_view_artwork` through `ListTarget::on_show`), when
    /// the centered item's artwork is already cached (the Albums and Artists
    /// arms still start their info settle timer then), when the view has no
    /// artwork panel to draw it in (`view_artwork_shown`), or when there is
    /// no active session.
    pub(crate) fn center_large_artwork_load_task(&mut self, view: View) -> Option<Task<Message>> {
        self.app_service.as_ref()?;
        // No artwork panel to draw it in: the pane layout's Browsing Art pane is
        // this view's column and follows another view.
        if !self.view_artwork_shown(view) {
            return None;
        }
        let mode = self.settings.track_artwork;

        match view {
            View::Albums => {
                let album_id = self.centred_album_id()?;
                // The panel's notes follow the centre too. A roulette spin
                // asks about none of the albums it sweeps past
                // (`album_notes_wanted`).
                let info = self.album_info_settle_task(album_id.clone());
                if self.artwork.large_artwork.peek(&album_id).is_some() {
                    return Some(info);
                }
                Some(Task::batch([
                    Task::done(Message::Artwork(ArtworkMessage::LoadLarge(album_id))),
                    info,
                ]))
            }
            View::Songs => {
                let total = self.library.songs.len();
                let center_idx = self.songs_page.common.get_center_item_index(total)?;
                let album_id = self
                    .library
                    .songs
                    .get(center_idx)?
                    .cover_key(mode)?
                    .to_owned();
                if self.artwork.large_artwork.peek(&album_id).is_some() {
                    return None;
                }
                Some(Task::done(Message::Artwork(ArtworkMessage::LoadLarge(
                    album_id,
                ))))
            }
            View::History => {
                let row = (self.history_page.common).get_center_item_index(self.history.rows.len());
                let key = self.history.cover_song(row)?.cover_key(mode)?.to_owned();
                if self.artwork.large_artwork.peek(&key).is_some() {
                    return None;
                }
                Some(Task::done(Message::Artwork(ArtworkMessage::LoadLarge(key))))
            }
            View::Stats => {
                let key = self.stats_panel_cover()?;
                if self.artwork.large_artwork.peek(&key).is_some() {
                    return None;
                }
                Some(Task::done(Message::Artwork(ArtworkMessage::LoadLarge(key))))
            }
            View::Queue => {
                // A queue that is the list alone (in a pane beside other
                // panes) has no panel to draw a full-size cover in.
                if !self.queue_has_artwork_panel() {
                    return None;
                }
                // queue/view.rs falls back to the centered song's artwork
                // whenever the playing song's isn't cached, so we always
                // want the centered slot's large artwork ready (matches
                // `load_queue_viewport_artwork`'s unconditional dispatch).
                let songs = self.filter_queue_songs();
                let total = songs.len();
                let center_idx = self.queue_page.common.get_center_item_index(total)?;
                let album_id = songs.get(center_idx)?.cover_key(mode)?.to_owned();
                if self.artwork.large_artwork.peek(&album_id).is_some() {
                    return None;
                }
                Some(Task::done(Message::Artwork(ArtworkMessage::LoadLarge(
                    album_id,
                ))))
            }
            View::Artists => {
                let artist_id = self.centred_artist_id()?;
                // The art, and the info settle. A roulette spin asks about
                // none of the artists it sweeps past (`artist_info_wanted`):
                // it plays its pick, and the next centring asks.
                Some(self.artist_center_tasks(artist_id))
            }
            // Shared with the `RadiosAction::None` browse arm so both center-load
            // paths agree on which station to load (see the helper).
            View::Radios => self.radio_center_large_load_task(),
            View::Harbour
            | View::Genres
            | View::Playlists
            | View::Settings
            | View::PlaylistEditor => None,
        }
    }

    /// Load task for the centered Radios station's large logo — the single
    /// source of truth shared by the view-enter/resize prefetch
    /// ([`Self::center_large_artwork_load_task`]) and the `RadiosAction::None`
    /// browse arm in `handle_radios`. Uses the EFFECTIVE center
    /// (`common.get_center_item_index`, which honors the click-focus
    /// `selected_offset`) so the prefetch targets the station the panel actually
    /// shows — not the raw viewport center the two paths previously disagreed on.
    /// Returns `None` when there's no session, the centered station has no
    /// uploaded logo (logo-less stations get their large panel from the ICY
    /// capture), or its large art is already cached.
    pub(crate) fn radio_center_large_load_task(&self) -> Option<Task<Message>> {
        self.app_service.as_ref()?;
        let stations = self.filter_radio_stations();
        let center_idx = self
            .radios_page
            .common
            .get_center_item_index(stations.len())?;
        let station = stations.get(center_idx)?;
        station.logo_cover_art()?;
        let station_id = station.id.clone();
        if self.artwork.radio_large_art.peek(&station_id).is_some() {
            return None;
        }
        Some(Task::done(Message::Artwork(
            ArtworkMessage::LoadRadioLarge(station_id),
        )))
    }

    /// The thumbnail entries of the Artists viewport (`artist_mini_entry`):
    /// the server's own cover at the artist's image hash (Navidrome 0.64+;
    /// artists have no `updated_at`), `None` on an older server. Art the
    /// server marked absent comes from the artist's poster, or not at all.
    fn artist_viewport_entries(&self) -> Vec<nokkvi_data::types::image_info::ArtistMini> {
        let total = self.library.artists.len();
        self.artists_page
            .common
            .slot_list
            .prefetch_indices(total)
            .filter_map(|idx| self.library.artists.get(idx))
            .filter_map(|artist| {
                nokkvi_data::types::image_info::artist_mini_entry(
                    &artist.id,
                    &artist.image,
                    artist.poster(),
                )
            })
            .collect()
    }

    /// The thumbnails the Artists viewport prefetch would fetch: the viewport's entries through Harbour's
    /// [`artist_minis_to_warm`](Self::artist_minis_to_warm), the one gate
    /// every `ar-` mini surface shares (the version-aware
    /// [`should_refetch`](crate::update::components::should_refetch) plus
    /// the in-flight set). A changed artist image refetches; on an older
    /// server the `None` version gates exactly like the old id-only
    /// `contains` + failed-at-`None` check.
    pub(crate) fn artist_minis_to_fetch(&self) -> Vec<nokkvi_data::types::image_info::ArtistMini> {
        self.artist_minis_to_warm(self.artist_viewport_entries())
    }

    /// Dispatch async fetches for any uncached artist mini artwork in the
    /// current viewport ([`Self::artist_minis_to_fetch`]), claiming each id
    /// in `album_art_pending`. Returns a batch of tasks producing
    /// `ArtworkMessage::Loaded`.
    ///
    /// Shared by: `handle_artists_loaded`, `handle_artists` (slot list change),
    /// and `prefetch_view_artwork` (window resize / view switch).
    pub(crate) fn prefetch_artist_mini_artwork_tasks(&mut self) -> Task<Message> {
        let albums_vm = match self.app_service.as_ref() {
            Some(svc) => svc.albums().clone(),
            None => return Task::none(),
        };
        let planned = self.artist_minis_to_fetch();
        Task::batch(self.dispatch_artist_minis(planned, &albums_vm))
    }
}
