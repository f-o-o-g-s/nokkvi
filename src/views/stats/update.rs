//! `StatsPage::update`: what a message changes on the page, and what it asks
//! of the root.

use super::{StatsAction, StatsMessage, StatsPage};
use crate::{
    state::{StatsRow, StatsState},
    widgets::{SlotListPageAction, SlotListPageMessage, context_menu::LibraryContextEntry},
};

impl StatsPage {
    pub fn update(&mut self, message: StatsMessage, stats: &mut StatsState) -> StatsAction {
        match message {
            StatsMessage::SlotList(msg) => {
                let Some(msg) = heard(msg, stats) else {
                    return StatsAction::None;
                };
                let total = stats.rows.len();
                match self.common.handle(msg, total) {
                    SlotListPageAction::RefreshViewData => StatsAction::Refresh,
                    SlotListPageAction::CenterOnPlaying => StatsAction::CenterOnPlaying,
                    SlotListPageAction::ActivateCenter(_) => (self.common)
                        .get_center_item_index(total)
                        .map_or(StatsAction::None, StatsAction::Activate),
                    SlotListPageAction::AddCenterToQueue => (self.common)
                        .get_center_item_index(total)
                        .map_or(StatsAction::None, |row| {
                            StatsAction::Menu(row, LibraryContextEntry::AddToQueue)
                        }),
                    // There is nothing to search and no order to pick.
                    SlotListPageAction::SearchChanged(_)
                    | SlotListPageAction::SortModeChanged(_)
                    | SlotListPageAction::SortOrderChanged(_)
                    | SlotListPageAction::None => StatsAction::None,
                }
            }
            StatsMessage::PressPeriod(pick) => StatsAction::PressPeriod(pick),
            StatsMessage::PressTile(tile) => StatsAction::PressTile(tile),
            StatsMessage::PressBar(bar) => StatsAction::PressBar(bar),
            StatsMessage::PointBar(bar) => {
                stats.pointed = bar;
                StatsAction::None
            }
            StatsMessage::PickTab(tab) => StatsAction::PickTab(tab),
            StatsMessage::PressHour(hour) => StatsAction::PressHour(hour),
            StatsMessage::PointHour(hour) => {
                stats.hour_pointed = hour;
                StatsAction::None
            }
            StatsMessage::YourYear => StatsAction::YourYear,
            StatsMessage::PickSource(source) => StatsAction::PickSource(source),
            StatsMessage::ContextMenuAction(row, entry) => StatsAction::Menu(row, entry),
            // Run at the root before the page sees them.
            StatsMessage::List(_)
            | StatsMessage::SetOpenMenu(_)
            | StatsMessage::ArtworkColumnDrag(_)
            | StatsMessage::ArtworkColumnVerticalDrag(_) => StatsAction::None,
        }
    }
}

/// What the page's list hears of `msg`: its rows are of many kinds, so none
/// are picked together, and a click on a row's bare ground only puts the
/// cursor there.
fn heard(msg: SlotListPageMessage, stats: &StatsState) -> Option<SlotListPageMessage> {
    let there = |row| SlotListPageMessage::SetOffset(row, iced::keyboard::Modifiers::default());
    match msg {
        SlotListPageMessage::SetOffset(row, _) => Some(there(row)),
        SlotListPageMessage::ClickPlay(row) => match stats.rows.get(row)? {
            StatsRow::Top(_)
            | StatsRow::ShowMore
            | StatsRow::NewArtist(_)
            | StatsRow::Skipped(_)
            | StatsRow::ClearRecord => Some(SlotListPageMessage::ClickPlay(row)),
            StatsRow::Period
            | StatsRow::Tiles
            | StatsRow::Chart
            | StatsRow::MostPlayed
            | StatsRow::Note(_)
            | StatsRow::Hours
            | StatsRow::NewArtists
            | StatsRow::Record
            | StatsRow::MostSkipped => Some(there(row)),
        },
        SlotListPageMessage::SelectRange(..)
        | SlotListPageMessage::SelectionToggle(_)
        | SlotListPageMessage::SelectAllToggle => None,
        msg => Some(msg),
    }
}
