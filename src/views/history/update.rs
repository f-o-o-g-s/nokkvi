//! `HistoryPage::update`: what a message changes on the page, and what it asks
//! of the root.

use nokkvi_data::types::{
    batch::{BatchItem, BatchPayload},
    history_rows::HistoryRow,
};

use super::{
    super::{
        CommonViewAction,
        row_menu::{MenuRow, RowAction, SongRow, batch_payload, row_action},
    },
    HistoryAction, HistoryColumn, HistoryMessage, HistoryPage,
};
use crate::{
    state::HistoryState,
    widgets::{
        SlotListPageAction, SlotListPageMessage, context_menu::LibraryContextEntry,
        slot_list_page::SelectAllState,
    },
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
                let ticks = matches!(
                    msg,
                    SlotListPageMessage::SetOffset(_, _)
                        | SlotListPageMessage::SelectionToggle(_)
                        | SlotListPageMessage::SelectAllToggle
                );
                if matches!(msg, SlotListPageMessage::SelectAllToggle)
                    && self.select_all_state(history) == SelectAllState::All
                {
                    self.common.clear_multi_selection();
                    return HistoryAction::None;
                }
                let action = self.common.handle(msg, total);
                if ticks {
                    self.untick_headings(history);
                }
                match action {
                    SlotListPageAction::ActivateCenter(force) => self.activate(force, history),
                    SlotListPageAction::AddCenterToQueue => {
                        let targets = self.common.get_queue_target_indices(total);
                        let lacked = history.lacked(targets.iter().copied());
                        batch_of(history, targets, |payload| {
                            row(RowAction::AddToQueue(payload), lacked)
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
            HistoryMessage::ToggleSection(index) => toggle_at(history, index),
            HistoryMessage::ExpandCenter => (self.common.get_center_item_index(total))
                .map_or(HistoryAction::None, |index| toggle_at(history, index)),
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
            HistoryMessage::ShowRuns(show) if show != self.column_visibility.runs => {
                self.column_visibility.set(HistoryColumn::Runs, show);
                HistoryAction::ColumnVisibilityChanged(HistoryColumn::Runs, show)
            }
            // The choice that is made already.
            HistoryMessage::ShowRuns(_)
            // Run at the root before the page sees them.
            | HistoryMessage::SetOpenMenu(_)
            | HistoryMessage::PickSource(_)
            | HistoryMessage::MenuPick(_)
            | HistoryMessage::List(_)
            | HistoryMessage::ShowAllPlays
            | HistoryMessage::DayPicker(_)
            | HistoryMessage::CountMonth(_)
            | HistoryMessage::JumpToDay(_)
            | HistoryMessage::ArtworkColumnDrag(_)
            | HistoryMessage::ArtworkColumnVerticalDrag(_) => HistoryAction::None,
        }
    }

    /// Enter: play the ticked rows, else fold the day under the cursor, play its
    /// run, or play from its play down.
    fn activate(&mut self, force: bool, history: &HistoryState) -> HistoryAction {
        if let Some(ticked) = self.common.activation_batch() {
            return batch_of(history, ticked, |payload| {
                HistoryAction::PlaySelection(payload, force)
            });
        }
        let Some(index) = self.common.get_center_item_index(history.rows.len()) else {
            return HistoryAction::None;
        };
        match history.rows.get(index) {
            Some(HistoryRow::Day { day, .. }) => HistoryAction::ToggleDay(*day),
            Some(HistoryRow::Run { .. }) => {
                self.common.slot_list.flash_center();
                HistoryAction::PlayRun(index, force)
            }
            Some(HistoryRow::Play(_) | HistoryRow::InRun(_)) => {
                self.common.slot_list.flash_center();
                HistoryAction::PlayFrom(index, force)
            }
            Some(HistoryRow::More) | None => HistoryAction::None,
        }
    }

    /// The box over the rows: a day's heading takes no tick, so every play
    /// ticked is all there is.
    pub(crate) fn select_all_state(&self, history: &HistoryState) -> SelectAllState {
        let ticked = &self.common.slot_list.selected_indices;
        let ticks = ticked.iter().filter(|row| history.takes_tick(**row));
        match ticks.count() {
            0 => SelectAllState::None,
            ticks if ticks == history.rows.iter().filter(|row| row.takes_tick()).count() => {
                SelectAllState::All
            }
            _ => SelectAllState::Some,
        }
    }

    /// Take the headings out of the ticked rows: a range steps over them. One
    /// that a plain click marked keeps its mark, which is the cursor.
    pub(crate) fn untick_headings(&mut self, history: &HistoryState) {
        if self.common.activation_batch().is_none() {
            return;
        }
        let list = &mut self.common.slot_list;
        list.selected_indices.retain(|&row| history.takes_tick(row));
        // A cursor outside the selection would be drawn nowhere.
        if let Some(cursor) = list.selected_offset
            && let Some(&nearest) =
                (list.selected_indices.iter()).min_by_key(|row| row.abs_diff(cursor))
        {
            list.selected_offset = Some(nearest);
        }
    }

    fn cover_at_the_cursor(&self, history: &HistoryState) -> HistoryAction {
        let row = self.common.get_center_item_index(history.rows.len());
        let cover = history
            .cover_song(row)
            .and_then(super::super::song_cover_key);
        HistoryAction::CursorMoved(cover.map(str::to_owned))
    }

    fn context_menu_action(
        &mut self,
        clicked: usize,
        entry: LibraryContextEntry,
        history: &HistoryState,
    ) -> HistoryAction {
        if matches!(entry, LibraryContextEntry::CopyTrackInfo) {
            return (history.words_at(clicked)).map_or(HistoryAction::None, |text| {
                HistoryAction::CopyText(format!("{} — {}", text.artist, text.title))
            });
        }
        let targets = self.common.menu_targets(clicked, entry);
        let clicked_row = match history.rows.get(clicked) {
            Some(HistoryRow::Day { .. } | HistoryRow::Run { .. }) => MenuRow::Section,
            Some(HistoryRow::Play(play) | HistoryRow::InRun(play)) => {
                match history.song_of(*play) {
                    Some(song) => MenuRow::Song(SongRow::Played(&song.song)),
                    None => return nothing_to_take(history, vec![clicked]),
                }
            }
            Some(HistoryRow::More) | None => return HistoryAction::None,
        };
        let songs = played_rows(history, targets.iter().copied());
        if entry.takes_selection() && songs.is_empty() {
            return nothing_to_take(history, targets);
        }
        let lacked = history.lacked(targets);
        row_action(entry, clicked_row, &songs)
            .map_or(HistoryAction::None, |action| row(action, lacked))
    }
}

/// `action`, which leaves out the songs that the library lacks. An add says so.
fn row(action: RowAction, lacked: usize) -> HistoryAction {
    match action {
        RowAction::AddToQueue(payload) if lacked > 0 => HistoryAction::AddWithout(payload, lacked),
        action => HistoryAction::Row(action),
    }
}

/// `act` on the songs of `rows`, or why there are none.
fn batch_of(
    history: &HistoryState,
    rows: Vec<usize>,
    act: impl FnOnce(BatchPayload) -> HistoryAction,
) -> HistoryAction {
    match batch_payload(&played_rows(history, rows.iter().copied())) {
        Some(payload) => act(payload),
        None => nothing_to_take(history, rows),
    }
}

fn nothing_to_take(history: &HistoryState, rows: Vec<usize>) -> HistoryAction {
    history
        .files_gone(rows)
        .map_or(HistoryAction::None, HistoryAction::FilesGone)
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

/// Fold what the row at `index` heads or stands in: its run, else its day.
fn toggle_at(history: &HistoryState, index: usize) -> HistoryAction {
    if let Some(run) = history.run_at(index) {
        return HistoryAction::ToggleRun(run);
    }
    history
        .day_at(index)
        .map_or(HistoryAction::None, HistoryAction::ToggleDay)
}

/// One play's song for a batch.
pub(crate) fn batch_item(song: &nokkvi_data::types::song::Song) -> BatchItem {
    BatchItem::Song(Box::new(song.clone()))
}
