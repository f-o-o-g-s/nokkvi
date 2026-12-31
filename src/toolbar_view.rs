//! The state each page's toolbar shows ([`views::ToolbarData`]), gathered for
//! whoever draws it: the page itself, or a line the toolbar shares.
//!
//! Each builder reads a handful of fields. The ones over a list with lengths
//! (Queue, Albums, Songs, Playlists) also sum every row's duration, so a frame
//! asks for a toolbar's data once. Harbour's count is read off its shelves
//! without building their rows.

use iced::{Element, Widget as _};
use nokkvi_data::{
    types::{history::Day, stats::Period},
    utils::search::ShownRows,
};

use crate::{
    Nokkvi, View,
    app_message::{MenuHeader, Message, OpenMenu},
    app_view::LibraryPage,
    views::{self, ToolbarData, queue::view::QueueChromeInputs},
    widgets::view_header::{Counted, LineTools, ToolbarRoom},
};

/// A total of fractional seconds as the toolbar counts it; `None` for a list
/// whose rows have no length.
fn whole_secs(secs: f64) -> Option<u64> {
    (secs > 0.0).then_some(secs as u64)
}

impl Nokkvi {
    /// The bounds of `view`'s columns button while its menu is open.
    fn columns_menu_at(&self, view: View) -> Option<iced::Rectangle> {
        match &self.open_menu {
            Some(OpenMenu::CheckboxDropdown {
                view: of,
                trigger_bounds,
            }) if *of == view => Some(*trigger_bounds),
            _ => None,
        }
    }

    /// The bounds of `view`'s "more" button while its menu is open.
    fn more_menu_at(&self, view: View) -> Option<iced::Rectangle> {
        match &self.open_menu {
            Some(OpenMenu::ToolbarMore {
                view: of,
                trigger_bounds,
            }) if *of == view => Some(*trigger_bounds),
            _ => None,
        }
    }

    /// Whether a library page's auto-hide header is collapsed. An open header
    /// menu holds it expanded; Similar's and Harbour's always are.
    pub(crate) fn library_toolbar_collapsed(&self, page: LibraryPage) -> bool {
        let view = match page {
            LibraryPage::Albums
            | LibraryPage::Artists
            | LibraryPage::Genres
            | LibraryPage::Playlists
            | LibraryPage::Songs
            | LibraryPage::Radios
            | LibraryPage::History
            | LibraryPage::Stats => page.view(),
            LibraryPage::Similar | LibraryPage::Harbour => None,
        };
        view.is_some_and(|view| {
            self.library_page_common(page).toolbar_collapsed(
                crate::theme::is_autohide_toolbar(),
                self.header_menu_open(MenuHeader::View(view)),
            )
        })
    }

    /// What every page's toolbar shows, for `shown` of `total` rows: the
    /// Queue's and every library page's. A page adds its own on top. `shown` is
    /// the same whether the view is a list or slots, so switching the layout
    /// doesn't move its button from under the pointer.
    fn page_toolbar_data(
        &self,
        room: ToolbarRoom,
        view: View,
        shown: usize,
        total: usize,
    ) -> ToolbarData {
        ToolbarData {
            room,
            shown,
            total,
            counted: Counted::Whole,
            duration_secs: None,
            in_browsing_panel: false,
            columns_at: self.columns_menu_at(view),
            list: self.list_toolbar_of(view),
            library_picker: self.library_picker(view),
            more_at: self.more_menu_at(view),
            search_in_use: self.search_in_use(view),
        }
    }

    pub(crate) fn history_toolbar_data(&self, room: ToolbarRoom) -> views::HistoryToolbarData<'_> {
        let history = &self.history;
        views::HistoryToolbarData {
            base: ToolbarData {
                // The server's whole log is read in a moment.
                counted: if history.is_listens()
                    && history.known > 0
                    && (history.filling || history.load == crate::state::HistoryLoad::Loading)
                {
                    Counted::Again("Loading... • ListenBrainz")
                } else if history.filling
                    || (history.is_listens() && history.load == crate::state::HistoryLoad::Loading)
                {
                    Counted::StillFilling
                } else if history.shows_failure() {
                    Counted::Failed
                } else {
                    Counted::Whole
                },
                ..self.page_toolbar_data(room, View::History, history.shown.len(), history.known)
            },
            open_menu: self.open_menu.as_ref(),
            days: history.days_to_pick(),
            source: history.listens_token.map(|_| history.source()),
            // Before the first page there is nothing "loaded" to speak of.
            whole: history.has_whole_log() || history.known == 0,
            day_shown: self.history_day_shown(),
        }
    }

    pub(crate) fn stats_toolbar_data(&self, room: ToolbarRoom) -> views::StatsToolbarData<'_> {
        views::StatsToolbarData {
            base: ToolbarData {
                counted: if self.stats.is_listens() {
                    Counted::ByListenBrainz(self.stats.listened.counted_on())
                } else {
                    Counted::Uncounted
                },
                ..self.page_toolbar_data(room, View::Stats, 0, 0)
            },
            source: (self.history.listens_token).map(|_| self.settings.history_source),
            your_year: self.stats.your_year(),
            open_menu: self.open_menu.as_ref(),
            days: self.stats_days(),
            span: self.stats_span(),
        }
    }

    /// The first and the last day a span on the Stats page can have; `None`
    /// with ListenBrainz's counts, which come for its own periods alone.
    pub(crate) fn stats_days(&self) -> Option<(Day, Day)> {
        let today = Day::today();
        (self.history.log_reach())
            .filter(|_| !self.stats.is_listens())
            .map(|(first, _)| (first.min(today), today))
    }

    /// The span it has on show.
    pub(crate) fn stats_span(&self) -> Option<(Day, Day)> {
        match self.stats.period {
            Period::Days { from, to } => Some((from.min(to), from.max(to))),
            Period::Week(_) | Period::Month(_) | Period::Year(_) | Period::AllTime => None,
        }
    }

    pub(crate) fn albums_toolbar_data(&self, room: ToolbarRoom) -> ToolbarData {
        let albums = &self.library.albums;
        ToolbarData {
            duration_secs: whole_secs(albums.iter().filter_map(|a| a.duration).sum()),
            ..self.page_toolbar_data(room, View::Albums, albums.len(), self.library.counts.albums)
        }
    }

    pub(crate) fn artists_toolbar_data(&self, room: ToolbarRoom) -> ToolbarData {
        self.page_toolbar_data(
            room,
            View::Artists,
            self.library.artists.len(),
            self.library.counts.artists,
        )
    }

    pub(crate) fn songs_toolbar_data(&self, room: ToolbarRoom) -> ToolbarData {
        let songs = &self.library.songs;
        ToolbarData {
            duration_secs: Some(songs.iter().map(|s| u64::from(s.duration)).sum()),
            ..self.page_toolbar_data(room, View::Songs, songs.len(), self.library.counts.songs)
        }
    }

    pub(crate) fn genres_toolbar_data(&self, room: ToolbarRoom) -> ToolbarData {
        self.page_toolbar_data(
            room,
            View::Genres,
            self.library.genres.len(),
            self.library.counts.genres,
        )
    }

    pub(crate) fn playlists_toolbar_data(
        &self,
        room: ToolbarRoom,
    ) -> views::PlaylistsToolbarData<'_> {
        let playlists = &self.library.playlists;
        views::PlaylistsToolbarData {
            base: ToolbarData {
                duration_secs: whole_secs(playlists.iter().map(|p| f64::from(p.duration)).sum()),
                ..self.page_toolbar_data(
                    room,
                    View::Playlists,
                    playlists.len(),
                    self.library.counts.playlists,
                )
            },
            create_at: match &self.open_menu {
                Some(OpenMenu::PlaylistsCreate { trigger_bounds }) => Some(*trigger_bounds),
                _ => None,
            },
            default_playlist_name: &self.settings.default_playlist_name,
            smart_available: self.rules_editor.caps_state.smart_available(),
            caps_fetch_failed: self.rules_editor.caps_state.fetch_failed(),
        }
    }

    /// `shown` is the count of the rows the page draws
    /// (`filter_radio_stations`).
    pub(crate) fn radios_toolbar_data(&self, room: ToolbarRoom, shown: usize) -> ToolbarData {
        self.page_toolbar_data(room, View::Radios, shown, self.library.radio_stations.len())
    }

    pub(crate) fn harbour_toolbar_data(&self, room: ToolbarRoom) -> views::HarbourToolbarData<'_> {
        let items = views::harbour::harbour_item_count(&self.harbour);
        views::HarbourToolbarData {
            base: self.page_toolbar_data(room, View::Harbour, items, items),
            search_query: &self.harbour.search_query,
        }
    }

    /// `shown` is the rows the page draws (`filter_queue_songs`) and `chrome`
    /// the inputs its header is sized from (`queue_chrome_inputs`): both are
    /// the page's already.
    pub(crate) fn queue_toolbar_data(
        &self,
        room: ToolbarRoom,
        shown: &ShownRows<'_, nokkvi_data::backend::queue::QueueSongUIViewData>,
        chrome: &QueueChromeInputs<'_>,
    ) -> views::QueueToolbarData<'_> {
        use crate::views::queue::view::playlist_strip_comment_width;

        views::QueueToolbarData {
            base: ToolbarData {
                duration_secs: Some(shown.iter().map(|s| u64::from(s.duration_seconds)).sum()),
                ..self.page_toolbar_data(room, View::Queue, shown.len(), self.queue_total())
            },
            playing_entry: self.queue_current.entry_id,
            playlist: self.active_playlist_info.as_ref().map(|context| {
                views::queue::PlayingPlaylist {
                    context,
                    smart: self.active_playlist_is_smart(),
                    custom_cover: self.active_playlist_custom_cover(),
                    quad: self.active_playlist_strip_quad(),
                    cover: self.active_playlist_strip_cover(),
                    menu_at: match &self.open_menu {
                        Some(OpenMenu::QueuePlaylist { trigger_bounds }) => Some(*trigger_bounds),
                        _ => None,
                    },
                    // The block opens under the revealed toolbar only.
                    detail_width: (chrome.strip_expanded && !room.collapsed)
                        .then(|| playlist_strip_comment_width(chrome)),
                }
            }),
            default_playlist_name: self
                .settings
                .queue_show_default_playlist
                .then_some(self.settings.default_playlist_name.as_str()),
            server_queue: self.supports_index_based_queue() && !self.active_playback.is_radio(),
            sync_at: match &self.open_menu {
                Some(OpenMenu::QueueSync { trigger_bounds }) => Some(*trigger_bounds),
                _ => None,
            },
            layout: self.settings.queue_layout,
        }
    }

    /// Whether `view`'s toolbar is on the line folded into its "more" button
    /// now, as the line draws it. Asked only while a menu hangs from that
    /// button (`settle_open_menu`): it plans the line and builds the toolbar's
    /// data.
    pub(crate) fn line_tools_folded(&self, view: View) -> bool {
        use crate::{update::nav_line::NavLine, widgets::nav_bar::LinePlan};
        if self.nav_line() != NavLine::Shared(view) {
            return false;
        }
        let width = self.nav_bar_width();
        let data = self.nav_bar_view_data_on(width, NavLine::Shared(view));
        let room = LinePlan::new(&data, self.line_form_at(&data.line_shape(), width), width).room();
        self.toolbar_tools(view, room)
            .is_some_and(|tools| tools.folds)
    }

    /// What `view`'s toolbar in `room` comes to on a line: whether its
    /// buttons fold into "more" and how many it has, read off the page's own
    /// `toolbar_config`. `None` for a view with no toolbar.
    pub(crate) fn toolbar_tools(&self, view: View, room: ToolbarRoom) -> Option<LineTools> {
        Some(match view {
            View::Queue => self.queue_page.toolbar_tools(&self.queue_toolbar_data(
                room,
                &self.filter_queue_songs(),
                &self.queue_chrome_inputs(),
            )),
            View::Albums => LineTools::of(
                &self
                    .albums_page
                    .toolbar_config(&self.albums_toolbar_data(room)),
                0.0,
            ),
            View::Artists => LineTools::of(
                &self
                    .artists_page
                    .toolbar_config(&self.artists_toolbar_data(room)),
                0.0,
            ),
            View::Songs => LineTools::of(
                &self
                    .songs_page
                    .toolbar_config(&self.songs_toolbar_data(room)),
                0.0,
            ),
            View::Genres => LineTools::of(
                &self
                    .genres_page
                    .toolbar_config(&self.genres_toolbar_data(room)),
                0.0,
            ),
            View::Playlists => LineTools::of(
                &self
                    .playlists_page
                    .toolbar_config(&self.playlists_toolbar_data(room)),
                0.0,
            ),
            View::Radios => LineTools::of(
                &self.radios_page.toolbar_config(
                    &self.radios_toolbar_data(room, self.filter_radio_stations().len()),
                ),
                0.0,
            ),
            View::History => LineTools::of(
                &self
                    .history_page
                    .toolbar_config(&self.history_toolbar_data(room)),
                0.0,
            ),
            View::Stats => LineTools::of(
                &views::StatsPage::toolbar_config(&self.stats_toolbar_data(room)),
                0.0,
            ),
            View::Harbour => LineTools::of(
                &views::HarbourPage::toolbar_config(&self.harbour_toolbar_data(room)),
                0.0,
            ),
            View::Settings | View::PlaylistEditor => return None,
        })
    }

    /// `view`'s toolbar drawn in `room`, for a line the page shares it with;
    /// `None` for a view that has none.
    ///
    /// It asks for the data again, so the page under it leaves its own header
    /// out and no total is summed twice in a frame. The Queue and Radios match
    /// their rows against a search here and in their page, which costs nothing
    /// without one.
    pub(crate) fn page_toolbar(
        &self,
        view: View,
        room: ToolbarRoom,
    ) -> Option<Element<'_, Message>> {
        Some(match view {
            View::Queue => self
                .queue_page
                .toolbar(&self.queue_toolbar_data(
                    room,
                    &self.filter_queue_songs(),
                    &self.queue_chrome_inputs(),
                ))
                .map(Message::Queue)
                .boxed(),
            View::Albums => self
                .albums_page
                .toolbar(&self.albums_toolbar_data(room))
                .map(Message::Albums)
                .boxed(),
            View::Artists => self
                .artists_page
                .toolbar(&self.artists_toolbar_data(room))
                .map(Message::Artists)
                .boxed(),
            View::Songs => self
                .songs_page
                .toolbar(&self.songs_toolbar_data(room))
                .map(Message::Songs)
                .boxed(),
            View::Genres => self
                .genres_page
                .toolbar(&self.genres_toolbar_data(room))
                .map(Message::Genres)
                .boxed(),
            View::Playlists => self
                .playlists_page
                .toolbar(&self.playlists_toolbar_data(room))
                .map(Message::Playlists)
                .boxed(),
            View::Radios => self
                .radios_page
                .toolbar(&self.radios_toolbar_data(room, self.filter_radio_stations().len()))
                .map(Message::Radios)
                .boxed(),
            View::History => self
                .history_page
                .toolbar(&self.history_toolbar_data(room))
                .map(Message::History)
                .boxed(),
            View::Stats => views::StatsPage::toolbar(&self.stats_toolbar_data(room))
                .map(Message::Stats)
                .boxed(),
            View::Harbour => views::HarbourPage::toolbar(&self.harbour_toolbar_data(room))
                .map(Message::Harbour)
                .boxed(),
            View::Settings | View::PlaylistEditor => return None,
        })
    }
}
