//! What a view's toolbar says and changes about its list: the button that
//! switches between Slots and List, and the columns menu of a view drawn as a
//! list, which has every list's Row Height and Spacing over the view's own
//! columns.
//!
//! A view's message enum carries a [`ListMenuMessage`], which the root runs
//! before the page sees it (`Nokkvi::handle_list_menu`).

use iced::Rectangle;
use nokkvi_data::types::{
    list_columns::{
        AlbumsListColumn, ArtistsListColumn, GenresListColumn, HistoryListColumn,
        LibraryListColumn, ListColumn, PlaylistsListColumn, SimilarListColumn, SongsListColumn,
    },
    name_set::NameSet,
    player_settings::{ListRowHeight, ListSpacing, QueueLayout},
};

use crate::{
    View,
    app_message::OpenMenu,
    widgets::{
        checkbox_dropdown::{HeaderMenu, MenuCheck, MenuChoice, MenuRows},
        view_header::{HeaderButton, ToolbarRoom},
    },
};

/// A pick in a view's layout button or its list's menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListMenuMessage<C> {
    /// Draw the view as a list, or in slots.
    ShowAsList(bool),
    /// Every list's, the Queue's too.
    RowHeight(ListRowHeight),
    Spacing(ListSpacing),
    /// Tick or untick a column of this view's list.
    Column(C),
}

/// The columns of a view that has none to pick (Radios).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoColumn {}

/// What a toolbar shows of its view as a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ListToolbar {
    /// The view is drawn as one, and not in slots.
    pub is_list: bool,
    /// Every list's.
    pub row_height: ListRowHeight,
    pub spacing: ListSpacing,
}

/// The title over a view's own columns in its list's menu.
pub(crate) trait ListMenuTitle: LibraryListColumn {
    const TITLE: &'static str;
}

impl ListMenuTitle for SongsListColumn {
    const TITLE: &'static str = "Columns in Songs";
}
impl ListMenuTitle for AlbumsListColumn {
    const TITLE: &'static str = "Columns in Albums";
}
impl ListMenuTitle for ArtistsListColumn {
    const TITLE: &'static str = "Columns in Artists";
}
impl ListMenuTitle for GenresListColumn {
    const TITLE: &'static str = "Columns in Genres";
}
impl ListMenuTitle for PlaylistsListColumn {
    const TITLE: &'static str = "Columns in Playlists";
}
impl ListMenuTitle for SimilarListColumn {
    const TITLE: &'static str = "Columns in Similar";
}
impl ListMenuTitle for HistoryListColumn {
    const TITLE: &'static str = "Columns in History";
}

impl ListToolbar {
    /// The button that shows how the view is drawn and switches it.
    pub(crate) fn button<'a, C, M>(
        &self,
        wrap: impl Fn(ListMenuMessage<C>) -> M,
    ) -> HeaderButton<'a, M> {
        let layout = if self.is_list {
            QueueLayout::List
        } else {
            QueueLayout::Slots
        };
        HeaderButton::Layout(layout, wrap(ListMenuMessage::ShowAsList(!self.is_list)))
    }

    /// [`Self::button`] on a toolbar of the browsing panel: none on the Full
    /// one, whose wide cells leave the count no room beside it. Settings' Show
    /// as a List switches the view there.
    pub(crate) fn panel_button<'a, C, M>(
        &self,
        room: ToolbarRoom,
        wrap: impl Fn(ListMenuMessage<C>) -> M,
    ) -> Option<HeaderButton<'a, M>> {
        room.compact.then(|| self.button(wrap))
    }

    /// The view's columns menu: `slots` as it is in Slots, and in a list the
    /// same button over the list's choices and its own `columns`. `idle` says
    /// why a tick does nothing for now.
    pub(crate) fn menu<'a, C: ListMenuTitle, M: Clone + 'a>(
        &self,
        slots: HeaderMenu<'a, M>,
        columns: &NameSet,
        idle: impl Fn(C) -> Option<&'static str>,
        wrap: impl Fn(ListMenuMessage<C>) -> M,
    ) -> HeaderMenu<'a, M> {
        self.menu_of(C::ALL.iter().copied(), slots, columns, idle, wrap)
    }

    /// [`Self::menu`] with the `offered` ones of the view's columns alone: a
    /// tick for what the server doesn't have would do nothing.
    pub(crate) fn menu_of<'a, C: ListMenuTitle, M: Clone + 'a>(
        &self,
        offered: impl Iterator<Item = C>,
        slots: HeaderMenu<'a, M>,
        columns: &NameSet,
        idle: impl Fn(C) -> Option<&'static str>,
        wrap: impl Fn(ListMenuMessage<C>) -> M,
    ) -> HeaderMenu<'a, M> {
        if !self.is_list {
            return slots;
        }
        let checks = offered.map(|column| MenuCheck {
            message: wrap(ListMenuMessage::Column(column)),
            label: ListColumn::label(column),
            checked: columns.has(column),
            idle: idle(column),
        });
        slots.with_rows(MenuRows::ChoicesAndChecks {
            choices: self.choices(
                |height| wrap(ListMenuMessage::RowHeight(height)),
                |spacing| wrap(ListMenuMessage::Spacing(spacing)),
            ),
            group: C::TITLE,
            checks: checks.collect(),
        })
    }

    /// The menu of a list without columns: every list's Row Height and Spacing.
    pub(crate) fn rows_menu<'a, M: Clone + 'a>(
        &self,
        view: View,
        wrap: impl Fn(ListMenuMessage<NoColumn>) -> M,
        on_set_open_menu: fn(Option<OpenMenu>) -> M,
        open_at: Option<Rectangle>,
    ) -> HeaderMenu<'a, M> {
        HeaderMenu {
            icon: "assets/icons/columns-3-cog.svg",
            label: "Row height and spacing",
            rows: MenuRows::ChoicesAndChecks {
                choices: self.choices(
                    |height| wrap(ListMenuMessage::RowHeight(height)),
                    |spacing| wrap(ListMenuMessage::Spacing(spacing)),
                ),
                group: "",
                checks: Vec::new(),
            },
            on_open_change: Box::new(move |bounds| {
                on_set_open_menu(bounds.map(|trigger_bounds| OpenMenu::CheckboxDropdown {
                    view,
                    trigger_bounds,
                }))
            }),
            open_at,
        }
    }

    /// The Row Height and the Spacing, which every list shares.
    pub(crate) fn choices<M>(
        &self,
        row_height: impl Fn(ListRowHeight) -> M,
        spacing: impl Fn(ListSpacing) -> M,
    ) -> Vec<MenuChoice<M>> {
        let heights = ListRowHeight::ALL.into_iter().map(|each| {
            (
                row_height(each),
                each.as_label().into(),
                each == self.row_height,
            )
        });
        let spacings = ListSpacing::ALL
            .into_iter()
            .map(|each| (spacing(each), each.as_label().into(), each == self.spacing));
        vec![
            MenuChoice {
                title: "Row Height in Every List",
                options: heights.collect(),
            },
            MenuChoice {
                title: "Spacing in Every List",
                options: spacings.collect(),
            },
        ]
    }
}
