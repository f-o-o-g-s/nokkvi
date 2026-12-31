//! The Stats view's numbers, worked out off the UI thread, one run at a time,
//! and what its rows do.

use std::sync::Arc;

use iced::Task;
use nokkvi_data::{
    backend::{albums::AlbumUIViewData, artists::ArtistUIViewData, genres::GenreUIViewData},
    types::{
        ItemKind,
        day_picker::{DayPickerMessage, MonthPlays},
        history::{Day, HistorySong, day_of},
        history_rows::Whose,
        song::SongCover,
        stats::{Period, RECAP_PLAYS, Ranked, Stats, recap_year, work_out},
    },
    utils::noun::Noun,
};
use tracing::{debug, error, warn};

use super::{
    components::{
        ArtworkGate, RowItems, session_expired_message, song_cover_entry, song_cover_tasks,
    },
    hotkeys::{CenterItem, CenterItemInfo},
    list_target::{ListTarget, RowKeys},
};
use crate::{
    Nokkvi, View,
    app_message::{ContextMenuId, HotkeyMessage, Message, NavigationMessage, OpenMenu},
    state::{
        HistoryLoad, Mark, MarkPress, PanelArt, PendingExpand, PeriodPick, StatsReturn, StatsRow,
        StatsStamp, StatsState, StopKey, TOP_FIRST, Tile, TopTab,
    },
    views::{
        FoundArtist, HistoryMessage, PeriodBar, RecapMessage, RowAction, StatsAction, StatsMessage,
        StatsSizes, UnreadItem,
        row_menu::{MenuRow, PlaysOf, SongRow, row_action},
        span_menu,
    },
    widgets::{
        SlotListPageState,
        base_slot_list_layout::{ArtworkBleed, list_column_width},
        context_menu::LibraryContextEntry,
        list_layout::{ListItem, ListShape},
        list_view::list_metrics,
    },
};

/// Its rows as the shared list takes them (`list_target.rs`).
pub(crate) struct StatsTarget;

impl StatsTarget {
    fn sizes(app: &Nokkvi) -> StatsSizes {
        StatsSizes::of(&list_metrics(
            app.list_scale(),
            app.settings.list_row_height,
            app.settings.list_spacing,
        ))
    }

    /// How many tiles stand side by side: what the page's width changes about
    /// its rows' heights.
    fn tiles_in_a_row(app: &Nokkvi) -> usize {
        let data = app.build_stats_view_data(false, ArtworkBleed::NONE);
        Self::sizes(app).tiles_in_a_row(list_column_width(&data.layout()))
    }
}

impl ListTarget for StatsTarget {
    const VIEW: Option<View> = Some(View::Stats);

    fn common(app: &Nokkvi) -> Option<&SlotListPageState> {
        Some(&app.stats_page.common)
    }

    fn common_mut(app: &mut Nokkvi) -> Option<&mut SlotListPageState> {
        Some(&mut app.stats_page.common)
    }

    /// Always a list: slots of one height can't hold a chart.
    fn shape(app: &Nokkvi) -> Option<ListShape> {
        Some(ListShape {
            albums: false,
            metrics: list_metrics(
                app.list_scale(),
                app.settings.list_row_height,
                app.settings.list_spacing,
            ),
        })
    }

    fn revision(app: &Nokkvi) -> (u64, u64) {
        (app.stats.rows.revision(), 0)
    }

    fn look(app: &Nokkvi) -> u64 {
        let rounded = u64::from(crate::theme::is_rounded_mode());
        Self::tiles_in_a_row(app) as u64 * 2 + rounded
    }

    fn items(app: &Nokkvi) -> Vec<ListItem<'_>> {
        let sizes = Self::sizes(app);
        let in_a_row = Self::tiles_in_a_row(app);
        let tiles = sizes.tiles_height(app.stats.tiles().len(), in_a_row);
        (app.stats.rows.iter())
            .map(|row| ListItem {
                key: match row {
                    StatsRow::Top(_) | StatsRow::NewArtist(_) | StatsRow::Skipped(_) => {
                        let entry = app.stats.entry_of(*row);
                        let id = entry.map(|it| (it.kind, &it.ranked.id, &it.ranked.name));
                        RowKeys::key_of((std::mem::discriminant(row), id))
                    }
                    row => RowKeys::key_of(std::mem::discriminant(row)),
                },
                height: match row {
                    StatsRow::Period
                    | StatsRow::MostPlayed
                    | StatsRow::NewArtists
                    | StatsRow::MostSkipped => Some(sizes.period),
                    StatsRow::Tiles => Some(tiles),
                    StatsRow::Chart => Some(sizes.heading + sizes.chart + sizes.gap),
                    StatsRow::Hours => Some(sizes.heading + sizes.hours + sizes.gap),
                    StatsRow::Record if app.stats.record_has_numbers() => {
                        Some(sizes.heading + sizes.tiles_height(4, in_a_row))
                    }
                    StatsRow::Record => Some(sizes.heading + sizes.period),
                    StatsRow::Top(_)
                    | StatsRow::ShowMore
                    | StatsRow::NewArtist(_)
                    | StatsRow::Skipped(_)
                    | StatsRow::ClearRecord => None,
                }
                .map(|height| {
                    let note = app.stats.note_under(*row).map_or(0.0, |_| sizes.note());
                    sizes.whole(height) + note
                }),
                ..ListItem::default()
            })
            .collect()
    }

    /// The thumbnails of the entries on show and around them.
    fn on_show(app: &mut Nokkvi) -> Task<Message> {
        let Some(shell) = &app.app_service else {
            return Task::none();
        };
        let mode = app.settings.track_artwork;
        let rows = (app.stats_page.common.slot_list).prefetch_indices(app.stats.rows.len());
        let songs = rows.filter_map(|row| {
            let cover = app.stats.entry_at(row)?.ranked.cover_song.as_deref()?;
            app.stats.song(&app.history, cover).map(|song| &song.song)
        });
        let gate = ArtworkGate::new(&app.artwork);
        let (queued, tasks) = song_cover_tasks(songs, &gate, shell.albums().clone(), |song| {
            song_cover_entry(song, &song.updated_at, mode)
        });
        drop(gate);
        app.claim_minis(queued);
        Task::batch(tasks)
    }
}

/// An entry of Most Played as a row's menu takes it. The log knows an album or
/// an artist by no more than this.
enum Entity {
    Song(Arc<HistorySong>),
    Artist(Box<ArtistUIViewData>),
    Album(Box<AlbumUIViewData>),
    Genre(Box<GenreUIViewData>),
}

impl Entity {
    fn row(&self) -> MenuRow<'_> {
        match self {
            Self::Song(song) => MenuRow::Song(SongRow::Played(&song.song)),
            Self::Artist(artist) => MenuRow::Artist(artist),
            Self::Album(album) => MenuRow::Album {
                album,
                track_path: None,
            },
            Self::Genre(genre) => MenuRow::Genre(genre),
        }
    }

    /// The song's file is gone from the server.
    fn is_gone(&self) -> bool {
        matches!(self, Self::Song(song) if song.file_missing)
    }
}

impl UnreadItem {
    fn with(self, mark: Mark) -> CenterItemInfo {
        CenterItemInfo {
            id: self.id,
            name: self.name,
            artist: self.artist,
            artist_id: self.artist_id,
            starred: mark.starred,
            rating: mark.rating,
            kind: self.kind,
        }
    }
}

impl Nokkvi {
    pub(crate) fn handle_stats(&mut self, msg: StatsMessage) -> Task<Message> {
        if let Some(task) = crate::update::dispatch_view_chrome(self, &msg, View::Stats) {
            return task;
        }
        if let StatsMessage::List(pick) = msg {
            return self.handle_list_menu(pick);
        }
        let action = self.stats_page.update(msg, &mut self.stats);
        if !matches!(
            action,
            StatsAction::None | StatsAction::Refresh | StatsAction::CenterOnPlaying
        ) {
            // Somebody is at work in this period: no late news changes it.
            self.stats.opened = true;
        }
        match action {
            StatsAction::Refresh => {
                self.stats.failed = None;
                self.stats.record_asked = None;
                if self.stats.is_listens() {
                    self.refresh_listened(Day::today());
                    // A token may have changed too.
                    return self.read_listens_token();
                }
                // The page's log, which ListenBrainz's plays can have put aside.
                if let Some(server) = self.history.server_aside() {
                    server.load = HistoryLoad::Idle;
                }
                self.handle_load_history()
            }
            StatsAction::CenterOnPlaying => {
                Task::done(Message::Hotkey(HotkeyMessage::CenterOnPlaying))
            }
            StatsAction::PressPeriod(pick) => {
                self.put_stats_cursor(&StopKey::Period);
                self.press_period(pick, Day::today())
            }
            StatsAction::PressTile(tile) => {
                let on = self.stats_cursor_is_on(StatsRow::Tiles) && self.stats.tile == tile;
                self.stats.tile = tile;
                self.put_stats_cursor(&StopKey::Tiles);
                if on {
                    self.open_tile(tile)
                } else {
                    Task::none()
                }
            }
            StatsAction::PressBar(bar) => {
                let on = self.stats_cursor_is_on(StatsRow::Chart)
                    && self.stats.bar_picked() == Some(bar);
                self.stats.bar = Some(bar);
                self.stats.keys_in = None;
                self.put_stats_cursor(&StopKey::Chart);
                if on { self.open_bar() } else { Task::none() }
            }
            StatsAction::PressHour(hour) => {
                self.stats.hour = Some(hour);
                self.stats.keys_in = None;
                self.put_stats_cursor(&StopKey::Hours);
                Task::none()
            }
            StatsAction::YourYear => {
                self.open_menu = None;
                self.open_your_year()
            }
            StatsAction::OpenArtist(artist) => self.open_artist(artist),
            StatsAction::MarkRead(item, mark) => self.mark_read(item, mark),
            StatsAction::PickSource(source) => self.pick_history_source(source),
            StatsAction::DayPicker(message) => self.handle_day_picker(message),
            StatsAction::CountMonth(month) => {
                let days = (self.history.server_plays().iter()).filter_map(|play| day_of(play.at));
                let plays = MonthPlays::count(month, days);
                self.handle_day_picker(DayPickerMessage::Counted(month, Some(plays)))
            }
            // ListenBrainz counts for its own periods alone.
            StatsAction::ShowDays(..) if self.stats.is_listens() => Task::none(),
            StatsAction::ShowDays(from, to) => {
                self.stats.stepped = true;
                // Picked under the name, the ring stays on it.
                let on_name = self.stats.period_pick == Some(PeriodPick::Days);
                self.stats.show_period(Period::Days { from, to });
                if !on_name {
                    self.stats.period_pick = Some(PeriodPick::Earlier);
                    self.turn_from_a_dead_end(PeriodPick::Earlier, Day::today());
                }
                Task::none()
            }
            StatsAction::PickTab(tab) => {
                self.put_stats_cursor(&StopKey::MostPlayed);
                self.show_top_tab(tab);
                Task::none()
            }
            StatsAction::Activate(row) => self.activate_stats_row(row),
            StatsAction::Menu(row, entry) => self.run_stats_menu(row, entry),
            StatsAction::None => Task::none(),
        }
    }

    // ── The stops ───────────────────────────────────────────────────────────

    fn stats_row_at_cursor(&self) -> Option<StatsRow> {
        let row = (self.stats_page.common).get_center_item_index(self.stats.rows.len())?;
        self.stats.rows.get(row).copied()
    }

    fn stats_cursor_is_on(&self, row: StatsRow) -> bool {
        self.stats_row_at_cursor() == Some(row)
    }

    /// Put the cursor on `stop`, in sight.
    fn put_stats_cursor(&mut self, stop: &StopKey) {
        let Some(row) = self.stats.row_of(stop) else {
            return;
        };
        let common = &mut self.stats_page.common;
        if common.slot_list.cursor() != row {
            common.clear_selection_for_refresh();
            common.handle_set_offset(row, self.stats.rows.len());
        }
    }

    /// `change` the page and lay it out again, the cursor on the stop it was
    /// on: its row can have another number.
    pub(super) fn change_stats(&mut self, change: impl FnOnce(&mut StatsState)) {
        let cursor = self.stats_page.common.slot_list.cursor();
        let stop = self.stats.stop_at(cursor);
        let menu_on = self.stats_menu_row().map(|row| *row);
        let menu_on = menu_on.map(|row| self.stats.stop_at(row));
        change(&mut self.stats);
        self.stats.lay_out();
        // An open row menu names its row by number too.
        if let Some(stop) = menu_on {
            let now = stop.and_then(|stop| self.stats.row_still_of(&stop));
            match (now, self.stats_menu_row()) {
                (Some(now), Some(row)) => *row = now,
                (None, _) | (_, None) => self.open_menu = None,
            }
        }
        let Some(row) = stop.and_then(|stop| self.stats.row_of(&stop)) else {
            return;
        };
        if row != cursor {
            let common = &mut self.stats_page.common;
            common.clear_selection_for_refresh();
            common.slot_list.renumber_cursor(row);
        }
    }

    /// The number of the row an open row menu hangs from.
    fn stats_menu_row(&mut self) -> Option<&mut usize> {
        match &mut self.open_menu {
            Some(OpenMenu::Context {
                id:
                    ContextMenuId::LibraryRow {
                        view: View::Stats,
                        item_index,
                    },
                ..
            }) => Some(item_index),
            _ => None,
        }
    }

    /// Whether Left and Right go through what is inside the row at the cursor.
    pub(super) fn stats_stop_has_a_sideways(&self) -> bool {
        self.current_target_view() == Some(View::Stats)
            && self.keyboard_has_list()
            && matches!(
                self.stats_row_at_cursor(),
                Some(
                    StatsRow::Period
                        | StatsRow::Tiles
                        | StatsRow::Chart
                        | StatsRow::MostPlayed
                        | StatsRow::Hours
                )
            )
    }

    /// Left or Right inside the row at the cursor. At either end it stays.
    pub(super) fn step_in_stats_stop(&mut self, forward: bool) -> Task<Message> {
        self.stats.opened = true;
        match self.stats_row_at_cursor() {
            Some(StatsRow::Period) => {
                let today = Day::today();
                let picks = self.stats.period_picks(self.history.log_reach(), today);
                self.stats.period_pick = step(&picks, self.stats.period_picked(), forward);
            }
            Some(StatsRow::Tiles) => {
                let next = step(&self.stats.tiles(), Some(self.stats.tile), forward);
                self.stats.tile = next.unwrap_or_default();
            }
            Some(StatsRow::Chart) => {
                let bars = self.stats.stats().map_or(0, |stats| stats.bars.len());
                let bars: Vec<usize> = (0..bars).collect();
                self.stats.bar = step(&bars, self.stats.bar_picked(), forward);
                self.stats.keys_in = Some(StatsRow::Chart);
            }
            Some(StatsRow::MostPlayed) => {
                if let Some(tab) = step(self.stats.tabs(), Some(self.stats.tab), forward) {
                    self.show_top_tab(tab);
                }
            }
            Some(StatsRow::Hours) => {
                let hours: Vec<usize> = (0..7 * 24).collect();
                self.stats.hour = step(&hours, self.stats.hour_picked(), forward);
                self.stats.keys_in = Some(StatsRow::Hours);
            }
            Some(
                StatsRow::Top(_)
                | StatsRow::ShowMore
                | StatsRow::NewArtists
                | StatsRow::NewArtist(_)
                | StatsRow::Record
                | StatsRow::MostSkipped
                | StatsRow::Skipped(_)
                | StatsRow::ClearRecord,
            )
            | None => {}
        }
        Task::none()
    }

    fn show_top_tab(&mut self, tab: TopTab) {
        if self.stats.tab != tab {
            self.change_stats(|stats| {
                stats.tab = tab;
                stats.whole_list = false;
            });
        }
    }

    /// Go to the period a button of the bar stands for. The kind is what the
    /// page opens on from now on; a step back in time is not.
    pub(crate) fn press_period(&mut self, pick: PeriodPick, today: Day) -> Task<Message> {
        self.stats.period_pick = Some(pick);
        if pick == PeriodPick::Days {
            return self.open_days();
        }
        let reach = self.history.log_reach();
        if let PeriodPick::Kind(kind) = pick
            && self.settings.stats_period != kind
        {
            self.settings.stats_period = kind;
            self.shell_spawn("persist_stats_period", move |shell| async move {
                shell.settings().set_stats_period(kind).await
            });
        }
        if self.stats.is_listens() && pick != PeriodPick::YourYear {
            self.press_listened_period(pick, today);
            self.turn_from_a_dead_end(pick, today);
            return Task::none();
        }
        let period = match pick {
            PeriodPick::Kind(kind) => Some(Period::opening(
                kind,
                today,
                reach.map(|(_, newest)| newest),
            )),
            PeriodPick::Earlier => (self.stats.period).earlier(reach.map_or(today, |it| it.0)),
            PeriodPick::Later => self.stats.period.later(today),
            PeriodPick::Days => None,
            PeriodPick::YourYear => return self.open_your_year(),
        };
        let Some(period) = period else {
            return Task::none();
        };
        self.stats.stepped = matches!(pick, PeriodPick::Earlier | PeriodPick::Later);
        if period != self.stats.period {
            self.stats.show_period(period);
        }
        self.turn_from_a_dead_end(pick, today);
        Task::none()
    }

    /// An arrow that led to the last period there is has no more to do: the
    /// next Enter is for the way back.
    fn turn_from_a_dead_end(&mut self, pick: PeriodPick, today: Day) {
        let picks = self.stats.period_picks(self.history.log_reach(), today);
        if !picks.contains(&pick) {
            let other = match pick {
                PeriodPick::Earlier => Some(PeriodPick::Later),
                PeriodPick::Later => Some(PeriodPick::Earlier),
                PeriodPick::Kind(_) | PeriodPick::Days | PeriodPick::YourYear => None,
            };
            self.stats.period_pick = other.filter(|other| picks.contains(other));
        }
    }

    /// The calendar under the period's name, by a click on it or by Enter.
    fn open_days(&mut self) -> Task<Message> {
        let Some(days) = self.stats_days() else {
            return Task::none();
        };
        self.handle_set_open_menu(Some(OpenMenu::Days {
            view: View::Stats,
            // Under its own trigger, wherever that is.
            trigger_bounds: iced::Rectangle::default(),
            days: Box::new(span_menu(days, self.stats_span())),
        }))
    }

    fn open_your_year(&self) -> Task<Message> {
        (self.stats.your_year()).map_or_else(Task::none, |year| {
            Task::done(Message::Recap(RecapMessage::Open(year)))
        })
    }

    // ── What the rows open ──────────────────────────────────────────────────

    fn activate_stats_row(&mut self, row: usize) -> Task<Message> {
        match self.stats.rows.get(row).copied() {
            Some(StatsRow::Period) => (self.stats.period_picked())
                .map_or_else(Task::none, |pick| self.press_period(pick, Day::today())),
            Some(StatsRow::Tiles) => self.open_tile(self.stats.tile),
            Some(StatsRow::Chart) => self.open_bar(),
            Some(StatsRow::Top(_) | StatsRow::NewArtist(_) | StatsRow::Skipped(_)) => {
                self.open_entry(row)
            }
            Some(StatsRow::ShowMore) => {
                self.change_stats(|stats| stats.whole_list = !stats.whole_list);
                // Unfolded, on the first of those that came; folded, on the
                // same button, which is up there now.
                let rows = &self.stats.rows;
                let to = (rows.iter())
                    .position(|row| *row == StatsRow::Top(TOP_FIRST))
                    .or_else(|| rows.iter().position(|row| *row == StatsRow::ShowMore));
                if let Some(to) = to {
                    let total = rows.len();
                    let common = &mut self.stats_page.common;
                    common.clear_selection_for_refresh();
                    common.handle_set_offset(to, total);
                }
                Task::none()
            }
            Some(StatsRow::ClearRecord) => {
                self.text_input_dialog.open_clear_play_record_confirmation();
                Task::none()
            }
            Some(
                StatsRow::MostPlayed
                | StatsRow::Hours
                | StatsRow::NewArtists
                | StatsRow::Record
                | StatsRow::MostSkipped,
            )
            | None => Task::none(),
        }
    }

    fn open_tile(&mut self, tile: Tile) -> Task<Message> {
        let tab = match tile {
            Tile::Plays => {
                let days = (self.stats.stats()).and_then(|stats| stats.days.last());
                let newest = days.map(|(day, _)| *day);
                return newest.map_or_else(Task::none, |day| self.open_history_at(day));
            }
            Tile::BusiestDay => {
                let busiest = self.stats.stats().and_then(|stats| stats.totals.busiest);
                return busiest.map_or_else(Task::none, |(day, _)| self.open_history_at(day));
            }
            Tile::Songs => TopTab::Songs,
            Tile::Artists => TopTab::Artists,
            Tile::Albums => TopTab::Albums,
            Tile::NewArtists => {
                self.put_stats_cursor(&StopKey::NewArtists);
                return Task::none();
            }
            Tile::Hours | Tile::DaysInARow => return Task::none(),
        };
        self.show_top_tab(tab);
        self.put_stats_cursor(&StopKey::MostPlayed);
        Task::none()
    }

    /// The history at the picked bar's last day with plays.
    fn open_bar(&mut self) -> Task<Message> {
        let bar = (self.stats.bar_picked())
            .and_then(|bar| self.stats.stats()?.bars.get(bar))
            .map(|bar| (bar.from, bar.to));
        let day = bar.and_then(|(from, to)| self.stats.newest_day(from, to));
        day.map_or_else(Task::none, |day| self.open_history_at(day))
    }

    /// Remember the way back from `opened`, which the next view switch goes to.
    fn leave_stats_for(&mut self, opened: View, row: usize) {
        let stop = self.stats.stop_at(row);
        self.stats.leaving = stop.map(|stop| StatsReturn { opened, stop });
    }

    fn open_history_at(&mut self, day: Day) -> Task<Message> {
        // The whole history: a search or one song's plays could lack the day.
        let common = &mut self.history_page.common;
        let narrowed = !std::mem::take(&mut common.search_query).is_empty()
            || self.history.one_song().is_some();
        let covers = if narrowed {
            self.history.show_plays_of(None);
            self.history_search_changed()
        } else {
            Task::none()
        };
        self.leave_stats_for(View::History, self.stats_page.common.slot_list.cursor());
        let switch = self.handle_switch_view(View::History);
        // Heard once the log the History shows is on show again.
        let jump = Task::done(Message::History(HistoryMessage::JumpToDay(day)));
        Task::batch([covers, switch, jump])
    }

    /// A song's plays in the History; an artist, an album or a genre in the
    /// view of its kind.
    fn open_entry(&mut self, row: usize) -> Task<Message> {
        let Some((kind, entry)) =
            (self.stats.entry_at(row)).map(|entry| (entry.kind, entry.ranked.clone()))
        else {
            return Task::none();
        };
        let Some(id) = entry.id else {
            self.toast_info(format!("\"{}\" isn't in your library", entry.name));
            return Task::none();
        };
        let view = match kind {
            TopTab::Songs => {
                self.leave_stats_for(View::History, row);
                return self.show_plays_of(PlaysOf::song(id, entry.name));
            }
            TopTab::Artists => return self.look_for_artist(id, entry.name, row),
            TopTab::Albums => View::Albums,
            TopTab::Genres => View::Genres,
        };
        let for_browsing_pane = self.jump_lands_in_browsing_pane(view);
        if !for_browsing_pane {
            self.leave_stats_for(view, row);
        }
        let expand = if view == View::Genres {
            PendingExpand::Genre {
                genre_name: entry.name,
                for_browsing_pane,
            }
        } else {
            PendingExpand::Album {
                album_id: id,
                for_browsing_pane,
            }
        };
        Task::done(Message::Navigation(NavigationMessage::Expand(expand)))
    }

    /// Open the artist of `row`. The Artists view lists those with albums of
    /// their own unless the user wants them all, so one who isn't loaded there
    /// is asked about first.
    fn look_for_artist(&mut self, id: String, name: String, row: usize) -> Task<Message> {
        let is_listed = !self.settings.show_album_artists_only
            || self.library.artists.iter().any(|artist| artist.id == id);
        let Some(stop) = self.stats.stop_at(row) else {
            return Task::none();
        };
        let mut found = FoundArtist {
            id,
            name,
            stop,
            is_listed,
        };
        if is_listed {
            return self.open_artist(found);
        }
        let asked = found.id.clone();
        self.shell_task(
            move |shell| async move { shell.artist_has_albums(&asked).await },
            move |answer| {
                found.is_listed = answer.unwrap_or_else(|e| {
                    warn!(" [STATS] Can't look the artist up: {e:#}");
                    true
                });
                Message::Stats(StatsMessage::OpenArtist(found))
            },
        )
    }

    /// The artist in the Artists view, or their plays where it doesn't have
    /// them.
    fn open_artist(&mut self, artist: FoundArtist) -> Task<Message> {
        // Gone elsewhere while the server was asked.
        if self.current_view != View::Stats {
            return Task::none();
        }
        let FoundArtist {
            id,
            name,
            stop,
            is_listed,
        } = artist;
        let row = self.stats.row_of(&stop).unwrap_or_default();
        if !is_listed {
            self.leave_stats_for(View::History, row);
            return self.show_plays_of(PlaysOf {
                whose: Whose::Artist(id),
                title: name,
            });
        }
        let for_browsing_pane = self.jump_lands_in_browsing_pane(View::Artists);
        if !for_browsing_pane {
            self.leave_stats_for(View::Artists, row);
        }
        Task::done(Message::Navigation(NavigationMessage::Expand(
            PendingExpand::Artist {
                artist_id: id,
                for_browsing_pane,
            },
        )))
    }

    /// Escape in a view that Stats opened: Stats as it was, the ring where the
    /// view was opened from.
    pub(super) fn go_back_to_stats(&mut self) -> Task<Message> {
        let Some(back) = self.stats_return.take() else {
            return Task::none();
        };
        let all = if self.history.one_song().is_some() {
            self.show_all_plays()
        } else {
            Task::none()
        };
        let switch = self.handle_switch_view(View::Stats);
        self.put_stats_cursor(&back.stop);
        Task::batch([all, switch])
    }

    // ── Loves and ratings ───────────────────────────────────────────────────

    /// The entry the ring is on. The log knows an artist and an album by id
    /// alone: whether they are loved another list may know, or the server does.
    pub(super) fn stats_center_item(&self) -> Option<CenterItem> {
        let row = (self.stats_page.common).get_center_item_index(self.stats.rows.len())?;
        let entry = self.stats.entry_at(row)?;
        let named = || Some(CenterItem::Named(entry.ranked.name.clone()));
        let marked = match self.stats_entity(entry.kind, entry.ranked) {
            Some(Entity::Song(song)) => {
                let song = &song.song;
                return Some(CenterItem::Rateable(CenterItemInfo {
                    id: song.id.clone(),
                    name: song.title.clone(),
                    artist: song.artist.clone(),
                    artist_id: song.artist_id.clone(),
                    starred: song.starred,
                    rating: song.rating.unwrap_or(0),
                    kind: ItemKind::Song,
                }));
            }
            Some(Entity::Artist(artist)) => UnreadItem {
                kind: ItemKind::Artist,
                id: artist.id,
                name: artist.name,
                artist: String::new(),
                artist_id: None,
            },
            Some(Entity::Album(album)) => UnreadItem {
                kind: ItemKind::Album,
                id: album.id,
                name: album.name,
                artist: album.artist,
                artist_id: Some(album.artist_id).filter(|id| !id.is_empty()),
            },
            Some(Entity::Genre(_)) | None => return named(),
        };
        Some(match self.mark_of(&marked) {
            Some(mark) => CenterItem::Rateable(marked.with(mark)),
            None => CenterItem::Unread(marked),
        })
    }

    /// Whether `item` is loved and how it is rated, as far as it is known here.
    fn mark_of(&self, item: &UnreadItem) -> Option<Mark> {
        let id = &item.id;
        let loaded = match item.kind {
            ItemKind::Artist => (self.library.artists.iter())
                .find(|artist| artist.id == *id)
                .map(|artist| (artist.is_starred, artist.rating)),
            ItemKind::Album => (self.library.albums.iter())
                .find(|album| album.id == *id)
                .map(|album| (album.is_starred, album.rating)),
            ItemKind::Song | ItemKind::Playlist => None,
        };
        let loaded = loaded.map(|(starred, rating)| Mark {
            starred,
            rating: rating.unwrap_or(0),
        });
        loaded.or_else(|| self.stats.marks.get(item.kind, id))
    }

    /// Ask the server whether `item` is loved and how it is rated, then do what
    /// `press` says. What is pressed meanwhile waits for the same answer.
    pub(super) fn ask_for_mark(&mut self, item: UnreadItem, press: MarkPress) -> Task<Message> {
        if !self.stats.marks.waits(item.kind, &item.id, press) {
            return Task::none();
        }
        let (kind, id) = (item.kind, item.id.clone());
        self.shell_task(
            move |shell| async move {
                let (starred, rating) = if kind == ItemKind::Artist {
                    let artist = shell.artists_api().await?.load_artist(&id).await?;
                    (artist.is_starred(), artist.rating)
                } else {
                    let album = shell.albums_api().await?.load_album(&id).await?;
                    (album.is_starred(), album.rating)
                };
                anyhow::Ok(Mark {
                    starred,
                    rating: rating.unwrap_or(0),
                })
            },
            move |answer| {
                let mark = match answer {
                    Ok(mark) => Some(mark),
                    Err(e) => {
                        if let Some(expired) = session_expired_message(&e) {
                            return expired;
                        }
                        warn!(" [STATS] Can't read a love and a rating: {e:#}");
                        None
                    }
                };
                Message::Stats(StatsMessage::MarkRead(item, mark))
            },
        )
    }

    /// The server's answer: what was pressed until now is one change.
    fn mark_read(&mut self, item: UnreadItem, mark: Option<Mark>) -> Task<Message> {
        let presses = (self.stats.marks).answered(item.kind, &item.id, mark);
        let Some(was) = mark else {
            self.toast_error(format!("Couldn't read \"{}\" from the server", item.name));
            return Task::none();
        };
        let now = presses.iter().copied().fold(was, Mark::after);
        let loved = (now.starred != was.starred).then(|| {
            let info = item.clone().with(was);
            self.toggle_star_of(info)
        });
        let rates = |press: &MarkPress| matches!(press, MarkPress::Rate { .. });
        let rated = (presses.iter().any(rates)).then(|| self.rate_item(item.with(was), now.rating));
        Task::batch(loved.into_iter().chain(rated))
    }

    /// Why the row at the cursor can't be loved or rated.
    pub(super) fn stats_unmarkable(&self) -> String {
        let row = (self.stats_page.common).get_center_item_index(self.stats.rows.len());
        match row.and_then(|row| self.stats.entry_at(row)) {
            None => "Pick a song, an artist or an album first".to_owned(),
            Some(entry) if entry.kind == TopTab::Genres => {
                "Genres can't be loved or rated".to_owned()
            }
            Some(entry) if entry.ranked.id.is_none() => {
                format!("\"{}\" isn't in your library", entry.ranked.name)
            }
            Some(entry) => format!("Can't find \"{}\" on the server", entry.ranked.name),
        }
    }

    // ── The menus ───────────────────────────────────────────────────────────

    fn stats_entity(&self, kind: TopTab, entry: &Ranked) -> Option<Entity> {
        let id = entry.id.clone()?;
        let name = entry.name.clone();
        Some(match kind {
            TopTab::Songs => Entity::Song(Arc::clone(self.stats.song(&self.history, &id)?)),
            TopTab::Artists => Entity::Artist(Box::new(ArtistUIViewData {
                id,
                name,
                ..ArtistUIViewData::default()
            })),
            TopTab::Albums => {
                let song = (entry.cover_song.as_deref())
                    .and_then(|song| self.stats.song(&self.history, song))
                    // Its artist is the album's own only where the names agree.
                    .filter(|song| song.song.artist == entry.by);
                let artist_id = song.and_then(|song| song.song.artist_id.clone());
                Entity::Album(Box::new(AlbumUIViewData {
                    id,
                    name,
                    artist: entry.by.clone(),
                    artist_id: artist_id.unwrap_or_default(),
                    ..AlbumUIViewData::default()
                }))
            }
            TopTab::Genres => Entity::Genre(Box::new(GenreUIViewData {
                id,
                name,
                ..GenreUIViewData::default()
            })),
        })
    }

    /// An entry's menu, or the heading's over all the entries that show.
    fn run_stats_menu(&mut self, row: usize, entry: LibraryContextEntry) -> Task<Message> {
        let entries = match (self.stats.entry_at(row), self.stats.rows.get(row)) {
            (Some(entry), _) => vec![entry],
            (None, Some(heading)) => self.stats.entries_under(*heading),
            (None, None) => Vec::new(),
        };
        let entities: Vec<Entity> = (entries.iter())
            .filter_map(|entry| self.stats_entity(entry.kind, entry.ranked))
            .collect();
        let lacked = entries.len() - entities.len();
        let Some(first) = entities.first() else {
            // Most often a skipped song that is still being looked up.
            let lost = match &entries[..] {
                [] => return Task::none(),
                [entry] => format!("Can't find \"{}\" on the server", entry.ranked.name),
                _ => "None of these are in your library".to_owned(),
            };
            self.toast_warn(lost);
            return Task::none();
        };
        let there: Vec<_> = (entities.iter())
            .filter(|entity| !entity.is_gone())
            .map(Entity::row)
            .collect();
        if there.is_empty() && entry.takes_selection() {
            let gone = match &entities[..] {
                [Entity::Song(song)] => {
                    format!(
                        "The file of \"{}\" is gone from the server",
                        song.song.title
                    )
                }
                songs => format!(
                    "The files of these {} are gone from the server",
                    Noun::SONG.count(songs.len())
                ),
            };
            self.toast_warn(gone);
            return Task::none();
        }
        let Some(action) = row_action(entry, first.row(), &there) else {
            return Task::none();
        };
        // The one entry that goes to another view.
        if matches!(action, RowAction::ShowPlays(_)) {
            self.leave_stats_for(View::History, row);
        }
        match action {
            RowAction::AddToQueue(payload) => {
                self.add_or_insert_to_queue_task(RowItems::batch(payload).without(lacked))
            }
            action => {
                if lacked > 0 {
                    let are = if lacked == 1 { "isn't" } else { "aren't" };
                    self.toast_info(format!("{lacked} of these {are} in your library"));
                }
                self.handle_row_action(action)
            }
        }
    }

    // ── The numbers ─────────────────────────────────────────────────────────

    /// After every message while the page is drawn: the period it opens on,
    /// its numbers, and the cover pane for the row at the cursor.
    pub(super) fn settle_stats(&mut self, today: Day) -> Option<Task<Message>> {
        self.settle_stats_source(today);
        let run = if self.stats.is_listens() {
            self.settle_listened(today)
        } else {
            self.settle_logged(today)
        };
        let record = self.settle_stats_record(today);
        self.settle_your_year(today);
        let cover = self.settle_stats_panel(today);
        let due: Vec<_> = [run, record, cover].into_iter().flatten().collect();
        (!due.is_empty()).then(|| Task::batch(due))
    }

    /// The part of it that is the server log's.
    fn settle_logged(&mut self, today: Day) -> Option<Task<Message>> {
        if let Some((_, newest)) = self.history.log_reach()
            && !self.stats.opened
        {
            let kind = self.settings.stats_period;
            let period = Period::opening(kind, today, Some(newest));
            if !self.stats.stepped && period != self.stats.period {
                self.stats.show_period(period);
            }
            // The log at hand can be the kept one, or from before the last
            // plays: what the first read brings has a say too.
            self.stats.opened = !self.history.server_reads();
        }
        let run = self.work_stats_out(today);
        // The songs that are missing now couldn't be read.
        if self.stats.waits_for_songs && self.stats.run.is_none() && !self.history.server_fills() {
            self.change_stats(|stats| stats.waits_for_songs = false);
        }
        run
    }

    /// The page has left the screen: the next time it opens on the period that
    /// holds that day, unless the user went to another one.
    pub(super) fn stats_off_screen(&mut self) {
        self.stats.opened = false;
        self.stats.pointed = None;
        self.stats.hour_pointed = None;
        // The rest of a play heard meanwhile is in it the next time.
        self.stats.record_asked = None;
        self.stats.marks.forget();
    }

    /// Read the play record for the period on show, and again whenever a play or
    /// a sitting was written to it; what came in goes on the page.
    fn settle_stats_record(&mut self, today: Day) -> Option<Task<Message>> {
        if self.stats.record_is_news() {
            self.change_stats(|_| {});
        }
        self.app_service.as_ref()?;
        self.stats.shown.as_ref()?;
        let stamp = StatsStamp {
            period: self.stats.period,
            log_revision: self.history.log_revision(),
            today,
        };
        if self.stats.record_asked == Some((stamp, self.play_recorder.written())) {
            return None;
        }
        let read = self.read_play_record(stamp.period);
        // Counted after it: the read writes down what plays now, and that is no
        // news to it.
        self.stats.record_asked = Some((stamp, self.play_recorder.written()));
        Some(read)
    }

    /// Which year's recap the page offers, and whether its period bar has room
    /// for the button.
    fn settle_your_year(&mut self, today: Day) {
        let newest = self.stats.newest_your_year(today);
        let wanted = (newest, self.history.log_revision());
        if self.stats.your_year.is_none_or(|(held, _)| held != wanted) {
            let plays = self.history.server_plays();
            // The log of a first year begins in it.
            let year = recap_year(plays, newest).or_else(|| recap_year(plays, today.year));
            self.stats.your_year = Some((wanted, year));
        }
        // A whole year of ListenBrainz's has its recap from there.
        if self.stats.is_listens()
            && let (Period::Year(year), false) = (self.stats.period, self.stats.is_running(today))
            && (self.stats.stats()).is_some_and(|stats| stats.totals.plays >= RECAP_PLAYS)
        {
            self.stats.your_year = Some((wanted, Some(year)));
        }
        let width = {
            let data = self.build_stats_view_data(false, ArtworkBleed::NONE);
            list_column_width(&data.layout())
        };
        let first = self.stats.since(self.history.log_reach());
        let bar = PeriodBar::new(&self.stats, &StatsTarget::sizes(self), first, width);
        self.stats.your_year_fits = bar.has_your_year;
    }

    /// The words and the cover for the row at the cursor.
    fn settle_stats_panel(&mut self, today: Day) -> Option<Task<Message>> {
        if !self.view_artwork_shown(View::Stats) {
            return None;
        }
        let before = self.stats_panel_cover();
        let row = (self.stats_page.common).get_center_item_index(self.stats.rows.len());
        let history = &self.history;
        // ListenBrainz's songs come without their listens.
        let plays = if self.stats.is_listens() {
            &[]
        } else {
            history.server_plays()
        };
        let row_song = (row.and_then(|row| self.stats.entry_at(row)))
            .and_then(|entry| entry.ranked.id.as_deref())
            .and_then(|id| self.stats.song(history, id));
        let album = row_song.map(|song| song.song.album.clone());
        self.stats
            .settle_panel(row, today, plays, |_| album.clone());
        let key = self.stats_panel_cover()?;
        (before.as_ref() != Some(&key))
            .then(|| self.panel_art_step(Some(View::Stats), PanelArt::Album(key)))
    }

    /// The key of the cover pane's cover.
    pub(super) fn stats_panel_cover(&self) -> Option<String> {
        let song = self.stats.panel()?.cover_song.as_deref()?;
        let song = &self.stats.song(&self.history, song)?.song;
        song.cover_key(self.settings.track_artwork)
            .map(str::to_owned)
    }

    /// Work the numbers out for the period on show, unless they are there or a
    /// run is on its way: what changed meanwhile is the next one's.
    fn work_stats_out(&mut self, today: Day) -> Option<Task<Message>> {
        self.app_service.as_ref()?;
        let stamp = StatsStamp {
            period: self.stats.period,
            log_revision: self.history.log_revision(),
            today,
        };
        let shown = self.stats.shown.as_ref().map(|(shown, _)| *shown);
        if self.stats.run.is_some() || shown == Some(stamp) || self.stats.failed == Some(stamp) {
            return None;
        }
        let Some(input) = self.history.server_log() else {
            // A log that was emptied has no numbers either.
            if self.stats.shown.take().is_some() {
                self.stats.lay_out();
            }
            return None;
        };
        self.stats.run = Some(stamp);
        // The few that new plays bring are not worth taking the lists away.
        let has_lists =
            shown.is_some_and(|shown| shown.period == stamp.period) && !self.stats.waits_for_songs;
        self.stats.run_waits = input.songs_missing > 0 && self.history.server_fills() && !has_lists;
        Some(self.shell_task(
            move |_| async move {
                let start = std::time::Instant::now();
                let run = move || work_out(&input, stamp.period, stamp.today);
                let stats = tokio::task::spawn_blocking(run).await;
                debug!(" [STATS] {} in {:?}", stamp.period.label(), start.elapsed());
                stats
            },
            move |stats| {
                if let Err(e) = &stats {
                    error!(" [STATS] The numbers can't be worked out: {e}");
                }
                Message::StatsWorkedOut(stamp, stats.ok().map(Arc::new))
            },
        ))
    }

    /// The numbers asked for are here. Those of a period that was left
    /// meanwhile are nobody's.
    pub(crate) fn handle_stats_worked_out(
        &mut self,
        stamp: StatsStamp,
        stats: Option<Arc<Stats>>,
    ) -> Task<Message> {
        if self.stats.run != Some(stamp) || self.stats.is_listens() {
            return Task::none();
        }
        self.stats.run = None;
        match stats {
            Some(stats) if stamp.period == self.stats.period => {
                self.change_stats(|state| {
                    state.waits_for_songs = state.run_waits;
                    state.shown = Some((stamp, stats));
                });
            }
            Some(_) => {}
            None => self.stats.failed = Some(stamp),
        }
        Task::none()
    }
}

/// The neighbour of `at` in `all`; at either end it stays.
fn step<T: Copy + PartialEq>(all: &[T], at: Option<T>, forward: bool) -> Option<T> {
    let place = all.iter().position(|each| Some(*each) == at);
    let next = match (place, forward) {
        (Some(place), true) => (place + 1).min(all.len().saturating_sub(1)),
        (Some(place), false) => place.saturating_sub(1),
        (None, _) => 0,
    };
    all.get(next).copied()
}

#[cfg(test)]
mod tests {
    use nokkvi_data::types::stats::sample;

    use super::*;
    use crate::views::top_entries;

    /// An entry that did nothing would be a menu line that lies.
    #[test]
    fn every_entry_a_menu_offers_does_something() {
        let mut app = crate::test_helpers::home_app();
        let log = sample::input();
        app.history.take_log(log.plays);
        app.history.take_songs(log.songs);
        let stamp = StatsStamp {
            period: Period::Year(2026),
            log_revision: app.history.log_revision(),
            today: sample::TODAY,
        };
        app.stats.shown = Some((stamp, Arc::new(sample::stats())));
        for tab in TopTab::ALL {
            app.stats.tab = tab;
            let top = app.stats.top()[0].clone();
            let entity = app.stats_entity(tab, &top).expect("an entry");
            for entry in top_entries(tab) {
                if matches!(entry, LibraryContextEntry::Separator) {
                    continue;
                }
                let does = row_action(entry, entity.row(), &[entity.row()]);
                assert!(does.is_some(), "{tab:?}: {entry:?}");
            }
        }
        app.stats.tab = TopTab::Albums;
        let top = app.stats.top()[0].clone();
        let entity = app.stats_entity(TopTab::Albums, &top);
        let Some(Entity::Album(album)) = entity else {
            panic!("an album");
        };
        assert_eq!(album.artist_id, format!("artist {}", top.by));
    }

    #[test]
    fn a_step_stays_at_either_end() {
        let all = [1, 2, 3];
        assert_eq!(step(&all, Some(1), true), Some(2));
        assert_eq!(step(&all, Some(3), true), Some(3));
        assert_eq!(step(&all, Some(1), false), Some(1));
        assert_eq!(step(&all, None, true), Some(1));
        assert_eq!(step::<u8>(&[], None, true), None);
    }
}
