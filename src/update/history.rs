//! The History view: reading the server's play log, and the page's messages.
//!
//! The log comes in steps, each a `shell_task` with a message of its own: the
//! copy kept on disk (first time only), the server's whole log, then the songs
//! it names that are not held, the newest plays' first. The rows are worked
//! out again after each, so the newest days show long before the last song is
//! here.

use std::sync::Arc;

use iced::Task;
use nokkvi_data::{
    backend::history::{plays_of, rows_of},
    services::history_store::KeptLog,
    types::{
        ItemKind, OneShotShuffle,
        day_picker::DayPickerMessage,
        error::NokkviError,
        history::{Day, Play},
        history_rows::HistoryRow,
        library_lists::LibraryList,
    },
};
use tracing::{debug, info, warn};

use crate::{
    Nokkvi, View,
    app_message::{
        ArtworkMessage, HistoryLoaderMessage, HistoryReadError, HotkeyMessage, Message,
        NavigationMessage,
    },
    state::HistoryLoad,
    update::{
        components::{ArtworkGate, ReplaceWith, RowItems, song_cover_entry, song_cover_tasks},
        list_target::{ListTarget, RowKeys},
    },
    views::{CommonViewAction, HistoryAction, HistoryMessage, history::batch_item},
    widgets::{
        SlotListPageState,
        list_layout::{ListItem, ListShape, RowKind},
    },
};

/// How many plays Enter on a play queues, from that one down.
pub(crate) const HISTORY_PLAY_CAP: usize = 500;

pub(crate) struct HistoryTarget;

impl ListTarget for HistoryTarget {
    const VIEW: Option<View> = Some(View::History);

    fn common(app: &Nokkvi) -> Option<&SlotListPageState> {
        Some(&app.history_page.common)
    }

    fn common_mut(app: &mut Nokkvi) -> Option<&mut SlotListPageState> {
        Some(&mut app.history_page.common)
    }

    fn shape(app: &Nokkvi) -> Option<ListShape> {
        app.list_shape(LibraryList::History, false)
    }

    // The search is worked into the rows (`HistoryState::rebuild`).
    fn revision(app: &Nokkvi) -> (u64, u64) {
        (app.history.rows.revision(), 0)
    }

    fn items(app: &Nokkvi) -> Vec<ListItem<'_>> {
        let history = &app.history;
        history
            .rows
            .iter()
            .map(|row| match row {
                HistoryRow::Day { day, .. } => ListItem {
                    key: RowKeys::key_of(day),
                    kind: RowKind::Day,
                    ..ListItem::default()
                },
                HistoryRow::Play(play) => {
                    let song = history.song_of(*play).map(|song| &song.song);
                    ListItem {
                        key: history
                            .plays
                            .get(*play)
                            .map_or(0, |play| RowKeys::key_of(&play.id)),
                        album_id: song
                            .and_then(|song| song.album_id.as_deref())
                            .unwrap_or_default(),
                        seconds: song.map_or(0, |song| song.duration),
                        plays: song.and_then(|song| song.play_count).unwrap_or(0),
                        ..ListItem::default()
                    }
                }
            })
            .collect()
    }

    fn on_show(app: &mut Nokkvi) -> Task<Message> {
        app.prefetch_history_covers()
    }
}

/// A read's error, told apart by what the view does about it.
fn read_error(e: &anyhow::Error) -> HistoryReadError {
    if NokkviError::is_unauthorized(e) {
        HistoryReadError::SessionEnded
    } else if NokkviError::is_not_found(e) {
        HistoryReadError::ServerTooOld
    } else {
        HistoryReadError::Other(format!("{e:#}"))
    }
}

impl Nokkvi {
    /// Read the log: when the view first shows, and at every Refresh.
    pub(crate) fn handle_load_history(&mut self) -> Task<Message> {
        if self.history.load == HistoryLoad::Loading {
            return Task::none();
        }
        let first = self.history.plays.is_empty();
        self.history.load = HistoryLoad::Loading;
        let generation = self.history.generation.bump();
        if !first {
            return self.read_play_log(generation);
        }
        self.shell_task(
            |shell| async move {
                match shell.kept_history().await {
                    Ok(kept) => kept.map(|kept| (Arc::new(plays_of(kept.scrobbles)), kept.songs)),
                    Err(e) => {
                        warn!(" [HISTORY] The kept copy can't be read: {e:#}");
                        None
                    }
                }
            },
            move |kept| Message::HistoryLoader(HistoryLoaderMessage::Kept { generation, kept }),
        )
    }

    fn read_play_log(&self, generation: u64) -> Task<Message> {
        self.shell_task(
            |shell| async move {
                let rows = shell.play_log().await.map_err(|e| read_error(&e))?;
                Ok(Arc::new(plays_of(rows)))
            },
            move |result| Message::HistoryLoader(HistoryLoaderMessage::Log { generation, result }),
        )
    }

    pub(crate) fn handle_history_loader(&mut self, message: HistoryLoaderMessage) -> Task<Message> {
        let (HistoryLoaderMessage::Kept { generation, .. }
        | HistoryLoaderMessage::Log { generation, .. }
        | HistoryLoaderMessage::Songs { generation, .. }) = message;
        if !self.history.generation.accepts(generation) {
            return Task::none();
        }
        match message {
            HistoryLoaderMessage::Kept { kept, .. } => {
                let mut covers = Task::none();
                if let Some((plays, songs)) = kept {
                    info!(" [HISTORY] {} plays kept on disk", plays.len());
                    self.history.songs = songs;
                    self.history.take_log(plays);
                    self.history.unsaved = false;
                    covers = self.history_rows_changed();
                }
                Task::batch([covers, self.read_play_log(generation)])
            }
            HistoryLoaderMessage::Log { result, .. } => match result {
                Ok(plays) => {
                    info!(" [HISTORY] {} plays in the server's log", plays.len());
                    self.history.take_log(plays);
                    let covers = self.history_rows_changed();
                    Task::batch([covers, self.read_history_songs(generation)])
                }
                Err(e) => self.history_read_failed(e),
            },
            HistoryLoaderMessage::Songs { result, .. } => match result {
                Ok(songs) => {
                    self.history.take_songs(songs);
                    let covers = self.history_rows_changed();
                    Task::batch([covers, self.read_history_songs(generation)])
                }
                Err(e) => self.history_read_failed(e),
            },
        }
    }

    /// Ask for the next songs the log names, or finish the load.
    fn read_history_songs(&mut self, generation: u64) -> Task<Message> {
        let wanted = self.history.next_songs();
        if wanted.is_empty() {
            self.history.load = HistoryLoad::Ready;
            return self.keep_history_task();
        }
        debug!(" [HISTORY] Asking for {} songs", wanted.len());
        self.shell_task(
            move |shell| async move {
                (shell.history_songs(&wanted).await).map_err(|e| read_error(&e))
            },
            move |result| {
                Message::HistoryLoader(HistoryLoaderMessage::Songs { generation, result })
            },
        )
    }

    /// What is held stays on screen: only an empty view says why.
    fn history_read_failed(&mut self, error: HistoryReadError) -> Task<Message> {
        self.history.load = HistoryLoad::Failed;
        match error {
            HistoryReadError::SessionEnded => return self.handle_session_expired(),
            HistoryReadError::ServerTooOld => self.history.load = HistoryLoad::ServerTooOld,
            HistoryReadError::Other(e) => {
                warn!(" [HISTORY] The play log can't be read: {e}");
                if self.history.known > 0 {
                    self.toast_warn("Couldn't update the history. Refresh to try again.");
                }
            }
        }
        // What came before the failure is worth keeping.
        self.keep_history_task()
    }

    /// Write what is held to disk, when it is more than the file has.
    fn keep_history_task(&mut self) -> Task<Message> {
        if !std::mem::take(&mut self.history.unsaved) {
            return Task::none();
        }
        let plays: Arc<Vec<Play>> = Arc::clone(&self.history.plays);
        let songs = self.history.songs.clone();
        self.shell_task(
            move |shell| async move {
                let kept = tokio::task::spawn_blocking(move || {
                    let mut kept = KeptLog {
                        scrobbles: rows_of(&plays),
                        songs,
                    };
                    let named: std::collections::HashSet<&str> = plays
                        .iter()
                        .filter_map(|play| play.track.song_id())
                        .collect();
                    kept.songs.retain(|id, _| named.contains(id.as_str()));
                    kept
                })
                .await?;
                shell.keep_history(kept).await
            },
            |result: anyhow::Result<()>| {
                if let Err(e) = result {
                    warn!(" [HISTORY] The play log can't be kept: {e:#}");
                }
                Message::NoOp
            },
        )
    }

    /// The plays, their songs or the folded days changed: work the rows out
    /// again, with the cursor on the row it was on.
    fn history_rows_changed(&mut self) -> Task<Message> {
        let common = &mut self.history_page.common;
        let cursor = common.slot_list.cursor();
        let row = self.history.rebuild_keeping(&common.search_query, cursor);
        common.clear_selection_for_refresh();
        // At the top it stays there, and what is new shows.
        common
            .slot_list
            .renumber_cursor(if cursor == 0 { 0 } else { row });
        self.history_covers_for_slots()
    }

    /// Another search: its rows from the top.
    fn history_search_changed(&mut self) -> Task<Message> {
        let common = &mut self.history_page.common;
        self.history.search_changed();
        self.history.rebuild(&common.search_query);
        common.clear_selection_for_refresh();
        common.slot_list.start_over();
        self.history_covers_for_slots()
    }

    /// Fold `day`, or unfold it, with the cursor on its heading. A list keeps
    /// the heading where it stands, at the top where it was held there, as an
    /// open album's is on closing: its number is the same, only rows under it
    /// come or go.
    fn toggle_history_day(&mut self, day: Day) -> Task<Message> {
        let Some(heading) = self.history.row_of_day(day) else {
            return Task::none();
        };
        self.history.toggle_day(day);
        let common = &mut self.history_page.common;
        common.slot_list.hold_row(heading, heading);
        self.history.rebuild(&common.search_query);
        common.clear_selection_for_refresh();
        common.slot_list.renumber_cursor(heading);
        self.history_covers_for_slots()
    }

    /// A list asks for its covers once its new rows are laid out
    /// (`ListTarget::on_show`); slots ask here.
    fn history_covers_for_slots(&mut self) -> Task<Message> {
        if self.settings.library_lists.has(LibraryList::History)
            || !self.view_on_screen(View::History)
        {
            return Task::none();
        }
        self.prefetch_view_artwork(View::History)
    }

    /// The thumbnails of the plays on show and around them.
    pub(crate) fn prefetch_history_covers(&mut self) -> Task<Message> {
        let Some(shell) = &self.app_service else {
            return Task::none();
        };
        let mode = self.settings.track_artwork;
        let rows = self
            .history_page
            .common
            .slot_list
            .prefetch_indices(self.history.rows.len());
        let songs = rows.filter_map(|row| self.history.song_at(row).map(|song| &song.song));
        let gate = ArtworkGate::new(&self.artwork);
        let (queued, tasks) = song_cover_tasks(songs, &gate, shell.albums().clone(), |song| {
            song_cover_entry(song, &song.updated_at, mode)
        });
        drop(gate);
        self.claim_minis(queued);
        Task::batch(tasks)
    }

    /// Put the cursor on the newest play of `song_id`, its day unfolded.
    pub(crate) fn center_history_on(&mut self, song_id: &str) -> Task<Message> {
        let Some(day) = self.history.newest_play_of(song_id) else {
            self.toast_info("The playing song isn't in the history shown here");
            return Task::none();
        };
        if self.history.unfold(day) {
            self.history.rebuild(&self.history_page.common.search_query);
        }
        let Some(row) = self.history.row_of_song(song_id) else {
            return Task::none();
        };
        let common = &mut self.history_page.common;
        common.clear_selection_for_refresh();
        common.handle_centre_offset(row, self.history.rows.len());
        self.prefetch_view_artwork(View::History)
    }

    /// The day the rows on screen are of: the cursor's, or that of the first
    /// row where a list is scrolled away from it.
    pub(crate) fn history_day_shown(&self) -> Option<Day> {
        let slots = &self.history_page.common.slot_list;
        let row = match slots.list() {
            Some(list) if slots.cursor_on_show().is_none() => list.viewport().visible_items().start,
            Some(_) | None => slots.get_effective_center_index(self.history.rows.len())?,
        };
        self.history.day_at(row)
    }

    /// Show `day` from its heading down, unfolded, the cursor on its newest
    /// play.
    fn jump_to_history_day(&mut self, day: Day) -> Task<Message> {
        if self.history.unfold(day) {
            self.history.rebuild(&self.history_page.common.search_query);
        }
        let Some(heading) = self.history.row_of_day(day) else {
            return Task::none();
        };
        let common = &mut self.history_page.common;
        common.clear_selection_for_refresh();
        let slots = &mut common.slot_list;
        slots.lead_with(heading, heading + 1, self.history.rows.len());
        slots.record_scroll();
        self.prefetch_view_artwork(View::History)
    }

    pub(crate) fn handle_history(&mut self, msg: HistoryMessage) -> Task<Message> {
        if let Some(task) = crate::update::dispatch_view_chrome(self, &msg, View::History) {
            return task;
        }
        if let HistoryMessage::List(pick) = msg {
            return Task::batch([self.handle_list_menu(pick), self.history_covers_for_slots()]);
        }
        match msg {
            HistoryMessage::DayPicker(message) => return self.handle_day_picker(message),
            HistoryMessage::CountMonth(month) => {
                let plays = Some(self.history.month_plays(month));
                return self.handle_day_picker(DayPickerMessage::Counted(month, plays));
            }
            HistoryMessage::JumpToDay(day) => return self.jump_to_history_day(day),
            _ => {}
        }
        match self.history_page.update(msg, &self.history) {
            HistoryAction::Common(CommonViewAction::SearchChanged) => self.history_search_changed(),
            HistoryAction::Common(CommonViewAction::RefreshViewData) => self.handle_load_history(),
            HistoryAction::Common(CommonViewAction::CenterOnPlaying) => {
                Task::done(Message::Hotkey(HotkeyMessage::CenterOnPlaying))
            }
            HistoryAction::Common(common) => self.handle_common_view_action(
                common,
                Message::LoadHistory,
                "history_order",
                self.history_page.common.current_sort_mode,
                false,
                // The order is fixed.
                |_, _, _| async { Ok(()) },
            ),
            HistoryAction::PlayFrom(row, force) => self.play_history_row(row, force),
            HistoryAction::PlaySelection(payload, force) => {
                self.history_page
                    .common
                    .slot_list
                    .clear_selection_indices_only();
                self.play_selection_task(View::History, payload, force)
            }
            HistoryAction::ToggleDay(day) => self.toggle_history_day(day),
            HistoryAction::FilesGone(gone) => {
                self.toast_warn(gone);
                Task::none()
            }
            HistoryAction::Row(action) => self.handle_row_action(action),
            HistoryAction::ToggleStar(id, star) => {
                self.toggle_star_with_revert_task(id, ItemKind::Song, star)
            }
            HistoryAction::SetRating(id, rating) => {
                let current = (self.history.songs.get(&id)).and_then(|song| song.song.rating);
                self.set_item_rating_task(id, ItemKind::Song, rating, current.unwrap_or(0))
            }
            HistoryAction::LoadLargeArtwork(key) => {
                let large =
                    self.panel_art_step(Some(View::History), crate::state::PanelArt::Album(key));
                Task::batch([large, self.prefetch_history_covers()])
            }
            HistoryAction::RefreshArtwork(key) => {
                self.update(Message::Artwork(ArtworkMessage::RefreshAlbumArtwork(key)))
            }
            HistoryAction::ColumnVisibilityChanged(column, shown) => {
                self.persist_column_visibility(column, shown)
            }
            HistoryAction::None => Task::none(),
        }
    }

    /// Enter on the play at `row`: the row alone, or the plays on show from it
    /// down, a song as often as it was played.
    fn play_history_row(&mut self, row: usize, force: bool) -> Task<Message> {
        let Some(song) = self.history.song_at(row) else {
            return Task::none();
        };
        if song.file_missing {
            if let Some(gone) = self.history.files_gone([row]) {
                self.toast_warn(gone);
            }
            return Task::none();
        }
        let items = RowItems::row(batch_item(&song.song), song.song.title.clone());
        self.activate_row_task(View::History, items, force, move |app, with| {
            let most = match with {
                ReplaceWith::Single => 1,
                ReplaceWith::All => HISTORY_PLAY_CAP,
            };
            let songs = app.history.plays_from(row, most);
            let shuffle = match with {
                ReplaceWith::Single => OneShotShuffle::None,
                ReplaceWith::All => app.activate_shuffle_directive(force, false),
            };
            app.queue_play_task(
                move |shell| async move { shell.play_songs(songs, 0, shuffle).await },
                || Message::Navigation(NavigationMessage::QueueAfterPlay),
                "Failed to play from the history".into(),
            )
        })
    }
}
