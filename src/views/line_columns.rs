//! Which columns a one-line row has room for, for every list that draws one
//! (Queue, Songs, Albums and the rest).
//!
//! A view says what it would show ([`LineLead`], and its [`LineColumn`]s in the
//! order they stand) and [`LineColumns::fit`] decides from the row's own width,
//! so every row of a list shows the same. Each column keeps the width it is
//! given; the title and the name after it share what is left.

use super::{one_line_row::RowSizes, song_list_pane::SONG_ROW_COLUMN_SPACING};
use crate::widgets::slot_list::SLOT_LIST_SLOT_PADDING;

/// The row's right edge, and beside a column that brings room of its own.
const RIGHT_PADDING: f32 = 12.0;
const RIGHT_PADDING_BESIDE_ROOM: f32 = 4.0;

/// A column after a one-line row's title. [`RowSizes`] makes them: a
/// `name`, `figures`, `stars` or a `heart`, each at the width it needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LineColumn<C> {
    pub id: C,
    pub width: f32,
    /// Its turn to step aside for the title, the lowest first; `None` stays.
    pub leaves: Option<u8>,
    /// It has room of its own around what it shows, so the row's edge adds
    /// less after it (the heart).
    pub roomy: bool,
}

impl<C> LineColumn<C> {
    /// The column steps aside as the `turn`th.
    pub(crate) fn leaving(self, turn: u8) -> Self {
        Self {
            leaves: Some(turn),
            ..self
        }
    }
}

/// What stands before a one-line row's title, each at its width, `None` for
/// what is not ticked.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct LineLead {
    /// Room before the cover or the number, after the index: a row under an
    /// open parent is pushed in by it.
    pub indent: f32,
    pub index: Option<f32>,
    pub cover: Option<f32>,
    /// A number that stands where no cover does.
    pub number: Option<f32>,
}

/// The columns a one-line row shows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LineColumns<C> {
    pub indent: f32,
    pub index: Option<f32>,
    /// The cover, or the number in its place.
    pub lead: Option<f32>,
    /// `lead` is a cover's, so a row without a number keeps its room and every
    /// title starts on one edge.
    pub cover: bool,
    /// Those after the title, from the left.
    pub after: Vec<LineColumn<C>>,
    /// None had to step aside.
    pub whole: bool,
}

impl<C> LineColumns<C> {
    /// A cover, where `cover`, and nothing after the name: an album's header.
    pub(crate) fn bare(cover: bool) -> Self {
        Self {
            indent: 0.0,
            index: None,
            lead: None,
            cover,
            after: Vec::new(),
            whole: true,
        }
    }
}

impl<C: Copy + PartialEq> LineColumns<C> {
    /// What a row `width` px wide shows of `lead` and `after`. While the title
    /// has less than [`RowSizes::title_least`], the columns that may step
    /// aside do, one by one in their turn. The one the list is `sorted` by goes
    /// last, and stays with less room for the title. In a sliver the index and
    /// then the cover follow.
    pub(crate) fn fit(
        width: f32,
        sizes: &RowSizes,
        lead: LineLead,
        after: impl IntoIterator<Item = LineColumn<C>>,
        sorted: Option<C>,
    ) -> Self {
        let mut columns = Self {
            indent: lead.indent,
            index: lead.index,
            lead: lead.cover.or(lead.number),
            cover: lead.cover.is_some(),
            after: after.into_iter().collect(),
            whole: true,
        };
        let mut turns: Vec<_> = columns
            .after
            .iter()
            .filter_map(|column| {
                let sorted = Some(column.id) == sorted;
                Some((sorted, column.leaves?, column.id))
            })
            .collect();
        turns.sort_by_key(|(sorted, turn, _)| (*sorted, *turn));
        for (sorted, _, id) in turns {
            let least = if sorted {
                RowSizes::title_least_beside_sorted(sizes.title)
            } else {
                RowSizes::title_least(sizes.title)
            };
            if columns.title_room(width) >= least {
                break;
            }
            columns.after.retain(|column| column.id != id);
            columns.whole = false;
        }
        if columns.title_room(width) < RowSizes::artist_least(sizes.artist) {
            columns.index = None;
        }
        if columns.title_room(width) < RowSizes::artist_least(sizes.artist) && columns.cover {
            columns.cover = false;
            columns.lead = lead.number;
        }
        columns
    }

    /// Whether `id`'s column is there.
    pub(crate) fn shows(&self, id: C) -> bool {
        self.after.iter().any(|column| column.id == id)
    }

    /// The width `id`'s column has, `None` when it is not there.
    #[cfg(test)]
    pub(crate) fn width_of(&self, id: C) -> Option<f32> {
        let column = self.after.iter().find(|column| column.id == id);
        column.map(|column| column.width)
    }

    /// The row's right edge.
    pub(crate) fn right_padding(&self) -> f32 {
        match self.after.last() {
            Some(column) if column.roomy => RIGHT_PADDING_BESIDE_ROOM,
            _ => RIGHT_PADDING,
        }
    }

    /// What the title and the name after it share in a row `width` px wide.
    pub(crate) fn title_room(&self, width: f32) -> f32 {
        let columns: f32 = [self.index, self.lead]
            .into_iter()
            .flatten()
            .chain(self.after.iter().map(|column| column.width))
            .map(|column| column + SONG_ROW_COLUMN_SPACING)
            .sum();
        width - SLOT_LIST_SLOT_PADDING - self.indent - self.right_padding() - columns
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::slot_list::SlotListRowMetrics;

    /// One-line rows at Compact.
    fn sizes() -> RowSizes {
        RowSizes::new(28.0, &SlotListRowMetrics::from_row(50.0), false)
    }

    fn column(id: char, leaves: Option<u8>) -> LineColumn<char> {
        LineColumn {
            id,
            width: 50.0,
            leaves,
            roomy: id == 'h',
        }
    }

    fn lead() -> LineLead {
        LineLead {
            indent: 0.0,
            index: Some(20.0),
            cover: Some(22.0),
            number: Some(18.0),
        }
    }

    /// `a` and `b` step aside, `b` first; `t` and the heart stay.
    fn at(width: f32, lead: LineLead, sorted: Option<char>) -> LineColumns<char> {
        let after = [('a', Some(7)), ('b', Some(3)), ('t', None), ('h', None)];
        let after = after.map(|(id, leaves)| column(id, leaves));
        LineColumns::fit(width, &sizes(), lead, after, sorted)
    }

    /// Every state a row goes through as it narrows a pixel at a time.
    fn narrowing(lead: LineLead, sorted: Option<char>) -> Vec<String> {
        let mut states: Vec<String> = (50..1000)
            .rev()
            .map(|width| {
                let columns = at(width as f32, lead, sorted);
                let mut state = String::new();
                state.push_str(columns.index.map_or("", |_| "#"));
                state.push_str(match (columns.cover, columns.lead) {
                    (true, _) => "c",
                    (false, Some(_)) => "n",
                    (false, None) => "",
                });
                state.extend(columns.after.iter().map(|column| column.id));
                state
            })
            .collect();
        states.dedup();
        states
    }

    /// They leave by their turn and not by their place, the sorted one last;
    /// the index and the cover follow, a number takes the cover's place, and
    /// what has no turn stays.
    #[test]
    fn columns_leave_in_their_turn() {
        assert_eq!(
            narrowing(lead(), None),
            ["#cabth", "#cath", "#cth", "cth", "nth"]
        );
        assert_eq!(
            narrowing(lead(), Some('b')),
            ["#cabth", "#cbth", "#cth", "cth", "nth"]
        );
        // A sort by a column that never leaves, or isn't there, changes nothing.
        for sorted in ['t', 'x'] {
            assert_eq!(narrowing(lead(), Some(sorted)), narrowing(lead(), None));
        }
        let bare = LineLead {
            index: None,
            number: None,
            ..lead()
        };
        assert_eq!(narrowing(bare, None), ["cabth", "cath", "cth", "th"]);
    }

    /// A row under an open parent has that much less, and nothing else differs.
    #[test]
    fn an_indent_narrows_the_row() {
        let indented = LineLead {
            indent: 30.0,
            ..lead()
        };
        for width in 200..900 {
            let width = width as f32;
            let (inner, plain) = (at(width + 30.0, indented, None), at(width, lead(), None));
            assert_eq!(inner.title_room(width + 30.0), plain.title_room(width));
            assert_eq!(inner.after, plain.after, "{width}");
        }
    }

    /// The row's edge is nearer after a column with room of its own.
    #[test]
    fn the_right_edge_follows_the_last_column() {
        let sizes = sizes();
        let ends_in = |id: char| {
            let after = [column(id, None)];
            LineColumns::fit(500.0, &sizes, LineLead::default(), after, None).right_padding()
        };
        assert_eq!((ends_in('t'), ends_in('h')), (12.0, 4.0));
        let none: [LineColumn<char>; 0] = [];
        let bare = LineColumns::fit(500.0, &sizes, LineLead::default(), none, None);
        assert_eq!(bare.right_padding(), 12.0);
    }
}
