//! Hotkey action handlers
//!
//! Split into domain-specific submodules:
//! - `star_rating`: Star/favorite and rating handlers
//! - `queue`: Queue management (add, remove, clear, shuffle, save, move)
//! - `marks`: Asking the server for a love and a rating before a key changes them
//! - `navigation`: Search, sort, and center-on-playing

mod marks;
pub(crate) mod navigation;
mod queue;
mod star_rating;

use iced::Task;
pub(in crate::update) use marks::{song_ids_of, songs_in, songs_queued_by};
use nokkvi_data::types::{hotkey_config::HotkeyAction, info_modal::InfoModalItem};
pub(in crate::update) use star_rating::{CenterItem, CenterItemInfo};
use tracing::{debug, trace};

use crate::{
    Nokkvi, View,
    app_message::{HotkeyMessage, Message},
    update::modals::ActiveModal,
    views,
    views::{DiscographyRow, expansion::SlotListEntry},
};

impl Nokkvi {
    /// The browsing panel's tab while the keyboard steers it: the split view
    /// is on screen and the browser pane has focus. The panel and the focus
    /// outlive the split view (another nav view), so the split view being up
    /// is part of the test. Every pane-aware resolver below starts here.
    pub(crate) fn focused_browsing_tab(&self) -> Option<views::BrowsingView> {
        // With panes up the split view can be on screen while the keyboard
        // steers another pane: the browser has the keys only from the pane
        // the split is in (the queue's, or the editor).
        let on_split_host = matches!(self.current_view, View::Queue | View::PlaylistEditor);
        if on_split_host
            && self.split_view_active()
            && self.pane_focus == crate::state::PaneFocus::Browser
        {
            self.browsing_panel.as_ref().map(|panel| panel.active_view)
        } else {
            None
        }
    }

    /// Get the focused list's page as a `&dyn ViewPage` for trait-based
    /// dispatch: the browsing panel's tab under browser focus (Similar
    /// included), else the current view. Returns None for Settings and the
    /// playlist editor (no `ViewPage` impl).
    pub(crate) fn current_view_page(&self) -> Option<&dyn views::ViewPage> {
        match self.current_target_view() {
            Some(view) => self.view_page(view),
            None => Some(&self.similar_page),
        }
    }

    /// Mutable twin of [`Self::current_view_page`].
    pub(crate) fn current_view_page_mut(&mut self) -> Option<&mut dyn views::ViewPage> {
        match self.current_target_view() {
            Some(view) => self.view_page_mut(view),
            None => Some(&mut self.similar_page),
        }
    }

    /// Resolve the `View` whose slot list the keyboard is currently steering,
    /// accounting for the split-view browsing panel.
    ///
    /// Under browser focus the focused list is the panel's active tab — not
    /// `self.current_view` (which is pinned to the host view, e.g.
    /// `View::PlaylistEditor` during playlist edit).
    ///
    /// Returns `None` when the focused tab is `BrowsingView::Similar`: the
    /// `View` enum has no `Similar` variant, so callers that need a concrete
    /// `View` must treat `None` as "Similar is focused" (e.g. roulette is
    /// intentionally unsupported there). Trait-based dispatch should prefer
    /// `current_view_page()` / `current_view_page_mut()`, which cover Similar.
    pub(crate) fn current_target_view(&self) -> Option<View> {
        match self.focused_browsing_tab() {
            Some(tab) => tab.view(),
            None => Some(self.current_view),
        }
    }

    /// The Similar tab's centered song. Similar has no search filter, so the
    /// slot index is an index into the results.
    pub(crate) fn similar_center_song(&self) -> Option<&nokkvi_data::types::song::Song> {
        let songs = &self.similar_songs.as_ref()?.songs;
        let center = self
            .similar_page
            .common
            .get_center_item_index(songs.len())?;
        songs.get(center)
    }

    /// Look up a page by explicit `View` — no pane-focus routing.
    /// Used by scrollbar timer handlers that always target a specific view.
    pub(crate) fn view_page(&self, view: View) -> Option<&dyn views::ViewPage> {
        match view {
            View::Albums => Some(&self.albums_page),
            View::Artists => Some(&self.artists_page),
            View::Songs => Some(&self.songs_page),
            View::Genres => Some(&self.genres_page),
            View::Playlists => Some(&self.playlists_page),
            View::Queue => Some(&self.queue_page),
            View::Radios => Some(&self.radios_page),
            View::History => Some(&self.history_page),
            View::Stats => Some(&self.stats_page),
            View::Harbour => Some(&self.harbour_page),
            // No `ViewPage` impl — the editor routes its slot events through
            // `EditorMessage::SlotList`, not the generic page dispatch.
            View::Settings | View::PlaylistEditor => None,
        }
    }

    /// Look up a page by explicit `View` (mutable) — no pane-focus routing.
    pub(crate) fn view_page_mut(&mut self, view: View) -> Option<&mut dyn views::ViewPage> {
        match view {
            View::Albums => Some(&mut self.albums_page),
            View::Artists => Some(&mut self.artists_page),
            View::Songs => Some(&mut self.songs_page),
            View::Genres => Some(&mut self.genres_page),
            View::Playlists => Some(&mut self.playlists_page),
            View::Queue => Some(&mut self.queue_page),
            View::Radios => Some(&mut self.radios_page),
            View::History => Some(&mut self.history_page),
            View::Stats => Some(&mut self.stats_page),
            View::Harbour => Some(&mut self.harbour_page),
            View::Settings | View::PlaylistEditor => None,
        }
    }

    /// Handle Get Info hotkey (Shift+I): open info modal for the centered item.
    /// Supports Songs, Albums (parent + child), Artists (three-tier), Playlists (parent + child), and Queue.
    pub(crate) fn handle_get_info(&mut self) -> Task<Message> {
        debug!("ℹ️ GetInfo (Shift+I) hotkey pressed");

        // Toggle: if the modal is already open, close it
        if self.info_modal.visible {
            return self.update(Message::InfoModal(
                crate::widgets::info_modal::InfoModalMessage::Close,
            ));
        }

        // Resolve the focused list: under browser focus this is the active tab,
        // not `self.current_view` (the host view, e.g. PlaylistEditor during
        // edit). `None` is the Similar tab.
        let Some(effective_view) = self.current_target_view() else {
            if let Some(song) = self.similar_center_song() {
                let item = InfoModalItem::from_song(song);
                return self.update(Message::InfoModal(
                    crate::widgets::info_modal::InfoModalMessage::Open(Box::new(item)),
                ));
            }
            self.toast_warn("No item selected");
            return Task::none();
        };
        match effective_view {
            View::Songs => {
                let center_idx = self
                    .songs_page
                    .common
                    .get_center_item_index(self.library.songs.len());
                if let Some(song) = center_idx.and_then(|idx| self.library.songs.get(idx)) {
                    let item = InfoModalItem::from_song_view_data(song);
                    return self.update(Message::InfoModal(
                        crate::widgets::info_modal::InfoModalMessage::Open(Box::new(item)),
                    ));
                }
            }
            // Asked for by id, as its menu does.
            View::History => {
                let center =
                    (self.history_page.common).get_center_item_index(self.history.rows.len());
                if let Some(song) = center.and_then(|row| self.history.song_at(row)) {
                    let id = song.song.id.clone();
                    return self.song_info_fetch_task(id);
                }
            }
            // Of its lists the songs alone, asked for by id like the History's.
            View::Stats => {
                let center = (self.stats_page.common).get_center_item_index(self.stats.rows.len());
                let song = (center.and_then(|row| self.stats.entry_at(row)))
                    .filter(|entry| entry.kind == crate::state::TopTab::Songs)
                    .and_then(|song| song.ranked.id.clone());
                if let Some(id) = song {
                    return self.song_info_fetch_task(id);
                }
            }
            View::Albums => {
                let total = self
                    .albums_page
                    .expansion
                    .flattened_len(&self.library.albums);
                let center_idx = self.albums_page.common.get_center_item_index(total);
                if let Some(entry) = center_idx.and_then(|idx| {
                    self.albums_page
                        .expansion
                        .get_entry_at(idx, &self.library.albums, |a| &a.id)
                }) {
                    let item = match entry {
                        SlotListEntry::Child(song, _) => InfoModalItem::from_song_view_data(song),
                        SlotListEntry::Parent(album) => self.albums_page.album_info_item(album),
                    };
                    return self.update(Message::InfoModal(
                        crate::widgets::info_modal::InfoModalMessage::Open(Box::new(item)),
                    ));
                }
            }
            View::Artists => {
                if let Some(entry) = self.artists_page.expansion.resolve_center(
                    &self.library.artists,
                    &self.artists_page.common,
                    |a| &a.id,
                ) {
                    let item = match entry {
                        SlotListEntry::Child(DiscographyRow::Album(album), _) => {
                            InfoModalItem::from_album_view_data(album, None)
                        }
                        // A release-type section header has nothing to show.
                        SlotListEntry::Child(DiscographyRow::Section(_), _) => {
                            return Task::none();
                        }
                        SlotListEntry::Parent(artist) => {
                            InfoModalItem::from_artist_view_data(artist)
                        }
                    };
                    return self.update(Message::InfoModal(
                        crate::widgets::info_modal::InfoModalMessage::Open(Box::new(item)),
                    ));
                }
            }
            View::Playlists => {
                let total = self
                    .playlists_page
                    .expansion
                    .flattened_len(&self.library.playlists);
                let center_idx = self.playlists_page.common.get_center_item_index(total);
                if let Some(entry) = center_idx.and_then(|idx| {
                    self.playlists_page
                        .expansion
                        .get_entry_at(idx, &self.library.playlists, |p| &p.id)
                }) {
                    let item = match entry {
                        SlotListEntry::Child(song, _) => InfoModalItem::from_song_view_data(song),
                        SlotListEntry::Parent(playlist) => {
                            InfoModalItem::from_playlist_view_data(playlist)
                        }
                    };
                    return self.update(Message::InfoModal(
                        crate::widgets::info_modal::InfoModalMessage::Open(Box::new(item)),
                    ));
                }
            }
            View::Queue => {
                // Queue uses async API re-fetch for full Song field coverage
                let filtered = self.filter_queue_songs();
                let center_idx = self.queue_page.common.get_center_item_index(filtered.len());
                if let Some(song_id) =
                    center_idx.and_then(|idx| filtered.get(idx).map(|s| s.id.clone()))
                {
                    return self.shell_task(
                        move |shell| async move {
                            let api = shell.songs_api().await?;
                            let song = api.load_song_by_id(&song_id).await?;
                            Ok(InfoModalItem::from_song(&song))
                        },
                        |result: Result<InfoModalItem, anyhow::Error>| match result {
                            Ok(item) => Message::InfoModal(
                                crate::widgets::info_modal::InfoModalMessage::Open(Box::new(item)),
                            ),
                            Err(e) => {
                                tracing::error!("Failed to load song info: {e}");
                                Message::Toast(crate::app_message::ToastMessage::Push(
                                    nokkvi_data::types::toast::Toast::new(
                                        format!("Failed to load song info: {e}"),
                                        nokkvi_data::types::toast::ToastLevel::Error,
                                    ),
                                ))
                            }
                        },
                    );
                }
            }
            // Exhaustive on purpose — a new view must decide whether Get Info
            // applies to it rather than silently landing here.
            View::Genres | View::Radios | View::Harbour | View::Settings | View::PlaylistEditor => {
                self.toast_info("Get Info is not available in this view");
                return Task::none();
            }
        }

        self.toast_warn("No item selected");
        Task::none()
    }

    /// Handle Shift+Enter: expand/collapse inline subgroup for center item.
    pub(crate) fn handle_expand_center(&self) -> Task<Message> {
        trace!(" ExpandCenter (Shift+Enter) hotkey pressed");
        // Settings uses drill-down navigation, not inline expand/collapse
        if self.current_view == crate::View::Settings {
            return Task::none();
        }
        if let Some(msg) = self
            .current_view_page()
            .and_then(|p| p.expand_center_message())
        {
            return Task::done(msg);
        }
        Task::none()
    }

    /// Dispatch a `HotkeyMessage` to its handler.
    pub(super) fn dispatch_hotkey(&mut self, msg: HotkeyMessage) -> Task<Message> {
        match msg {
            HotkeyMessage::ClearSearch => self.handle_clear_search(),
            HotkeyMessage::RemoteBack => self.handle_back(true),
            HotkeyMessage::CycleSortMode(forward) => self.handle_cycle_sort_mode(forward),
            HotkeyMessage::SeekStep(forward) => self.handle_seek_step(forward),
            HotkeyMessage::CenterOnPlaying => self.handle_center_on_playing(),
            HotkeyMessage::ToggleStar => self.handle_toggle_star(),
            HotkeyMessage::SongStarredStatusUpdated(song_id, new_starred_status) => {
                self.handle_song_starred_status_updated(song_id, new_starred_status)
            }
            HotkeyMessage::SongLoved(song_id) => self.handle_song_loved(song_id),
            HotkeyMessage::MarkRead(kind, id, mark) => self.handle_mark_read(kind, &id, mark),
            HotkeyMessage::MarkSlow(kind, id) => self.handle_mark_slow(kind, &id),
            HotkeyMessage::MarkWritten(kind, id, write) => {
                self.handle_mark_written(kind, &id, write)
            }
            HotkeyMessage::MarkUnanswered(kind, id, write) => {
                self.handle_mark_unanswered(kind, &id, write)
            }
            HotkeyMessage::ReadQueuedMarks(ids, asked) => self.read_queued_marks(ids, asked),
            HotkeyMessage::QueuedMarksRead(marks, asked) => {
                self.handle_queued_marks_read(marks, asked)
            }
            HotkeyMessage::QueuedMarksShown(ids, asked) => {
                self.marks.queue_has(&ids, asked);
                Task::none()
            }
            HotkeyMessage::AlbumStarredStatusUpdated(album_id, new_starred_status) => {
                self.handle_album_starred_status_updated(album_id, new_starred_status)
            }
            HotkeyMessage::ArtistStarredStatusUpdated(artist_id, new_starred_status) => {
                self.handle_artist_starred_status_updated(artist_id, new_starred_status)
            }
            HotkeyMessage::PlaylistStarredStatusUpdated(playlist_id, new_starred_status) => {
                self.handle_playlist_starred_status_updated(playlist_id, new_starred_status)
            }
            HotkeyMessage::AddToQueue => self.handle_add_to_queue(),
            HotkeyMessage::SaveQueueAsPlaylist => self.handle_save_queue_as_playlist(),
            HotkeyMessage::RemoveFromQueue => self.handle_remove_from_queue_key(),
            HotkeyMessage::ClearQueue => self.handle_clear_queue(),
            HotkeyMessage::FocusSearch => self.handle_focus_search(),
            HotkeyMessage::IncreaseRating => self.handle_increase_rating(),
            HotkeyMessage::DecreaseRating => self.handle_decrease_rating(),
            HotkeyMessage::SongRatingUpdated(song_id, new_rating) => {
                self.handle_song_rating_updated(song_id, new_rating)
            }
            HotkeyMessage::SongPlayCountIncremented(song_id) => {
                self.handle_song_play_count_incremented(song_id)
            }
            HotkeyMessage::AlbumRatingUpdated(album_id, new_rating) => {
                self.handle_album_rating_updated(album_id, new_rating)
            }
            HotkeyMessage::ArtistRatingUpdated(artist_id, new_rating) => {
                self.handle_artist_rating_updated(artist_id, new_rating)
            }
            HotkeyMessage::PlaylistRatingUpdated(playlist_id, new_rating) => {
                self.handle_playlist_rating_updated(playlist_id, new_rating)
            }
            HotkeyMessage::PlaylistAnnotated(playlist_id) => {
                self.handle_playlist_annotated(&playlist_id)
            }
            HotkeyMessage::ExpandCenter => self.handle_expand_center(),
            HotkeyMessage::FocusNavigation => self.handle_focus_navigation(),
            HotkeyMessage::Zoom(step) => self.handle_zoom(step),
            HotkeyMessage::EditCenteredPlaylist => self.handle_edit_centered_playlist(),
            HotkeyMessage::TrawlSaveAsPlaylist => self.handle_trawl_save_as_playlist_hotkey(),
            HotkeyMessage::MoveTrackUp => self.handle_move_track(true),
            HotkeyMessage::MoveTrackDown => self.handle_move_track(false),
            HotkeyMessage::GetInfo => self.handle_get_info(),
            HotkeyMessage::SimilarArtists => self.handle_similar_artists_hotkey(),
            HotkeyMessage::InstantMix => self.handle_instant_mix_hotkey(),
            HotkeyMessage::FindSimilar => self.handle_find_similar_for_playing_track(),
            HotkeyMessage::FindTopSongs => self.handle_find_top_songs_for_playing_track(),
            HotkeyMessage::EditValue(up) => self.handle_edit_value(up),
            HotkeyMessage::SettingsCategoryMotion(forward) => {
                self.handle_settings_category_motion(forward)
            }
            HotkeyMessage::RefreshView => {
                // MilkDrop: pick up presets dropped into the user folder.
                self.milkdrop_rescan_if_active();
                self.current_view_page()
                    .and_then(|p| p.reload_message())
                    .map_or_else(Task::none, Task::done)
            }
            HotkeyMessage::StartRoulette => {
                // Resolve the focused list: under browser-pane focus the visible
                // list is the active tab, not self.current_view (pinned to the
                // PlaylistEditor host during edit, whose roulette total is 0).
                // current_target_view() returns None for the Similar tab, which
                // has no roulette support, so the unwrap_or falls back to the
                // host view and the spin stays a no-op there (intended).
                let view = self.current_target_view().unwrap_or(self.current_view);
                self.handle_roulette_message(crate::app_message::RouletteMessage::Start(view))
            }
        }
    }

    /// The rules-session keyboard grammar — the three-mode machine
    /// (cursor / editing / JSON) plus the sub-pickers' modal-grade key
    /// ownership. Returns `Some(task)` when the session owned the key
    /// (including deliberate swallows) and `None` to fall through to
    /// normal hotkey dispatch (Space→PlayPause etc. keep working from
    /// cursor mode — the session is a view, not a modal).
    fn rules_session_key_intercept(
        &mut self,
        key: &iced::keyboard::Key,
        unnamed: Option<u32>,
        modifiers: iced::keyboard::Modifiers,
        status: iced::event::Status,
        resolved: &Option<Message>,
    ) -> Option<Task<Message>> {
        use iced::keyboard::key::Named;

        use crate::app_message::{HotkeyMessage, RulesEditorMessage as R, SlotListMessage};

        if self.current_view != crate::View::PlaylistEditor {
            return None;
        }
        let session = self.rules_session()?;
        let mode = session.mode;
        let pane = session.pane;
        let is_blank_create = session.is_blank_create();
        let picker_open = session.sub_picker.is_some();
        let date_picker = matches!(
            session.sub_picker.as_ref().map(|p| &p.kind),
            Some(crate::state::SubPickerKind::DateValue { .. })
        );
        let json_mode = session.json.is_some();
        let is_edit_target = matches!(
            session.target,
            nokkvi_data::types::rules_session::RulesTarget::Edit { .. }
        );
        let _ = is_edit_target;

        let named = match key {
            iced::keyboard::Key::Named(n) => Some(*n),
            iced::keyboard::Key::Character(_) | iced::keyboard::Key::Unidentified => None,
        };
        let is_char = |c: &str| matches!(key, iced::keyboard::Key::Character(s) if s.as_str().eq_ignore_ascii_case(c));
        let captured = status == iced::event::Status::Captured;
        let swallow = || Some(Task::none());

        // --- Sub-picker open: modal-grade ownership -----------------------
        // (a) the outer-gate rule: a non-nav resolved hotkey (t→OpenTrawl,
        // Space→PlayPause) must never fire against the obscured form;
        // (b) Up/Down/Enter/Escape drive the picker. Captured keys already
        // typed into the picker's search input — swallowed, never
        // double-handled (one press, one meaning).
        if picker_open {
            // A calendar date picker has no text search input, so the
            // captured/uncaptured split (which exists only because a text_input
            // swallows typed keys) does not apply — route all its keys
            // uniformly. Left/Right = ±1 day, Up/Down = ∓1 week, PageUp/Down =
            // month, Enter commits the focused day, Escape closes. Still inside
            // the picker_open gate so the outer-gate rule holds.
            if date_picker {
                return match named {
                    Some(Named::ArrowLeft) => {
                        Some(self.update(Message::RulesEditor(R::DatePickerMoveDay { by: -1 })))
                    }
                    Some(Named::ArrowRight) => {
                        Some(self.update(Message::RulesEditor(R::DatePickerMoveDay { by: 1 })))
                    }
                    Some(Named::ArrowUp) => {
                        Some(self.update(Message::RulesEditor(R::DatePickerMoveDay { by: -7 })))
                    }
                    Some(Named::ArrowDown) => {
                        Some(self.update(Message::RulesEditor(R::DatePickerMoveDay { by: 7 })))
                    }
                    Some(Named::PageUp) => {
                        Some(self.update(Message::RulesEditor(R::DatePickerShiftMonth {
                            forward: false,
                        })))
                    }
                    Some(Named::PageDown) => {
                        Some(self.update(Message::RulesEditor(R::DatePickerShiftMonth {
                            forward: true,
                        })))
                    }
                    Some(Named::Enter) => {
                        Some(self.update(Message::RulesEditor(R::DatePickerCommit)))
                    }
                    Some(Named::Escape) => {
                        Some(self.update(Message::RulesEditor(R::SubPickerCancel)))
                    }
                    _ => swallow(),
                };
            }
            if captured {
                return match named {
                    Some(Named::Escape) => {
                        Some(self.update(Message::RulesEditor(R::SubPickerCancel)))
                    }
                    // Enter on the focused input commits via on_submit —
                    // the raw event must not double-commit.
                    _ => swallow(),
                };
            }
            return match named {
                Some(Named::ArrowUp) => {
                    Some(self.update(Message::RulesEditor(R::SubPickerMove { down: false })))
                }
                Some(Named::ArrowDown) => {
                    Some(self.update(Message::RulesEditor(R::SubPickerMove { down: true })))
                }
                Some(Named::Enter) => Some(self.update(Message::RulesEditor(R::SubPickerCommit))),
                Some(Named::Escape) => Some(self.update(Message::RulesEditor(R::SubPickerCancel))),
                _ => swallow(),
            };
        }

        // --- JSON mode: the text_editor owns most keys --------------------
        if json_mode {
            if named == Some(Named::Escape) {
                return Some(self.update(Message::RulesEditor(R::JsonEscape)));
            }
            // Ctrl+Enter: apply the parse, then preview only when clean.
            if named == Some(Named::Enter) && modifiers.control() {
                let apply = self.update(Message::RulesEditor(R::JsonEscape));
                let clean = self.rules_session().is_some_and(|s| s.json.is_none());
                if clean {
                    let preview = self.update(Message::RulesEditor(R::Preview));
                    return Some(Task::batch([apply, preview]));
                }
                return Some(apply);
            }
            // Everything else belongs to the editor (captured) or is
            // swallowed so no hotkey fires under the JSON surface.
            return swallow();
        }

        // --- Editing mode: a value/name input is focused ------------------
        if mode == crate::state::FormMode::Editing {
            // Ctrl+Enter: commit the cell, then preview. Ahead of the captured
            // split: the edit bar's fields leave Enter uncaptured.
            if named == Some(Named::Enter) && modifiers.control() {
                let commit = self.update(Message::RulesEditor(R::CommitEditing));
                let preview = self.update(Message::RulesEditor(R::Preview));
                return Some(Task::batch([commit, preview]));
            }
            if captured {
                return match named {
                    // Escape reverts the CELL only — never the session.
                    Some(Named::Escape) => {
                        Some(self.update(Message::RulesEditor(R::RevertEditing)))
                    }
                    // Enter commits via on_submit; the raw event is
                    // swallowed to avoid the double-commit.
                    _ => swallow(),
                };
            }
            return match named {
                // Tab commits too ("Enter or Tab commits").
                Some(Named::Tab) if !modifiers.shift() => {
                    Some(self.update(Message::RulesEditor(R::CommitEditing)))
                }
                Some(Named::Escape) => Some(self.update(Message::RulesEditor(R::RevertEditing))),
                Some(Named::Enter) => Some(self.update(Message::RulesEditor(R::CommitEditing))),
                // An uncaptured key while Editing means focus was lost
                // (mouse click elsewhere) — commit, then re-run the key now
                // that we're back in Cursor mode so it still navigates. The
                // commit task carries `unfocus_all()`; dropping it (the old
                // `let _ = commit`) stranded a caret on a mixed
                // keyboard/mouse sequence. No recursion loop: the commit
                // flips mode to Cursor, so this arm can't re-fire.
                _ => {
                    let commit = self.update(Message::RulesEditor(R::CommitEditing));
                    let navigate =
                        self.handle_raw_key_event(key.clone(), unnamed, modifiers, status);
                    Some(Task::batch([commit, navigate]))
                }
            };
        }

        // --- Cursor mode --------------------------------------------------
        // Mouse-heal: a click focused the edit-bar name/comment input
        // without any message, so typing arrives Captured while the mirror
        // still says Cursor. Adopt Editing lazily (cosmetic ring fix) and
        // swallow — the input already consumed the keystroke.
        if captured {
            return match named {
                Some(Named::Escape) => Some(self.update(Message::RulesEditor(R::EscapePressed))),
                Some(Named::Tab) if modifiers.shift() => {
                    Some(self.update(Message::RulesEditor(R::SwitchPane)))
                }
                Some(Named::Tab) => Some(self.update(Message::RulesEditor(R::StepCell))),
                // A value cell's `on_submit` committed this Ctrl+Enter (its
                // CommitEditing runs before the raw event), so the field is
                // gone: it is the preview key, never typing to adopt.
                Some(Named::Enter) if modifiers.control() => {
                    Some(self.update(Message::RulesEditor(R::Preview)))
                }
                _ => {
                    // Snapshot the edit-bar text so a later Escape can revert
                    // the cell. Best-effort on this path: the click focused the
                    // input natively (no message), so we only see it now on the
                    // first captured keystroke — the baseline may already carry
                    // that one char. Still far better than no revert.
                    let (cur_name, cur_comment) = self
                        .playlist_editor
                        .as_ref()
                        .map(|e| {
                            (
                                e.edit.playlist_name.clone(),
                                e.edit.playlist_comment.clone(),
                            )
                        })
                        .unwrap_or_default();
                    self.with_rules_session(|s| {
                        let revert = if s.cell == crate::state::FormCell::Comment {
                            cur_comment.clone()
                        } else {
                            cur_name.clone()
                        };
                        s.mode = crate::state::FormMode::Editing;
                        s.editing = Some(crate::state::EditingCell {
                            row: crate::state::FormRow::EditBar,
                            cell: s.cell,
                            buffer: String::new(),
                            revert,
                        });
                    });
                    swallow()
                }
            };
        }

        // The discard confirm is showing: Enter confirms, Escape cancels.
        if self.rules_session().is_some_and(|s| s.confirm_discard) {
            return match named {
                Some(Named::Enter) => Some(self.update(Message::RulesEditor(R::ConfirmDiscard))),
                Some(Named::Escape) => Some(self.update(Message::RulesEditor(R::CancelDiscard))),
                _ => swallow(),
            };
        }

        // Blank create shows the Start-empty / Import / preset list in place
        // of the form rows — drive THAT list's cursor with Up/Down/Enter, so
        // the keys never walk the hidden form (where Enter would silently add
        // a phantom rule). Tab/Left/Right fall through untouched.
        if is_blank_create && pane == crate::state::RulesPane::Form {
            match named {
                Some(Named::ArrowUp) => {
                    return Some(
                        self.update(Message::RulesEditor(R::EmptyStateMove { down: false })),
                    );
                }
                Some(Named::ArrowDown) => {
                    return Some(
                        self.update(Message::RulesEditor(R::EmptyStateMove { down: true })),
                    );
                }
                Some(Named::Enter) if !modifiers.control() => {
                    return Some(self.update(Message::RulesEditor(R::EmptyStateActivate)));
                }
                _ => {}
            }
        }

        match named {
            Some(Named::ArrowUp) if modifiers.shift() => {
                return Some(self.update(Message::RulesEditor(R::MoveCursorRow { up: true })));
            }
            Some(Named::ArrowDown) if modifiers.shift() => {
                return Some(self.update(Message::RulesEditor(R::MoveCursorRow { up: false })));
            }
            Some(Named::ArrowUp) => {
                return Some(self.update(Message::RulesEditor(R::CursorMove { down: false })));
            }
            Some(Named::ArrowDown) => {
                return Some(self.update(Message::RulesEditor(R::CursorMove { down: true })));
            }
            Some(Named::ArrowLeft) => {
                return Some(self.update(Message::RulesEditor(R::CycleCell { forward: false })));
            }
            Some(Named::ArrowRight) => {
                return Some(self.update(Message::RulesEditor(R::CycleCell { forward: true })));
            }
            Some(Named::Tab) if modifiers.shift() => {
                return Some(self.update(Message::RulesEditor(R::SwitchPane)));
            }
            Some(Named::Tab) => return Some(self.update(Message::RulesEditor(R::StepCell))),
            Some(Named::Enter) if modifiers.control() => {
                return Some(self.update(Message::RulesEditor(R::Preview)));
            }
            Some(Named::Enter) => {
                if pane == crate::state::RulesPane::Results {
                    // The tweak-preview-HEAR loop: Enter plays the
                    // centered evaluated row.
                    return Some(self.update(Message::RulesEditor(R::PlayPreviewRow)));
                }
                return Some(self.update(Message::RulesEditor(R::EnterOnCursor)));
            }
            Some(Named::Delete | Named::Backspace) if !modifiers.shift() => {
                if pane == crate::state::RulesPane::Form {
                    return Some(self.update(Message::RulesEditor(R::DeleteCursorRow)));
                }
                return swallow();
            }
            Some(Named::Escape) => {
                return Some(self.update(Message::RulesEditor(R::EscapePressed)));
            }
            _ => {}
        }
        // `x` doubles as the row-delete key in the form (the grammar's
        // stated pair with Delete) — intercepted before its global
        // ToggleRandom resolution, form-pane only.
        if is_char("x") && pane == crate::state::RulesPane::Form {
            return Some(self.update(Message::RulesEditor(R::DeleteCursorRow)));
        }

        // Action-level remaps (rebind-safe: keyed on the RESOLVED action,
        // never the literal chord).
        match resolved {
            Some(Message::Hotkey(HotkeyMessage::SaveQueueAsPlaylist)) => {
                return Some(self.update(Message::RulesEditor(R::Save)));
            }
            Some(Message::SlotList(SlotListMessage::ActivateCenterShuffled)) => {
                return Some(self.update(Message::RulesEditor(R::Preview)));
            }
            Some(Message::Hotkey(HotkeyMessage::MoveTrackUp)) => {
                return Some(self.update(Message::RulesEditor(R::MoveCursorRow { up: true })));
            }
            Some(Message::Hotkey(HotkeyMessage::MoveTrackDown)) => {
                return Some(self.update(Message::RulesEditor(R::MoveCursorRow { up: false })));
            }
            Some(Message::Hotkey(HotkeyMessage::CycleSortMode(forward))) => {
                return Some(self.update(Message::RulesEditor(R::CycleCell { forward: *forward })));
            }
            Some(Message::Hotkey(HotkeyMessage::SettingsCategoryMotion(_))) => {
                return Some(self.update(Message::RulesEditor(R::SwitchPane)));
            }
            _ => {}
        }

        // Everything else falls through to normal dispatch — the session
        // is a view, not a modal; Space/transport hotkeys keep working.
        None
    }

    /// Translate a raw keyboard event into a hotkey action via the user's
    /// `HotkeyConfig`, or forward it to settings when hotkey-capture mode
    /// is active. Suppresses dispatch when a widget has captured the key
    /// event (typing into a text input), with Escape/Tab/Ctrl+key exceptions.
    /// `unnamed` is the Linux code of a key iced has no name for (bindable as
    /// `KeyCode::Native`).
    /// A first press of a key ([`Self::handle_key`] with no repeat).
    pub(super) fn handle_raw_key_event(
        &mut self,
        key: iced::keyboard::Key,
        unnamed: Option<u32>,
        modifiers: iced::keyboard::Modifiers,
        status: iced::event::Status,
    ) -> Task<Message> {
        self.handle_key(key, unnamed, modifiers, status, false)
    }

    /// A key press, or with `repeat` one of a held key's repeats (winit's
    /// flag), through every gate to the action it resolves to.
    pub(super) fn handle_key(
        &mut self,
        key: iced::keyboard::Key,
        unnamed: Option<u32>,
        modifiers: iced::keyboard::Modifiers,
        status: iced::event::Status,
        repeat: bool,
    ) -> Task<Message> {
        // The login screen owns its own keyboard handling: Tab focus traversal
        // arrives via the `login_events` subscription (main.rs) and Enter via
        // the password field's `on_submit`. The global hotkey system has
        // nothing to drive before login — no slot list, queue, or playback — so
        // dispatching here only causes harm: Tab would be DOUBLE-handled (the
        // login form advances focus AND this path drives `SlotList(NavigateDown)`
        // against the off-screen queue, which reads as focus jumping the wrong
        // way), and bare keys like `x`/`c` would toggle random/consume against an
        // idle engine. One guard closes the whole class.
        if self.screen == crate::Screen::Login {
            return Task::none();
        }

        // A TV remote's Back is Escape from here on, so every Escape check
        // below (hotkey capture, the modal gate, the rules editor, theater)
        // covers it. It keeps one difference, applied at the dispatch: with
        // nothing left to back out of, it goes up to the view tabs.
        let remote_back = crate::hotkeys::is_remote_back(&key);
        if remote_back {
            debug!(" [HOTKEY] Remote Back pressed ({status:?})");
        }
        let key = if remote_back {
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape)
        } else {
            key
        };

        // Escape always reaches the dispatcher: it closes overlays / clears
        // search. Read up here so every guard block below can ask it.
        let is_escape = matches!(
            key,
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape)
        );
        // An open menu closed on this press: one press, one meaning, ahead of
        // a hotkey capture too, or the press would end that as well.
        // The event status can't say so here, as a focused text field
        // captures Escape too and that press still closes its modal.
        if is_escape && crate::widgets::menu_dismiss::take_escape() {
            self.stamp_theater_activity();
            return Task::none();
        }

        // If settings is in hotkey capture mode, forward the raw event there
        // instead of dispatching it as a normal hotkey action
        if self.settings_page.capturing_hotkey.is_some() {
            return self.handle_settings(crate::views::SettingsMessage::HotkeyCaptured(
                key, unnamed, modifiers,
            ));
        }

        // A bare modifier / lock keypress — the Shift or CapsLock the user
        // presses to type a capital, or a bare Ctrl/Alt/Super/etc. — is
        // delivered by winit as its own `KeyPressed`. It is NEVER a hotkey
        // (`iced_key_to_keycode` maps every one of them to `None`) and is NEVER
        // captured by a focused `text_input` (which only captures the character
        // it produces), so it always arrives `Status::Ignored`. Its one live
        // effect today is tripping the rules editor's Editing-mode "focus lost"
        // fall-through, which commits the cell and blurs the input — so the
        // capital that follows lands on a blurred field and leaks to a global
        // hotkey (Shift+S → FindSimilar, Shift+D → ClearQueue). Dropping it here,
        // before any dispatch, keeps the field focused so the capital types
        // normally; it is behavior-neutral everywhere else (it resolves to no
        // hotkey regardless of where it lands). Placed AFTER the hotkey-capture
        // forward so rebinding a chord still receives the modifier keydowns.
        if matches!(
            key,
            iced::keyboard::Key::Named(
                iced::keyboard::key::Named::Shift
                    | iced::keyboard::key::Named::Control
                    | iced::keyboard::key::Named::Alt
                    | iced::keyboard::key::Named::AltGraph
                    | iced::keyboard::key::Named::Super
                    | iced::keyboard::key::Named::Meta
                    | iced::keyboard::key::Named::Hyper
                    | iced::keyboard::key::Named::CapsLock
                    | iced::keyboard::key::Named::NumLock
                    | iced::keyboard::key::Named::ScrollLock
                    | iced::keyboard::key::Named::Fn
                    | iced::keyboard::key::Named::FnLock
                    | iced::keyboard::key::Named::Symbol
                    | iced::keyboard::key::Named::SymbolLock
            )
        ) {
            return Task::none();
        }

        // Name what an unusual key reads as in the log, so a remote's odd
        // button can be identified (and bound, as "Key <code>" when it has no
        // name) without a key tester.
        match unnamed {
            Some(code) => debug!(" [HOTKEY] Key with no name pressed: bind it as \"Key {code}\""),
            None if crate::hotkeys::key_press_to_keycode(&key, None).is_none() => {
                debug!(" [HOTKEY] Unbindable key pressed: {key:?}");
            }
            None => {}
        }

        let is_tab = matches!(
            key,
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Tab)
        );

        // The EQ modal's band table (Parametric view, modal on top) moves
        // between its fields on Tab / Shift+Tab and nudges the focused one on
        // Up / Down. Ahead of the text-field guard below, because a focused
        // field captures the arrows. The table asks which field has focus:
        // with none, Tab lands on the first field and the arrows do nothing.
        if let Some(table_key) = self.eq_table_key(&key, modifiers) {
            return Self::eq_table_key_task(table_key);
        }
        // Its AutoEq panel moves the highlight on Up / Down from the search
        // field (which captures the arrows), and takes an Enter no field
        // took (`eq_autoeq_key`).
        if let Some(panel_key) = self.eq_autoeq_key(&key, modifiers, status) {
            return self.handle_eq_modal(crate::widgets::EqModalMessage::AutoEq(panel_key));
        }

        // When a widget (e.g. text_input search bar) has captured the
        // key event, suppress hotkey dispatch to avoid triggering actions
        // while the user is typing. Exceptions:
        //   - Escape: always allowed (close overlays, clear search)
        //   - Tab: always allowed (slot-list navigation)
        //   - Ctrl+key: always allowed (intentional shortcuts like Ctrl+S)
        //   - Shift+Tab / Shift+Backspace: allowed for the settings-sidebar
        //     category nav. The exception is scoped to these two named keys
        //     only — plain Shift+character (a capital letter while typing)
        //     must stay suppressed, otherwise e.g. a capital D fires
        //     ClearQueue (destructive) mid-edit.
        if status == iced::event::Status::Captured {
            let is_shift_nav = modifiers.shift()
                && matches!(
                    key,
                    iced::keyboard::Key::Named(
                        iced::keyboard::key::Named::Tab | iced::keyboard::key::Named::Backspace
                    )
                );
            if !is_escape && !is_tab && !modifiers.control() && !is_shift_nav {
                return Task::none();
            }
        }

        // Look up the key event against the user's hotkey config once — reused
        // by the modal-open guard below and the final dispatch.
        let resolved_action = self.resolve_hotkey(&key, unnamed, modifiers);
        // A Ctrl chord a text field took for itself stays the field's: the
        // pane-focus keys default to Ctrl+Arrow, which in a search box jumps
        // a word, and must not move the keyboard to another pane as well.
        if status == iced::event::Status::Captured
            && resolved_action.is_some_and(|action| {
                matches!(
                    action,
                    HotkeyAction::FocusPaneLeft
                        | HotkeyAction::FocusPaneRight
                        | HotkeyAction::FocusPaneUp
                        | HotkeyAction::FocusPaneDown
                )
            })
        {
            return Task::none();
        }
        let resolved = resolved_action.map(crate::hotkeys::action_to_message);

        // The modal on top owns the keyboard (`ActiveModal::STACK`). One
        // open OVER the rules split-view (the Trawl mix builder via `t`, EQ,
        // a text-input dialog, ...) is handled by its own gate below; the
        // rules intercept must NOT run underneath, or Escape/Enter/arrows
        // would drive the hidden form (arming the invisible discard confirm,
        // or discarding the dirty session under the modal) instead of
        // closing/using the modal.
        let top_modal = self.top_modal();

        // An open calendar takes the arrows, Page Up / Down and Enter ahead of
        // the list under it.
        if top_modal.is_none()
            && !self.theater.active
            && let Some(message) = self.day_picker_key(&key, modifiers)
        {
            return self.handle_day_picker(message);
        }

        // The highlighted nav bar (Focus Navigation, a TV remote's Menu) takes
        // the arrows, Enter and Escape ahead of the view under it. A modal on
        // top owns its keys instead; theater hides the bar.
        if top_modal.is_none()
            && !self.theater.active
            && let Some(task) = self.nav_focus_key_intercept(&key, resolved_action)
        {
            return task;
        }

        // Rules-session grammar: view-gated keys for the smart-playlist
        // rules editor. Intercepted before any SFX/toolbar arms could fire
        // on the resolved actions (ui-queue.md "Gate placement"), but
        // AFTER the no-modal check — the session is
        // view-hosted, and its own sub-pickers get their modal-grade key
        // ownership inside the intercept.
        // Theater Mode hides the editor, so its grammar stands down there.
        // The media keys steer playback only, and the zoom keys scale the
        // whole window, so the rules editor's pickers and dialogs, which
        // swallow every other key, let them through.
        let media_key = resolved_action.is_some_and(|a| {
            crate::update::modals::MEDIA_KEY_ACTIONS.contains(&a)
                || crate::update::modals::ZOOM_ACTIONS.contains(&a)
        });
        if top_modal.is_none()
            && !self.theater.active
            && !media_key
            && let Some(task) =
                self.rules_session_key_intercept(&key, unnamed, modifiers, status, &resolved)
        {
            return task;
        }

        // Modal-open suppression: the modals are mouse-opaque, but most host
        // no focused text_input, so bare-key hotkeys arrive Status::Ignored
        // and would otherwise drive the obscured view (e.g. Space toggling
        // playback behind an open EQ modal). With a modal open only Escape
        // passes (it closes the top modal), plus the keys the top modal takes
        // itself — slot_list.rs routes the list keys to it.
        if let Some(modal) = top_modal {
            // The MilkDrop picker also takes the arrow keys (the rules-editor
            // sub-picker precedent): stepping a live preview is its whole job,
            // and the search field never uses Up/Down.
            if modal == ActiveModal::MilkdropPicker
                && let iced::keyboard::Key::Named(
                    named @ (iced::keyboard::key::Named::ArrowUp
                    | iced::keyboard::key::Named::ArrowDown),
                ) = &key
            {
                use crate::widgets::milkdrop_picker::MilkdropPickerMessage as P;
                return self.handle_milkdrop_picker(
                    if *named == iced::keyboard::key::Named::ArrowUp {
                        P::SlotListUp
                    } else {
                        P::SlotListDown
                    },
                );
            }
            // Your Year turns its plates on the arrows, which seek elsewhere.
            if let Some(turn) = self.recap_key(&key, modifiers) {
                return self.handle_recap(turn);
            }
            let takes_key = resolved_action.is_some_and(|action| modal.takes_action(action));
            if !is_escape && !takes_key {
                return Task::none();
            }
            // A Trawl key the search field CAPTURED already did something in
            // the field, so it must not ALSO drive the tray or enqueue the
            // mix: one press, one meaning (`TRAWL_TRAY_ACTIONS`). Keyed on the
            // event status rather than the `search_input_focused` mirror (the
            // flag goes stale around mouse clicks — iced sends no focus
            // events) and matched on the whole list so user rebinds can't
            // open a double-handling hole. Tab is exempt: a focused text_input
            // never captures Tab, and the settings precedent (is_shift_nav +
            // its pinned test) admits even a theoretically-captured Shift+Tab.
            if modal == ActiveModal::Trawl
                && status == iced::event::Status::Captured
                && !is_tab
                && resolved_action.is_some_and(|action| {
                    crate::update::modals::TRAWL_TRAY_ACTIONS.contains(&action)
                })
            {
                return Task::none();
            }
        }

        // Theater Mode's key policy. A modal open over theater keeps owning
        // its keys (the block above), so this runs only without one.
        // Any key press counts as activity for Theater Mode's bar.
        self.stamp_theater_activity();
        if self.theater.active && top_modal.is_none() {
            match resolved_action.map(|a| self.theater_key_policy_here(a)) {
                Some(crate::update::theater::TheaterKeyPolicy::ExitOnly) => {
                    return self.exit_theater();
                }
                Some(crate::update::theater::TheaterKeyPolicy::ExitThenPerform) => {
                    // Re-run the raw key rather than dispatching `resolved`, so
                    // every gate above (the rules-editor remaps, the Settings
                    // arrows) applies exactly as it would without theater.
                    // Cannot loop: theater is off by the second pass.
                    let exit = self.exit_theater();
                    return Task::batch([
                        exit,
                        self.handle_key(key, unnamed, modifiers, status, repeat),
                    ]);
                }
                Some(crate::update::theater::TheaterKeyPolicy::Passthrough) | None => {}
            }
        }

        // The panes are up and none shows the focused view (a layout without
        // a main pane): a key aimed at that view's list does nothing. A
        // modal on top keeps its own keys (the gate above), and Theater Mode
        // has sorted its own (its card's volume keys need no list).
        if top_modal.is_none() && resolved_action.is_some_and(|action| self.lacks_its_list(action))
        {
            return Task::none();
        }

        // A held key's repeats run only the actions where repeating is the
        // point (`repeats_while_held`). Here, after the intercepts above that
        // read the literal keys (the EQ table, the rules editor and its date
        // picker, the MilkDrop picker), which keep their repeats.
        if repeat && resolved_action.is_some_and(|a| !crate::hotkeys::repeats_while_held(a)) {
            return Task::none();
        }

        // Dispatch the resolved hotkey (Escape + allowed picker nav fall here).
        let resolved = match resolved {
            // A Captured Back (a widget took it) acts as the keyboard's Escape;
            // only an uncaptured one goes up to the tabs.
            Some(Message::Hotkey(HotkeyMessage::ClearSearch))
                if remote_back && status != iced::event::Status::Captured =>
            {
                Some(Message::Hotkey(HotkeyMessage::RemoteBack))
            }
            other => other,
        };
        match resolved {
            Some(msg) => self.update(msg),
            None => Task::none(),
        }
    }

    /// What the open number box in Settings does with a key press, `None` for one
    /// that isn't its own: the arrows, Escape, Tab, Delete and every chord keep
    /// their meaning, and a dialog or a text field has the keys to itself. The box
    /// is closed wherever else they go (`settle_number_box`). Read by the character the press types, since the key
    /// alone calls the keypad's 1 End and `%` a 5. A character that is no part of
    /// a number does nothing: its hotkey would act on a view out of sight.
    pub(super) fn number_box_key(
        &mut self,
        key: &iced::keyboard::Key,
        typed: Option<char>,
        modifiers: iced::keyboard::Modifiers,
        status: iced::event::Status,
        repeat: bool,
    ) -> Option<Task<Message>> {
        use iced::keyboard::{Key, key::Named};

        use crate::views::{SettingsMessage, settings::NumberKey};

        if self.settings_page.open_number_box().is_none()
            || status == iced::event::Status::Captured
            || self.top_modal().is_some()
        {
            return None;
        }
        let chord = modifiers.control() || modifiers.alt() || modifiers.logo();
        let message = match key {
            // A held Enter would save, then close the box, then open it again.
            Key::Named(Named::Enter) if repeat => return Some(Task::none()),
            Key::Named(Named::Enter) => SettingsMessage::EditActivate,
            _ if chord => return None,
            Key::Named(Named::Backspace) if !modifiers.shift() => {
                SettingsMessage::NumberBoxKey(NumberKey::Backspace)
            }
            _ => match typed {
                Some(c) => SettingsMessage::NumberBoxKey(NumberKey::Char(c)),
                None if matches!(key, Key::Character(_)) => return Some(Task::none()),
                None => return None,
            },
        };
        Some(self.handle_settings(message))
    }

    /// The action a key press fires: its binding, then the tab order while
    /// Number Keys Follow Tab Order is on.
    fn resolve_hotkey(
        &self,
        key: &iced::keyboard::Key,
        unnamed: Option<u32>,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<HotkeyAction> {
        let bound = crate::hotkeys::resolve_action(key, unnamed, modifiers, &self.hotkey_config);
        let Some(order) = self.tab_numbers() else {
            return bound;
        };
        let combo = crate::hotkeys::key_combo(
            crate::hotkeys::key_press_to_keycode(key, unnamed)?,
            modifiers,
        );
        crate::hotkeys::by_tab_order(&combo, bound, &order)
    }

    /// Settings sidebar category motion: forward = next category, backward =
    /// previous. Routes to `SettingsMessage::SidebarDown`/`SidebarUp` when the
    /// settings view is active; no-op everywhere else (the hotkey config can
    /// bind these globally without bleeding into other views).
    ///
    /// The trawl branch sits FIRST: with the mix builder on top, the same
    /// action steps the tray-controls focus ring instead — `current_view`
    /// still names the obscured view, so falling through would drive it.
    pub(crate) fn handle_settings_category_motion(&mut self, forward: bool) -> Task<Message> {
        if self.modal_is_top(ActiveModal::Trawl) {
            return self.handle_trawl_tray_focus_move(forward);
        }
        if self.current_view != View::Settings {
            return Task::none();
        }
        let msg = if forward {
            crate::views::SettingsMessage::SidebarDown
        } else {
            crate::views::SettingsMessage::SidebarUp
        };
        self.handle_settings(msg)
    }

    /// Track the current keyboard modifier state so views can read it
    /// without subscribing to per-event updates themselves.
    pub(super) fn handle_modifiers_changed(
        &mut self,
        modifiers: iced::keyboard::Modifiers,
    ) -> Task<Message> {
        self.window.keyboard_modifiers = modifiers;
        Task::none()
    }
}
