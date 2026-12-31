//! Update handlers for split-view playlist editing mode.
//!
//! Covers browsing panel tab switching, enter/exit edit mode,
//! pane focus switching, and save flow.

use iced::Task;
use tracing::{debug, error, info};

use crate::{
    Nokkvi, View,
    app_message::{EditorMessage, Message, SplitViewMessage},
    state::PaneFocus,
    views::{BrowsingPanel, BrowsingPanelMessage, BrowsingView},
};

/// Outcome of the async playlist-save task.
///
/// Distinguishes a completed save from an aborted one (the server playlist
/// moved on since the editor opened) so the UI can surface a distinct
/// "reload before saving" warning rather than a generic error toast.
enum SaveOutcome {
    /// Save completed (metadata and/or tracks persisted, or a clean no-op).
    /// Carries the server's new `updatedAt` token (empty when the post-write
    /// re-read was skipped or failed) so the editor's optimistic-concurrency
    /// guard can advance for a subsequent save in the same still-mounted session.
    Saved(String),
    /// A deferred-create session's first Save minted the playlist: carries the
    /// new server id + `updatedAt` so the session adopts the id (becoming an
    /// edit session) and its concurrency guard seeds.
    Created { id: String, updated_at: String },
    /// Aborted: the server playlist changed since the editor opened; the
    /// destructive track overwrite was refused.
    Stale,
}

impl Nokkvi {
    /// Dispatch `SplitViewMessage` sub-enum variants to their per-variant
    /// handlers. Mirrors the per-handler routing pattern other sub-enums
    /// use (e.g. `handle_find_message` in `similar.rs`).
    pub(crate) fn handle_split_view_message(&mut self, msg: SplitViewMessage) -> Task<Message> {
        match msg {
            SplitViewMessage::EnterEditMode {
                playlist_id,
                playlist_name,
                playlist_comment,
                playlist_public,
            } => self.handle_enter_playlist_edit_mode(
                playlist_id,
                playlist_name,
                playlist_comment,
                playlist_public,
            ),
            SplitViewMessage::ExitEditMode => self.handle_exit_playlist_edit_mode(),
            SplitViewMessage::ToggleBrowsingPanel => self.handle_toggle_browsing_panel(),
            SplitViewMessage::SwitchPaneFocus => self.handle_switch_pane_focus(),
            SplitViewMessage::PanePressed(pane) => self.handle_split_pane_pressed(pane),
            SplitViewMessage::SavePlaylistEdits => self.handle_save_playlist_edits(),
            SplitViewMessage::PlaylistEditsSaved(updated_at) => {
                self.handle_playlist_edits_saved(updated_at)
            }
            SplitViewMessage::PlaylistCreated { id, updated_at } => {
                self.handle_playlist_created(id, updated_at)
            }
            SplitViewMessage::PlaylistCreateFailed(error) => {
                self.handle_playlist_create_failed(error)
            }
            SplitViewMessage::EnterRulesMode { target } => self.handle_enter_rules_mode(target),
        }
    }

    /// Handle browsing panel messages (tab switching).
    pub(crate) fn handle_browsing_panel_message(
        &mut self,
        msg: BrowsingPanelMessage,
    ) -> Task<Message> {
        match msg {
            BrowsingPanelMessage::SwitchView(view) => {
                if !self.browsing_tab_allowed(view) {
                    return Task::none();
                }
                if let Some(panel) = &mut self.browsing_panel {
                    debug!(" [BROWSE] Switching browsing panel to {:?}", view);
                    panel.active_view = view;
                }
                // Trigger data load if the view's data hasn't been fetched yet
                // (mirrors the lazy-load pattern in handle_switch_view)
                match view {
                    BrowsingView::Albums if self.library.albums.is_empty() => {
                        Task::done(Message::LoadAlbums)
                    }
                    BrowsingView::Songs if self.library.songs.is_empty() => {
                        Task::done(Message::LoadSongs)
                    }
                    BrowsingView::Artists if self.library.artists.is_empty() => {
                        Task::done(Message::LoadArtists)
                    }
                    BrowsingView::Genres if self.library.genres.is_empty() => {
                        Task::done(Message::LoadGenres)
                    }
                    _ => Task::none(),
                }
            }
            BrowsingPanelMessage::Close => self.handle_toggle_browsing_panel(),
        }
    }

    /// Whether the browsing panel may show `tab`. A page renders in one place:
    /// with panes up, a library tab whose view is on screen in a pane (pinned,
    /// or the main pane's) is left out of the panel. Similar has no other
    /// place and always shows.
    pub(crate) fn browsing_tab_allowed(&self, tab: BrowsingView) -> bool {
        match tab.view() {
            Some(view) => !(self.layout_active() && self.view_on_screen(view)),
            None => true,
        }
    }

    /// Whether a find-and-expand or filter jump to `view`, started from the
    /// focused list, lands in the browsing panel: the panel is open beside
    /// the queue, the keyboard is on the queue, and the panel may show
    /// `view`'s tab. A view pinned to a pane of its own takes the jump there.
    pub(crate) fn jump_lands_in_browsing_pane(&self, view: View) -> bool {
        let tab = match view {
            View::Albums => BrowsingView::Albums,
            View::Songs => BrowsingView::Songs,
            View::Artists => BrowsingView::Artists,
            View::Genres => BrowsingView::Genres,
            View::Queue
            | View::Playlists
            | View::Radios
            | View::History
            | View::Stats
            | View::Harbour
            | View::Settings
            | View::PlaylistEditor => return false,
        };
        self.browsing_panel.is_some()
            && self.current_view == View::Queue
            && self.browsing_tab_allowed(tab)
    }

    /// Move the browsing panel off a tab it may no longer show
    /// ([`Self::browsing_tab_allowed`]), onto the first one it may, and load
    /// that tab's first page when it has none. Runs wherever the views on
    /// screen change: a view switch, a pane-layout change, the panel opening.
    pub(crate) fn reconcile_browsing_tab(&mut self) -> Task<Message> {
        let Some(active) = self.browsing_panel.as_ref().map(|panel| panel.active_view) else {
            return Task::none();
        };
        if self.browsing_tab_allowed(active) {
            return Task::none();
        }
        let Some(next) = BrowsingView::ALL
            .iter()
            .copied()
            .find(|tab| self.browsing_tab_allowed(*tab))
        else {
            return Task::none();
        };
        debug!(" [BROWSE] {active:?} is on screen in a pane; tab moves to {next:?}");
        // The old tab's header unmounts with a hover or dropdown flag set.
        self.clear_browsing_panel_reveal_locks();
        self.handle_browsing_panel_message(BrowsingPanelMessage::SwitchView(next))
    }

    /// Clear the auto-hide toolbar reveal-locks on every page the browsing panel
    /// can host (`BrowsingView::ALL`). The panel and its `pick_list`s / hover
    /// `mouse_area`s unmount when it closes, so an open dropdown's `on_close` or
    /// a pending hover `on_exit` can't fire — leaving `toolbar_dropdown_open` /
    /// `toolbar_hovered` stranded `true` (toolbar stuck revealed) until the next
    /// header interaction. Mirrors the `collapse_playlist_strip` reset on the
    /// same close edge. The queue pane stays mounted, so its flags are left
    /// untouched.
    fn clear_browsing_panel_reveal_locks(&mut self) {
        self.songs_page.common.reset_reveal_locks();
        self.albums_page.common.reset_reveal_locks();
        self.artists_page.common.reset_reveal_locks();
        self.genres_page.common.reset_reveal_locks();
        self.similar_page.common.reset_reveal_locks();
    }

    /// Close the browsing panel: the keyboard goes back to the queue, and the
    /// headers that unmount with it drop their reveal locks.
    pub(crate) fn close_browsing_panel(&mut self) {
        self.browsing_panel = None;
        self.pane_focus = PaneFocus::Queue;
        self.clear_browsing_panel_reveal_locks();
    }

    /// Toggle the browsing panel on/off while on Queue view.
    ///
    /// When in playlist edit mode, the panel cannot be closed (use Discard/Save).
    /// Otherwise, toggles the panel and switches to Queue view if not already there.
    pub(crate) fn handle_toggle_browsing_panel(&mut self) -> Task<Message> {
        // Only allow toggling from Queue view
        if self.current_view != View::Queue {
            debug!(" [BROWSE] Toggle ignored — not on Queue view");
            return Task::none();
        }

        // In edit mode, don't allow closing the panel
        if self.playlist_editor.is_some() {
            debug!(" [BROWSE] Toggle ignored — in playlist edit mode");
            return Task::none();
        }

        if self.browsing_panel.is_some() {
            info!(" [BROWSE] Closing browsing panel");
            // A split view zoomed over the panes gives them back as it
            // closes, and their views load like any that come on screen
            // (in the settle after this message).
            self.close_browsing_panel();
            Task::none()
        } else {
            info!(" [BROWSE] Opening browsing panel");
            self.browsing_panel = Some(BrowsingPanel::new());
            self.pane_focus = PaneFocus::Queue;
            // Default tab is Songs — trigger load if data hasn't arrived yet
            // (mirrors the lazy-load pattern in handle_browsing_panel_message::SwitchView)
            let load = if self.library.songs.is_empty() {
                Task::done(Message::LoadSongs)
            } else {
                Task::none()
            };
            // With panes up, Songs may be on screen in one already.
            Task::batch([load, self.reconcile_browsing_tab()])
        }
    }

    /// Enter split-view playlist editing mode.
    ///
    /// Resolves the playlist's songs into the editor's OWN buffer (via
    /// `resolve_playlist_for_editor` → `EditorMessage::SongsLoaded`), sets up
    /// the browsing panel, and switches to Queue view. The live play queue,
    /// audio engine, and persisted state are left entirely untouched — music
    /// keeps playing while the user edits.
    pub(crate) fn handle_enter_playlist_edit_mode(
        &mut self,
        playlist_id: String,
        playlist_name: String,
        playlist_comment: String,
        playlist_public: bool,
    ) -> Task<Message> {
        // Central smart-gate backstop (D4): the server rejects track
        // mutations on smart playlists (error 50/403), so a Tracks editor
        // must never mount on one. The dispatch sites carry their own
        // better-copy guards; this covers any chain that reaches the
        // handler with a smart id (e.g. a future create path chaining into
        // edit — the M6 import chain touches exactly this flow).
        if self
            .library
            .playlists
            .iter()
            .any(|p| p.id == playlist_id && p.is_smart)
        {
            self.toast_warn("Smart playlists are edited by rules");
            return Task::none();
        }

        info!(
            " Entering playlist edit mode: \"{}\" ({}) [public={}]",
            playlist_name, playlist_id, playlist_public
        );

        // Set up edit state — the dirty snapshot gets seeded from the loaded
        // rows once `EditorMessage::SongsLoaded` arrives (see
        // `handle_editor_songs_loaded`). The editor owns its `PlaylistEditState`
        // and its own track buffer; the live queue is never read or written
        // during the edit session.
        let mut edit_state = nokkvi_data::types::playlist_edit::PlaylistEditState::new(
            playlist_id.clone(),
            playlist_name,
            playlist_comment,
            playlist_public,
            Vec::new(),
        );
        // Capture the server `updatedAt` so the save path can detect a
        // concurrent server-side edit (optimistic-concurrency guard). Prefer the
        // freshest playlists-list entry; fall back to the active-playlist context
        // — the same object the queue toolbar's playlist identity reads its name / comment from —
        // for the case where the list is not loaded (e.g. a restored session
        // opened on Queue, never visiting Playlists). Absent in both (e.g. a
        // freshly-created empty playlist) → empty, which the staleness check
        // treats as never-stale.
        let loaded_updated_at = self
            .library
            .playlists
            .iter()
            .find(|p| p.id == playlist_id)
            .map(|p| p.updated_at.clone())
            .or_else(|| {
                self.active_playlist_info
                    .as_ref()
                    .filter(|ctx| ctx.id == playlist_id)
                    .map(|ctx| ctx.updated.clone())
            })
            .unwrap_or_default();
        if !loaded_updated_at.is_empty() {
            edit_state.set_loaded_updated_at(loaded_updated_at);
        }
        self.playlist_editor = Some(crate::state::PlaylistEditorState::new(edit_state));
        // Leave `active_playlist_info` (the "Playing From" banner) untouched:
        // editing is decoupled from playback, so the queue keeps playing from
        // whatever it was playing from. Re-anchoring here would leave a stale
        // banner pointing at the edited playlist after the user discards.
        self.browsing_panel = Some(BrowsingPanel::new());
        self.pane_focus = PaneFocus::Queue;
        // Collapse the "Playing From" identity: the view swap below unmounts its
        // hover `mouse_area`, so the `on_exit` that would normally collapse a
        // hover-expanded strip can never fire. Reset the flag here (a reset hook
        // alongside `clear_active_playlist`) so the identity re-mounts collapsed
        // rather than carrying a stale expansion onto the Queue tab.
        self.queue_page.collapse_playlist_strip();
        // Navigate to the dedicated editor view. The live Queue tab is left
        // alone, so the user can always switch back to their real queue.
        let enter = self.enter_editor_view();

        // Default browsing tab is Songs — trigger load if data hasn't arrived yet
        let songs_load = if self.library.songs.is_empty() {
            Task::done(Message::LoadSongs)
        } else {
            Task::none()
        };

        // Warm the custom cover into the cache so the edit-bar thumbnail shows
        // the uploaded art (not the quad fallback) if this playlist has one.
        let cover_fetch = self.fetch_playlist_custom_mini_task(playlist_id.clone(), None);

        // Resolve the playlist's tracks into the editor's OWN buffer WITHOUT
        // touching the queue/engine/redb. The result is dispatched as
        // `EditorMessage::SongsLoaded`, which fills the buffer and seeds the
        // dirty snapshot. The live play queue is left entirely untouched.
        let editor_load = self.shell_task(
            move |shell| async move { shell.resolve_playlist_for_editor(&playlist_id).await },
            |result| match result {
                Ok(rows) => Message::Editor(EditorMessage::SongsLoaded(rows)),
                Err(e) => {
                    // A rejected token has to reach the session-expired
                    // teardown; without this the error is flattened into a
                    // payload-free `SongsLoadFailed` and the dead session keeps
                    // looking alive.
                    if let Some(msg) = crate::update::components::session_expired_message(&e) {
                        return msg;
                    }
                    // Mark the session Failed AND surface the error: the
                    // `SongsLoadFailed` handler sets the load-state marker (so
                    // save/mutations are gated off) and pushes the error toast.
                    error!(" Failed to resolve playlist for editing: {}", e);
                    Message::Editor(EditorMessage::SongsLoadFailed)
                }
            },
        );

        // Size the editor's stored slot_count to its actual render NOW (it is
        // not one of the pooled pages resync loops, and resize is the only other
        // trigger) so the within-list drag maps correctly from the first drag.
        self.resync_slot_counts();

        Task::batch([enter, editor_load, songs_load, cover_fetch])
    }

    /// Enter the drop-into-editor "New Playlist" create flow: mount a BLANK
    /// Tracks editor with NO server row yet (the row is minted on the first
    /// Save — deferred create). Mirrors the smart-create flow: an empty
    /// placeholder name focused for immediate typing, the browsing panel open
    /// to add tracks, private by default.
    pub(crate) fn handle_enter_playlist_create_mode(&mut self) -> Task<Message> {
        if self.playlist_editor.is_some() {
            self.toast_warn("Finish or discard the current playlist edit first");
            return Task::none();
        }
        info!(" Entering playlist create mode (drop-into-editor, deferred create)");
        // Empty id + private default (matches the smart-create flow). The
        // edit-bar name input collects the real name; Save mints the row.
        let edit_state = nokkvi_data::types::playlist_edit::PlaylistEditState::new(
            String::new(),
            String::new(),
            String::new(),
            false,
            Vec::new(),
        );
        self.playlist_editor = Some(crate::state::PlaylistEditorState::new_create(edit_state));
        self.browsing_panel = Some(BrowsingPanel::new());
        self.pane_focus = PaneFocus::Queue;
        self.queue_page.collapse_playlist_strip();
        let enter = self.enter_editor_view();

        // Load the browser's Songs tab if it hasn't arrived, so tracks can be
        // dragged in immediately.
        let songs_load = if self.library.songs.is_empty() {
            Task::done(Message::LoadSongs)
        } else {
            Task::none()
        };
        // Focus the edit-bar name input so the user types the name at once —
        // no priming click (mirrors the smart-create focus seed).
        let focus = crate::widgets::focus_text_input(
            crate::views::playlist_editor::view::EDITOR_NAME_INPUT_ID,
        );
        // Size the editor's stored slot_count to its actual render (see the
        // edit-mode path) so a drag in a fresh create session maps correctly.
        self.resync_slot_counts();
        Task::batch([enter, songs_load, focus])
    }

    /// A deferred-create session's first Save minted the playlist. Adopt the
    /// new server id (the session becomes an ordinary edit — a second Save now
    /// updates rather than re-creates), then run the shared saved bookkeeping
    /// (snapshot re-baseline, concurrency-token seed, toast, list refresh).
    pub(crate) fn handle_playlist_created(
        &mut self,
        id: String,
        updated_at: String,
    ) -> Task<Message> {
        if let Some(e) = self.playlist_editor.as_mut() {
            e.edit.playlist_id = id;
            e.creating = false;
        }
        self.handle_playlist_edits_saved(updated_at)
    }

    /// A deferred-create Save failed (or was refused). Clear the in-flight flag
    /// so the user can retry, and surface the error. The session stays a create
    /// session (empty id) — a retry re-attempts the create.
    pub(crate) fn handle_playlist_create_failed(&mut self, error: String) -> Task<Message> {
        if let Some(e) = self.playlist_editor.as_mut() {
            e.creating = false;
        }
        self.toast_error(error);
        Task::none()
    }

    /// Exit split-view playlist editing mode.
    pub(crate) fn handle_exit_playlist_edit_mode(&mut self) -> Task<Message> {
        // A deferred-create is in flight — refuse discard so the async create
        // can't complete after teardown, minting an orphan playlist the user
        // thinks they discarded. Mirrors the rules-save guard.
        if self.playlist_editor.as_ref().is_some_and(|e| e.creating) {
            self.toast_warn("Creating the playlist… try again in a moment");
            return Task::none();
        }
        if let Some(edit_state) = self.playlist_editor.as_ref().map(|e| &e.edit) {
            let current_ids = self.editor_song_ids();
            let is_dirty = edit_state.is_dirty(&current_ids);
            let name = edit_state.playlist_name.clone();
            if is_dirty {
                self.toast_warn("Discarded unsaved playlist changes");
            }
            info!(" Exiting playlist edit mode: \"{}\"", name);
        }

        // A queue within-list drag stranded under the editor session (dormant
        // while the editor owns the pane) would resurface when the editor closes
        // — clear it here too, mirroring reset_session_state.
        self.clear_stranded_within_list_drag();
        // Invalidate any in-flight rules-preview task (same reasoning as
        // reset_session_state): a task whose captured generation still equals
        // the root counter would otherwise be adopted by the NEXT session
        // (e.g. a blank-create that dispatches no preview of its own),
        // seeding it with a foreign draft handle + stale results.
        self.rules_editor.preview_generation.bump();
        self.playlist_editor = None;
        self.browsing_panel = None;
        self.pane_focus = PaneFocus::Queue;
        self.clear_browsing_panel_reveal_locks();
        // Symmetric to the enter edge: the queue's playlist identity re-mounts
        // here with no cursor over it, so clear any expansion stranded during
        // the session (its hover `on_exit` could not fire while unmounted).
        self.queue_page.collapse_playlist_strip();

        // Return to wherever the edit was launched from (mirrors closing
        // Settings). Cleared the session above first, so the switch-view guard
        // sees no active editor.
        let target = self.editor_return_view;
        self.return_to_view(target)
    }

    /// Toggle keyboard focus between queue and browser panes.
    pub(crate) fn handle_switch_pane_focus(&mut self) -> Task<Message> {
        if self.browsing_panel.is_some() {
            self.pane_focus = match self.pane_focus {
                PaneFocus::Queue => PaneFocus::Browser,
                PaneFocus::Browser => PaneFocus::Queue,
            };
            debug!(" [PANE] Focus switched to {:?}", self.pane_focus);
        }
        Task::none()
    }

    /// A press in one half of the split view moves the keyboard there, before
    /// the pressed row or button acts (`PressFirst`): Ctrl+D after a click in
    /// the library half must not remove a queue song.
    pub(crate) fn handle_split_pane_pressed(&mut self, pane: PaneFocus) -> Task<Message> {
        if self.browsing_panel.is_some() {
            self.pane_focus = pane;
        }
        Task::none()
    }

    /// Save the current queue as the edited playlist's tracks.
    /// Also renames the playlist if the name was changed.
    pub(crate) fn handle_save_playlist_edits(&mut self) -> Task<Message> {
        // Kind gate: a RULES session saves through the rules lane (native
        // rules PUT/POST), never the track-overwrite flow below.
        if self
            .playlist_editor
            .as_ref()
            .is_some_and(|e| e.rules_session().is_some())
        {
            return self.handle_rules_editor(crate::app_message::RulesEditorMessage::Save);
        }
        // Gate the save on a successfully-loaded buffer: a still-loading or
        // failed resolve leaves an empty/partial buffer that is NOT the real
        // playlist, so persisting it would full-overwrite the server playlist
        // with garbage. Discard/Exit remain available (they never touch the
        // server). The editor stays mounted — no auto-abort.
        match self.playlist_editor.as_ref().map(|e| e.load_state) {
            Some(crate::state::EditorLoadState::Loaded) => {}
            Some(crate::state::EditorLoadState::Loading) => {
                self.toast_warn("Playlist hasn't finished loading");
                return Task::none();
            }
            Some(crate::state::EditorLoadState::Failed) => {
                self.toast_warn("Playlist failed to load — reload before saving");
                return Task::none();
            }
            None => return Task::none(),
        }

        let Some(edit_state) = self.playlist_editor.as_ref().map(|e| &e.edit) else {
            return Task::none();
        };

        let playlist_id = edit_state.playlist_id.clone();
        let playlist_name = edit_state.playlist_name.clone();
        let playlist_comment = edit_state.playlist_comment.clone();
        let playlist_public = edit_state.playlist_public;
        // Serialize the editor's OWN full ordered buffer (never the filtered
        // subset, never the live queue) — the editor buffer is the source of
        // truth for what gets persisted.
        let song_ids = self.editor_song_ids();

        // Deferred-create session (drop-into-editor "New Playlist"): no server
        // row exists yet. Mint it now — create_playlist POSTs the name + tracks
        // + visibility in one call — then the SaveCompleted handler adopts the
        // returned id so the session becomes an ordinary edit. A name is
        // required (the server keys the row on it, and an empty name is a
        // mistake); block the Save with a hint rather than creating "".
        if playlist_id.is_empty() {
            // A create is already in flight — refuse a second Save. The id is
            // only adopted when the async create returns, so a double-click
            // would otherwise spawn a SECOND create_playlist and mint a
            // duplicate playlist the user must delete by hand.
            if self.playlist_editor.as_ref().is_some_and(|e| e.creating) {
                return Task::none();
            }
            if playlist_name.trim().is_empty() {
                self.toast_warn("Name the playlist before saving");
                return Task::none();
            }
            if let Some(e) = self.playlist_editor.as_mut() {
                e.creating = true;
            }
            return self.shell_task(
                move |shell| async move {
                    let service = shell.playlists_api().await?;
                    // Name + comment + tracks + visibility in one create — the
                    // comment rides the create POST (the endpoint accepts it),
                    // so a typed description is never dropped.
                    let new_id = service
                        .create_playlist(
                            &playlist_name,
                            &playlist_comment,
                            &song_ids,
                            playlist_public,
                        )
                        .await?;
                    // Seed the concurrency token from the freshly-minted row so a
                    // second Save in the same session guards correctly.
                    let updated_at = service
                        .get_playlist_updated_at(&new_id)
                        .await
                        .unwrap_or_default();
                    Ok::<SaveOutcome, anyhow::Error>(SaveOutcome::Created {
                        id: new_id,
                        updated_at,
                    })
                },
                |result| match result {
                    Ok(SaveOutcome::Created { id, updated_at }) => {
                        Message::SplitView(SplitViewMessage::PlaylistCreated { id, updated_at })
                    }
                    // Created is the only Ok this branch yields; route the rest
                    // through PlaylistCreateFailed so the `creating` flag clears
                    // (a Toast alone would leave the session stuck mid-create).
                    Ok(SaveOutcome::Saved(t)) => {
                        Message::SplitView(SplitViewMessage::PlaylistEditsSaved(t))
                    }
                    Ok(SaveOutcome::Stale) => {
                        Message::SplitView(SplitViewMessage::PlaylistCreateFailed(
                            "Playlist changed on the server — reload before saving".to_string(),
                        ))
                    }
                    Err(e) => {
                        if let Some(msg) = crate::update::components::session_expired_message(&e) {
                            return msg;
                        }
                        error!(" Failed to create playlist: {}", e);
                        Message::SplitView(SplitViewMessage::PlaylistCreateFailed(format!(
                            "Failed to create playlist: {e}"
                        )))
                    }
                },
            );
        }
        let name_changed = edit_state.is_name_dirty();
        let comment_changed = edit_state.is_comment_dirty();
        let public_changed = edit_state.is_public_dirty();
        let metadata_changed = edit_state.has_metadata_changes();
        // Track-dirty gate: skip the destructive full-overwrite entirely when
        // the buffer matches the loaded snapshot (no track edits).
        let tracks_changed = edit_state.is_dirty(&song_ids);
        // Optimistic-concurrency token captured at editor open; empty = never
        // stale (freshly-created playlist).
        let loaded_updated_at = edit_state.loaded_updated_at().to_string();

        info!(
            " Saving playlist \"{}\" with {} tracks{}{}{}{}",
            playlist_name,
            song_ids.len(),
            if name_changed { " (renamed)" } else { "" },
            if comment_changed {
                " (comment changed)"
            } else {
                ""
            },
            if public_changed {
                " (visibility changed)"
            } else {
                ""
            },
            if tracks_changed {
                " (tracks changed)"
            } else {
                ""
            },
        );

        self.shell_task(
            move |shell| async move {
                let service = shell.playlists_api().await?;
                // Optimistic-concurrency guard, BEFORE any write. The track
                // overwrite is destructive (full createPlaylist replace), so it
                // runs only when tracks changed and only after confirming the
                // server playlist has not moved on since the editor opened.
                // Checking BEFORE the metadata write is load-bearing: that write
                // bumps the server's own `updatedAt`, so re-reading it afterward
                // would compare the editor-open token against THIS save's own
                // change and false-abort — silently dropping the track edits.
                if tracks_changed && !loaded_updated_at.is_empty() {
                    let current = service.get_playlist_updated_at(&playlist_id).await?;
                    if current != loaded_updated_at {
                        return Ok::<SaveOutcome, anyhow::Error>(SaveOutcome::Stale);
                    }
                }
                // Update name/comment/visibility if any of them changed. Pass
                // only the dirty fields as `Some`; `update_playlist` re-reads the
                // current record and overlays them before sending the full
                // triple (Navidrome's PUT is a FULL REPLACE that zero-fills any
                // omitted field), so a rename cannot wipe the comment and an
                // untouched field keeps its current server value.
                if metadata_changed {
                    let name_arg = name_changed.then_some(playlist_name.as_str());
                    let comment_arg = comment_changed.then_some(playlist_comment.as_str());
                    let public_arg = public_changed.then_some(playlist_public);
                    service
                        .update_playlist(&playlist_id, name_arg, comment_arg, public_arg)
                        .await?;
                }
                if tracks_changed {
                    service
                        .replace_playlist_tracks(&playlist_id, &song_ids)
                        .await?;
                }
                // Re-read the server token AFTER the writes so the editor's
                // staleness guard advances to what THIS save produced; a second
                // save in the still-mounted session then compares against the
                // value just written, not the now-stale open-time token. Best
                // effort — a failed re-read yields an empty token, which the
                // saved-handler treats as "leave the prior token in place".
                let new_updated_at = if metadata_changed || tracks_changed {
                    service
                        .get_playlist_updated_at(&playlist_id)
                        .await
                        .unwrap_or_default()
                } else {
                    loaded_updated_at.clone()
                };
                Ok(SaveOutcome::Saved(new_updated_at))
            },
            |result| match result {
                Ok(SaveOutcome::Saved(new_updated_at)) => {
                    Message::SplitView(SplitViewMessage::PlaylistEditsSaved(new_updated_at))
                }
                // Structurally unreachable on the update/replace path (only the
                // empty-id create branch yields Created), but the match must be
                // exhaustive — route it correctly rather than dropping it.
                Ok(SaveOutcome::Created { id, updated_at }) => {
                    Message::SplitView(SplitViewMessage::PlaylistCreated { id, updated_at })
                }
                Ok(SaveOutcome::Stale) => {
                    tracing::warn!(" Aborting playlist save — server changed since edit opened");
                    Message::Toast(crate::app_message::ToastMessage::Push(
                        nokkvi_data::types::toast::Toast::new(
                            "Playlist changed on the server — reload before saving".to_string(),
                            nokkvi_data::types::toast::ToastLevel::Warning,
                        ),
                    ))
                }
                Err(e) => {
                    if let Some(msg) = crate::update::components::session_expired_message(&e) {
                        return msg;
                    }
                    error!(" Failed to save playlist edits: {}", e);
                    Message::Toast(crate::app_message::ToastMessage::Push(
                        nokkvi_data::types::toast::Toast::new(
                            format!("Failed to save playlist edits: {e}"),
                            nokkvi_data::types::toast::ToastLevel::Error,
                        ),
                    ))
                }
            },
        )
    }

    /// Handle successful playlist save — update snapshot and show toast.
    pub(crate) fn handle_playlist_edits_saved(&mut self, new_updated_at: String) -> Task<Message> {
        let current_ids = self.editor_song_ids();

        if let Some(edit_state) = self.playlist_editor.as_mut().map(|e| &mut e.edit) {
            let name = edit_state.playlist_name.clone();
            let comment = edit_state.playlist_comment.clone();
            let id = edit_state.playlist_id.clone();
            edit_state.update_snapshot(current_ids);
            // Advance the optimistic-concurrency token to the server's new value
            // so a SECOND save in this still-mounted session compares against
            // what THIS save wrote — the editor-open token is now stale by one
            // (or two) writes. Empty means the save task could not re-read it:
            // keep the prior token rather than blanking (which disables the guard).
            if !new_updated_at.is_empty() {
                edit_state.set_loaded_updated_at(new_updated_at);
            }
            self.toast_success(format!("Playlist \"{name}\" saved"));

            // Only refresh the "Playing From" banner when the live queue is
            // actually playing from the playlist just saved — then a rename
            // shows immediately. Saving any other playlist leaves the banner
            // pointed at whatever is really playing.
            if self
                .active_playlist_info
                .as_ref()
                .is_some_and(|ctx| ctx.id == id)
            {
                // Borrow the richer fields (count / duration / public / updated)
                // from the cached list entry when present, but FORCE the just-
                // saved name/comment. The cache still holds the PRE-edit values
                // (LoadPlaylists below refreshes it asynchronously), so trusting
                // `from_playlist` wholesale would snap the banner — and the
                // persisted redb copy — back to the old text the instant the user
                // saves, and leave it wrong if that reload is filtered or fails.
                let mut ctx = self
                    .library
                    .playlists
                    .iter()
                    .find(|p| p.id == id)
                    .map_or_else(
                        || {
                            crate::state::ActivePlaylistContext::minimal(
                                id.clone(),
                                name.clone(),
                                comment.clone(),
                            )
                        },
                        crate::state::ActivePlaylistContext::from_playlist,
                    );
                ctx.name = name;
                ctx.comment = comment;
                self.active_playlist_info = Some(ctx);
                self.persist_active_playlist_info();
            }
        }

        // Reload playlists so the Playlists view reflects any rename immediately
        // and the banner's count / duration / updated fields reconcile to server.
        self.reload_playlists_after_edit()
    }
}
