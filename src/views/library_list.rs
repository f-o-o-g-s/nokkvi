//! A library view's rows as a list: what every one of them does alike around
//! what its rows say. The list is measured once, its rows' sizes and columns
//! are worked out at that width, and each row becomes its button, with its menu
//! and its Select box.

use iced::{
    Alignment, Element, Length, Padding, Widget as _,
    widget::{Row, Space, container, responsive},
};

use super::{
    library_row::{LibraryCell, LibraryRows, Longest, RowTicks},
    line_columns::LineColumns,
    song_list_pane::SONG_ROW_COLUMN_SPACING,
};
use crate::{
    theme,
    widgets::{
        SlotListPageMessage, SlotListView,
        list_layout::ListViewport,
        list_view::{HeaderBuilder, list_view},
        slot_list::{
            RowChrome, SLOT_LIST_SELECT_WIDTH, SLOT_LIST_SLOT_PADDING, SlotHoverCallback,
            SlotListConfig, SlotListRowContext, SlotListSlotStyle, SlotRows, beside_select_column,
            highlight_only_slot_button, primary_slot_button, slot_list_background_container,
            slot_list_static_icon_color, slot_list_text, wrap_with_select_column_for,
        },
    },
};

/// What a click on a row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowPress {
    /// Plays or opens it, or takes the cursor there first (Stable Viewport).
    Plays,
    /// Takes the cursor there and nothing more: the Similar tab's.
    Marks,
    /// It is a button: the first click acts, wherever the cursor is.
    Acts,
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

impl ListLines {
    /// Where the covers of the rows under the open one start, or their names
    /// where they lead with a number: from the row's padding on.
    pub(crate) fn child_start(&self) -> f32 {
        let columns = &self.child_columns;
        let past = |column: Option<f32>| column.map_or(0.0, |it| it + SONG_ROW_COLUMN_SPACING);
        let number = columns.lead.filter(|_| !columns.cover);
        past(columns.index) + columns.indent + past(number)
    }
}

/// A line among the rows under an open one, on their ground and in their small
/// letters: a release type of an artist, a disc of an album. `before` fills
/// the room up to its name.
pub(crate) fn child_line<'a, M: 'a>(
    before: Element<'a, M>,
    name: String,
    note: Option<String>,
    letters: f32,
    style: SlotListSlotStyle,
) -> Element<'a, M> {
    let ink = slot_list_static_icon_color(style, theme::fg4(), 1.0);
    // The theme's border all but vanishes on a row's ground.
    let line = slot_list_static_icon_color(style, theme::fg4(), 0.35);
    let text = |text: String| slot_list_text(text, letters, ink).boxed();
    let rule = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style {
            background: Some(line.into()),
            ..Default::default()
        });
    let named = Row::<Element<'a, M>>::new()
        .push(text(name))
        .push(rule.boxed())
        .extend(note.map(text))
        .spacing(8.0)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .padding(Padding {
            // Where the hearts end.
            right: SLOT_LIST_SLOT_PADDING,
            ..Padding::ZERO
        });
    container(
        Row::<Element<'a, M>>::new()
            .push(before)
            .push(named.boxed())
            .align_y(Alignment::Center)
            .height(Length::Fill),
    )
    .style(move |_theme| style.to_container_style())
    .width(Length::Fill)
    .boxed()
}

/// The line over a disc of the open album: no row, so with nothing to press.
fn disc_line<'a, M: 'a>(
    disc: u32,
    lines: &ListLines,
    select: f32,
    chrome: &RowChrome,
) -> Element<'a, M> {
    let before = SLOT_LIST_SLOT_PADDING + lines.child_start();
    let line = child_line(
        Space::new().width(Length::Fixed(before)).boxed(),
        format!("Disc {disc}"),
        None,
        chrome.metrics.metadata_size,
        SlotListSlotStyle::for_slot(false, false, false, false, false, 1.0, 1),
    );
    let card = chrome.card_padding;
    container(line)
        .padding(Padding {
            left: card.left + select,
            ..card
        })
        .boxed()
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
        self.view_with(items, |_| RowPress::Plays, None, content, menu, |_| true)
    }

    /// The same, where a click may do less (`press`), album headers may stand
    /// over the rows (`headers`, asked for in `ListShape::albums`) and some
    /// rows take no tick (`ticks`).
    pub(crate) fn view_with<T: 'a>(
        self,
        items: impl SlotRows<T> + 'a,
        press: fn(&T) -> RowPress,
        headers: Option<Box<HeaderBuilder<'a, 'a, M>>>,
        content: impl Fn(&T, &ListLines, &SlotListRowContext) -> Element<'a, M> + 'a,
        menu: impl Fn(&T, Element<'a, M>, &SlotListRowContext) -> Element<'a, M> + 'a,
        ticks: fn(&T) -> bool,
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
                &|disc| disc_line(disc, &lines, select, &chrome),
                |item, ctx| {
                    let row = content(item, &lines, &ctx);
                    let button = match press(item) {
                        RowPress::Plays => {
                            primary_slot_button(row, &ctx, self.stable_viewport, self.on_list)
                        }
                        RowPress::Marks => highlight_only_slot_button(row, &ctx, self.on_list),
                        RowPress::Acts => primary_slot_button(row, &ctx, false, self.on_list),
                    };
                    let button = menu(item, button, &ctx);
                    if self.ticks.select && !ticks(item) {
                        return beside_select_column(button);
                    }
                    wrap_with_select_column_for(self.ticks.select, &ctx, self.on_list, button)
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
