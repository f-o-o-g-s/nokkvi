//! The History view: reading the server's play log, and the page's messages.
//!
//! The log comes in steps, each a `shell_task` with a message of its own: the
//! copy kept on disk (first time only), the server's whole log, then the songs
//! it names that are not held, the newest plays' first. The rows are worked
//! out again after each, so the newest days show long before the last song is
//! here.
//!
//! After that the log is only checked for news, and the kept songs on show are
//! read again once ([`Nokkvi::settle_history`]).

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
        ArtworkMessage, AsideNews, ContextMenuId, HistoryLoaderMessage, HistoryReadError,
        HotkeyMessage, Message, NavigationMessage, OpenMenu,
    },
    services::navidrome_sse::LibraryChange,
    state::{DragSource, HistoryLoad, Place, RowId},
    update::{
        components::{ArtworkGate, ReplaceWith, RowItems, song_cover_entry, song_cover_tasks},
        hotkeys::{songs_in, songs_queued_by},
        list_target::{ListTarget, RowKeys},
    },
    views::{
        CommonViewAction, HistoryAction, HistoryMessage, history::batch_item, row_menu::PlaysOf,
    },
    widgets::{
        SlotListPageMessage, SlotListPageState,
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
                HistoryRow::More => ListItem {
                    // Another one with every page: the picture holds on to plays.
                    key: RowKeys::key_of(("more", history.plays.len())),
                    kind: RowKind::Day,
                    ..ListItem::default()
                },
                // Its name can be a play's too: the row it opens to.
                HistoryRow::Run { .. } => ListItem {
                    key: RowKeys::key_of(("run", history.oldest_id(row))),
                    ..ListItem::default()
                },
                HistoryRow::Play(play) | HistoryRow::InRun(play) => {
                    let song = history.song_of(*play).map(|song| &song.song);
                    ListItem {
                        kind: if matches!(row, HistoryRow::InRun(_)) {
                            RowKind::Nested
                        } else {
                            RowKind::Row
                        },
                        key: history
                            .plays
                            .get(*play)
                            .map_or(0, |play| RowKeys::key_of(&play.id)),
                        album_id: song
                            .and_then(|song| song.album_id.as_deref())
                            .unwrap_or_default(),
                        seconds: song.map_or(0, |song| song.duration),
                        plays: song.map_or(0, |song| history.plays_of(&song.id)),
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

/// Which row of a list stays where it is on screen while others are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    /// Whichever most of the rows in sight agree on; at its very top the list
    /// stays there, and what is new shows.
    ByShift,
    /// The first in sight, at the very top too: rows came in above it without
    /// being new.
    First,
    /// The cursor's, or the first in sight where the list was scrolled away from
    /// it: the rows move by different amounts, and most agree on nothing.
    InSight,
}

/// What [`Nokkvi::history_searched`] has to know of the view from before.
struct BeforeSearch {
    /// It had a search already.
    searched: bool,
    /// The row the user put the cursor on, unless the search put it there.
    moved_to: Option<RowId>,
    place: Place,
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
        let forgotten = self.read_listens_token();
        if let Some(other) = self.settle_history_source() {
            return Task::batch([forgotten, other]);
        }
        if self.history.is_listens() {
            return Task::batch([forgotten, self.load_listens()]);
        }
        if self.history.load == HistoryLoad::Loading {
            return Task::none();
        }
        let first = self.history.plays.is_empty();
        let generation = self.history.start_load();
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
        // Both for the calendar, which outlives a load.
        if let HistoryLoaderMessage::Rested(month) = message {
            return self.count_rested_month(month);
        }
        if let HistoryLoaderMessage::Month {
            token,
            month,
            result,
        } = message
        {
            return self.month_counted(token, month, result);
        }
        if let HistoryLoaderMessage::Aside(answer) = message {
            return self.server_news_aside_landed(answer);
        }
        let (HistoryLoaderMessage::Kept { generation, .. }
        | HistoryLoaderMessage::Log { generation, .. }
        | HistoryLoaderMessage::Songs { generation, .. }
        | HistoryLoaderMessage::News { generation, .. }
        | HistoryLoaderMessage::Listens { generation, .. }
        | HistoryLoaderMessage::Checked { generation, .. }) = message
        else {
            return Task::none();
        };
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
                    self.history.filling = false;
                    covers = Task::batch([self.history_rows_changed(), self.recount_calendar()]);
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
            HistoryLoaderMessage::Songs { asked, result, .. } => match result {
                Ok(songs) => {
                    self.history.take_asked_songs(asked, songs);
                    let covers = self.history_rows_changed();
                    Task::batch([covers, self.read_history_songs(generation)])
                }
                Err(e) => self.history_read_failed(e),
            },
            HistoryLoaderMessage::News { result, .. } => match result {
                Ok(Some(plays)) => {
                    self.history.take_log(plays);
                    let covers = self.history_rows_changed();
                    Task::batch([covers, self.read_history_songs(generation)])
                }
                // An earlier play's song may still be missing: its read failed,
                // or its answer was dropped with a change of the source.
                Ok(None) => {
                    self.history.want_missing_songs();
                    self.read_history_songs(generation)
                }
                Err(e) => self.history_read_failed(e),
            },
            HistoryLoaderMessage::Listens { aim, result, .. } => match result {
                Ok(read) => self.listens_landed(aim, read),
                Err(e) => self.listens_failed(aim, e),
            },
            // Taken above.
            HistoryLoaderMessage::Rested(_)
            | HistoryLoaderMessage::Month { .. }
            | HistoryLoaderMessage::Aside(_) => Task::none(),
            HistoryLoaderMessage::Checked { check, .. } if !self.history.accepts_check(check) => {
                Task::none()
            }
            HistoryLoaderMessage::Checked { result, .. } => match result {
                Ok(songs) => {
                    if self.history.take_checked(songs) {
                        self.history_rows_changed()
                    } else {
                        Task::none()
                    }
                }
                Err(e) => {
                    self.history.checking_failed();
                    self.small_history_read_failed(e)
                }
            },
        }
    }

    /// Whether a view that lives on the play log is on screen, and the log to be
    /// read and kept up to date for it.
    pub(crate) fn plays_wanted(&self) -> bool {
        self.view_on_screen(View::History) || self.view_on_screen(View::Stats)
    }

    /// After every message while the view is drawn: the cover pane's words for
    /// the row at the cursor, and the small reads that are due.
    pub(super) fn settle_history(&mut self) -> Option<Task<Message>> {
        if !self.plays_wanted() {
            return None;
        }
        let source = self.settle_history_source();
        let history = self.view_on_screen(View::History);
        if history && self.view_artwork_shown(View::History) {
            let row = (self.history_page.common).get_center_item_index(self.history.rows.len());
            self.history.settle_panel(row, Day::today());
        }
        let news = self.check_history_news();
        let aside = self.check_server_news_aside();
        // What its own rows on show want.
        let songs = (history.then(|| self.check_history_songs())).flatten();
        let more = (history.then(|| self.read_more_listens())).flatten();
        let due: Vec<_> = [source, news, aside, songs, more]
            .into_iter()
            .flatten()
            .collect();
        (!due.is_empty()).then(|| Task::batch(due))
    }

    /// Ask for the plays since the log was read, when there may be some.
    fn check_history_news(&mut self) -> Option<Task<Message>> {
        if !self.history.news_due || self.history.news_running {
            return None;
        }
        match self.history.load {
            HistoryLoad::Ready => {}
            // A Refresh failed over the plays held: they may have a hole, so
            // the log is read whole again.
            HistoryLoad::Failed if !self.history.plays.is_empty() => {
                return Some(self.handle_load_history());
            }
            HistoryLoad::Failed
            | HistoryLoad::Idle
            | HistoryLoad::Loading
            | HistoryLoad::ServerTooOld => return None,
        }
        if self.history.is_listens() {
            return self.check_new_listens();
        }
        self.app_service.as_ref()?;
        self.history.news_due = false;
        self.history.news_running = true;
        let generation = self.history.generation.current();
        let held = Arc::clone(&self.history.plays);
        Some(self.shell_task(
            move |shell| async move {
                let plays = shell.play_log_news(&held).await;
                (plays.map(|plays| plays.map(Arc::new))).map_err(|e| read_error(&e))
            },
            move |result| Message::HistoryLoader(HistoryLoaderMessage::News { generation, result }),
        ))
    }

    /// Stats beside ListenBrainz's plays: the server's log goes on where it is
    /// held. Put on show for every new play, it would take the History's rows
    /// away each time.
    fn check_server_news_aside(&mut self) -> Option<Task<Message>> {
        if !self.view_on_screen(View::Stats) {
            return None;
        }
        self.app_service.as_ref()?;
        let server = (self.history.server_aside())?;
        if server.load != HistoryLoad::Ready || !server.news_due || server.news_running {
            return None;
        }
        server.news_due = false;
        server.news_running = true;
        let held = Arc::clone(&server.plays);
        Some(self.shell_task(
            move |shell| async move {
                let plays = shell.play_log_news(&held).await;
                (plays.map(|plays| plays.map(Arc::new))).map_err(|e| read_error(&e))
            },
            |plays| Message::HistoryLoader(HistoryLoaderMessage::Aside(AsideNews::Log(plays))),
        ))
    }

    /// The answer to [`Self::check_server_news_aside`], or to the songs it
    /// lacked: nobody's once that log is on show.
    fn server_news_aside_landed(&mut self, answer: AsideNews) -> Task<Message> {
        let Some(server) = (self.history.server_aside()).filter(|server| server.news_running)
        else {
            return Task::none();
        };
        let failed = match answer {
            AsideNews::Log(Ok(Some(plays))) => {
                server.take_log(plays);
                None
            }
            AsideNews::Log(Ok(None)) => {
                server.want_missing_songs();
                None
            }
            AsideNews::Songs {
                asked,
                result: Ok(songs),
            } => {
                server.take_asked_songs(asked, songs);
                None
            }
            AsideNews::Log(Err(e)) | AsideNews::Songs { result: Err(e), .. } => Some(e),
        };
        let asked = if failed.is_some() {
            Vec::new()
        } else {
            server.next_songs()
        };
        server.news_running = !asked.is_empty();
        if let Some(e) = failed {
            return self.small_history_read_failed(e);
        }
        if asked.is_empty() {
            return Task::none();
        }
        let wanted = asked.clone();
        self.shell_task(
            move |shell| async move {
                (shell.history_songs(&wanted).await).map_err(|e| read_error(&e))
            },
            move |result| {
                let songs = AsideNews::Songs { asked, result };
                Message::HistoryLoader(HistoryLoaderMessage::Aside(songs))
            },
        )
    }

    /// Ask again for the songs on show that came off the disk: their stars,
    /// hearts and titles may have changed in another app.
    fn check_history_songs(&mut self) -> Option<Task<Message>> {
        if !self.history.songs_due || self.history.is_checking_songs() {
            return None;
        }
        self.app_service.as_ref()?;
        self.history.songs_due = false;
        let rows = self
            .history_page
            .common
            .slot_list
            .prefetch_indices(self.history.rows.len());
        let (check, ids) = self.history.songs_to_check(rows)?;
        debug!(" [HISTORY] Reading {} songs on show again", ids.len());
        let generation = self.history.generation.current();
        Some(
            self.shell_task(
                move |shell| async move {
                    (shell.history_songs(&ids).await).map_err(|e| read_error(&e))
                },
                move |result| {
                    Message::HistoryLoader(HistoryLoaderMessage::Checked {
                        generation,
                        check,
                        result,
                    })
                },
            ),
        )
    }

    /// What a server event means for the log. It names a play's song, album
    /// and artist together; a star or a rating names the song alone.
    pub(crate) fn history_hears(&mut self, change: &LibraryChange) {
        if change.is_wildcard {
            self.history.songs_changed(None);
            self.history.server_may_have_news();
        } else if !change.song_ids.is_empty() {
            self.history.songs_changed(Some(&change.song_ids));
            if !change.album_ids.is_empty() {
                self.history.server_may_have_news();
            }
        }
    }

    /// A read the view can do without failed: what is held stays, and the next
    /// one catches up.
    fn small_history_read_failed(&mut self, error: HistoryReadError) -> Task<Message> {
        match error {
            HistoryReadError::SessionEnded => self.handle_session_expired(),
            HistoryReadError::ServerTooOld => Task::none(),
            HistoryReadError::Other(e) => {
                warn!(" [HISTORY] Can't check for changes: {e}");
                Task::none()
            }
        }
    }

    /// Ask for the next songs the log names, or finish the load.
    pub(super) fn read_history_songs(&mut self, generation: u64) -> Task<Message> {
        let wanted = self.history.next_songs();
        if wanted.is_empty() {
            if std::mem::take(&mut self.history.news_running) {
                // Kept on disk when the view is left: the file is written
                // whole, megabytes of it, and a play comes every few minutes.
                return Task::none();
            }
            let loaded = self.history.load == HistoryLoad::Loading || self.history.filling;
            self.history.load = HistoryLoad::Ready;
            self.history.filling = false;
            self.history.listens.songs_read();
            let calendar = if loaded {
                self.recount_calendar()
            } else {
                Task::none()
            };
            return Task::batch([calendar, self.keep_history_task()]);
        }
        debug!(" [HISTORY] Asking for {} songs", wanted.len());
        let asked = wanted.clone();
        self.shell_task(
            move |shell| async move {
                (shell.history_songs(&wanted).await).map_err(|e| read_error(&e))
            },
            move |result| {
                Message::HistoryLoader(HistoryLoaderMessage::Songs {
                    generation,
                    asked,
                    result,
                })
            },
        )
    }

    /// What is held stays on screen: only an empty view says why.
    fn history_read_failed(&mut self, error: HistoryReadError) -> Task<Message> {
        if std::mem::take(&mut self.history.news_running) {
            return self.small_history_read_failed(error);
        }
        if self.history.is_listens() && self.history.known > 0 {
            return self.listens_songs_failed(error);
        }
        self.history.load = HistoryLoad::Failed;
        self.history.filling = false;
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
        // What came before the failure is worth keeping, and all there is to
        // count.
        Task::batch([self.recount_calendar(), self.keep_history_task()])
    }

    /// A load ended under the open calendar, whose days and counts were those
    /// of the plays there were at its opening.
    pub(super) fn recount_calendar(&mut self) -> Task<Message> {
        if !matches!(&self.open_menu, Some(OpenMenu::Days { view, .. }) if *view == View::History) {
            return Task::none();
        }
        let Some((first, last)) = self.history.days_to_pick() else {
            return Task::none();
        };
        self.handle_day_picker(DayPickerMessage::Grown { first, last })
    }

    /// Other views took the History's place: write what came since the load.
    pub(super) fn history_left_task(&mut self) -> Task<Message> {
        if self.history.load == HistoryLoad::Ready && !self.plays_wanted() {
            self.keep_history_task()
        } else {
            Task::none()
        }
    }

    /// Write what is held to disk, when it is more than the file has.
    pub(super) fn keep_history_task(&mut self) -> Task<Message> {
        // The file is the server's log.
        if self.history.is_listens() || !std::mem::take(&mut self.history.unsaved) {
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

    /// The row the open row menu hangs from.
    pub(crate) fn history_menu_row(&self) -> Option<usize> {
        match self.open_menu {
            Some(OpenMenu::Context {
                id:
                    ContextMenuId::LibraryRow {
                        view: View::History,
                        item_index,
                    },
                ..
            }) => Some(item_index),
            _ => None,
        }
    }

    /// The plays, their songs or how they are listed changed: work the rows out
    /// again, with the cursor and the ticks on the rows they were on.
    fn history_rows_changed(&mut self) -> Task<Message> {
        self.lay_history_out(Held::ByShift)
    }

    /// [`Self::history_rows_changed`] with a say in what stays in place. The
    /// plays ticked are ticked again whatever rows they are in now.
    pub(super) fn lay_history_out(&mut self, held: Held) -> Task<Message> {
        let menu_on = self.history_menu_row();
        let common = &mut self.history_page.common;
        let history = &mut self.history;
        let mut places = common.slot_list.places_on_record();
        places.extend(menu_on);
        let dragged = (self.cross_pane_drag.source == Some(DragSource::History))
            .then_some(self.cross_pane_drag.pressed_item)
            .flatten();
        places.extend(dragged);
        let first = common.slot_list.first_on_show();
        let held_row = match held {
            Held::ByShift => None,
            Held::First => first,
            Held::InSight => common.slot_list.cursor_on_show().or(first),
        };
        places.extend(held_row);
        // A run at the top opens downwards, from its newest play.
        let newest_of_run = held_row
            .filter(|row| Some(*row) == first)
            .and_then(|row| history.newest_of_run(row));
        let batch = common.activation_batch();
        let any_ticked = batch.is_some();
        // A heading among them is the one a drag has picked up.
        let (ticks, headings): (Vec<_>, Vec<_>) =
            (batch.into_iter().flatten()).partition(|row| history.takes_tick(*row));
        let ticked = (!ticks.is_empty()).then(|| history.plays_ticked(ticks.iter().copied()));
        let on_a_tick = (common.slot_list.selected_offset).filter(|row| ticks.contains(row));
        let total = history.rows.len();
        let menu_slot = menu_on.and_then(|row| {
            let slots = &common.slot_list;
            (0..slots.slot_count).find(|slot| slots.slot_to_item_index(*slot, total) == Some(row))
        });
        // Rows stand still under an open menu.
        let at_top =
            held == Held::ByShift && menu_slot.is_none() && common.slot_list.shows_item(0, total);
        let moved = history.rebuild_following(&common.search_query, places, ticked.as_deref());
        let last = history.rows.len().saturating_sub(1);
        let held_now = held_row.and_then(|row| {
            let now = newest_of_run.and_then(|play| history.row_with(&play));
            Some((row, now.or_else(|| history.place_now(&moved, row))?))
        });
        let cursor = |place: usize| {
            // At the top it stays there, and what is new shows.
            if place == 0 && held != Held::First {
                return 0;
            }
            (history.place_now(&moved, place))
                .or_else(|| held_now.map(|(_, now)| now))
                .unwrap_or_else(|| place.min(last))
        };
        common.slot_list.renumber_all(cursor, |place| {
            if any_ticked {
                moved.same.get(&place).copied()
            } else {
                // A click's marker, which goes with the cursor.
                Some(cursor(place))
            }
        });
        if let Some(ticked) = ticked {
            let selected = &mut common.slot_list.selected_indices;
            *selected = history.rows_ticked(&ticked);
            selected.extend(headings.iter().filter_map(|row| moved.same.get(row)));
            let opened = |row: &usize| !history.takes_tick(*row);
            if on_a_tick
                .and_then(|row| moved.same.get(&row))
                .is_some_and(opened)
            {
                // The cursor was on a closed run, whose line takes none now.
                self.history_page.untick_headings(history);
            }
        }
        let common = &mut self.history_page.common;
        if let Some((row, now)) = held_now {
            common.slot_list.hold_row(row, now);
        }
        if at_top {
            common.slot_list.show_first_again(history.rows.len());
        }
        // So do a drag and a row's menu, which name their row by number.
        if let Some(row) = dragged {
            let row = moved.same.get(&row).copied();
            self.cross_pane_drag.pressed_item = row;
            if let Some(drag) = &mut self.cross_pane_drag.active {
                drag.center_index = row;
            }
            if row.is_none() {
                self.cancel_cross_pane_drag();
            }
        }
        if let Some(row) = menu_on {
            match moved.same.get(&row) {
                Some(&now) => {
                    self.history_menu_goes_to(now);
                    self.keep_history_row_in_sight(row, now, menu_slot);
                }
                None => self.open_menu = None,
            }
        }
        self.history_covers()
    }

    /// The open row menu hangs from row `now` by this time.
    fn history_menu_goes_to(&mut self, now: usize) {
        if let Some(OpenMenu::Context {
            id: ContextMenuId::LibraryRow { item_index, .. },
            ..
        }) = &mut self.open_menu
        {
            *item_index = now;
        }
    }

    /// The row with the open menu, at `was` and in `slot` before, is at `now`:
    /// leave it where it stood. A menu is drawn by its row, so one that slid
    /// out at the bottom, which only a view at its very top lets rows do, would
    /// take the menu off the screen.
    fn keep_history_row_in_sight(&mut self, was: usize, now: usize, slot: Option<usize>) {
        let total = self.history.rows.len();
        let slots = &mut self.history_page.common.slot_list;
        if slots.list().is_some() {
            if slots.shows_item(was, total) {
                slots.hold_row(was, now);
            }
        } else if let Some(slot) = slot
            && !slots.shows_item(now, total)
        {
            slots.lead_with(now.saturating_sub(slot), slots.cursor(), total);
        }
    }

    /// Work the rows out again for a step of the user's own (a search, a fold,
    /// a jump). A row menu closes with it, as with a view switch.
    fn relist_history(&mut self) {
        self.let_go_of_history_rows();
        (self.history).rebuild(&self.history_page.common.search_query);
    }

    /// Close the open row menu and end a drag: each names its row by number, and
    /// other rows are about to come.
    fn let_go_of_history_rows(&mut self) {
        if self.history_menu_row().is_some() {
            self.open_menu = None;
        }
        if self.cross_pane_drag.source == Some(DragSource::History) {
            self.cancel_cross_pane_drag();
        }
    }

    /// Another search: its rows from the top, the cursor on the first hit and
    /// not on its day's heading, which Enter would fold.
    pub(super) fn history_search_changed(&mut self) -> Task<Message> {
        self.list_history_anew();
        self.history_covers()
    }

    fn list_history_anew(&mut self) {
        self.history.search_changed();
        self.relist_history();
        let common = &mut self.history_page.common;
        common.clear_selection_for_refresh();
        common.slot_list.start_over();
        let hit = self.history.first_hit();
        if let Some(hit) = hit {
            (common.slot_list).lead_with(0, hit, self.history.rows.len());
        }
        self.history.starts_from(hit);
    }

    /// Where the search field finds the view, before what is typed there takes
    /// the rows away.
    fn before_history_search(&self) -> BeforeSearch {
        let common = &self.history_page.common;
        let slots = &common.slot_list;
        let clicked = slots.selected_offset.is_some() && !slots.selected_offset_pinned;
        BeforeSearch {
            searched: !common.search_query.trim().is_empty(),
            moved_to: (self.history.id_at(slots.cursor()))
                .filter(|id| clicked || !self.history.is_first_hit(id)),
            place: self.history.place(slots),
        }
    }

    /// The search field has other words. Without any the view goes back to the
    /// play the cursor was moved to among the hits, or to where it stood before
    /// the search: far down the years the way back is a long one.
    fn history_searched(&mut self, was: BeforeSearch) -> Task<Message> {
        let clears = self.history_page.common.search_query.trim().is_empty();
        if !was.searched {
            *self.history.before_search() = Some(was.place);
        }
        self.list_history_anew();
        if !clears {
            return self.history_covers();
        }
        let place = self.history.before_search().take();
        self.history.starts_from(None);
        let common = &mut self.history_page.common;
        let moved_to =
            (was.moved_to.filter(|_| was.searched)).and_then(|play| self.history.row_now(&play));
        if let Some(row) = moved_to {
            common.handle_centre_offset(row, self.history.rows.len());
        } else if let Some(place) = place {
            self.history.stand_at(&place, &mut common.slot_list);
            // Under Show Plays that can be the play it started on, still.
            let hit = (self.history.first_hit()).filter(|hit| *hit == common.slot_list.cursor());
            self.history.starts_from(hit);
        }
        self.history_covers()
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
        (self.history_page.common.slot_list).hold_row(heading, heading);
        self.relist_history();
        let common = &mut self.history_page.common;
        common.clear_selection_for_refresh();
        common.slot_list.renumber_cursor(heading);
        self.history_covers()
    }

    /// Open the run at `row`, or close it: like [`Self::toggle_history_day`].
    fn toggle_history_run(&mut self, row: usize) -> Task<Message> {
        self.history.toggle_run(row);
        self.history_page.common.slot_list.hold_row(row, row);
        self.relist_history();
        let common = &mut self.history_page.common;
        common.clear_selection_for_refresh();
        common.slot_list.renumber_cursor(row);
        self.history_covers()
    }

    /// Take the choice between a row per play and one for an album's plays in
    /// a row, picked in the menu or read with the settings. The plays in sight
    /// stay there, and those ticked stay ticked.
    pub(crate) fn sync_history_runs(&mut self) -> Task<Message> {
        let show = self.history_page.column_visibility.runs;
        if std::mem::replace(&mut self.history.shows_runs, show) == show {
            return Task::none();
        }
        self.lay_history_out(Held::InSight)
    }

    /// Show Plays: the History view with the plays of one song alone, the
    /// newest first. A search made there before would hide some of them: one it
    /// was picked under comes back after it.
    pub(crate) fn show_plays_of(&mut self, of: PlaysOf) -> Task<Message> {
        let place = self.history.place(&self.history_page.common.slot_list);
        let query = std::mem::take(&mut self.history_page.common.search_query);
        if self.history.one_song().is_none() {
            let picked_here = self.current_view == View::History;
            self.history.before_one_song = picked_here.then_some(place);
            let searched = picked_here && !query.trim().is_empty();
            self.history.search_left = searched.then_some(query);
        }
        self.history.show_plays_of(Some(of));
        let covers =
            (self.settle_history_source()).unwrap_or_else(|| self.history_search_changed());
        // One never played is in no log: read for its cover and its words.
        self.history.news_due = true;
        if self.current_view == View::History {
            self.stats_return = None;
            // Asked for again, a view that stands over the panes would go.
            return Task::batch([self.exit_theater(), covers]);
        }
        Task::batch([covers, self.handle_switch_view(View::History)])
    }

    /// Everything again, with the cursor on the play it was moved to, in the
    /// middle of what was played around it. Without a move the view stands where
    /// Show Plays was picked: its plays begin with the newest, which can be a
    /// year away from there.
    pub(crate) fn show_all_plays(&mut self) -> Task<Message> {
        self.let_go_of_history_rows();
        let is_moved = self.before_history_search().moved_to.is_some();
        let place = (self.history.before_one_song.take()).filter(|_| !is_moved);
        let common = &mut self.history_page.common;
        let on = common.slot_list.cursor();
        if let Some(query) = self.history.search_left.take() {
            common.search_query = query;
        }
        self.history.show_plays_of(None);
        // Back to ListenBrainz's plays, where those were on show.
        if let Some(back) = self.settle_history_source() {
            self.history.starts_from(None);
            return back;
        }
        self.history.starts_from(None);
        let common = &mut self.history_page.common;
        let moved = (self.history).rebuild_following(&common.search_query, [on], None);
        let row = (self.history.place_now(&moved, on))
            .or_else(|| self.history.first_hit())
            .unwrap_or(0);
        common.clear_selection_for_refresh();
        if !place.is_some_and(|place| self.history.stand_at(&place, &mut common.slot_list)) {
            common.handle_centre_offset(row, self.history.rows.len());
        }
        self.history_covers()
    }

    /// The covers new rows need: the thumbnails, and the full-size one of the row
    /// at the cursor. A list asks for its thumbnails itself once its rows are
    /// laid out (`ListTarget::on_show`).
    pub(super) fn history_covers(&mut self) -> Task<Message> {
        if !self.view_on_screen(View::History) {
            return Task::none();
        }
        if self.settings.library_lists.has(LibraryList::History) {
            return (self.center_large_artwork_load_task(View::History)).unwrap_or_else(Task::none);
        }
        self.prefetch_view_artwork(View::History)
    }

    /// The thumbnails of the plays on show and around them.
    pub(crate) fn prefetch_history_covers(&mut self) -> Task<Message> {
        self.history.songs_due = true;
        let Some(shell) = &self.app_service else {
            return Task::none();
        };
        let mode = self.settings.track_artwork;
        let rows = self
            .history_page
            .common
            .slot_list
            .prefetch_indices(self.history.rows.len());
        let songs = rows.filter_map(|row| self.history.cover_song_at(row));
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
            self.relist_history();
        }
        if self.history.open_run_of(song_id) {
            self.relist_history();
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
    pub(super) fn jump_to_history_day(&mut self, day: Day) -> Task<Message> {
        if self.history.unfold(day) {
            self.relist_history();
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
            return Task::batch([self.handle_list_menu(pick), self.history_covers()]);
        }
        match msg {
            HistoryMessage::DayPicker(message) => return self.handle_day_picker(message),
            HistoryMessage::CountMonth(month) => {
                // Counted now they would be too low; `recount_calendar` asks
                // again. ListenBrainz's months come from ListenBrainz.
                if self.history.filling && !self.history.is_listens() {
                    return Task::none();
                }
                if self.asks_for_listens_of(month) {
                    return self.count_listens_of(month);
                }
                let plays = Some(self.history.month_plays(month));
                return self.handle_day_picker(DayPickerMessage::Counted(month, plays));
            }
            HistoryMessage::JumpToDay(day) => {
                return (self.jump_to_listens_of(day))
                    .unwrap_or_else(|| self.jump_to_history_day(day));
            }
            HistoryMessage::PickSource(source) => return self.pick_history_source(source),
            HistoryMessage::ShowAllPlays => return self.show_all_plays(),
            _ => {}
        }
        let msg = match msg {
            // Closed since the press: its play is gone.
            HistoryMessage::MenuPick(entry) => match self.history_menu_row() {
                Some(row) => HistoryMessage::ContextMenuAction(row, entry),
                None => return Task::none(),
            },
            msg => msg,
        };
        let searches = matches!(
            &msg,
            HistoryMessage::SlotList(SlotListPageMessage::SearchQueryChanged(_))
        );
        let was = searches.then(|| self.before_history_search());
        match self.history_page.update(msg, &self.history) {
            HistoryAction::Common(CommonViewAction::SearchChanged) => {
                was.map_or_else(Task::none, |was| self.history_searched(was))
            }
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
                let queued = songs_in(&payload);
                let play = self.play_selection_task(View::History, payload, force);
                self.reading_marks(queued, play)
            }
            HistoryAction::PlayRun(row, force) => self.play_history_run(row, force),
            HistoryAction::ToggleRun(row) => self.toggle_history_run(row),
            HistoryAction::ToggleDay(day) => self.toggle_history_day(day),
            HistoryAction::FilesGone(gone) => {
                self.toast_warn(gone);
                Task::none()
            }
            HistoryAction::CopyText(text) => {
                self.toast_info("Copied to clipboard");
                iced::clipboard::write(text).map(|_| Message::NoOp)
            }
            HistoryAction::Row(action) => {
                let queued = songs_queued_by(&action);
                let run = self.handle_row_action(action);
                self.reading_marks(queued, run)
            }
            HistoryAction::AddWithout(payload, lacked) => {
                let queued = songs_in(&payload);
                let items = RowItems::batch(payload).without(lacked);
                let add = self.add_or_insert_to_queue_task(items);
                self.reading_marks(queued, add)
            }
            HistoryAction::ToggleStar(id, star) => {
                self.toggle_star_with_revert_task(id, ItemKind::Song, star)
            }
            HistoryAction::SetRating(id, rating) => {
                let current = (self.history.songs.get(&id)).and_then(|song| song.song.rating);
                self.set_item_rating_task(id, ItemKind::Song, rating, current.unwrap_or(0))
            }
            HistoryAction::CursorMoved(cover) => {
                let large = cover.map(|key| {
                    let cover = crate::state::PanelArt::Album(key);
                    self.panel_art_step(Some(View::History), cover)
                });
                let rows = self.prefetch_history_covers();
                Task::batch(large.into_iter().chain([rows]))
            }
            HistoryAction::RefreshArtwork(key) => {
                self.update(Message::Artwork(ArtworkMessage::RefreshAlbumArtwork(key)))
            }
            HistoryAction::ColumnVisibilityChanged(column, shown) => {
                let covers = self.sync_history_runs();
                Task::batch([covers, self.persist_column_visibility(column, shown)])
            }
            HistoryAction::None => Task::none(),
        }
    }

    /// Why the row at the cursor can't be loved or rated; `None` where the
    /// cursor is on no row.
    pub(super) fn history_unmarkable(&self) -> Option<String> {
        let total = self.history.rows.len();
        let row = self.history_page.common.get_center_item_index(total)?;
        let lacked = (self.history.words_at(row)).and_then(|_| self.history.files_gone([row]));
        Some(lacked.unwrap_or_else(|| "Pick a song first".to_owned()))
    }

    /// Enter on the play at `row`: the row alone, or the plays on show from it
    /// down, a song as often as it was played.
    fn play_history_row(&mut self, row: usize, force: bool) -> Task<Message> {
        let Some(song) = self.history.song_at(row) else {
            if let Some(lacked) = self.history.files_gone([row]) {
                self.toast_warn(lacked);
            }
            return Task::none();
        };
        if song.file_missing {
            if let Some(gone) = self.history.files_gone([row]) {
                self.toast_warn(gone);
            }
            return Task::none();
        }
        let items = RowItems::row(batch_item(&song.song), song.song.title.clone());
        let mut queued = vec![song.song.id.clone()];
        let play = self.activate_row_task(View::History, items, force, |app, with| {
            let most = match with {
                ReplaceWith::Single => 1,
                ReplaceWith::All => HISTORY_PLAY_CAP,
            };
            let songs = app.history.plays_from(row, most);
            queued = songs.iter().map(|song| song.id.clone()).collect();
            let shuffle = match with {
                ReplaceWith::Single => OneShotShuffle::None,
                ReplaceWith::All => app.activate_shuffle_directive(force, false),
            };
            app.queue_play_task(
                move |shell| async move { shell.play_songs(songs, 0, shuffle).await },
                || Message::Navigation(NavigationMessage::QueueAfterPlay),
                "Failed to play from the history".into(),
            )
        });
        self.reading_marks(queued, play)
    }

    /// Enter on the run at `row`: its plays from the first one on, a song as
    /// often as it was played.
    fn play_history_run(&mut self, row: usize, force: bool) -> Task<Message> {
        let songs = self.history.run_songs(row);
        if songs.is_empty() {
            if let Some(gone) = self.history.files_gone([row]) {
                self.toast_warn(gone);
            }
            return Task::none();
        }
        let queued = songs.iter().map(|song| song.id.clone()).collect();
        let items = RowItems::songs(songs.clone());
        let play = self.activate_row_task(View::History, items, force, move |app, _| {
            let shuffle = app.activate_shuffle_directive(force, false);
            app.queue_play_task(
                move |shell| async move { shell.play_songs(songs, 0, shuffle).await },
                || Message::Navigation(NavigationMessage::QueueAfterPlay),
                "Failed to play from the history".into(),
            )
        });
        self.reading_marks(queued, play)
    }
}
