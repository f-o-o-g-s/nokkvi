//! What the scrolling lists over paged library views (Songs, Albums, Artists)
//! are waiting for from the server (`update/list_loading.rs`).

use std::collections::VecDeque;

use nokkvi_data::types::paged_buffer::PageSlot;

use crate::{View, app_message::Message};

/// One view's requests. The marks are for the list as it was when they were
/// made (its [`PageSlot`]): one that was replaced since has none of them.
#[derive(Debug, Clone, Copy, Default)]
pub struct ListAsks {
    /// Where the rows asked for last go, `None` for a load of the list from its
    /// top. Out while the buffer is loading.
    pub out: Option<PageSlot>,
    /// A request for these rows failed at this `scroll_generation_id`: they
    /// are asked for again after the next scroll, not at once and for ever.
    pub failed: Option<(PageSlot, u64)>,
    /// A background reload came while rows were on their way: it runs once
    /// they are here, so it covers them.
    pub reload_waits: Option<PageSlot>,
    /// A background reload fell short of the rows on show and was asked for
    /// again: the next answer lands, however few rows it brings.
    pub asked_again: Option<PageSlot>,
    /// The sort, search or refresh that was to replace these rows failed. They
    /// stay on show, but the view asks for another list by now: the next
    /// request is for that one, from its top.
    pub outdated: Option<PageSlot>,
}

/// A row by what an album opening or closing above it leaves alone: its number
/// among the view's own rows (`ListLayout::own_row`), and how far under that
/// one it is when it is one of an open row's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ListPlace {
    pub own: usize,
    pub under: usize,
}

/// Where rows were dropped on the Queue, or in the playlist being edited, by
/// what no change to it renumbers. The rows can come seconds later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropPlace {
    /// The `entry_id`s from the row under the line on, none for a drop past
    /// the last one. The first that is still there has the rows above it.
    pub under: Vec<u64>,
    /// Dropped in the playlist being edited.
    pub in_editor: bool,
}

/// Something done to a row that is not loaded yet: it runs once, when the row
/// is here.
#[derive(Debug, Clone)]
pub struct AwaitedAct {
    pub message: Message,
    /// The last row it needs.
    pub needs: ListPlace,
    /// The row its click names, which has another number by the time it runs
    /// when an album above opened.
    pub clicked: Option<ListPlace>,
    /// Where a Shift click's range starts.
    pub anchor: Option<usize>,
    /// Where the row was dropped
    /// (`CrossPaneDragUi::pending_queue_insert_position`).
    pub insert_at: Option<DropPlace>,
}

/// What was done to rows of one list that are not loaded yet, in order, and
/// where the user was: one who moves on has changed their mind.
#[derive(Debug, Clone)]
pub struct AwaitedRows {
    pub view: View,
    pub acts: VecDeque<AwaitedAct>,
    pub cursor: ListPlace,
    /// The ticked rows, a plain click's marker not among them.
    pub ticks: Option<Vec<usize>>,
    /// The cursor or the ticks change now and that is no moving on.
    pub settles: bool,
    /// The list it was meant for.
    pub list: PageSlot,
}

#[derive(Debug, Default)]
pub struct ListLoading {
    pub songs: ListAsks,
    pub albums: ListAsks,
    pub artists: ListAsks,
    pub awaited: Option<AwaitedRows>,
}

impl ListLoading {
    /// The requests of a paged view; `None` for any other.
    pub fn asks_of(&mut self, view: Option<View>) -> Option<&mut ListAsks> {
        match view? {
            View::Songs => Some(&mut self.songs),
            View::Albums => Some(&mut self.albums),
            View::Artists => Some(&mut self.artists),
            View::Queue
            | View::Genres
            | View::Playlists
            | View::Radios
            | View::History
            | View::Stats
            | View::Harbour
            | View::Settings
            | View::PlaylistEditor => None,
        }
    }
}
