//! The state each page's toolbar shows ([`views::ToolbarData`]), gathered for
//! whoever draws it: the page itself, or a line the toolbar shares.
//!
//! Each builder reads a handful of fields. The ones over a list with lengths
//! (Queue, Albums, Songs, Playlists) also sum every row's duration, so a frame
//! asks for a toolbar's data once. Harbour's count is read off its shelves
//! without building their rows.

use iced::{Element, Widget as _};
use nokkvi_data::utils::search::ShownRows;

use crate::{
    Nokkvi, View,
    app_message::{MenuHeader, Message, OpenMenu},
    app_view::LibraryPage,
    views::{self, ToolbarData, queue::view::QueueChromeInputs},
    widgets::view_header::ToolbarRoom,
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

    /// Whether a library page's auto-hide header is collapsed. An open header
    /// menu holds it expanded; Similar's and Harbour's always are.
    pub(crate) fn library_toolbar_collapsed(&self, page: LibraryPage) -> bool {
        let view = match page {
            LibraryPage::Albums
            | LibraryPage::Artists
            | LibraryPage::Genres
            | LibraryPage::Playlists
            | LibraryPage::Songs
            | LibraryPage::Radios => page.view(),
            LibraryPage::Similar | LibraryPage::Harbour => None,
        };
        view.is_some_and(|view| {
            self.library_page_common(page).toolbar_collapsed(
                crate::theme::is_autohide_toolbar(),
                self.header_menu_open(MenuHeader::View(view)),
            )
        })
    }

    /// What every library page's toolbar shows, for `shown` of `total` rows.
    fn library_toolbar_data(
        &self,
        room: ToolbarRoom,
        page: LibraryPage,
        view: View,
        shown: usize,
        total: usize,
    ) -> ToolbarData {
        ToolbarData {
            room,
            shown,
            total,
            duration_secs: None,
            collapsed: self.library_toolbar_collapsed(page),
            in_browsing_panel: false,
            columns_at: self.columns_menu_at(view),
            library_picker: self.library_picker(view),
        }
    }

    pub(crate) fn albums_toolbar_data(&self, room: ToolbarRoom) -> ToolbarData {
        let albums = &self.library.albums;
        ToolbarData {
            duration_secs: whole_secs(albums.iter().filter_map(|a| a.duration).sum()),
            ..self.library_toolbar_data(
                room,
                LibraryPage::Albums,
                View::Albums,
                albums.len(),
                self.library.counts.albums,
            )
        }
    }

    pub(crate) fn artists_toolbar_data(&self, room: ToolbarRoom) -> ToolbarData {
        self.library_toolbar_data(
            room,
            LibraryPage::Artists,
            View::Artists,
            self.library.artists.len(),
            self.library.counts.artists,
        )
    }

    pub(crate) fn songs_toolbar_data(&self, room: ToolbarRoom) -> ToolbarData {
        let songs = &self.library.songs;
        ToolbarData {
            duration_secs: Some(songs.iter().map(|s| u64::from(s.duration)).sum()),
            ..self.library_toolbar_data(
                room,
                LibraryPage::Songs,
                View::Songs,
                songs.len(),
                self.library.counts.songs,
            )
        }
    }

    pub(crate) fn genres_toolbar_data(&self, room: ToolbarRoom) -> ToolbarData {
        self.library_toolbar_data(
            room,
            LibraryPage::Genres,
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
                ..self.library_toolbar_data(
                    room,
                    LibraryPage::Playlists,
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
        self.library_toolbar_data(
            room,
            LibraryPage::Radios,
            View::Radios,
            shown,
            self.library.radio_stations.len(),
        )
    }

    pub(crate) fn harbour_toolbar_data(&self, room: ToolbarRoom) -> views::HarbourToolbarData<'_> {
        let items = views::harbour::harbour_item_count(&self.harbour);
        views::HarbourToolbarData {
            base: self.library_toolbar_data(
                room,
                LibraryPage::Harbour,
                View::Harbour,
                items,
                items,
            ),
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
                room,
                shown: shown.len(),
                total: self.queue_total(),
                duration_secs: Some(shown.iter().map(|s| u64::from(s.duration_seconds)).sum()),
                collapsed: chrome.toolbar_collapsed,
                in_browsing_panel: false,
                columns_at: self.columns_menu_at(View::Queue),
                library_picker: self.library_picker(View::Queue),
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
                    detail_width: chrome
                        .detail_open()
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
        }
    }

    /// `view`'s toolbar drawn in `room`, for a line the page shares it with;
    /// `None` for a view that has none.
    ///
    /// It asks for the data again, so the page under it leaves its own header
    /// out and no total is summed twice in a frame.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the One Strip line (block 4) draws it")
    )]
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
                    &crate::views::queue::view::QueueChromeInputs {
                        header_on_line: true,
                        ..self.queue_chrome_inputs()
                    },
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
            View::Harbour => views::HarbourPage::toolbar(&self.harbour_toolbar_data(room))
                .map(Message::Harbour)
                .boxed(),
            View::Settings | View::PlaylistEditor => return None,
        })
    }
}
