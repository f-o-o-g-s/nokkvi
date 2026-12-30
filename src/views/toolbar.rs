//! What a page's toolbar shows of the app's state.
//!
//! Every list page has a `toolbar(..)` that builds its header from a small
//! struct, and its `view(..)` draws the header with the same function, so the
//! toolbar can also be drawn away from the page (a line it shares with the
//! navigation). What the page holds itself (sort, query, column toggles) it
//! reads off itself; the rest is here, with the room it is drawn in. [`ToolbarData`] serves most pages, and
//! the Queue, Playlists and Harbour add their own.
//!
//! `Nokkvi::*_toolbar_data` (`toolbar_view.rs`) fills them in. A total over
//! every row (a duration) is summed there, so whoever draws the toolbar asks
//! for its data, and a frame sums it once.

use iced::Rectangle;

use super::list_menu::{ListMenuMessage, ListToolbar};
use crate::widgets::{
    library_filter_trigger::LibraryPicker,
    view_header::{HeaderButton, ToolbarRoom},
};

/// The part every toolbar shares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolbarData {
    /// Where it is drawn: the page's own header, or its part of a line.
    pub room: ToolbarRoom,
    /// The loaded rows, after a search.
    pub shown: usize,
    /// Rows there are.
    pub total: usize,
    /// Whether `total` is the whole, or worth showing at all.
    pub counted: crate::widgets::view_header::Counted,
    /// The shown rows' total duration, on a view whose rows have one.
    pub duration_secs: Option<u64>,
    /// The page is in the split view's browsing panel: no Center on Playing
    /// (the narrow pane needs the room, and the queue's toolbar beside it has
    /// the button), no Roulette (a play there is an add to the queue, so the
    /// spin would append in silence) and on the Full toolbar no layout button
    /// ([`Self::layout_button`]).
    pub in_browsing_panel: bool,
    /// The columns button's bounds while its menu is open.
    pub columns_at: Option<Rectangle>,
    /// Whether the view is a list, and what every list is drawn with.
    pub list: ListToolbar,
    /// The library picker, on the one toolbar that carries it
    /// (`Nokkvi::library_picker`).
    pub library_picker: Option<LibraryPicker>,
    /// The "more" button's bounds while its menu is open (a toolbar on a line
    /// it shares with the tabs, folded).
    pub more_at: Option<Rectangle>,
    /// Whether the search holds a query or the keyboard: on a shared line the
    /// playlist's name gives it room.
    pub search_in_use: bool,
}

impl ToolbarData {
    /// The button that shows how the view is drawn and switches it, where this
    /// toolbar has one.
    pub(crate) fn layout_button<'a, C, M>(
        &self,
        wrap: impl Fn(ListMenuMessage<C>) -> M,
    ) -> Option<HeaderButton<'a, M>> {
        if self.in_browsing_panel {
            self.list.panel_button(self.room, wrap)
        } else {
            Some(self.list.button(wrap))
        }
    }
}
