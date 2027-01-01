//! The History view's other source, the user's ListenBrainz listens: which log
//! is on show, and the pages read as its rows run out.
//!
//! One read runs at a time, a `shell_task` that ends in
//! `HistoryLoaderMessage::Listens`. Nothing here sends ListenBrainz anything.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant},
};

use iced::Task;
use nokkvi_data::{
    backend::listens::{ListensRead, MonthCount, month_span},
    services::listenbrainz_history::ListensError,
    types::{
        day_picker::{DayPickerMessage, Month},
        history::{Day, DaySpan, HistorySource, day_of},
    },
};
use tracing::{debug, warn};

use crate::{
    Nokkvi, View,
    app_message::{ContextMenuId, HistoryLoaderMessage, HistoryReadError, Message, OpenMenu},
    state::{DragSource, HistoryLoad, ListensAim},
    update::history::Held,
    views::history::listens_trouble,
};

/// How long the calendar stands on a month before ListenBrainz is asked for
/// it: longer than between two clicks on an arrow, so that the months and the
/// years stepped through cost no request.
const MONTH_REST: Duration = Duration::from_millis(400);

impl Nokkvi {
    /// See which ListenBrainz token is set: asked as the view is entered or
    /// refreshed, and when a token or the settings changed. What another one
    /// read is dropped.
    pub(crate) fn read_listens_token(&mut self) -> Task<Message> {
        let Some(shell) = &self.app_service else {
            return Task::none();
        };
        let token = shell.listenbrainz_token().map(|token| {
            let mut hasher = DefaultHasher::new();
            token.hash(&mut hasher);
            hasher.finish()
        });
        self.take_listens_token(token)
    }

    pub(super) fn take_listens_token(&mut self, token: Option<u64>) -> Task<Message> {
        let was = std::mem::replace(&mut self.history.listens_token, token);
        if was.is_none() || was == token {
            return Task::none();
        }
        // Before the server's log is shown: where that has not been read, reading
        // it settles the source again, and ListenBrainz's comes straight back.
        let on_show = self.history.is_listens();
        self.history.forget_listens();
        if on_show {
            self.show_history_source(HistorySource::Server)
        } else {
            Task::none()
        }
    }

    /// The source picked in the columns menu.
    pub(super) fn pick_history_source(&mut self, source: HistorySource) -> Task<Message> {
        if self.settings.history_source != source {
            self.settings.history_source = source;
            self.shell_spawn("persist_history_source", move |shell| async move {
                shell.settings().set_history_source(source).await
            });
        }
        // Show Plays has the server's log on show whatever is picked: a pick of
        // the other one ends it.
        if source != self.history.source() {
            self.history.show_plays_of(None);
        }
        self.settle_history_source().unwrap_or_else(Task::none)
    }

    /// Show the log the user picked, or the server's while there is no token
    /// for ListenBrainz's and for Show Plays, which knows songs by the server's
    /// ids. `None` when it is on show.
    pub(super) fn settle_history_source(&mut self) -> Option<Task<Message>> {
        let source = match self.history.listens_token {
            Some(_) if self.history.one_song().is_none() && !self.stats_need_the_log() => {
                self.settings.history_source
            }
            _ => HistorySource::Server,
        };
        (source != self.history.source()).then(|| self.show_history_source(source))
    }

    /// Whether Stats waits for the server's log: it is read, and kept up to
    /// date, while it is the one on show. With the History beside it that has
    /// its way again once the log is there.
    fn stats_need_the_log(&self) -> bool {
        self.view_on_screen(View::Stats)
            && (!self.view_on_screen(View::History)
                || matches!(
                    self.history.server_load(),
                    HistoryLoad::Idle | HistoryLoad::Loading
                ))
    }

    fn show_history_source(&mut self, source: HistorySource) -> Task<Message> {
        debug!(" [HISTORY] Showing the plays from {source}");
        let keep = self.keep_history_task();
        if self.cross_pane_drag.source == Some(DragSource::History) {
            self.cancel_cross_pane_drag();
        }
        // An open calendar or row menu is the other log's; the columns menu, where
        // the pick was made, stays.
        if matches!(
            self.open_menu,
            Some(
                OpenMenu::Days { .. }
                    | OpenMenu::Context {
                        id: ContextMenuId::LibraryRow {
                            view: View::History,
                            ..
                        },
                        ..
                    }
            )
        ) {
            self.open_menu = None;
        }
        let row = self.history_row_in_sight();
        self.history.show_source(source, row);
        let mut rows = self.history_search_changed();
        if let Some(row) = self.history.row_left_on() {
            let total = self.history.rows.len();
            self.history_page.common.handle_centre_offset(row, total);
            rows = Task::batch([rows, self.history_covers()]);
        }
        let load = match self.history.load {
            HistoryLoad::Idle | HistoryLoad::Failed if self.plays_wanted() => {
                self.handle_load_history()
            }
            HistoryLoad::Idle | HistoryLoad::Failed | HistoryLoad::Loading => Task::none(),
            HistoryLoad::Ready | HistoryLoad::ServerTooOld => {
                self.history.news_due = true;
                Task::none()
            }
        };
        Task::batch([keep, rows, load])
    }

    /// The row to come back to: the cursor's, or the middle one on screen where
    /// a list was scrolled away from it.
    fn history_row_in_sight(&self) -> usize {
        let slots = &self.history_page.common.slot_list;
        let cursor = slots.cursor();
        match slots.list().map(|list| list.viewport().visible_items()) {
            Some(shown) if !shown.contains(&cursor) => shown.start + shown.len() / 2,
            _ => cursor,
        }
    }

    /// Read the newest listens: the first time, and at a Refresh, which stays
    /// where the reader is.
    pub(super) fn load_listens(&mut self) -> Task<Message> {
        if self.history.load == HistoryLoad::Loading {
            return Task::none();
        }
        let shown = self.history_day_shown();
        let history = &mut self.history;
        history.listens.matcher.forget_misses();
        history.listens.months.forget(None);
        let failed_jump = history.listens.try_again();
        if let Some(day) = failed_jump.filter(|_| !history.is_narrowed()) {
            return (self.jump_to_listens_of(day)).unwrap_or_else(|| self.jump_to_history_day(day));
        }
        // Far down the years the newest would take the place of all that was read,
        // and of the reader's: the day on show is read again.
        let shown = shown.or_else(|| day_of(history.plays.last()?.at));
        let aim = shown
            .filter(|_| !history.listens.holds_newest())
            .map_or(ListensAim::Newest, ListensAim::Again);
        history.start_load();
        self.read_listens(aim)
    }

    /// A look at what is new on top, once the view is entered.
    pub(super) fn check_new_listens(&mut self) -> Option<Task<Message>> {
        // The page the reader waits for goes first.
        if self.history.listens.reading.is_some() || self.listens_wanted().is_some() {
            return None;
        }
        self.history.news_due = false;
        // With the newest out of the list there is nothing to put new ones on.
        (self.history.listens.holds_newest()).then(|| self.read_listens(ListensAim::Newest))
    }

    /// Read on where the rows on show come near an end of those held. Not
    /// under a search, which would walk through the years for a few hits.
    pub(super) fn read_more_listens(&mut self) -> Option<Task<Message>> {
        let aim = self.listens_wanted()?;
        let history = &mut self.history;
        if history.listens.reading.is_some() {
            // A look at what is new, which can wait for the next turn.
            history.generation.bump();
            history.drop_check();
            history.news_due = true;
        }
        Some(self.read_listens(aim))
    }

    fn listens_wanted(&self) -> Option<ListensAim> {
        let history = &self.history;
        if !history.is_listens() || history.is_narrowed() || history.load != HistoryLoad::Ready {
            return None;
        }
        let rows = history.rows.len();
        let shown = (self.history_page.common.slot_list).prefetch_indices(rows);
        history.listens.wants(&shown, rows, Instant::now())
    }

    fn read_listens(&mut self, aim: ListensAim) -> Task<Message> {
        let history = &mut self.history;
        let Some(ask) = history.listens.ask(aim, &history.plays) else {
            return Task::none();
        };
        let generation = history.generation.current();
        // The server's songs, before anything was matched.
        let known = if history.plays.is_empty() {
            history.songs_to_match()
        } else {
            Vec::new()
        };
        let unmatched = if aim == ListensAim::Newest {
            history.unmatched()
        } else {
            Vec::new()
        };
        let matcher = self.listens_matcher();
        let read = self.shell_task(
            move |shell| async move { shell.read_listens(ask, matcher, known, unmatched).await },
            move |result| {
                Message::HistoryLoader(HistoryLoaderMessage::Listens {
                    generation,
                    aim,
                    result,
                })
            },
        );
        let (read, handle) = read.abortable();
        self.history.listens.reads(aim, handle);
        read
    }

    pub(super) fn listens_landed(&mut self, aim: ListensAim, read: ListensRead) -> Task<Message> {
        let ListensRead {
            page,
            songs,
            session_ended,
        } = read;
        debug!(" [HISTORY] {} listens read", page.plays.len());
        self.history.listens.stop_reading();
        let joined = self.history.take_listens(aim, page, songs);
        let mut tasks = vec![if joined {
            let held = match aim {
                ListensAim::Newer | ListensAim::Again(_) => Held::First,
                ListensAim::Newest | ListensAim::Day(_) | ListensAim::Older => Held::ByShift,
            };
            self.lay_history_out(held)
        } else {
            // Other rows, with nothing to stay on.
            self.history_search_changed()
        }];
        if let (false, ListensAim::Day(day) | ListensAim::Again(day)) = (joined, aim) {
            tasks.push(self.jump_to_history_day(day));
        }
        // Songs the matcher had at hand and the view has not.
        let generation = self.history.generation.current();
        tasks.push(self.read_history_songs(generation));
        if session_ended {
            tasks.push(self.handle_session_expired());
        }
        Task::batch(tasks)
    }

    /// What is held stays; only an empty view says why it is empty.
    pub(super) fn listens_failed(&mut self, aim: ListensAim, error: ListensError) -> Task<Message> {
        let says = listens_trouble(&error);
        warn!(" [HISTORY] Listens can't be read: {says}");
        let history = &mut self.history;
        let asked_for = aim != ListensAim::Newest || history.load == HistoryLoad::Loading;
        history.filling = false;
        if history.plays.is_empty() {
            history.listens.failed(aim, error, Instant::now());
            history.load = HistoryLoad::Failed;
            return Task::none();
        }
        history.load = HistoryLoad::Ready;
        if !asked_for {
            history.listens.stop_reading();
        } else if history.listens.failed(aim, error, Instant::now()) {
            self.toast_warn(says);
        }
        Task::none()
    }

    /// The library songs of the plays just read can't be read from the server:
    /// those with a row stay, and older ones are asked for after a while.
    pub(super) fn listens_songs_failed(&mut self, error: HistoryReadError) -> Task<Message> {
        let history = &mut self.history;
        history.load = HistoryLoad::Ready;
        history.filling = false;
        let is_news = history.listens.songs_failed(Instant::now());
        match error {
            HistoryReadError::SessionEnded => return self.handle_session_expired(),
            HistoryReadError::ServerTooOld => {
                warn!(" [HISTORY] The server has no songs for the listens");
            }
            HistoryReadError::Other(e) => {
                warn!(" [HISTORY] The listens' songs can't be read: {e}");
            }
        }
        if is_news {
            self.toast_warn("Couldn't update the history. Refresh to try again.");
        }
        self.recount_calendar()
    }

    /// Whether ListenBrainz has to count `month`: not where its listens are
    /// held, nor under a search, whose days are those it found something on.
    pub(super) fn asks_for_listens_of(&self, month: Month) -> bool {
        let history = &self.history;
        history.is_listens()
            && !history.is_narrowed()
            && month_span(month)
                .is_some_and(|(from, to)| !history.listens.has_all_of(from..to, &history.plays))
    }

    /// Have the calendar told of `month`: as counted before, once the count on
    /// its way is in, or by asking ListenBrainz.
    pub(super) fn count_listens_of(&mut self, month: Month) -> Task<Message> {
        let months = &self.history.listens.months;
        if let Some(plays) = months.get(month) {
            return self.handle_day_picker(DayPickerMessage::Counted(month, Some(plays)));
        }
        if months.is_on_its_way(month) {
            return Task::none();
        }
        self.rest_on_month(month)
    }

    /// Come back to `month` once the calendar has stood on it for a moment.
    fn rest_on_month(&self, month: Month) -> Task<Message> {
        self.shell_task(
            |_| tokio::time::sleep(MONTH_REST),
            move |()| Message::HistoryLoader(HistoryLoaderMessage::Rested(month)),
        )
    }

    /// Have `month` counted if the calendar is still on it, or go on to the one
    /// it is on by now.
    pub(super) fn count_rested_month(&mut self, month: Month) -> Task<Message> {
        if !self.calendar_waits_for(month) {
            return self.handle_day_picker(DayPickerMessage::Passed(month));
        }
        if !self.asks_for_listens_of(month) {
            let plays = Some(self.history.month_plays(month));
            return self.handle_day_picker(DayPickerMessage::Counted(month, plays));
        }
        let months = &mut self.history.listens.months;
        if months.is_on_its_way(month) {
            return Task::none();
        }
        if months.rests(month, Instant::now()) {
            // In short steps, to hear when the calendar goes on.
            return self.rest_on_month(month);
        }
        self.ask_for_month(month)
    }

    /// Whether the calendar is on `month` and has no count of it.
    fn calendar_waits_for(&self, month: Month) -> bool {
        matches!(
            &self.open_menu,
            Some(OpenMenu::Days { days, .. }) if days.picker.waits_for(month)
        )
    }

    /// Have ListenBrainz count `month`, or what is left of it, as far as one
    /// request goes.
    fn ask_for_month(&mut self, month: Month) -> Task<Message> {
        let so_far = self.history.listens.months.ask(month);
        debug!(" [HISTORY] Asking ListenBrainz for a month's listens");
        let token = self.history.listens_token;
        self.shell_task(
            move |shell| async move { shell.count_listens(month, so_far).await },
            move |result| {
                Message::HistoryLoader(HistoryLoaderMessage::Month {
                    token,
                    month,
                    result,
                })
            },
        )
    }

    /// Keep the count of `month`, and give it to the calendar that waits for it.
    /// One opened under a search has the days found, and asked for nothing. Where
    /// only a part of the month is counted the rest is asked for while the
    /// calendar is on it; else the month it is on by now goes first.
    pub(super) fn month_counted(
        &mut self,
        token: Option<u64>,
        month: Month,
        result: Result<MonthCount, ListensError>,
    ) -> Task<Message> {
        if token != self.history.listens_token {
            return Task::none();
        }
        let mut again = false;
        let months = self.history.listens_held().map(|held| &mut held.months);
        let count = match (result, months) {
            (Ok(count), Some(months)) => {
                months.take(month, count);
                Some(count)
            }
            (Err(e), Some(months)) => {
                let says = listens_trouble(&e);
                warn!(" [HISTORY] A month can't be counted: {says}");
                again = months.failed(month, &e, Instant::now());
                None
            }
            (_, None) => return Task::none(),
        };
        if !self.history.is_listens() || self.history.is_narrowed() {
            return Task::none();
        }
        if again {
            // The calendar goes on saying that it loads.
            return self.rest_on_month(month);
        }
        if count.is_some_and(|count| count.rest.is_some()) {
            return if self.calendar_waits_for(month) {
                self.ask_for_month(month)
            } else {
                self.handle_day_picker(DayPickerMessage::Passed(month))
            };
        }
        let plays = count.map(|count| count.plays);
        self.handle_day_picker(DayPickerMessage::Counted(month, plays))
    }

    /// Read the listens of `day` and those before it, unless they are held.
    pub(super) fn jump_to_listens_of(&mut self, day: Day) -> Option<Task<Message>> {
        let history = &mut self.history;
        if !history.is_listens() || history.is_narrowed() {
            return None;
        }
        let end = DaySpan::of(day)?.to;
        if history.listens.reaches(end) && history.row_of_day(day).is_some() {
            return None;
        }
        history.generation.bump();
        history.drop_check();
        // The rows stay until the others are here; the count says why.
        history.filling = true;
        Some(self.read_listens(ListensAim::Day(day)))
    }
}
