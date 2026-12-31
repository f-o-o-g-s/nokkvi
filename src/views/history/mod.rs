//! The History view: every play the server has logged, newest first, under the
//! day it was played.
//!
//! - `mod.rs`: the page, its messages and actions, its columns
//! - `update.rs`: `HistoryPage::update`
//! - `view.rs`: toolbar, artwork panel, the rows as slots
//! - `list.rs`: the rows as a scrolling list, and a day's line in both
//!
//! The rows are worked out ahead, in `state::HistoryState`, so a search or a
//! fold is a change of state and `view` only draws.

use std::collections::HashMap;

use iced::widget::image;
use nokkvi_data::types::{
    day_picker::{DayPickerMessage, Month},
    history::{Day, HistorySource},
    list_columns::{HistoryListColumn, LibraryListColumn as _},
    name_set::NameSet,
};

use super::list_menu::ListMenuMessage;
use crate::{
    app_message::Message,
    widgets::{SlotListPageMessage, SlotListPageState, view_header::SortMode},
};

mod list;
mod update;
mod view;

pub(crate) use update::batch_item;
#[cfg(test)]
pub(crate) use view::calendar;
pub(crate) use view::listens_trouble;
pub(in crate::views) use view::panel_text;
#[cfg(test)]
pub(crate) use view::plays_of_bar;

#[derive(Debug)]
pub struct HistoryPage {
    pub common: SlotListPageState,
    pub column_visibility: HistoryColumnVisibility,
    /// The columns of the view drawn as a list, which are its own.
    pub list_columns: NameSet,
}

super::define_view_columns! {
    HistoryColumn => HistoryColumnVisibility {
        Select("Select"): select = false => set_history_show_select @ history_show_select,
        Time("Time Played"): time = true => set_history_show_time @ history_show_time,
        Thumbnail("Thumbnail"): thumbnail = true => set_history_show_thumbnail @ history_show_thumbnail,
        Stars("Stars"): stars = false => set_history_show_stars @ history_show_stars,
        Album("Album"): album = false => set_history_show_album @ history_show_album,
        Genre("Genre"): genre = false => set_history_show_genre @ history_show_genre,
        Duration("Duration"): duration = true => set_history_show_duration @ history_show_duration,
        Plays("Plays"): plays = false => set_history_show_plays @ history_show_plays,
        Love("Love"): love = true => set_history_show_love @ history_show_love,
        // No column: a choice of its own in the menu (`HistoryPage::menu`).
        Runs("Album Runs"): runs = false => set_history_show_runs @ history_show_runs,
    }
}

/// What the toolbar shows besides every toolbar's part.
#[derive(Debug, Clone, Copy)]
pub struct HistoryToolbarData<'a> {
    pub base: super::ToolbarData,
    /// The menu open now, for the calendar's.
    pub open_menu: Option<&'a crate::app_message::OpenMenu>,
    /// The first and the last day with plays on show.
    pub days: Option<(Day, Day)>,
    /// The day the rows on screen are of.
    pub day_shown: Option<Day>,
    /// Whose log is on show; `None` where there is only the server's.
    pub source: Option<HistorySource>,
    /// All of that log is held.
    pub whole: bool,
}

pub struct HistoryViewData<'a> {
    /// The columns its rows show now as a list, `None` while the view is in
    /// slots (`Nokkvi::list_ticks`).
    pub(crate) columns: Option<super::library_row::RowTicks>,
    pub history: &'a crate::state::HistoryState,
    pub album_art: &'a HashMap<String, image::Handle>,
    pub placeholders: &'a HashMap<String, crate::state::Placeholder>,
    pub large_artwork: &'a HashMap<String, image::Handle>,
    pub chrome: crate::widgets::slot_list::SlotListChrome,
    pub modifiers: iced::keyboard::Modifiers,
    pub stable_viewport: bool,
    pub bleed: crate::widgets::base_slot_list_layout::ArtworkBleed,
    pub menus: crate::widgets::context_menu::RowMenus<'a>,
    /// The user picked ListenBrainz's plays, whichever are on show.
    pub listens_picked: bool,
}

#[derive(Debug, Clone)]
pub enum HistoryMessage {
    SlotList(SlotListPageMessage),
    ClickSetRating(usize, usize),
    ClickToggleStar(usize),
    /// Run a menu entry on this row: a click on its title, or a key.
    ContextMenuAction(usize, crate::widgets::context_menu::LibraryContextEntry),
    /// Picked in the open row menu: for the row it hangs from by now, which
    /// need not be the number it had when it was drawn. Turned into the one
    /// above at the root.
    MenuPick(crate::widgets::context_menu::LibraryContextEntry),
    /// A click on the chevron of the day heading at this row.
    ToggleSection(usize),
    /// Shift+Enter: fold or unfold the day the cursor is in.
    ExpandCenter,
    RefreshArtwork(String),
    NavigateAndExpandAlbum(String),
    NavigateAndExpandArtist(String),
    NavigateAndExpandGenre(String),
    /// Take Show Plays' filter off: everything again.
    ShowAllPlays,
    /// Albums Played in a Row: one row for them, or a row each.
    ShowRuns(bool),
    ToggleColumnVisible(HistoryColumn),
    /// Whose log to show: run at the root.
    PickSource(HistorySource),
    /// The layout button, or a pick in the list's menu: run at the root
    /// (`Nokkvi::handle_list_menu`).
    List(ListMenuMessage<HistoryListColumn>),
    /// The calendar's own presses and keys: run at the root
    /// (`Nokkvi::handle_day_picker`), as the two after it are.
    DayPicker(DayPickerMessage),
    /// The calendar wants the plays of a month.
    CountMonth(Month),
    /// A day was taken in the calendar.
    JumpToDay(Day),
    // Run at the root (`dispatch_view_chrome`).
    SetOpenMenu(Option<crate::app_message::OpenMenu>),
    ArtworkColumnDrag(crate::widgets::artwork_split_handle::DragEvent),
    ArtworkColumnVerticalDrag(crate::widgets::artwork_split_handle::DragEvent),
}

#[derive(Debug, Clone)]
pub enum HistoryAction {
    /// Play the plays on show from this row down (`true`: shuffled once).
    PlayFrom(usize, bool),
    /// Enter on ticked rows.
    PlaySelection(nokkvi_data::types::batch::BatchPayload, bool),
    ToggleDay(Day),
    /// Open or close the run at this row.
    ToggleRun(usize),
    /// Play the run at this row from its first play on (`true`: shuffled once).
    PlayRun(usize, bool),
    /// The rows acted on have no file left to play; the words that say so.
    FilesGone(String),
    CopyText(String),
    Row(crate::views::RowAction),
    /// Add the songs to the queue and say how many more the library lacks.
    AddWithout(nokkvi_data::types::batch::BatchPayload, usize),
    Common(crate::views::CommonViewAction),
    ToggleStar(String, bool),
    SetRating(String, usize),
    /// The cursor or the slots moved; with the key of the cover to show large,
    /// if the row has one.
    CursorMoved(Option<String>),
    RefreshArtwork(String),
    ColumnVisibilityChanged(HistoryColumn, bool),
    None,
}

impl Default for HistoryPage {
    fn default() -> Self {
        Self {
            // The order is fixed and never read off the page.
            common: SlotListPageState::new(SortMode::RecentlyPlayed, false),
            column_visibility: HistoryColumnVisibility::default(),
            list_columns: HistoryListColumn::starting(),
        }
    }
}

impl HistoryPage {
    pub fn new() -> Self {
        Self::default()
    }
}

impl super::ViewPage for HistoryPage {
    fn common(&self) -> &SlotListPageState {
        &self.common
    }
    fn common_mut(&mut self) -> &mut SlotListPageState {
        &mut self.common
    }

    fn search_input_id(&self) -> &'static str {
        super::HISTORY_SEARCH_ID
    }

    // Newest first, always.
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
        Some(Message::LoadHistory)
    }
    fn expand_center_message(&self) -> Option<Message> {
        Some(Message::History(HistoryMessage::ExpandCenter))
    }

    fn synth_set_offset_message(&self, offset: usize) -> Option<Message> {
        Some(self.slot_list_message(SlotListPageMessage::SetOffset(
            offset,
            iced::keyboard::Modifiers::default(),
        )))
    }

    fn slot_list_message(&self, msg: SlotListPageMessage) -> Message {
        Message::History(HistoryMessage::SlotList(msg))
    }

    fn uses_horizontal_artwork_column(&self) -> bool {
        true
    }
}
