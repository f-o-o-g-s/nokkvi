//! What the scrolling lists over paged library views (Songs, Albums, Artists)
//! are waiting for from the server (`update/list_loading.rs`).

use nokkvi_data::types::paged_buffer::PageSlot;

use crate::{View, app_message::Message};

/// One view's requests. The marks are for the list as it was when they were
/// made (its [`PageSlot`]): one that was replaced since has none of them.
#[derive(Debug, Clone, Copy, Default)]
pub struct ListAsks {
    /// Where the rows asked for last go. Out while the buffer is loading.
    pub out: Option<PageSlot>,
    /// A request for these rows failed at this `scroll_generation_id`: they
    /// are asked for again after the next scroll, not at once and for ever.
    pub failed: Option<(PageSlot, u64)>,
    /// A background reload came while rows were on their way: it runs once
    /// they are here, so it covers them.
    pub reload_waits: Option<PageSlot>,
}

/// Something done to a row that is not loaded yet: it runs once, when the row
/// is here.
#[derive(Debug, Clone)]
pub struct AwaitedRow {
    pub view: View,
    pub message: Message,
    /// The last row it needs, as the slot list counts them.
    pub row: usize,
    /// Where the cursor was: the user who moves it on has changed their mind.
    pub cursor: usize,
    /// The list it was meant for.
    pub list: PageSlot,
}

#[derive(Debug, Default)]
pub struct ListLoading {
    pub songs: ListAsks,
    pub albums: ListAsks,
    pub artists: ListAsks,
    pub awaited: Option<AwaitedRow>,
}
