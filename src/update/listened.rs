//! ListenBrainz's own counts on the Stats page: which source the page has, and
//! the parts asked for one after another. Nothing here sends ListenBrainz
//! anything, and nothing walks through the listens.

use std::sync::Arc;

use iced::Task;
use nokkvi_data::{
    backend::listened_stats::{ListenedNumbers, ListenedPart},
    services::{listenbrainz_history::ListenMatcher, listenbrainz_stats::StatsRange},
    types::{
        history::{Day, HistorySource},
        stats::Period,
    },
};
use tracing::{debug, warn};

use crate::{
    Nokkvi, View,
    app_message::{ListenedAnswer, Message, OpenMenu},
    state::{PeriodPick, StatsStamp, Tile, TopTab},
    views::history::listens_trouble,
};

impl Nokkvi {
    /// Have the page show the counts of the source the user picked: the
    /// server's while there is no token for ListenBrainz's.
    pub(super) fn settle_stats_source(&mut self, today: Day) {
        let token = self.history.listens_token;
        if self.stats.listened.token != token {
            self.stats.listened = self.stats.listened.forgotten();
            self.stats.listened.token = token;
            if self.stats.is_listens() {
                self.stats.source = HistorySource::Server;
                self.leave_listened(today);
            }
        }
        let source = if token.is_some() {
            self.settings.history_source
        } else {
            HistorySource::Server
        };
        if source == self.stats.source {
            return;
        }
        self.stats.source = source;
        // An open calendar is the other source's.
        let calendar = |menu: &OpenMenu| {
            matches!(
                menu,
                OpenMenu::Days {
                    view: View::Stats,
                    ..
                }
            )
        };
        if self.open_menu.as_ref().is_some_and(calendar) {
            self.open_menu = None;
        }
        let kind = self.settings.stats_period;
        match source {
            HistorySource::ListenBrainz => {
                (self.stats.run, self.stats.failed) = (None, None);
                self.stats.waits_for_songs = false;
                if self.stats.tab == TopTab::Genres {
                    self.stats.tab = TopTab::Songs;
                }
                self.stats.tile = Tile::Plays;
                self.stats.show_period(Period::holding(kind, today));
                self.show_listened(StatsRange::this(kind), true, today);
            }
            HistorySource::Server => self.leave_listened(today),
        }
    }

    /// Back to the server's log, on the period that holds now.
    fn leave_listened(&mut self, today: Day) {
        let stats = &mut self.stats;
        stats.listened.stop_asking();
        (stats.shown, stats.your_year) = (None, None);
        (stats.opened, stats.stepped) = (false, false);
        stats.show_period(Period::holding(self.settings.stats_period, today));
        stats.lay_out();
    }

    fn show_listened(&mut self, range: StatsRange, falls_back: bool, today: Day) {
        self.stats.listened.show(range, falls_back, today);
        let period = self.stats.listened.period(today);
        // Opened again on the same one, the chart keeps its picked bar.
        if period != self.stats.period {
            self.stats.show_period(period);
        }
    }

    /// Go where a button of the period bar leads: ListenBrainz has the running
    /// period of a kind and the one before.
    pub(super) fn press_listened_period(&mut self, pick: PeriodPick, today: Day) {
        let range = self.stats.listened.range;
        let to = match pick {
            PeriodPick::Kind(kind) => Some(StatsRange::this(kind)),
            PeriodPick::Earlier => range.earlier(),
            PeriodPick::Later => range.later(),
            PeriodPick::Days | PeriodPick::YourYear => None,
        };
        if let Some(to) = to.filter(|to| *to != range) {
            self.show_listened(to, matches!(pick, PeriodPick::Kind(_)), today);
        }
    }

    /// Ask for every number again, and the library for what it lacked.
    pub(super) fn refresh_listened(&mut self, today: Day) {
        self.listens_matcher().forget_misses();
        self.stats.listened.refresh(today);
    }

    /// After every message while the page shows ListenBrainz's counts: the next
    /// request, and the page as far as it has come.
    pub(super) fn settle_listened(&mut self, today: Day) -> Option<Task<Message>> {
        self.app_service.as_ref()?;
        if !self.stats.opened {
            // An open page stays on its period past midnight.
            self.stats.opened = true;
            let listened = &self.stats.listened;
            let (range, falls_back) = if listened.is_of_another_day(today) {
                (StatsRange::this(self.settings.stats_period), true)
            } else {
                (listened.range, listened.falls_back)
            };
            self.show_listened(range, falls_back, today);
        }
        if let Some(before) = self.stats.listened.falls_back_to() {
            self.show_listened(before, false, today);
        }
        let ask = self.ask_listened();
        if !self.stats.listened.is_shown {
            self.show_what_is_listened(today);
        }
        ask
    }

    /// Lay the page out from what ListenBrainz has said so far.
    fn show_what_is_listened(&mut self, today: Day) {
        self.stats.listened.is_shown = true;
        let period = self.stats.listened.period(today);
        let stats = Arc::new(self.stats.listened.stats());
        let stamp = StatsStamp {
            period,
            log_revision: 0,
            today,
        };
        self.change_stats(|state| {
            state.period = period;
            state.shown = Some((stamp, stats));
        });
    }

    /// What finds the library's songs: the History's, where that has read
    /// ListenBrainz's plays.
    pub(super) fn listens_matcher(&mut self) -> ListenMatcher {
        let matcher = (self.history.listens_held()).map_or_else(
            || self.stats.listened.matcher.clone(),
            |listens| listens.matcher.clone(),
        );
        if let Some(version) = &self.server_version {
            matcher.server_is(version);
        }
        matcher
    }

    fn ask_listened(&mut self) -> Option<Task<Message>> {
        let (part, generation) = self.stats.listened.next_part()?;
        let range = self.stats.listened.range;
        debug!(" [STATS] Asking ListenBrainz for {part:?} of {range:?}");
        let matcher = self.listens_matcher();
        let known = match part {
            ListenedPart::Top(_) => self.history.songs_to_match(),
            ListenedPart::Activity | ListenedPart::Hours => Vec::new(),
        };
        let ask = self.shell_task(
            move |shell| async move { shell.listened_part(part, range, matcher, known).await },
            move |answer| {
                Message::StatsListened(ListenedAnswer {
                    generation,
                    part,
                    answer,
                })
            },
        );
        let (ask, handle) = ask.abortable();
        self.stats.listened.asks(part, handle);
        Some(ask)
    }

    pub(crate) fn handle_stats_listened(&mut self, answer: ListenedAnswer) -> Task<Message> {
        let ListenedAnswer {
            generation,
            part,
            answer,
        } = answer;
        let session_ended = matches!(
            &answer,
            Ok(Some(counted))
                if matches!(&counted.value, ListenedNumbers::Top(top) if top.session_ended)
        );
        let answer = answer.map_err(|error| {
            let words = listens_trouble(&error);
            // Not the error itself: it can hold the user's name.
            warn!(" [STATS] ListenBrainz's {part:?} can't be read: {words}");
            (error, words)
        });
        // Beside the numbers it was to replace the page has no place for it.
        if let Some(words) = self.stats.listened.take(generation, part, answer) {
            self.toast_warn(words);
        }
        if session_ended {
            return self.handle_session_expired();
        }
        Task::none()
    }
}
