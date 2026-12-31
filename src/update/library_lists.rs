//! The library views as lists: which are (`settings.library_lists`), and what
//! their toolbars change about them.

use iced::Task;
use nokkvi_data::types::{
    library_lists::LibraryList,
    list_columns::{
        AlbumsListColumn, ArtistsListColumn, GenresListColumn, HistoryListColumn,
        PlaylistsListColumn, SimilarListColumn, SongsListColumn,
    },
    name_set::NameSet,
    player_settings::{ListRowHeight, ListSpacing},
};
use tracing::debug;

use super::components::expansion_child_album_ids;
use crate::{
    Nokkvi, View,
    app_message::Message,
    views::{
        library_row::{LibraryCell, ListRowColumn, RowTicks},
        list_menu::{ListMenuMessage, ListToolbar, NoColumn},
    },
    widgets::{SlotListPageState, list_layout::ListShape, list_view::list_metrics},
};

/// The columns of a library view's list, and where they are kept.
pub(crate) trait ListMenuColumn: Copy {
    const LIST: LibraryList;

    /// Flip the column in the view, and save it.
    fn flip(self, app: &mut Nokkvi) -> Task<Message>;
}

/// `page => Column` for each view whose list has columns of its own.
macro_rules! impl_list_menu_columns {
    ($( $page:ident => $column:ident @ $list:ident ),* $(,)?) => {$(
        impl ListMenuColumn for $column {
            const LIST: LibraryList = LibraryList::$list;

            fn flip(self, app: &mut Nokkvi) -> Task<Message> {
                let columns = &mut app.$page.list_columns;
                let shown = !columns.has(self);
                columns.set(self, shown);
                app.persist_column_visibility(self, shown)
            }
        }
    )*};
}

impl_list_menu_columns! {
    songs_page => SongsListColumn @ Songs,
    albums_page => AlbumsListColumn @ Albums,
    artists_page => ArtistsListColumn @ Artists,
    genres_page => GenresListColumn @ Genres,
    playlists_page => PlaylistsListColumn @ Playlists,
    similar_page => SimilarListColumn @ Similar,
    history_page => HistoryListColumn @ History,
}

impl ListMenuColumn for NoColumn {
    const LIST: LibraryList = LibraryList::Radios;

    fn flip(self, _app: &mut Nokkvi) -> Task<Message> {
        match self {}
    }
}

fn page_ticks<C: ListRowColumn>(ticked: &NameSet, page: &SlotListPageState) -> RowTicks {
    RowTicks::of::<C>(ticked, Some(page.current_sort_mode))
}

impl Nokkvi {
    /// A press of a view's layout button, or a pick in its list's menu, which
    /// stays open for the next one.
    pub(crate) fn handle_list_menu<C: ListMenuColumn>(
        &mut self,
        pick: ListMenuMessage<C>,
    ) -> Task<Message> {
        match pick {
            ListMenuMessage::ShowAsList(list) => {
                // An open menu would change its rows under the pointer.
                self.open_menu = None;
                self.show_as_list(C::LIST, list);
                self.covers_for_slots(C::LIST)
            }
            ListMenuMessage::RowHeight(height) => self.pick_list_row_height(height),
            ListMenuMessage::Spacing(spacing) => self.pick_list_spacing(spacing),
            ListMenuMessage::Column(column) => {
                self.lists_want_covers_again();
                column.flip(self)
            }
        }
    }

    /// What `view` still has to fetch once it is drawn in slots
    /// ([`Self::show_as_list`]): they expect every cover of an open genre's
    /// albums, and its list asked for those on show.
    pub(crate) fn covers_for_slots(&mut self, view: LibraryList) -> Task<Message> {
        if view != LibraryList::Genres || self.settings.library_lists.has(view) {
            return Task::none();
        }
        let albums = expansion_child_album_ids(&self.genres_page.expansion.children);
        self.append_expansion_album_prefetch(Task::none(), albums)
    }

    /// The columns `view`'s list shows now, `None` while it is in slots. The
    /// rows under an open one follow the same.
    pub(crate) fn list_ticks(&self, view: LibraryList) -> Option<RowTicks> {
        if !self.settings.library_lists.has(view) {
            return None;
        }
        Some(match view {
            LibraryList::Songs => page_ticks::<SongsListColumn>(
                &self.songs_page.list_columns,
                &self.songs_page.common,
            ),
            LibraryList::Albums => page_ticks::<AlbumsListColumn>(
                &self.albums_page.list_columns,
                &self.albums_page.common,
            ),
            LibraryList::Artists => page_ticks::<ArtistsListColumn>(
                &self.artists_page.list_columns,
                &self.artists_page.common,
            ),
            LibraryList::Genres => page_ticks::<GenresListColumn>(
                &self.genres_page.list_columns,
                &self.genres_page.common,
            ),
            LibraryList::Playlists => page_ticks::<PlaylistsListColumn>(
                &self.playlists_page.list_columns,
                &self.playlists_page.common,
            ),
            // In the order the server found them.
            LibraryList::Similar => {
                RowTicks::of::<SimilarListColumn>(&self.similar_page.list_columns, None)
            }
            LibraryList::History => {
                let ticks =
                    RowTicks::of::<HistoryListColumn>(&self.history_page.list_columns, None);
                // Of ListenBrainz's plays only those loaded could be counted.
                if self.history.is_listens() {
                    ticks.without(LibraryCell::Plays)
                } else {
                    ticks
                }
            }
            // Their columns are fixed, and their views know them.
            LibraryList::Radios | LibraryList::PlaylistEditor => RowTicks::default(),
        })
    }

    /// What a song under an open album or playlist shows in a list: the
    /// columns of Songs' own list, whether that view is one or not.
    pub(crate) fn child_song_ticks(&self) -> RowTicks {
        RowTicks::of::<SongsListColumn>(&self.songs_page.list_columns, None)
    }

    /// The same for an album under an open artist or genre: Albums' columns.
    pub(crate) fn child_album_ticks(&self) -> RowTicks {
        RowTicks::of::<AlbumsListColumn>(&self.albums_page.list_columns, None)
    }

    /// Save List Row Height, picked in a view's menu.
    pub(crate) fn pick_list_row_height(&mut self, height: ListRowHeight) -> Task<Message> {
        self.pick_toolbar_setting(
            "general.list_row_height",
            height.as_label(),
            ListRowHeight::LABELS,
        )
    }

    /// The same for List Spacing.
    pub(crate) fn pick_list_spacing(&mut self, spacing: ListSpacing) -> Task<Message> {
        self.pick_toolbar_setting(
            "general.list_spacing",
            spacing.as_label(),
            ListSpacing::LABELS,
        )
    }

    /// What `view`'s toolbar shows of it as a list.
    pub(crate) fn list_toolbar(&self, view: LibraryList) -> ListToolbar {
        ListToolbar {
            is_list: self.settings.library_lists.has(view),
            row_height: self.settings.list_row_height,
            spacing: self.settings.list_spacing,
        }
    }

    /// The same by [`View`]. The Queue keeps its own layout beside it, and what
    /// is never a list is in slots.
    pub(crate) fn list_toolbar_of(&self, view: View) -> ListToolbar {
        let list = match view {
            View::Albums => LibraryList::Albums,
            View::Artists => LibraryList::Artists,
            View::Songs => LibraryList::Songs,
            View::Genres => LibraryList::Genres,
            View::Playlists => LibraryList::Playlists,
            View::Radios => LibraryList::Radios,
            View::History => LibraryList::History,
            View::PlaylistEditor => LibraryList::PlaylistEditor,
            // Always a list, which Show as a List leaves out.
            View::Stats => {
                return ListToolbar {
                    is_list: true,
                    ..self.list_toolbar(LibraryList::Similar)
                };
            }
            View::Queue | View::Harbour | View::Settings => {
                return ListToolbar {
                    is_list: false,
                    ..self.list_toolbar(LibraryList::Similar)
                };
            }
        };
        self.list_toolbar(list)
    }

    /// How `view` is drawn as a list, `None` while it shows slots: what its
    /// `ListTarget::shape` says. `albums`: neighbours from one album stand
    /// under a header.
    pub(crate) fn list_shape(&self, view: LibraryList, albums: bool) -> Option<ListShape> {
        self.settings.library_lists.has(view).then(|| ListShape {
            albums,
            metrics: list_metrics(
                self.list_scale(),
                self.settings.list_row_height,
                self.settings.list_spacing,
            ),
        })
    }

    /// Draw `view` as a list, or in slots, and persist the choice: its layout
    /// button, or its badge of Show as a List.
    pub(crate) fn show_as_list(&mut self, view: LibraryList, list: bool) {
        if self.settings.library_lists.has(view) == list {
            return;
        }
        debug!(" [LIST] {view:?} as a list: {list}");
        self.settings.library_lists.set(view, list);
        // The badges of Show as a List read the same set.
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        let lists = self.settings.library_lists.clone();
        self.shell_spawn("persist_library_lists", move |shell| async move {
            shell.settings().set_library_lists(lists).await
        });
    }
}
