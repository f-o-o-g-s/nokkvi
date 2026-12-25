//! Queue data loading and component message handlers

use std::collections::HashSet;

use iced::Task;
use nokkvi_data::{
    backend::queue::QueueSongUIViewData,
    types::{
        ItemKind, player_settings::QueueLayout, queue::MoveBatchTarget,
        queue_sort_mode::QueueSortMode, song::SongCover,
    },
    utils::{noun::Noun, reorder::move_block_before, search::ShownRows},
};
use tracing::{debug, error, trace};

use super::{
    components::{ArtworkGate, duplicates_removed_text, queue_row_artwork_tasks},
    list_target::ListTarget,
};
use crate::{
    Nokkvi, View,
    app_message::{ArtworkMessage, Message, NavigationMessage, PlaybackMessage, SplitViewMessage},
    views::{self, QueueAction, QueueMessage, queue::FollowHold},
    widgets::{
        SlotListPageMessage, SlotListPageState,
        drag_column::DragEvent,
        list_layout::{ListItem, ListShape},
        list_view::{groups_albums, list_metrics},
    },
};

/// The Queue's side of the shared list.
pub(crate) struct QueueTarget;

impl ListTarget for QueueTarget {
    const VIEW: Option<View> = Some(View::Queue);
    const SEARCHES_HERE: bool = true;

    fn common(app: &Nokkvi) -> Option<&SlotListPageState> {
        Some(&app.queue_page.common)
    }

    fn common_mut(app: &mut Nokkvi) -> Option<&mut SlotListPageState> {
        Some(&mut app.queue_page.common)
    }

    fn shape(app: &Nokkvi) -> Option<ListShape> {
        Some(ListShape {
            albums: groups_albums(app.settings.queue_layout)?,
            metrics: list_metrics(
                app.list_scale(),
                app.settings.list_row_height,
                app.settings.list_spacing,
            ),
        })
    }

    fn revision(app: &Nokkvi) -> (u64, u64) {
        (app.library.queue_songs.revision(), 0)
    }

    fn items(app: &Nokkvi) -> Vec<ListItem<'_>> {
        app.filter_queue_songs()
            .iter()
            .map(|song| ListItem {
                key: song.entry_id,
                album_id: &song.album_id,
                disc: song.disc,
                seconds: song.duration_seconds,
                plays: song.play_count.unwrap_or(0),
                ..ListItem::default()
            })
            .collect()
    }

    fn on_show(app: &mut Nokkvi) -> Task<Message> {
        app.load_queue_viewport_artwork()
    }
}

impl Nokkvi {
    /// Resolve a per-row `entry_id` to its current position in
    /// `library.queue_songs`. This is the load-bearing drift-safety primitive
    /// for optimistic queue mutations — entry_id survives the optimistic-shift
    /// window that raw indices don't — so every queue reorder path resolves
    /// through it (mirrors `QueueManager::index_of_entry` on the backend side).
    pub(crate) fn queue_position_by_entry_id(&self, entry_id: u64) -> Option<usize> {
        self.library
            .queue_songs
            .iter()
            .position(|s| s.entry_id == entry_id)
    }

    /// Save a setting picked in the Queue's own toolbar. Its Settings row shows
    /// the same value: rebuild it on the next visit.
    fn pick_queue_setting(
        &mut self,
        key: &str,
        label: &str,
        options: &[&'static str],
    ) -> Task<Message> {
        self.settings_page.config_dirty = true;
        self.handle_settings_general(
            key.to_string(),
            nokkvi_data::types::setting_value::SettingValue::Enum {
                val: label.to_string(),
                options: options.to_vec(),
            },
        )
    }

    /// Where rows moved above the shown row at `to` go in the backend: above
    /// that song, or below the last one shown when `to` is past it. The
    /// backend can hold rows after that one which the Queue has not loaded.
    /// `None` for an empty queue.
    pub(crate) fn queue_move_target(&self, to: usize) -> Option<MoveBatchTarget> {
        let rows = &self.library.queue_songs;
        match rows.get(to) {
            Some(song) => Some(MoveBatchTarget::AboveEntry(song.entry_id)),
            None => Some(MoveBatchTarget::BelowEntry(rows.last()?.entry_id)),
        }
    }

    /// Load the queue's rows: the one place they are built
    /// (`QueueService::rows`), as the queue is when the load runs.
    pub(crate) fn handle_load_queue(&self) -> Task<Message> {
        self.shell_task(
            |shell| async move { Ok(shell.queue().rows().await) },
            |result| Message::QueueLoader(crate::app_message::QueueLoaderMessage::Loaded(result)),
        )
    }

    /// The highlighted queue row's `entry_id`, read against the rows the
    /// Queue shows (filtered under a search) before a reload replaces them.
    fn focused_queue_entry(&self) -> Option<u64> {
        let list = &self.queue_page.common.slot_list;
        // A list keeps its cursor on the song however it got there: nothing
        // re-centres it, so a row dropped above would leave it on another.
        let cursor = list.list().map(|_| list.viewport_offset);
        let row = list.selected_offset.or(cursor)?;
        self.filter_queue_songs().get(row).map(|song| song.entry_id)
    }

    /// [`Self::focused_queue_entry`] where the queue shows as a list, whose
    /// cursor stays on its song through an edit too; the slots keep their
    /// place in the queue instead.
    fn focused_list_entry(&self) -> Option<u64> {
        self.queue_page.common.slot_list.list()?;
        self.focused_queue_entry()
    }

    /// Put the highlight back on its song after a reload: a row dropped above
    /// it (a consume advance, another client's edit) would otherwise slide a
    /// different song under it. Dropped when the song is gone or no longer on
    /// screen, where it would steer the keys without the user seeing it.
    fn refocus_queue_entry(&mut self, entry: Option<u64>) {
        let Some(entry) = entry else {
            return;
        };
        let rows = self.filter_queue_songs();
        let total = rows.len();
        let row = rows.iter().position(|song| song.entry_id == entry);
        drop(rows);
        let list = &mut self.queue_page.common.slot_list;
        if list.list().is_some() {
            // The list may be scrolled away from its cursor, so off screen is
            // no reason to drop it. The wheel's view stays where it is.
            match row {
                Some(row) if list.selected_offset.is_some() => list.set_selected(row, total),
                Some(row) => list.viewport_offset = row,
                None => list.clear_focus_cursor(),
            }
            return;
        }
        let on_screen = row.filter(|&row| list.shows_item(row, total));
        match on_screen {
            Some(row) if list.selected_offset_pinned => list.pin_selected(row, total),
            Some(row) => list.set_selected(row, total),
            None => list.clear_focus_cursor(),
        }
    }

    /// The ticked rows' `entry_id`s and the anchor's, read against the rows
    /// the Queue shows before a reload replaces them. A plain click's one-row
    /// marker is no tick: `focused_queue_entry` carries that.
    fn ticked_queue_entries(&self) -> Option<(HashSet<u64>, Option<u64>)> {
        let (ticked, anchor) = self.queue_page.common.ticked_rows()?;
        let rows = self.filter_queue_songs();
        let entry = |row: usize| rows.get(row).map(|song| song.entry_id);
        Some((
            ticked.into_iter().filter_map(entry).collect(),
            anchor.and_then(entry),
        ))
    }

    /// Put the ticks back on their songs after a reload: every song change
    /// reloads the queue, and Ctrl+D with the ticks gone took the highlighted
    /// row, the playing one under Auto-Follow. A song that left the queue
    /// takes its tick along; a replaced queue holds none of them.
    fn retick_queue_entries(&mut self, ticked: Option<(HashSet<u64>, Option<u64>)>) {
        let Some((ticked, anchor)) = ticked else {
            return;
        };
        let mut anchor_row = None;
        let mut ticked_rows = std::collections::BTreeSet::new();
        for (row, song) in self.filter_queue_songs().iter().enumerate() {
            if ticked.contains(&song.entry_id) {
                ticked_rows.insert(row);
            }
            if anchor == Some(song.entry_id) {
                anchor_row = Some(row);
            }
        }
        if ticked_rows.is_empty() {
            return;
        }
        let list = &mut self.queue_page.common.slot_list;
        // One tick left under the highlight would read as a plain click, which
        // the next jump drops: a list's cursor stays there without its marker.
        if ticked_rows.len() == 1
            && let Some(row) = list
                .selected_offset
                .take_if(|row| ticked_rows.contains(row))
            && list.list().is_some()
        {
            list.viewport_offset = row;
        }
        list.selected_indices = ticked_rows;
        list.anchor_index = anchor_row;
    }

    pub(crate) fn handle_queue_loaded(
        &mut self,
        result: Result<Vec<QueueSongUIViewData>, String>,
    ) -> Task<Message> {
        match result {
            Ok(songs) => {
                let focused = self.focused_queue_entry();
                let ticked = self.ticked_queue_entries();
                // A row this queue did not hold is new to the list, so
                // Auto-Follow has yet to show it.
                if self
                    .queue_page
                    .followed_entry
                    .is_some_and(|entry| self.queue_position_by_entry_id(entry).is_none())
                {
                    self.queue_page.followed_entry = None;
                }
                let old: HashSet<u64> = self.queue_entry_ids().into_iter().collect();
                // Another queue came in, over the one that was here.
                let replaced =
                    !old.is_empty() && !songs.iter().any(|song| old.contains(&song.entry_id));
                if replaced {
                    self.queue_page.dropped_at = None;
                }
                // The songs dropped from another pane, once here.
                let dropped: HashSet<u64> = songs
                    .iter()
                    .skip(self.queue_page.dropped_at.unwrap_or(songs.len()))
                    .map(|song| song.entry_id)
                    .take_while(|entry| !old.contains(entry))
                    .collect();
                self.library.queue_songs = songs.into();
                self.forget_replaced_order();
                if replaced && !self.queue_page.told_scattered {
                    self.hint_at_scattered_albums();
                }
                // The selection holds positions, which name other songs once
                // the rows change (consume-mode advance, SSE refresh); the
                // ticks go back on their own songs below.
                self.queue_page.common.slot_list.clear_multi_selection();
                // The viewport comes back onto the rows the Queue shows
                // first (a replaced queue can be shorter than the old offset,
                // which rendered every slot empty), so the highlight is
                // judged against the rows then on screen.
                let shown = self.filter_queue_songs().len();
                let list = &mut self.queue_page.common.slot_list;
                if shown > 0 && list.viewport_offset >= shown {
                    list.viewport_offset = shown - 1;
                }
                self.refocus_queue_entry(focused);
                self.retick_queue_entries(ticked);
                if !dropped.is_empty() {
                    self.queue_page.dropped_at = None;
                    let rows = self.filter_queue_songs();
                    let is_new = |song: &QueueSongUIViewData| dropped.contains(&song.entry_id);
                    let first = rows.iter().position(is_new);
                    let count = rows.iter().filter(|song| is_new(song)).count();
                    drop(rows);
                    if let Some(first) = first {
                        let list = &mut self.queue_page.common.slot_list;
                        list.show_dropped(first..first + count);
                    }
                }
                // With no row left to show, the list starts over at its top:
                // the old cursor would land on a later song of what is queued
                // next.
                if shown == 0 {
                    self.queue_page.common.slot_list.viewport_offset = 0;
                }

                // Honest sort label: an applied queue sort survives a reload
                // only while the reloaded order still matches the applied mode.
                // Every external repopulation (play album/playlist, session
                // restore, add/remove, consume advance, SSE refresh) lands here
                // with an order that may no longer match and reverts the
                // dropdown to its "Unsorted" placeholder. Demote-only —
                // `apply_queue_sort` is the sole promoter — so a queue that
                // merely coincides with a mode is never shown as applied.
                self.revalidate_queue_sorted();

                // Freeze the strip quad identity on the FIRST queue that
                // arrives for the active playlist context (PlayPlaylist
                // clears the snapshot; a restored session boots with it
                // empty) — at that moment queue order == playlist track
                // order. Later reloads (consume advance, sort, SSE) leave
                // the frozen ids untouched.
                if self.active_playlist_info.is_some() && self.strip_quad_album_ids.is_empty() {
                    self.snapshot_strip_quad_ids();
                }

                // Load artwork for queue songs using canonical prefetch
                let mut tasks: Vec<Task<Message>> = Vec::new();

                if let Some(shell) = &self.app_service {
                    // The slot indices name rows of the list the Queue shows
                    // (filtered under a search).
                    let rows = self.filter_queue_songs();
                    if !rows.is_empty() {
                        // Mini artwork prefetch using canonical helper
                        let mode = self.settings.track_artwork;
                        let gate = ArtworkGate::new(&self.artwork);
                        let (queued, prefetch) = queue_row_artwork_tasks(
                            &self.queue_page.common.slot_list,
                            &rows,
                            &gate,
                            shell.albums().clone(),
                            mode,
                        );
                        drop(gate);
                        tasks.extend(prefetch);

                        // Load large artwork for center song
                        let center_key = self
                            .queue_page
                            .common
                            .get_center_item_index(rows.len())
                            .and_then(|center_idx| rows.get(center_idx))
                            .and_then(|song| song.cover_key(mode))
                            .map(str::to_owned);
                        drop(rows);
                        self.claim_minis(queued);
                        if let Some(key) = center_key {
                            tasks
                                .push(Task::done(Message::Artwork(ArtworkMessage::LoadLarge(key))));
                        }
                    }
                }

                // Warm the "Playing From" strip's frozen quad tiles — the
                // restored viewport may sit far past the queue head, so the
                // visible-row prefetch above can miss exactly these albums.
                tasks.extend(self.strip_quad_prefetch_tasks());
                // …and its uploaded cover, which beats the quad when the
                // playlist has one.
                tasks.push(self.prefetch_active_playlist_custom_cover());

                // Focus slot list on current playing row by per-row entry_id
                // (only when auto_follow_playing is ON). entry_id was captured
                // alongside current_index in PlaybackStateUpdate under the qm
                // lock, so it identifies the right duplicate even across the
                // post-reload re-stamp.
                if self.settings.auto_follow_playing
                    && self.view_on_screen(View::Queue)
                    && let Some(entry_id) = self.queue_current.entry_id
                    && self.queue_page.follow_due(entry_id)
                {
                    tasks.push(Task::done(Message::Queue(
                        views::QueueMessage::FocusCurrentPlaying(entry_id, false),
                    )));
                }

                if !tasks.is_empty() {
                    return Task::batch(tasks);
                }
            }
            Err(e) => {
                if nokkvi_data::types::error::NokkviError::is_unauthorized_str(&e) {
                    return self.handle_session_expired();
                }
                error!("Error loading queue: {}", e);
                self.toast_error("Failed to load queue");
            }
        }
        Task::none()
    }

    pub(crate) fn handle_queue(&mut self, msg: views::QueueMessage) -> Task<Message> {
        if let Some(task) = crate::update::dispatch_view_chrome(self, &msg, crate::View::Queue) {
            return task;
        }
        // ── Fast path for scrollbar seek ──
        // During a scrollbar drag, CursorMoved fires on_seek hundreds of times
        // per second. The normal path re-filters the queue under a search
        // (O(n)), builds a HashSet over the artwork cache, and spawns fetch
        // tasks for the viewport — all per event. With 12k items and a search
        // active this starves the main thread and can lock the system.
        //
        // The seek handler only needs to move the viewport offset, so we
        // short-circuit here: move the offset, record the scroll for the
        // scrollbar fade animation, and return immediately.
        if let QueueMessage::SlotList(SlotListPageMessage::ScrollSeek(offset)) = &msg {
            let total = if self.queue_page.common.search_query.is_empty() {
                self.library.queue_songs.len()
            } else {
                self.filter_queue_songs().len()
            };
            self.queue_page.common.handle_set_offset(*offset, total);
            self.queue_page.common.slot_list.record_scroll();
            // Spawn two lightweight timers (no O(n) work, just gen_id guards):
            // 1. Fade timer (1.5s) — hides the scrollbar after drag ends
            // 2. Seek-settled timer (150ms) — loads artwork for final viewport
            return Task::batch([
                self.scrollbar_fade_timer(View::Queue),
                self.seek_settled_timer(View::Queue),
            ]);
        }

        // ── The list layouts' scroll ──
        if let QueueMessage::SlotList(message) = &msg
            && let Some(task) = self.scroll_list::<QueueTarget>(message)
        {
            return task;
        }

        // Keep slot_count in sync with the rendered slot list so drag index
        // translation uses the correct effective_center. The resync sizes the
        // queue from `queue_effective_chrome` over the same inputs its view
        // renders with (detail block, select bar, pane width, header collapse,
        // stacked artwork), so the stored count equals the rendered one.
        self.resync_slot_counts();

        // ── Fast paths for pointer motion ──
        // Every message published per cursor move returns from this block,
        // before the row list below is touched; a new one joins it here.
        //
        // Slot hover: the slot list republishes `HoverEnterSlot` on EVERY
        // `CursorMoved` while the cursor sits inside a row (`slot_list.rs`
        // `on_move`). Hover never moves `viewport_offset`, and
        // `prefetch_indices` is centered solely on the offset, so the prefetch
        // window on a hover frame is identical to the previous non-hover
        // frame's — re-running the tail below would (a) pay a cache-wide
        // HashSet build plus a fresh batch of `Task::perform`s per cursor pixel
        // (and an O(n) re-filter under a search) and (b) thrash the
        // version-aware mini-thumbnail dedup for a single-album queue
        // (album_id-keyed cache fed per-song `updated_at`), re-`put`ting the
        // `album_art` handle with a new `Id::unique()` texture for identical
        // bytes → visible flicker. Mirror the shared `hovered_slot` bookkeeping
        // (`views/mod.rs`) so cross-pane drag still tracks the row, then return.
        match &msg {
            QueueMessage::SlotList(SlotListPageMessage::HoverEnterSlot(h)) => {
                self.queue_page.common.slot_list.hovered_slot = Some(*h);
                return Task::none();
            }
            QueueMessage::SlotList(SlotListPageMessage::HoverExitSlot(h)) => {
                if self.queue_page.common.slot_list.hovered_slot == Some(*h) {
                    self.queue_page.common.slot_list.hovered_slot = None;
                }
                return Task::none();
            }
            // Drag motion: `DragColumn` publishes `Dragged` on EVERY
            // `CursorMoved` while a row is held (`drag_column.rs`). When the
            // body below still cloned the queue per message, this froze the
            // window on a ~20k-row queue: the events outpaced the handler, and
            // the release and the close request queued behind the backlog.
            // Record the live cursor, edge band, and drop-target slot for the
            // ghost + edge auto-scroll (or cancel under a search), then return.
            // Rows the auto-scroll brings into view get their artwork from the
            // tick (`tick_within_list_autoscroll`), not from this path.
            QueueMessage::DragReorder(DragEvent::Dragged {
                cursor,
                edge,
                target_slot,
            }) => {
                self.queue_page
                    .track_drag_motion(*cursor, *edge, *target_slot);
                return Task::none();
            }
            // Wheel over a plain lyrics sheet: a touchpad sends a burst of
            // pixel deltas, so this belongs here rather than in the tail. It
            // writes only `lyrics.drift_offset` — the queue's selection and
            // viewport are untouched.
            QueueMessage::LyricsWheel(delta_lines) => {
                self.handle_lyrics_wheel(*delta_lines);
                return Task::none();
            }
            // Everything else takes the path below. Listed rather than `_`, so
            // a new variant fails to compile until it is placed: one published
            // per cursor move joins the arms above. ScrollSeek returned from
            // its own fast path before this block.
            QueueMessage::SlotList(
                SlotListPageMessage::NavigateUp
                | SlotListPageMessage::NavigateDown
                | SlotListPageMessage::SetOffset(..)
                | SlotListPageMessage::ScrollSeek(_)
                | SlotListPageMessage::ScrollListBy(_)
                | SlotListPageMessage::ScrollListTo(_)
                | SlotListPageMessage::SelectRange(..)
                | SlotListPageMessage::ActivateCenter(_)
                | SlotListPageMessage::ClickPlay(_)
                | SlotListPageMessage::SelectionToggle(_)
                | SlotListPageMessage::SelectAllToggle
                | SlotListPageMessage::AddCenterToQueue
                | SlotListPageMessage::RefreshViewData
                | SlotListPageMessage::CenterOnPlaying
                | SlotListPageMessage::SearchQueryChanged(_)
                | SlotListPageMessage::SearchFocused(_)
                | SlotListPageMessage::SortModeSelected(_)
                | SlotListPageMessage::ToggleSortOrder
                | SlotListPageMessage::ToolbarHoverEnter
                | SlotListPageMessage::ToolbarHoverExit
                | SlotListPageMessage::ToolbarDropdownToggled(_),
            )
            | QueueMessage::DragReorder(DragEvent::Picked { .. } | DragEvent::Dropped { .. })
            | QueueMessage::FocusCurrentPlaying(..)
            | QueueMessage::ClickSetRating(..)
            | QueueMessage::ClickToggleStar(_)
            | QueueMessage::ContextMenuAction(..)
            | QueueMessage::AlbumMenuAction(..)
            | QueueMessage::SetLayout(_)
            | QueueMessage::SetRowHeight(_)
            | QueueMessage::SortModeSelected(_)
            | QueueMessage::RestoreOrder
            | QueueMessage::GroupAlbums
            | QueueMessage::ToggleColumnVisible(_)
            | QueueMessage::ToggleListColumn(_)
            | QueueMessage::Roulette
            | QueueMessage::EditPlaylist
            | QueueMessage::QuickSavePlaylist
            | QueueMessage::RefreshArtwork(_)
            | QueueMessage::EnterTheater
            | QueueMessage::SetBarOverCover(_)
            | QueueMessage::SetBarOverCoverStyle(_)
            | QueueMessage::SetBarOverCoverAutoHide(_)
            | QueueMessage::Milkdrop(_)
            | QueueMessage::NavigateAndFilter(..)
            | QueueMessage::NavigateAndExpandAlbum(_)
            | QueueMessage::NavigateAndExpandArtist(_)
            | QueueMessage::NavigateAndExpandGenre(_)
            | QueueMessage::SetOpenMenu(_)
            | QueueMessage::ArtworkColumnDrag(_)
            | QueueMessage::ArtworkColumnVerticalDrag(_)
            | QueueMessage::OpenDefaultPlaylistPicker
            | QueueMessage::OpenTrawl
            | QueueMessage::PushQueue
            | QueueMessage::PullQueue
            | QueueMessage::PlaylistStripHoverEnter(_)
            | QueueMessage::PlaylistStripHoverExit(_)
            | QueueMessage::PlaylistStripHoverSettled(_) => {}
        }

        // Slot indices are relative to the rows the view shows: a search's
        // matches while one is active, the full queue otherwise. Every read
        // borrows `library.queue_songs` through the field path, which stays
        // disjoint from `&mut self.queue_page` and the other fields the arms
        // write; a search keeps only its matches' positions
        // (`shown_at`), so a message never copies a row. Derive `rows` where
        // it is read (`ShownRows::at_positions`): a `&mut self` call ends the
        // borrow. The arms that change the search, the order, or (under a
        // search) the rows refresh `shown_at` before the tail reads it; drags
        // are blocked under a search, so the reorder arms always see every
        // row.
        let mut shown_at = self.queue_search_positions();
        let rows = ShownRows::at_positions(&self.library.queue_songs, shown_at.as_deref());
        let (cmd, action) = self.queue_page.update(msg, &rows);

        match action {
            QueueAction::PlaySong(index) => {
                // Guard: transition radio → queue.
                // Deliberately omit `enter_new_playback_context()` — this path only
                // moves the current-track pointer; queue contents (and the loaded
                // playlist header) must survive.
                self.guard_play_action();

                // Look up from FILTERED list since the slot list index is relative to filtered results
                let rows = ShownRows::at_positions(&self.library.queue_songs, shown_at.as_deref());
                if let Some(song) = rows.get(index) {
                    debug!(
                        "🎵 Playing song from queue: {} - {} (filtered index: {})",
                        song.title, song.artist, index
                    );

                    // Suppress auto-center for this track change — the user already
                    // sees the item they clicked/activated in the slot list.
                    self.suppress_next_auto_center = true;

                    // Per-row entry_id is drift-immune across the optimistic-
                    // mutation window AND disambiguates duplicate tracks (the
                    // legacy track_number-1 dance did the latter but not the
                    // former — a stale projection silently picked the wrong row).
                    let entry_id = song.entry_id;
                    return self.shell_task(
                        move |shell| async move { shell.play_entry_from_queue(entry_id).await },
                        |result| match result {
                            Ok(()) => Message::Playback(PlaybackMessage::Tick), // Trigger immediate UI update
                            Err(e) => {
                                error!(" Failed to play song from queue: {}", e);
                                crate::update::playback::play_failed_message(&e)
                            }
                        },
                    );
                }
            }
            QueueAction::SortModeChanged(sort_mode) => {
                debug!(" Queue sort mode changed to: {:?}", sort_mode);
                if matches!(sort_mode, QueueSortMode::Random) {
                    return self.dispatch_random_queue_shuffle();
                }
                let ascending = self.queue_page.common.sort_ascending;
                self.apply_queue_sort(sort_mode, ascending);
                shown_at = self.queue_search_positions();
            }
            QueueAction::SortOrderChanged(ascending) => {
                debug!(
                    "🔄 Queue sort order changed to: {}",
                    if ascending { "ASC" } else { "DESC" }
                );
                let sort_mode = self.queue_page.queue_sort_mode;
                if matches!(sort_mode, QueueSortMode::Random) {
                    // Random treats the order toggle as a re-shuffle trigger,
                    // mirroring how library views refresh their random sort.
                    return self.dispatch_random_queue_shuffle();
                }
                self.apply_queue_sort(sort_mode, ascending);
                shown_at = self.queue_search_positions();
            }
            QueueAction::GroupAlbums => {
                let moved = self.group_queue_albums();
                let said = match (moved, self.playing_song_splits_an_album()) {
                    (true, false) => "Songs grouped by album",
                    (true, true) => {
                        "Songs grouped by album. An album on both sides of the playing song stays in two parts."
                    }
                    (false, false) => "Albums are already grouped",
                    (false, true) => {
                        "Nothing to group: an album on both sides of the playing song stays in two parts."
                    }
                };
                self.toast_info(said);
                shown_at = self.queue_search_positions();
            }
            QueueAction::RestoreOrder => {
                self.restore_queue_order();
                self.toast_info("Queue order restored");
                shown_at = self.queue_search_positions();
            }
            QueueAction::SearchChanged(_query) => {
                // NOTE: Don't set search_input_focused or refocus here - text_input manages its own focus.
                // Setting flag causes race conditions with Escape (text_input captures it, flag stays stale)
                // Re-filter with updated search query for artwork prefetching
                shown_at = self.queue_search_positions();
                let rows = ShownRows::at_positions(&self.library.queue_songs, shown_at.as_deref());
                // Reset slot list offset to 0 for the new filtered count
                self.queue_page.common.slot_list.set_offset(0, rows.len());
            }
            QueueAction::FocusOnSong(entry_id, flash) => {
                // Find the row in the FILTERED list by its per-row entry_id —
                // drift-immune across the optimistic-mutation window where
                // `track_number` would still carry stale stamps from the
                // pre-mutation projection.
                let rows = ShownRows::at_positions(&self.library.queue_songs, shown_at.as_deref());
                if let Some(idx) = rows.iter().position(|s| s.entry_id == entry_id) {
                    trace!(
                        " [FOCUS] Found entry_id {} at filtered index {}",
                        entry_id, idx
                    );
                    self.queue_page.common.slot_list.set_offset(idx, rows.len());
                    self.queue_page.followed_entry = Some(entry_id);
                    self.queue_page.follow_hold = None;
                    // Only flash for active user actions (track change, MPRIS).
                    // Suppress for passive callers (view switch, queue reload)
                    // and during progressive queue loading.
                    if flash && self.library.queue_loading_total().is_none() {
                        self.queue_page.common.slot_list.flash_center();
                    }
                } else {
                    trace!(" [FOCUS] entry_id {} not found in filtered list", entry_id);
                }
            }
            QueueAction::SetRating(song_id, new_rating) => {
                // A song's rating is the same on every row that holds it, so
                // the whole queue answers for the rows a search shows.
                let current = Self::find_current_rating(
                    &self.library.queue_songs,
                    &song_id,
                    |s| s.id.as_str(),
                    |s| s.rating,
                );
                return self.set_item_rating_task(song_id, ItemKind::Song, new_rating, current);
            }
            QueueAction::ToggleStar(song_id, star) => {
                return self.toggle_star_with_revert_task(song_id, ItemKind::Song, star);
            }
            QueueAction::MoveItem {
                source_entry_id,
                to,
            } => {
                // The SOURCE is identified by per-row `entry_id` captured at
                // PICK time, so a mid-drag viewport shift (playback auto-follow
                // re-centering on a track change) or a queue reload can't make
                // it name a different row. Re-find its current position here at
                // drop time. `to` is the live drop item index into
                // `library.queue_songs` (== filtered while a drag is allowed,
                // since search blocks the drag); `to == len` appends.
                let Some(from) = self.queue_position_by_entry_id(source_entry_id) else {
                    return Task::none();
                };

                let len = self.library.queue_songs.len();
                if to == from || to == from + 1 {
                    // Let go in its own place: nothing moves, and the song
                    // takes the highlight as any dropped one does.
                    let list = &mut self.queue_page.common.slot_list;
                    list.set_selected(from, len);
                    list.show_dropped(from..from + 1);
                } else if to <= len {
                    // Capture the backend target by entry_id BEFORE the
                    // optimistic reorder shifts indices: insert above the row
                    // currently at `to`, or below the last one when `to` is past
                    // it. Sending entry_ids (not a raw index) lets the backend
                    // re-resolve under its own write lock, so a rapid second
                    // drag can't relocate the wrong server-side row — matching
                    // the MoveBatch path.
                    let Some(target_for_backend) = self.queue_move_target(to) else {
                        return Task::none();
                    };

                    let item = self.library.queue_songs.remove(from);
                    let insert_at = if from < to { to - 1 } else { to };
                    self.library.queue_songs.insert(insert_at, item);
                    // Keep the highlight on the moved row at its new position
                    // (the view no longer knows `from`, so the cursor lives here).
                    let new_len = self.library.queue_songs.len();
                    let list = &mut self.queue_page.common.slot_list;
                    list.set_selected(insert_at, new_len);
                    list.show_dropped(insert_at..insert_at + 1);

                    self.shell_spawn("queue_move_item", move |shell| async move {
                        shell
                            .move_queue_batch_by_entry_ids(
                                vec![source_entry_id],
                                target_for_backend,
                            )
                            .await;
                        Ok(())
                    });

                    // Drag reorder mutates the local order without a reload, so
                    // re-check whether it still matches the applied sort.
                    self.revalidate_queue_sorted();
                }
            }
            QueueAction::MoveBatch { entry_ids, target } => {
                // Multi-selection drag reorder, addressed end-to-end by per-row
                // `entry_id`: the source rows are snapshotted at PICK time (so a
                // mid-drag viewport shift / reload — or a reload that clears the
                // multi-selection — can't change which rows move), and every
                // position lookup here resolves through `entry_id` so a stale
                // `track_number` projection (post-optimistic-mutation) can't
                // pick the wrong row to remove or land before.
                if entry_ids.is_empty() {
                    return Task::none();
                }

                // Target — either a row's entry_id, or none if the user dropped
                // past the last row (`target == filtered len`).
                let target_entry_id =
                    ShownRows::at_positions(&self.library.queue_songs, shown_at.as_deref())
                        .get(target)
                        .map(|s| s.entry_id);
                let raw_target = target_entry_id
                    .and_then(|eid| self.queue_position_by_entry_id(eid))
                    .unwrap_or(self.library.queue_songs.len());
                let Some(target_for_backend) = self.queue_move_target(raw_target) else {
                    return Task::none();
                };

                // Resolve the entry_ids to their current positions in
                // `library.queue_songs` in ONE pass (ascending, each row once:
                // an unknown id matches no row, a repeated id collapses in the
                // set), so the optimistic local reorder operates on the same
                // rows the backend will. entry_id lookups survive the previous
                // batch's optimistic shift, closing the rapid-drag drift window.
                let picked: HashSet<u64> = entry_ids.iter().copied().collect();
                let indices: Vec<usize> = self
                    .library
                    .queue_songs
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| picked.contains(&s.entry_id))
                    .map(|(i, _)| i)
                    .collect();
                if indices.is_empty() {
                    return Task::none();
                }

                debug!(
                    "📦 [QUEUE] Batch move: {} items → target_eid {:?} (raw {})",
                    indices.len(),
                    target_entry_id,
                    raw_target,
                );

                // Optimistic local reorder: one pass that moves each row once.
                // The songs stay ticked, by identity: a reload during the drag
                // can have dropped a tick.
                move_block_before(&mut self.library.queue_songs, &indices, raw_target);
                let rows = self.filter_queue_songs();
                let total = rows.len();
                let dropped = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, song)| picked.contains(&song.entry_id))
                    .map(|(row, _)| row)
                    .collect();
                drop(rows);
                let common = &mut self.queue_page.common;
                common.select_dropped_rows(dropped, total);

                self.shell_spawn("queue_move_batch", move |shell| async move {
                    shell
                        .move_queue_batch_by_entry_ids(entry_ids, target_for_backend)
                        .await;
                    Ok(())
                });

                // Drag reorder mutates the local order without a reload, so
                // re-check whether it still matches the applied sort.
                self.revalidate_queue_sorted();
            }
            QueueAction::RemoveFromQueue(entry_ids) => {
                if entry_ids.is_empty() {
                    return Task::none();
                }

                let id_set: HashSet<u64> = entry_ids.iter().copied().collect();
                let title_text = if let [entry_id] = entry_ids[..] {
                    self.library
                        .queue_songs
                        .iter()
                        .find(|s| s.entry_id == entry_id)
                        .map(|s| format!("\"{}\"", s.title))
                        .unwrap_or_default()
                } else {
                    Noun::SONG.count(entry_ids.len())
                };
                // Optimistic: the backend removes exactly these rows.
                shown_at = self.remove_queue_rows(&id_set);
                self.toast_info(format!("Removed {title_text} from queue"));

                // Goes through `AppService::remove_queue_entries` so the
                // audio engine follows the queue when the playing row is
                // removed — a bare `QueueService` call would leave the
                // engine streaming the deleted track while the UI advertises
                // a different one.
                // The UI owns the radio/queue mode (`guard_play_action` is what
                // switches back) and the engine's own radio flag lags a station
                // start, so the station is named here. The URL rather than a
                // bare bool because the mode outlives the stream: a cold-start
                // Play leaves the app in radio mode while a queue song plays,
                // and the backend has to tell those apart.
                let radio_stream_url = self
                    .active_playback
                    .radio_station()
                    .map(|s| s.stream_url.clone());
                self.shell_spawn("queue_remove_batch", move |shell| async move {
                    shell
                        .remove_queue_entries(&entry_ids, radio_stream_url.as_deref())
                        .await
                });
            }
            QueueAction::RemoveDuplicates => {
                // Not optimistic: which copy of the playing song stays hangs
                // on the live play cursor, and the UI's mirror of it
                // (`queue_current.entry_id`) lags a track change. The
                // backend decides under the queue lock and reports the rows
                // it dropped (`handle_queue_duplicates_removed`).
                return self.shell_task(
                    |shell| async move { shell.remove_queue_duplicates().await },
                    |dropped| {
                        Message::QueueLoader(
                            crate::app_message::QueueLoaderMessage::DuplicatesRemoved(dropped),
                        )
                    },
                );
            }
            QueueAction::PlayNext(entry_ids) => {
                // The playing song stays where it is (`QueueManager::play_next`):
                // an album picked by its header can hold it.
                let playing = self.queue_current.entry_id;
                let entry_ids: Vec<u64> = entry_ids
                    .into_iter()
                    .filter(|&entry| Some(entry) != playing)
                    .collect();
                if entry_ids.is_empty() {
                    if playing.is_some() {
                        self.toast_info("That song is already the current one");
                    }
                    return Task::none();
                }

                let id_set: std::collections::HashSet<u64> = entry_ids.iter().copied().collect();
                let title_text = if entry_ids.len() == 1 {
                    self.library
                        .queue_songs
                        .iter()
                        .find(|s| id_set.contains(&s.entry_id))
                        .map(|s| format!("\"{}\"", s.title))
                        .unwrap_or_default()
                } else {
                    Noun::SONG.count(entry_ids.len())
                };

                self.toast_info(format!("{title_text} will play next"));
                if self.modes.random {
                    self.toast_warn("Shuffle is on — next tracks will be random, not these");
                }

                // No optimistic move: the slot after the playing song is the
                // backend's to know, so the view loads the rows once they moved.
                return self.shell_task(
                    move |shell| async move { shell.play_next_in_queue(entry_ids).await },
                    |()| Message::LoadQueue,
                );
            }
            QueueAction::ShowToast(msg) => {
                self.toast_info(msg);
            }
            QueueAction::Row(action) => return self.handle_row_action(action),
            QueueAction::SaveAsPlaylist => {
                if self.library.queue_songs.is_empty() {
                    self.toast_warn("Queue is empty");
                } else {
                    // Fetch all playlists from server before opening the dialog.
                    // library.playlists may not be populated if the user hasn't
                    // visited the Playlists view yet.
                    return self.shell_task(
                        |shell| async move {
                            let service = shell.playlists_api().await?;
                            let library_ids = shell.active_library_ids_vec();
                            let (playlists, _) = service
                                .load_playlists_with_libraries("name", "ASC", None, &library_ids)
                                .await?;
                            // Smart rows filtered by the shared helper — an
                            // overwrite target must be track-editable (D4).
                            Ok(nokkvi_data::services::api::playlists::non_smart_name_pairs(
                                &playlists,
                            ))
                        },
                        |result: Result<Vec<(String, String)>, anyhow::Error>| match result {
                            Ok(playlists) => Message::PlaylistsFetchedForDialog(playlists),
                            Err(e) => crate::update::components::playlists_fetch_failed_message(
                                &e,
                                "for the save dialog",
                            ),
                        },
                    );
                }
            }
            QueueAction::EditPlaylist => {
                // Enter edit mode for the currently-playing playlist —
                // routed by the best synchronously-available smartness
                // signal (D4: a Tracks editor must never mount on a smart
                // playlist; its saves would 403).
                if let Some(ref ctx) = self.active_playlist_info {
                    let lib_row = self.library.playlists.iter().find(|p| p.id == ctx.id);
                    // Freshest native signal first (library row), then the
                    // play-time context. `ctx.readonly` cannot upgrade an
                    // unknown to "regular" — it is also true for unowned
                    // regulars — so it never force-routes; it only rides
                    // the None arm below into refusal.
                    let known_smart = lib_row.map(|p| p.is_smart).or(ctx.smart);
                    match known_smart {
                        Some(true) => {
                            // Route into the RULES session. A library row
                            // means the fast path (rules already local);
                            // context-only smartness (list never loaded)
                            // takes the JIT meta fetch — the enter handler
                            // needs the rules substrate.
                            let playlist_id = ctx.id.clone();
                            if lib_row.is_some() {
                                return self.handle_enter_rules_mode(
                                    crate::app_message::RulesEntryTarget::Edit { playlist_id },
                                );
                            }
                            return self.dispatch_playlist_kind_fetch(playlist_id);
                        }
                        None => {
                            // Unknown window (Harbour-played / restored
                            // session, list never loaded): resolve with a
                            // just-in-time meta fetch BEFORE routing — no
                            // late 403s, no Tracks editor ever mounting on
                            // a smart playlist. The conservative `readonly`
                            // tripwire rides the same lane (it cannot
                            // upgrade to "regular": it is also true for
                            // unowned regulars).
                            let playlist_id = ctx.id.clone();
                            return self.dispatch_playlist_kind_fetch(playlist_id);
                        }
                        Some(false) => {}
                    }
                    // Prefer the freshest cached visibility from the
                    // playlists library; fall back to the context's own
                    // (played / persisted) flag when the playlists list
                    // hasn't loaded yet, rather than defaulting to public —
                    // a private playlist must not open looking public.
                    let playlist_public = lib_row.map_or(ctx.public, |p| p.public);
                    return Task::done(Message::SplitView(SplitViewMessage::EnterEditMode {
                        playlist_id: ctx.id.clone(),
                        playlist_name: ctx.name.clone(),
                        playlist_comment: ctx.comment.clone(),
                        playlist_public,
                    }));
                }
            }
            QueueAction::OpenBrowsingPanel => {
                return Task::done(Message::SplitView(SplitViewMessage::ToggleBrowsingPanel));
            }
            QueueAction::EnterTheater => {
                return Task::batch([cmd.map(Message::Queue), self.enter_theater()]);
            }
            QueueAction::SetBarOverCover(on) => {
                return Task::batch([
                    cmd.map(Message::Queue),
                    self.handle_set_pane_setting(
                        crate::update::pane_settings::PaneSetting::BarOverCover,
                        crate::update::pane_settings::PaneSettingValue::Toggle(on),
                    ),
                ]);
            }
            QueueAction::SetBarOverCoverStyle(style) => {
                return Task::batch([
                    cmd.map(Message::Queue),
                    self.handle_set_pane_setting(
                        crate::update::pane_settings::PaneSetting::BarOverCoverStyle,
                        crate::update::pane_settings::PaneSettingValue::Choice(style),
                    ),
                ]);
            }
            QueueAction::SetBarOverCoverAutoHide(on) => {
                return Task::batch([
                    cmd.map(Message::Queue),
                    self.handle_set_pane_setting(
                        crate::update::pane_settings::PaneSetting::BarOverCoverAutoHide,
                        crate::update::pane_settings::PaneSettingValue::Toggle(on),
                    ),
                ]);
            }
            QueueAction::Milkdrop(control) => {
                return Task::batch([
                    cmd.map(Message::Queue),
                    self.handle_milkdrop(crate::app_message::MilkdropMessage::Control(control)),
                ]);
            }
            QueueAction::RefreshArtwork(album_id) => {
                return self.update(Message::Artwork(ArtworkMessage::RefreshAlbumArtwork(
                    album_id,
                )));
            }
            QueueAction::NavigateAndFilter(view, filter) => {
                return Task::done(Message::Navigation(NavigationMessage::NavigateAndFilter {
                    view,
                    filter,
                    for_browsing_pane: false,
                }));
            }
            QueueAction::NavigateAndExpandAlbum(album_id) => {
                return Task::done(Message::Navigation(NavigationMessage::Expand(
                    crate::state::PendingExpand::Album {
                        album_id,
                        for_browsing_pane: false,
                    },
                )));
            }
            QueueAction::NavigateAndExpandArtist(artist_id) => {
                return Task::done(Message::Navigation(NavigationMessage::Expand(
                    crate::state::PendingExpand::Artist {
                        artist_id,
                        for_browsing_pane: false,
                    },
                )));
            }
            QueueAction::NavigateAndExpandGenre(genre_name) => {
                return Task::done(Message::Navigation(NavigationMessage::Expand(
                    crate::state::PendingExpand::Genre {
                        genre_name,
                        for_browsing_pane: false,
                    },
                )));
            }
            QueueAction::ColumnVisibilityChanged(col, value) => {
                return self.persist_column_visibility(col, value);
            }
            QueueAction::ListColumnChanged(column, shown) => {
                return self.persist_column_visibility(column, shown);
            }
            // From the open menu, which stays up as it does for a tick.
            QueueAction::SetRowHeight(height) => {
                return self.pick_queue_setting(
                    "general.list_row_height",
                    height.as_label(),
                    nokkvi_data::types::player_settings::ListRowHeight::LABELS,
                );
            }
            QueueAction::SetLayout(layout) => {
                self.open_menu = None;
                return self.pick_queue_setting(
                    "general.queue_layout",
                    layout.as_label(),
                    nokkvi_data::types::player_settings::QueueLayout::LABELS,
                );
            }
            QueueAction::OpenTrawl => {
                return self
                    .handle_trawl_modal(crate::widgets::trawl_modal::TrawlModalMessage::Open);
            }
            QueueAction::PushQueue => {
                // UI-side empty guard (owner default: block + warn) — an
                // empty save would CLEAR the server's stored queue. The
                // backend refuses too (defense-in-depth), and the CLI verb
                // carries its own structured-error guard.
                if self.library.queue_songs.is_empty() {
                    self.toast_warn("Queue is empty — nothing to push");
                    return Task::none();
                }
                return self.push_queue_task();
            }
            QueueAction::PullQueue => {
                return self.pull_queue_task();
            }
            QueueAction::OpenDefaultPlaylistPicker => {
                return Task::done(Message::DefaultPlaylistPicker(
                    crate::widgets::default_playlist_picker::DefaultPlaylistPickerMessage::Open,
                ));
            }
            QueueAction::None => {}
        }

        // Load artwork from network for visible queue slots after any slot list
        // change, from the rows the view shows (re-derived: the arms above may
        // have reordered, removed, or re-filtered them).
        let rows = ShownRows::at_positions(&self.library.queue_songs, shown_at.as_deref());
        let (queued, tasks) = self.queue_viewport_artwork_tasks(&rows);
        self.claim_minis(queued);

        // Execute artwork loading tasks in parallel with the command
        if !tasks.is_empty() {
            return Task::batch(vec![cmd.map(Message::Queue), Task::batch(tasks)]);
        }

        cmd.map(Message::Queue)
    }

    /// Drop the rows `entry_ids` names from the queue the UI shows, by
    /// per-row entry_id (duplicate rows of a song lose only the named ones),
    /// then settle the slot list: nothing reloads the queue after a removal,
    /// and a large one could otherwise leave the viewport past the end, where
    /// every slot renders empty. Returns the refreshed search positions for
    /// the `handle_queue` tail (`None` without a search).
    fn drop_queue_rows(&mut self, entry_ids: &HashSet<u64>) -> Option<Vec<usize>> {
        let focused = self.focused_list_entry();
        let (shown_at, shown) = self.take_queue_rows(entry_ids);
        self.queue_page.common.settle_after_shrink(shown);
        self.refocus_queue_entry(focused);
        shown_at
    }

    /// [`Self::drop_queue_rows`] for rows the user picked: the cursor stays in
    /// place (`settle_after_removal`), and Auto-Follow leaves it there while
    /// the song that plays because of it does.
    fn remove_queue_rows(&mut self, entry_ids: &HashSet<u64>) -> Option<Vec<usize>> {
        let rows = self.filter_queue_songs();
        let before = rows.len();
        let gone = (0..before)
            .filter(|&row| {
                rows.get(row)
                    .is_some_and(|song| entry_ids.contains(&song.entry_id))
            })
            .collect();
        drop(rows);
        let (shown_at, _) = self.take_queue_rows(entry_ids);
        self.queue_page.common.settle_after_removal(&gone, before);
        // A second removal can come before the first one's next song: the
        // hold is still for the song after that one.
        if !matches!(self.queue_page.follow_hold, Some(FollowHold::After(_))) {
            self.queue_page.follow_hold = self.queue_current.entry_id.map(|playing| {
                if entry_ids.contains(&playing) {
                    FollowHold::After(playing)
                } else {
                    FollowHold::While(playing)
                }
            });
        }
        shown_at
    }

    fn take_queue_rows(&mut self, entry_ids: &HashSet<u64>) -> (Option<Vec<usize>>, usize) {
        self.library
            .queue_songs
            .retain(|s| !entry_ids.contains(&s.entry_id));
        let shown_at = self.queue_search_positions();
        let shown = shown_at
            .as_ref()
            .map_or(self.library.queue_songs.len(), Vec::len);
        (shown_at, shown)
    }

    /// Mirror a finished Remove Duplicates: drop the rows the backend
    /// dropped, toast the count (or that there were none), and fetch
    /// thumbnails for rows a large shrink scrolled into view.
    pub(crate) fn handle_queue_duplicates_removed(&mut self, dropped: Vec<u64>) -> Task<Message> {
        if dropped.is_empty() {
            self.toast_info("No duplicates found");
            return Task::none();
        }
        let shown_at = self.drop_queue_rows(&dropped.iter().copied().collect());
        self.toast_info(duplicates_removed_text(dropped.len()));
        let rows = ShownRows::at_positions(&self.library.queue_songs, shown_at.as_deref());
        let (queued, tasks) = self.queue_viewport_artwork_tasks(&rows);
        self.claim_minis(queued);
        Task::batch(tasks)
    }

    /// The positions in `library.queue_songs` of the rows an active search
    /// shows, or `None` when no search is active (every row shows). Owned, so
    /// no borrow of `self` outlives the call; `ShownRows::at_positions`
    /// rebuilds the rows from them.
    fn queue_search_positions(&self) -> Option<Vec<usize>> {
        self.filter_queue_songs().into_positions()
    }

    /// Mini-artwork prefetch for the queue viewport plus a large-artwork load
    /// for the centered row, over `rows` (the list the view shows: filtered
    /// under a search). Empty without a backend or rows. The one builder
    /// behind the `handle_queue` tail and `load_queue_viewport_artwork`.
    /// Returns `(queued_ids, tasks)`: `rows` borrows the queue, so the caller
    /// claims the ids in `album_art_pending` once that borrow ends.
    fn queue_viewport_artwork_tasks(
        &self,
        rows: &ShownRows<'_, QueueSongUIViewData>,
    ) -> (Vec<String>, Vec<Task<Message>>) {
        let total = rows.len();
        let mut queued_ids: Vec<String> = Vec::new();
        let mut tasks: Vec<Task<Message>> = Vec::new();

        if total > 0
            && let Some(shell) = &self.app_service
        {
            let mode = self.settings.track_artwork;
            let gate = ArtworkGate::new(&self.artwork);
            let (queued, prefetch) = queue_row_artwork_tasks(
                &self.queue_page.common.slot_list,
                rows,
                &gate,
                shell.albums().clone(),
                mode,
            );
            queued_ids = queued;
            tasks.extend(prefetch);

            // Load large artwork for center song, where the queue has a
            // panel to show it in: a queue that is the list alone (in a pane
            // beside other panes) would fetch a full-size cover per step for
            // nothing.
            if self.queue_has_artwork_panel()
                && let Some(center_idx) = self.queue_page.common.get_center_item_index(total)
                && let Some(key) = rows.get(center_idx).and_then(|song| song.cover_key(mode))
            {
                // A step: through the big panel's gate, cached rows included,
                // so a step onto one leaves nothing waiting from before it.
                tasks.push(Task::done(Message::Artwork(ArtworkMessage::PanelArtStep {
                    source: Some(crate::View::Queue),
                    target: crate::state::PanelArt::Album(key.to_owned()),
                })));
            }
        }

        (queued_ids, tasks)
    }

    /// [`Self::list_shows_more`] for the queue.
    #[cfg(test)]
    pub(crate) fn cover_new_queue_rows(&mut self) -> Option<Task<Message>> {
        self.list_shows_more::<QueueTarget>()
    }

    /// Load artwork for the current queue viewport. Called by `SeekSettled`
    /// after a scrollbar drag settles and by the drag edge auto-scroll tick,
    /// so the per-cursor-move paths stay free of it. Borrows the queue when
    /// no search is active and filters once when one is.
    pub(crate) fn load_queue_viewport_artwork(&mut self) -> Task<Message> {
        let rows = self.filter_queue_songs();
        let (queued, tasks) = self.queue_viewport_artwork_tasks(&rows);
        drop(rows);
        self.claim_minis(queued);
        if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
        }
    }

    /// Sort the queue locally, re-filter, re-center on the playing song,
    /// and dispatch a backend reorder + persist task.
    ///
    /// Callers must route `QueueSortMode::Random` to
    /// `dispatch_random_queue_shuffle` instead — this path's UI sort + backend
    /// sort would each draw their own RNG and produce diverging orders.
    pub(crate) fn apply_queue_sort(&mut self, sort_mode: QueueSortMode, ascending: bool) {
        // Drop any multi-selection — the in-place reorder leaves the indices
        // pointing at different songs.
        self.queue_page.common.slot_list.clear_multi_selection();
        // This is the sole promoter of the "sorted" state — the dropdown now
        // shows the applied mode instead of the "Unsorted" placeholder.
        self.queue_page.queue_sorted = true;
        let before = self.queue_entry_ids();
        self.sort_queue_songs();
        if self.queue_entry_ids() != before {
            self.keep_queue_order(before);
        }
        self.centre_queue_on_playing();
        // Physically reorder backend queue so next/prev follows sorted order.
        // `AppService::sort_queue` bundles the mutation, the reactive refresh,
        // the engine gapless-prep reset, and the settings persist.
        self.shell_spawn("sort_backend_queue", move |shell| async move {
            shell.sort_queue(sort_mode, ascending).await
        });
    }

    fn queue_entry_ids(&self) -> Vec<u64> {
        let rows = &self.library.queue_songs;
        rows.iter().map(|song| song.entry_id).collect()
    }

    /// Keep the rows' order from `before` a sort for Restore Order. An order
    /// kept from an earlier sort stays, and the rows queued since then follow
    /// it in the order they came, or a second sort would lose theirs.
    fn keep_queue_order(&mut self, before: Vec<u64>) {
        let order = self.queue_page.order_before_sort.get_or_insert_default();
        let known: HashSet<u64> = order.iter().copied().collect();
        order.extend(before.into_iter().filter(|entry| !known.contains(entry)));
    }

    /// The sort menu's Restore Order: the rows go back to where they were
    /// before the first sort, whatever was sorted or moved since; songs queued
    /// since go last, in the order they came.
    pub(crate) fn restore_queue_order(&mut self) {
        if let Some(order) = self.queue_page.order_before_sort.take() {
            self.arrange_queue(order);
            self.queue_page.queue_sorted = false;
        }
    }

    /// Put the queue's rows in `order`, here and in the backend, around the
    /// playing song.
    fn arrange_queue(&mut self, order: Vec<u64>) {
        self.queue_page.common.slot_list.clear_multi_selection();
        nokkvi_data::utils::reorder::put_back(&mut self.library.queue_songs, &order, |song| {
            song.entry_id
        });
        self.revalidate_queue_sorted();
        self.centre_queue_on_playing();
        self.shell_spawn("arrange_queue", move |shell| async move {
            shell.arrange_queue(&order).await;
            Ok(())
        });
    }

    /// The rows with each album's scattered songs brought together, or `None`
    /// when no album is scattered. No song below the playing one ends up above
    /// it, where it would be skipped.
    fn grouped_queue_order(&self) -> Option<Vec<u64>> {
        let rows = &self.library.queue_songs;
        let playing = self
            .queue_song()
            .and_then(|song| song.position_in(rows.iter().as_slice()));
        let albums: Vec<&str> = rows.iter().map(|song| song.album_id.as_str()).collect();
        // Under shuffle a row above the playing one may not have played yet,
        // so the album's rows from above can join the ones below.
        let order =
            nokkvi_data::utils::reorder::gathered(&albums, playing.unwrap_or(0), self.modes.random);
        (!order.is_sorted()).then(|| order.into_iter().map(|at| rows[at].entry_id).collect())
    }

    /// The sort menu's Group Albums. `false` when no album is scattered.
    pub(crate) fn group_queue_albums(&mut self) -> bool {
        let Some(order) = self.grouped_queue_order() else {
            return false;
        };
        let before = self.queue_entry_ids();
        self.keep_queue_order(before);
        self.arrange_queue(order);
        true
    }

    /// Whether an album still lies in two parts once grouped: its songs from
    /// above the playing one stay above, or grouping would have songs still to
    /// come skipped ([`Self::grouped_queue_order`]).
    fn playing_song_splits_an_album(&self) -> bool {
        let mut done = HashSet::new();
        let rows = &self.library.queue_songs;
        rows.chunk_by(|a, b| a.album_id == b.album_id)
            .any(|run| !run[0].album_id.is_empty() && !done.insert(run[0].album_id.as_str()))
    }

    /// Albums has few headers to show while albums lie scattered: say where
    /// to group them. The layout itself never moves a song.
    fn hint_at_scattered_albums(&mut self) {
        if matches!(self.settings.queue_layout, QueueLayout::Albums)
            && self.grouped_queue_order().is_some()
        {
            self.queue_page.told_scattered = true;
            self.toast_info("Some albums are scattered. Group Albums is in the sort menu.");
        }
    }

    /// A setting was applied; `was` is the Queue Layout before it.
    pub(crate) fn queue_layout_changed(&mut self, was: QueueLayout) {
        if was != self.settings.queue_layout {
            self.hint_at_scattered_albums();
        }
    }

    /// A queue that holds none of the rows a sort moved, or only one (Continue
    /// with an instant mix keeps the playing song), is another queue, with no
    /// order of its own to go back to.
    fn forget_replaced_order(&mut self) {
        let Some(order) = &self.queue_page.order_before_sort else {
            return;
        };
        let known: std::collections::HashSet<u64> = order.iter().copied().collect();
        let rows = &self.library.queue_songs;
        let left = rows.iter().filter(|song| known.contains(&song.entry_id));
        if left.take(2).count() < 2 {
            self.queue_page.order_before_sort = None;
        }
    }

    /// Whether the queue shows as a list scrolled away from this row.
    pub(crate) fn queue_list_hides(&self, entry_id: u64) -> bool {
        let list = &self.queue_page.common.slot_list;
        if list.list().is_none() {
            return false;
        }
        let rows = self.filter_queue_songs();
        rows.iter()
            .position(|song| song.entry_id == entry_id)
            .is_some_and(|row| !list.shows_item(row, rows.len()))
    }

    /// Centre the queue on the playing song after a sort, in the rows the view
    /// shows (borrowed when no search is active).
    fn centre_queue_on_playing(&mut self) {
        let (playing_idx, len) = {
            let rows = self.filter_queue_songs();
            // The queue's playing row (`PlayingSong::position_in`: the song
            // can be queued twice).
            let playing_idx = self.queue_song().and_then(|song| song.position_in(&rows));
            (playing_idx, rows.len())
        };
        if let Some(idx) = playing_idx {
            self.queue_page.common.slot_list.centre_offset(idx, len);
        } else if len > 0 {
            // Playing song not in filtered results — clamp to start
            self.queue_page.common.slot_list.set_offset(0, len);
        }
    }

    /// Re-shuffle the queue via the backend and reload the UI from the
    /// freshly-shuffled order.
    ///
    /// `Random` is a refresh-style sort: re-selecting it (or toggling the
    /// order button while it's the active mode) re-shuffles. Implemented
    /// backend-first + `LoadQueue` rather than the synchronous-UI-sort path
    /// in `apply_queue_sort` because each side draws its own RNG, so doing
    /// both would produce diverging orders. The new mode is intentionally
    /// not persisted to `config.toml` — the previously-saved deterministic
    /// mode survives a relaunch.
    pub(crate) fn dispatch_random_queue_shuffle(&mut self) -> Task<Message> {
        // Drop multi-selection — indices won't survive the reorder.
        self.queue_page.common.slot_list.clear_multi_selection();
        // The cached signature was keyed against the previous deterministic
        // mode; clear it so the next deterministic pick actually re-sorts
        // the now-randomized list.
        self.queue_page.last_sort_signature = None;
        // A randomized order has no verifiable sort — show "Unsorted" rather
        // than a stale deterministic mode (Random is never persisted either).
        self.queue_page.queue_sorted = false;
        let before = self.queue_entry_ids();
        self.keep_queue_order(before);

        self.shell_task(
            |shell| async move {
                shell.shuffle_queue_randomly().await;
                shell.queue().rows().await
            },
            |songs| Message::QueueLoader(crate::app_message::QueueLoaderMessage::Shuffled(songs)),
        )
    }

    /// Routes `Message::QueueLoader(...)` arrivals: a queue load to
    /// `handle_queue_loaded` (the queue *is* the entire dataset, not paged),
    /// a finished Remove Duplicates to `handle_queue_duplicates_removed`.
    pub(crate) fn dispatch_queue_loader(
        &mut self,
        msg: crate::app_message::QueueLoaderMessage,
    ) -> Task<Message> {
        use crate::app_message::QueueLoaderMessage;
        match msg {
            QueueLoaderMessage::Loaded(result) => self.handle_queue_loaded(result),
            QueueLoaderMessage::Shuffled(songs) => {
                let task = self.handle_queue_loaded(Ok(songs));
                self.centre_queue_on_playing();
                // The reload planned its covers around the old place.
                Task::batch([task, self.load_queue_viewport_artwork()])
            }
            QueueLoaderMessage::DuplicatesRemoved(dropped) => {
                self.handle_queue_duplicates_removed(dropped)
            }
            QueueLoaderMessage::Cleared(outcome) => self.handle_queue_cleared(outcome),
            QueueLoaderMessage::DropBroughtNothing { at, then } => {
                // A later drop may be waiting for its own songs.
                if self.queue_page.dropped_at == Some(at) {
                    self.queue_page.dropped_at = None;
                }
                Task::done(*then)
            }
        }
    }
}

// === Server queue sync task builders (shared by the header buttons + IPC) ===
impl Nokkvi {
    /// Dispatch the async server-queue PUSH with the standard toasts.
    /// Callers apply their surface's own empty-queue guard first (the header
    /// arm warns via toast; the CLI verb returns a structured error); the
    /// backend refuses an empty push regardless, as defense-in-depth.
    pub(crate) fn push_queue_task(&self) -> Task<Message> {
        self.shell_task(
            |shell| async move { shell.push_queue().await },
            |result| match result {
                Ok(n) => Message::Toast(crate::app_message::ToastMessage::Push(
                    nokkvi_data::types::toast::Toast::new(
                        format!("Pushed {} to server", Noun::TRACK.count(n)),
                        nokkvi_data::types::toast::ToastLevel::Success,
                    ),
                )),
                Err(e) => {
                    if let Some(msg) = crate::update::components::session_expired_message(&e) {
                        return msg;
                    }
                    error!(" Queue push failed: {e}");
                    Message::Toast(crate::app_message::ToastMessage::Push(
                        nokkvi_data::types::toast::Toast::new(
                            format!("Push failed: {e}"),
                            nokkvi_data::types::toast::ToastLevel::Error,
                        ),
                    ))
                }
            },
        )
    }

    /// Dispatch the async server-queue PULL with the standard toasts. A
    /// successful restore chains `LoadQueue` so the view picks up the fresh
    /// rows + entry_ids; an empty/absent server queue is an info toast with
    /// no local change.
    pub(crate) fn pull_queue_task(&self) -> Task<Message> {
        // A pulled queue replaces the local one, so a running Songs
        // progressive load must stop appending to it, but only once the
        // server has entries to replace it with. The bump hides the chain's
        // "X of Y" count too (`LibraryData::queue_loading_total`).
        let progressive_queue_generation = self.library.progressive_queue_generation.clone();
        self.shell_task(
            move |shell| async move {
                shell
                    .pull_queue(move || {
                        progressive_queue_generation.bump();
                    })
                    .await
            },
            |result| match result {
                Ok(s) if s.restored == 0 => Message::Toast(crate::app_message::ToastMessage::Push(
                    nokkvi_data::types::toast::Toast::new(
                        "No saved queue on server".to_string(),
                        nokkvi_data::types::toast::ToastLevel::Info,
                    ),
                )),
                Ok(s) => Message::Toast(crate::app_message::ToastMessage::PushThen(
                    nokkvi_data::types::toast::Toast::new(
                        format!("Pulled {} from server", Noun::TRACK.count(s.restored)),
                        nokkvi_data::types::toast::ToastLevel::Success,
                    ),
                    Box::new(Message::LoadQueue),
                )),
                Err(e) => {
                    if let Some(msg) = crate::update::components::session_expired_message(&e) {
                        return msg;
                    }
                    error!(" Queue pull failed: {e}");
                    Message::Toast(crate::app_message::ToastMessage::Push(
                        nokkvi_data::types::toast::Toast::new(
                            format!("Pull failed: {e}"),
                            nokkvi_data::types::toast::ToastLevel::Error,
                        ),
                    ))
                }
            },
        )
    }
}
