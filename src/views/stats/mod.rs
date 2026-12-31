//! The Stats view: what the plays the server has logged add up to over a
//! week, a month, a year or all of the log.
//!
//! - `mod.rs`: the page, its messages and actions
//! - `update.rs`: `StatsPage::update`
//! - `view.rs`: toolbar, artwork panel, the states without numbers
//! - `page.rs`: the rows, in the sizes of `sizes.rs`
//!
//! The page is a list whose rows have a height each (`state::StatsRow`), and
//! its numbers are worked out ahead (`Nokkvi::settle_stats`), so `view` only
//! draws.

use std::collections::HashMap;

use iced::widget::image;
use nokkvi_data::types::history::Day;

use super::list_menu::{ListMenuMessage, NoColumn};
use crate::{
    app_message::Message,
    widgets::{SlotListPageMessage, SlotListPageState, view_header::SortMode},
};

mod page;
mod sizes;
mod update;
mod view;

pub(crate) use page::PeriodBar;
#[cfg(test)]
pub(crate) use page::top_entries;
pub(crate) use sizes::StatsSizes;
pub(crate) use view::span_menu;

#[derive(Debug)]
pub struct StatsPage {
    pub common: SlotListPageState,
}

pub struct StatsViewData<'a> {
    pub stats: &'a crate::state::StatsState,
    pub history: &'a crate::state::HistoryState,
    pub album_art: &'a HashMap<String, image::Handle>,
    pub placeholders: &'a HashMap<String, crate::state::Placeholder>,
    pub large_artwork: &'a HashMap<String, image::Handle>,
    pub chrome: crate::widgets::slot_list::SlotListChrome,
    pub modifiers: iced::keyboard::Modifiers,
    pub stable_viewport: bool,
    pub bleed: crate::widgets::base_slot_list_layout::ArtworkBleed,
    pub menus: crate::widgets::context_menu::RowMenus<'a>,
    /// The setting behind nokkvi's own play record is on.
    pub keeps_record: bool,
}

pub struct StatsToolbarData<'a> {
    pub base: super::ToolbarData,
    /// The menu open now, for the calendar's.
    pub open_menu: Option<&'a crate::app_message::OpenMenu>,
    /// The first and the last day a span can have; `None` with ListenBrainz's
    /// counts, which come for its own periods alone.
    pub days: Option<(Day, Day)>,
    /// The span on show.
    pub span: Option<(Day, Day)>,
    /// The plays on show and the other ones to pick; `None` where there is one
    /// source alone.
    pub source: Option<nokkvi_data::types::history::HistorySource>,
    pub your_year: Option<i32>,
}

/// An artist of the lists, on the way to where their songs are.
#[derive(Debug, Clone)]
pub struct FoundArtist {
    pub id: String,
    pub name: String,
    /// Where Escape comes back to.
    pub stop: crate::state::StopKey,
    /// The Artists view has them.
    pub is_listed: bool,
}

/// An artist or an album whose love and rating nothing here knows yet.
#[derive(Debug, Clone)]
pub struct UnreadItem {
    pub kind: nokkvi_data::types::ItemKind,
    pub id: String,
    pub name: String,
    /// The artist of an album, and their id where it is known.
    pub artist: String,
    pub artist_id: Option<String>,
}

/// What the Stats page sends.
#[derive(Debug, Clone)]
pub enum StatsMessage {
    /// What the calendar of the toolbar sends.
    DayPicker(nokkvi_data::types::day_picker::DayPickerMessage),
    /// The calendar wants this month's plays.
    CountMonth(nokkvi_data::types::day_picker::Month),
    /// Both ends of a span were picked in it.
    ShowDays(Day, Day),
    SlotList(SlotListPageMessage),
    /// A button of the period bar.
    PressPeriod(crate::state::PeriodPick),
    PressTile(crate::state::Tile),
    PressBar(usize),
    /// The pointer came over this bar, or left them.
    PointBar(Option<usize>),
    PickTab(crate::state::TopTab),
    /// `weekday * 24 + hour` of the grid.
    PressHour(usize),
    PointHour(Option<usize>),
    /// Open the recap on offer.
    YourYear,
    /// An artist was looked up on the server.
    OpenArtist(FoundArtist),
    /// Whether an artist or an album is loved and how it is rated, for the key
    /// pressed on it; `None` where the server didn't say.
    MarkRead(UnreadItem, Option<crate::state::Mark>),
    /// The source picked in the menu, the History's too.
    PickSource(nokkvi_data::types::history::HistorySource),
    /// Run a menu entry on this row.
    ContextMenuAction(usize, crate::widgets::context_menu::LibraryContextEntry),
    /// A pick in the menu of the rows: run at the root
    /// (`Nokkvi::handle_list_menu`).
    List(ListMenuMessage<NoColumn>),
    // Run at the root (`dispatch_view_chrome`).
    SetOpenMenu(Option<crate::app_message::OpenMenu>),
    ArtworkColumnDrag(crate::widgets::artwork_split_handle::DragEvent),
    ArtworkColumnVerticalDrag(crate::widgets::artwork_split_handle::DragEvent),
}

#[derive(Debug, Clone)]
pub enum StatsAction {
    DayPicker(nokkvi_data::types::day_picker::DayPickerMessage),
    CountMonth(nokkvi_data::types::day_picker::Month),
    ShowDays(Day, Day),
    /// Read the log again.
    Refresh,
    CenterOnPlaying,
    PressPeriod(crate::state::PeriodPick),
    PressTile(crate::state::Tile),
    PressBar(usize),
    PickTab(crate::state::TopTab),
    PressHour(usize),
    YourYear,
    OpenArtist(FoundArtist),
    MarkRead(UnreadItem, Option<crate::state::Mark>),
    PickSource(nokkvi_data::types::history::HistorySource),
    /// Enter on this row, or a click on the one the cursor is on.
    Activate(usize),
    /// Run a menu entry on this row.
    Menu(usize, crate::widgets::context_menu::LibraryContextEntry),
    None,
}

impl Default for StatsPage {
    fn default() -> Self {
        Self {
            // There is no order to pick, and it is never read off the page.
            common: SlotListPageState::new(SortMode::MostPlayed, false),
        }
    }
}

impl super::ViewPage for StatsPage {
    fn common(&self) -> &SlotListPageState {
        &self.common
    }
    fn common_mut(&mut self) -> &mut SlotListPageState {
        &mut self.common
    }

    // No field has it: there is nothing to search.
    fn search_input_id(&self) -> &'static str {
        super::STATS_SEARCH_ID
    }

    fn sort_mode_options(&self) -> Option<&'static [SortMode]> {
        None
    }
    fn sort_mode_selected_message(&self, _mode: SortMode) -> Option<Message> {
        None
    }
    fn toggle_sort_order_message(&self) -> Message {
        Message::NoOp
    }

    fn add_to_queue_message(&self) -> Option<Message> {
        Some(self.slot_list_message(SlotListPageMessage::AddCenterToQueue))
    }
    fn reload_message(&self) -> Option<Message> {
        Some(self.slot_list_message(SlotListPageMessage::RefreshViewData))
    }

    fn synth_set_offset_message(&self, offset: usize) -> Option<Message> {
        Some(self.slot_list_message(SlotListPageMessage::SetOffset(
            offset,
            iced::keyboard::Modifiers::default(),
        )))
    }

    fn slot_list_message(&self, msg: SlotListPageMessage) -> Message {
        Message::Stats(StatsMessage::SlotList(msg))
    }

    fn uses_horizontal_artwork_column(&self) -> bool {
        true
    }
}
