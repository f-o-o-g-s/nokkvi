//! The row that stands over the rows it names: an album's header in the Queue
//! and in Songs, and an open album, artist, genre or playlist in its own view.
//!
//! Its cover, its name over a second line, and further facts at the far end
//! which leave first in a narrow list ([`TailRow`]). An open row has its
//! columns after those, where they stood when it was closed.

use iced::{Element, Length, Widget as _, widget::container};

use super::{
    library_row::RowNames,
    line_columns::LineColumns,
    one_line_row::{
        LineCell, NameLink, RowCover, RowSizes, cells_in_a_row, column_cells, index_cell,
    },
};
use crate::widgets::{
    link_text::LinkText,
    slot_list::{
        SLOT_LIST_SLOT_PADDING, SecondName, SlotListSlotStyle, slot_list_name, slot_list_text,
    },
    tail_row::TailRow,
    text_measure::{TextFace, text_width},
};

/// A header's cover and the room after it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HeaderSizes {
    pub cover: f32,
    pub gap: f32,
}

impl HeaderSizes {
    /// In a header `height` px tall, less a card's inset.
    pub(crate) fn of(height: f32) -> Self {
        Self {
            cover: (height - 12.0).max(32.0),
            gap: SLOT_LIST_SLOT_PADDING,
        }
    }
}

/// What a header says before its columns.
pub(crate) struct HeaderRow<'a, M> {
    /// What the Index column says.
    pub index: String,
    /// `None` without the Thumbnail column.
    pub cover: Option<RowCover<'a>>,
    pub names: RowNames<M>,
    /// Further facts, against the columns: "14 songs · 57m".
    pub note: Option<NameLink<M>>,
    /// Its shorter form, for a row without room for the whole.
    pub short_note: Option<NameLink<M>>,
}

/// The room a header's names keep before its note gives way: the wider one's
/// own width, or the least a one-line row's name gets where that is less.
fn names_least<M>(names: &RowNames<M>, sizes: &RowSizes) -> f32 {
    let bold = crate::theme::weighted_ui_font(iced::font::Weight::Bold);
    let name = text_width(&names.name.name, TextFace::new(sizes.title, bold));
    let second = TextFace::new(sizes.artist, crate::theme::ui_font());
    name.max(text_width(&names.second_text(), second))
        .min(RowSizes::title_least(sizes.title))
}

/// `row` with what `cell` says for each of `columns`, on the header's ground:
/// the content of its button. `sizes` are the letters and the cells of the rows
/// it stands among, `header` its cover's.
pub(crate) fn header_row<'a, C: Copy + PartialEq, M: Clone + 'static>(
    row: HeaderRow<'a, M>,
    columns: &LineColumns<C>,
    cell: impl FnMut(C) -> Option<LineCell<'a, M>>,
    sizes: &RowSizes,
    header: HeaderSizes,
    style: SlotListSlotStyle,
) -> Element<'a, M> {
    // Spacing the parts carry themselves: the row that lets the note give way
    // sets them edge to edge.
    let gap = |left: f32, right: f32| iced::Padding {
        left,
        right,
        ..iced::Padding::ZERO
    };
    let nothing = || iced::widget::Space::new().boxed();
    let least = names_least(&row.names, sizes);
    let cover = match row.cover {
        Some(cover) if columns.cover => container(cover.draw(header.cover))
            .padding(gap(0.0, header.gap))
            .boxed(),
        _ => nothing(),
    };
    let names = slot_list_name(row.names.into_text(sizes, true), SecondName::Under, style);
    let note = |note: NameLink<M>| {
        let text = match note.open {
            None => slot_list_text(note.name, sizes.small, style.subtext_color).boxed(),
            open => LinkText::new(note.name)
                .size(sizes.small)
                .color(style.subtext_color)
                .hover_color(style.hover_text_color)
                .font(crate::theme::ui_font())
                .on_press(open)
                .boxed(),
        };
        container(text)
            .padding(gap(SLOT_LIST_SLOT_PADDING, 0.0))
            .boxed()
    };
    let parts = TailRow::new(cover, names, row.note.map_or_else(nothing, note), least);
    let parts = match row.short_note {
        Some(short) => parts.short_tail(note(short)),
        None => parts,
    };
    let index = columns
        .index
        .map(|width| index_cell(row.index, width, sizes, sizes.small, style));
    let after = column_cells(columns, cell, sizes, sizes.small, style);
    let cells = index.into_iter().chain([parts.boxed()]).chain(after);
    container(cells_in_a_row(columns, cells))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(iced::Padding {
            top: 4.0,
            bottom: 4.0,
            ..iced::Padding::ZERO
        })
        .style(move |_theme| style.to_container_style())
        .boxed()
}

/// What a row shows once it is laid out, for the tests of every row.
#[cfg(test)]
pub(crate) mod shown {
    use iced::{
        Element, Rectangle, Size,
        advanced::{
            Layout, Widget as _,
            layout::Limits,
            widget::{Id, Operation, Tree, operation::Text},
        },
    };

    /// Collects every text and where it stands.
    #[derive(Default)]
    pub(crate) struct Texts(pub(crate) Vec<(String, Rectangle)>);

    impl Operation for Texts {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, text: &mut dyn Text) {
            self.0.push((text.text().to_string(), bounds));
        }
    }

    /// The texts of `row`, `width` by `height` px, from the left, and where
    /// each stands.
    pub(crate) fn texts<M>(
        mut row: Element<'_, M>,
        width: f32,
        height: f32,
        renderer: &iced::Renderer,
    ) -> Vec<(String, Rectangle)> {
        let mut tree = Tree::new(&row);
        tree.diff(&mut row);
        let size = Size::new(width, height);
        row.layout(&mut tree, renderer, &Limits::new(Size::ZERO, size));
        let layout = Layout::new(tree.size);
        let mut texts = Texts(Vec::new());
        let bounds = Rectangle::with_size(size);
        row.operate(&mut tree, layout, &bounds, renderer, &mut texts);
        texts.0
    }
}
