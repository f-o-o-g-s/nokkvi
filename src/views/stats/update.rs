//! `StatsPage::update`: what a message changes on the page, and what it asks
//! of the root.

use super::{StatsAction, StatsMessage, StatsPage};
use crate::{state::StatsState, widgets::SlotListPageAction};

impl StatsPage {
    pub fn update(&mut self, message: StatsMessage, stats: &StatsState) -> StatsAction {
        match message {
            StatsMessage::SlotList(msg) => match self.common.handle(msg, stats.rows.len()) {
                SlotListPageAction::RefreshViewData => StatsAction::Refresh,
                SlotListPageAction::CenterOnPlaying => StatsAction::CenterOnPlaying,
                SlotListPageAction::ActivateCenter(_)
                | SlotListPageAction::AddCenterToQueue
                // There is nothing to search and no order to pick.
                | SlotListPageAction::SearchChanged(_)
                | SlotListPageAction::SortModeChanged(_)
                | SlotListPageAction::SortOrderChanged(_)
                | SlotListPageAction::None => StatsAction::None,
            },
            StatsMessage::ContextMenuAction(..)
            // Run at the root before the page sees them.
            | StatsMessage::List(_)
            | StatsMessage::SetOpenMenu(_)
            | StatsMessage::ArtworkColumnDrag(_)
            | StatsMessage::ArtworkColumnVerticalDrag(_) => StatsAction::None,
        }
    }
}
