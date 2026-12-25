//! A library view's rows as a list: what every one of them does alike around
//! what its rows say. The list is measured once, its rows' sizes and columns
//! are worked out at that width, and each row becomes its button, with its menu
//! and its Select box.
#![allow(
    dead_code,
    reason = "the library views' lists take this up one view at a time; the first one removes this line"
)]

use iced::{Element, Widget as _, widget::responsive};

use super::{
    library_row::{LibraryCell, LibraryRows, Longest, RowTicks},
    line_columns::LineColumns,
};
use crate::widgets::{
    SlotListPageMessage, SlotListView,
    list_layout::ListViewport,
    list_view::{HeaderBuilder, list_view},
    slot_list::{
        RowChrome, SLOT_LIST_SELECT_WIDTH, SlotHoverCallback, SlotListConfig, SlotListRowContext,
        SlotRows, highlight_only_slot_button, primary_slot_button, slot_list_background_container,
        wrap_with_select_column_for,
    },
};

/// What a click on a row that is the cursor's already does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowPress {
    Plays,
    /// Nothing more than any other click: the Similar tab's.
    Marks,
}

/// The rows under an open one, as their columns are worked out.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ChildRows {
    /// Songs of one album, each with its track number: Songs' columns.
    Numbered(RowTicks),
    /// Rows with a cover: Albums' columns, or Songs' under a playlist.
    Covered(RowTicks),
}

impl ChildRows {
    /// The columns ticked for them, before their width has a say.
    pub(crate) fn ticks(&self) -> &RowTicks {
        match self {
            Self::Numbered(ticks) | Self::Covered(ticks) => ticks,
        }
    }
}

/// What the rows of one list are drawn with, at the width it has now.
pub(crate) struct ListLines {
    pub rows: LibraryRows,
    pub ticks: RowTicks,
    pub columns: LineColumns<LibraryCell>,
    pub child: ChildRows,
    pub child_columns: LineColumns<LibraryCell>,
}

/// A library view's list. `on_list` is its `SlotList` message.
pub(crate) struct LibraryListView<'a, M> {
    pub slot_list: &'a SlotListView,
    pub viewport: &'a ListViewport,
    pub config: SlotListConfig,
    /// Of a list as long as the server says, an open row's own not counted, so
    /// that opening one moves no column: [`Longest::of`] the layout and the
    /// loaded rows with its missing ones.
    pub longest: Longest,
    pub ticks: RowTicks,
    pub child: ChildRows,
    pub stable_viewport: bool,
    pub on_list: fn(SlotListPageMessage) -> M,
}

impl<'a, M: Clone + 'static> LibraryListView<'a, M> {
    /// The list of `items`, an open row's own among them. `content` is what a
    /// row says ([`LibraryRows::row`]), `menu` its button with its menu on it.
    pub(crate) fn view<T: 'a>(
        self,
        items: impl SlotRows<T> + 'a,
        content: impl Fn(&T, &ListLines, &SlotListRowContext) -> Element<'a, M> + 'a,
        menu: impl Fn(&T, Element<'a, M>, &SlotListRowContext) -> Element<'a, M> + 'a,
    ) -> Element<'a, M> {
        self.view_with(items, RowPress::Plays, None, content, menu)
    }

    /// The same, where a click may do less (`press`) and album headers may
    /// stand over the rows (`headers`, asked for in `ListShape::albums`).
    pub(crate) fn view_with<T: 'a>(
        self,
        items: impl SlotRows<T> + 'a,
        press: RowPress,
        headers: Option<Box<HeaderBuilder<'a, 'a, M>>>,
        content: impl Fn(&T, &ListLines, &SlotListRowContext) -> Element<'a, M> + 'a,
        menu: impl Fn(&T, Element<'a, M>, &SlotListRowContext) -> Element<'a, M> + 'a,
    ) -> Element<'a, M> {
        let layout = self.viewport.layout();
        let metrics = layout.metrics();
        let chrome = RowChrome::new(&self.config, metrics.letters);
        let rows = LibraryRows::new(&metrics, &chrome, &self.longest);
        let rows = if layout.grouped() {
            rows.under_headers()
        } else {
            rows
        };
        let select = if self.ticks.select {
            SLOT_LIST_SELECT_WIDTH
        } else {
            0.0
        };
        let beside = select + chrome.card_padding.x();
        let list = responsive(move |size| {
            let lines = self.lines(rows, size.width - beside);
            list_view(
                self.slot_list,
                self.viewport,
                &items,
                &self.config,
                select,
                self.on_list,
                SlotHoverCallback::for_slot_list(self.on_list),
                headers.as_deref(),
                |item, ctx| {
                    let row = content(item, &lines, &ctx);
                    let button = match press {
                        RowPress::Plays => {
                            primary_slot_button(row, &ctx, self.stable_viewport, self.on_list)
                        }
                        RowPress::Marks => highlight_only_slot_button(row, &ctx, self.on_list),
                    };
                    wrap_with_select_column_for(
                        self.ticks.select,
                        &ctx,
                        self.on_list,
                        menu(item, button, &ctx),
                    )
                },
            )
        });
        slot_list_background_container(list.boxed())
    }

    /// The columns of rows `width` px wide.
    fn lines(&self, rows: LibraryRows, width: f32) -> ListLines {
        let columns = rows.columns(width, &self.ticks);
        let numbered = matches!(self.child, ChildRows::Numbered(_));
        let child_columns = rows.child_columns(width, &columns, self.child.ticks(), numbered);
        ListLines {
            rows,
            ticks: self.ticks,
            columns,
            child: self.child,
            child_columns,
        }
    }
}
