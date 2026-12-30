//! `HistoryPage::update`: what a message changes on the page, and what it asks
//! of the root.

use nokkvi_data::types::{batch::BatchItem, history_rows::HistoryRow};

use super::{
    super::{
        CommonViewAction,
        row_menu::{MenuRow, RowAction, SongRow, batch_payload, row_action},
    },
    HistoryAction, HistoryMessage, HistoryPage,
};
use crate::{
    state::HistoryState,
    widgets::{SlotListPageAction, SlotListPageMessage, context_menu::LibraryContextEntry},
};

impl HistoryPage {
    pub fn update(&mut self, message: HistoryMessage, history: &HistoryState) -> HistoryAction {
        let total = history.rows.len();
        match message {
            HistoryMessage::SlotList(msg) => {
                let moves = matches!(
                    msg,
                    SlotListPageMessage::NavigateUp
                        | SlotListPageMessage::NavigateDown
                        | SlotListPageMessage::SetOffset(_, _)
                );
                match self.common.handle(msg, total) {
                    SlotListPageAction::ActivateCenter(force) => self.activate(force, history),
                    SlotListPageAction::AddCenterToQueue => {
                        let targets = self.common.get_queue_target_indices(total);
                        batch_payload(&played_rows(history, targets))
                            .map_or(HistoryAction::None, |payload| {
                                HistoryAction::Row(RowAction::AddToQueue(payload))
                            })
                    }
                    SlotListPageAction::SearchChanged(_) => {
                        HistoryAction::Common(CommonViewAction::SearchChanged)
                    }
                    SlotListPageAction::RefreshViewData => {
                        HistoryAction::Common(CommonViewAction::RefreshViewData)
                    }
                    SlotListPageAction::CenterOnPlaying => {
                        HistoryAction::Common(CommonViewAction::CenterOnPlaying)
                    }
                    SlotListPageAction::None if moves => self.cover_at_the_cursor(history),
                    // The order is fixed.
                    SlotListPageAction::SortModeChanged(_)
                    | SlotListPageAction::SortOrderChanged(_)
                    | SlotListPageAction::None => HistoryAction::None,
                }
            }
            HistoryMessage::ClickSetRating(index, star) => {
                history.song_at(index).map_or(HistoryAction::None, |song| {
                    let current = song.song.rating.unwrap_or(0) as usize;
                    let rating =
                        nokkvi_data::utils::formatters::compute_rating_toggle(current, star);
                    HistoryAction::SetRating(song.song.id.clone(), rating)
                })
            }
            HistoryMessage::ClickToggleStar(index) => {
                history.song_at(index).map_or(HistoryAction::None, |song| {
                    HistoryAction::ToggleStar(song.song.id.clone(), !song.song.starred)
                })
            }
            HistoryMessage::ContextMenuAction(clicked, entry) => {
                self.context_menu_action(clicked, entry, history)
            }
            HistoryMessage::ToggleSection(index) => toggle_day_at(history, index),
            HistoryMessage::ExpandCenter => (self.common.get_center_item_index(total))
                .map_or(HistoryAction::None, |index| toggle_day_at(history, index)),
            HistoryMessage::RefreshArtwork(key) => HistoryAction::RefreshArtwork(key),
            HistoryMessage::NavigateAndExpandAlbum(id) => {
                HistoryAction::Common(CommonViewAction::NavigateAndExpandAlbum(id))
            }
            HistoryMessage::NavigateAndExpandArtist(id) => {
                HistoryAction::Common(CommonViewAction::NavigateAndExpandArtist(id))
            }
            HistoryMessage::NavigateAndExpandGenre(genre) => {
                HistoryAction::Common(CommonViewAction::NavigateAndExpandGenre(genre))
            }
            HistoryMessage::ToggleColumnVisible(column) => {
                let shown = self.column_visibility.toggle(column);
                HistoryAction::ColumnVisibilityChanged(column, shown)
            }
            // Run at the root before the page sees them.
            HistoryMessage::SetOpenMenu(_)
            | HistoryMessage::List(_)
            | HistoryMessage::DayPicker(_)
            | HistoryMessage::CountMonth(_)
            | HistoryMessage::JumpToDay(_)
            | HistoryMessage::ArtworkColumnDrag(_)
            | HistoryMessage::ArtworkColumnVerticalDrag(_) => HistoryAction::None,
        }
    }

    /// Enter: play the ticked rows, else fold the day under the cursor or play
    /// from its play down.
    fn activate(&mut self, force: bool, history: &HistoryState) -> HistoryAction {
        if let Some(ticked) = self.common.activation_batch() {
            return batch_payload(&played_rows(history, ticked))
                .map_or(HistoryAction::None, |payload| {
                    HistoryAction::PlaySelection(payload, force)
                });
        }
        let Some(index) = self.common.get_center_item_index(history.rows.len()) else {
            return HistoryAction::None;
        };
        match history.rows.get(index) {
            Some(HistoryRow::Day { day, .. }) => HistoryAction::ToggleDay(*day),
            Some(HistoryRow::Play(_)) => {
                self.common.slot_list.flash_center();
                HistoryAction::PlayFrom(index, force)
            }
            None => HistoryAction::None,
        }
    }

    fn cover_at_the_cursor(&self, history: &HistoryState) -> HistoryAction {
        self.common
            .get_center_item_index(history.rows.len())
            .and_then(|index| history.song_at(index))
            .and_then(|song| super::super::song_cover_key(&song.song))
            .map_or(HistoryAction::None, |key| {
                HistoryAction::LoadLargeArtwork(key.to_owned())
            })
    }

    fn context_menu_action(
        &mut self,
        clicked: usize,
        entry: LibraryContextEntry,
        history: &HistoryState,
    ) -> HistoryAction {
        let targets = self.common.menu_targets(clicked, entry);
        let row = match history.rows.get(clicked) {
            Some(HistoryRow::Day { .. }) => MenuRow::Section,
            Some(HistoryRow::Play(play)) => match history.song_of(*play) {
                Some(song) => MenuRow::Song(SongRow::Played(&song.song)),
                None => return HistoryAction::None,
            },
            None => return HistoryAction::None,
        };
        row_action(entry, row, &played_rows(history, targets))
            .map_or(HistoryAction::None, HistoryAction::Row)
    }
}

/// The songs the rows at `indices` stand for, as an action takes them: a day
/// is its plays in the order they were played, and no song comes twice.
fn played_rows(
    history: &HistoryState,
    indices: impl IntoIterator<Item = usize>,
) -> Vec<MenuRow<'_>> {
    history
        .songs_for(indices)
        .into_iter()
        .map(|song| MenuRow::Song(SongRow::Played(song)))
        .collect()
}

fn toggle_day_at(history: &HistoryState, index: usize) -> HistoryAction {
    history
        .day_at(index)
        .map_or(HistoryAction::None, HistoryAction::ToggleDay)
}

/// One play's song for a batch.
pub(crate) fn batch_item(song: &nokkvi_data::types::song::Song) -> BatchItem {
    BatchItem::Song(Box::new(song.clone()))
}
