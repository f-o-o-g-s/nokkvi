//! Loading for a paged library view shown as a scrolling list (Songs, Albums,
//! Artists). The list is as long as the server says from the first page on
//! (`ListTarget::missing`); a row that is not here yet shows its number.
//!
//! What to ask for follows the rows on show, looked at after every update
//! ([`Nokkvi::lists_load`]), one request at a time and as large as it takes to
//! reach them. Anything done to a missing row waits for it
//! ([`Nokkvi::await_missing_row`]). Slots load as they always did, by the
//! centred row and a page at a time (`LoaderTarget`).

use std::ops::Range;

use iced::{Task, keyboard::Modifiers};
use tracing::debug;

use super::{
    AlbumsTarget, ArtistsTarget, SongsTarget,
    list_target::ListTarget,
    loader_target::{LoaderTarget, PagedLoad, Reload},
};
use crate::{
    Nokkvi, View,
    app_message::{HotkeyMessage, Message},
    state::{AwaitedRow, ListAsks, ListLoading},
    views::{AlbumsMessage, ArtistsMessage, SongsMessage},
    widgets::{SlotListPageMessage, view_header::SortMode},
};

/// Rows a list keeps loaded below the last one on show, or three screens of
/// them where that is more.
const AHEAD: usize = 100;

/// A request for rows from the loaded end on, in whole pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RowsAsk {
    pub from: usize,
    pub rows: usize,
}

/// What a list showing `screen` rows, down to but not including `through`,
/// asks for: everything it lacks up to there and [`AHEAD`] in one request,
/// `None` while the loaded rows reach that far.
pub(crate) fn rows_to_ask(
    through: usize,
    screen: usize,
    loaded: usize,
    total: usize,
    page_size: usize,
) -> Option<RowsAsk> {
    let need = through.saturating_add(AHEAD.max(3 * screen)).min(total);
    if loaded >= total || need < loaded {
        return None;
    }
    let page_size = page_size.max(1);
    let pages = (need - loaded).div_ceil(page_size).max(1);
    Some(RowsAsk {
        from: loaded,
        rows: pages * page_size,
    })
}

/// A paged view that can be a list.
pub(crate) trait PagedTarget: LoaderTarget + ListTarget {
    const PAGED_VIEW: View;

    fn asks(loading: &mut ListLoading) -> &mut ListAsks;

    /// Fetch rows after the loaded ones (`PagedLoad`'s page variants).
    fn load_rows(app: &mut Nokkvi, load: PagedLoad) -> Task<Message>;

    /// Fetch the list again behind the user's back.
    fn reload(app: &mut Nokkvi, reload: Reload) -> Task<Message>;
}

impl PagedTarget for SongsTarget {
    const PAGED_VIEW: View = View::Songs;

    fn asks(loading: &mut ListLoading) -> &mut ListAsks {
        &mut loading.songs
    }

    fn load_rows(app: &mut Nokkvi, load: PagedLoad) -> Task<Message> {
        app.load_songs_rows(load)
    }

    fn reload(app: &mut Nokkvi, reload: Reload) -> Task<Message> {
        app.handle_load_songs(Some(reload))
    }
}

impl PagedTarget for AlbumsTarget {
    const PAGED_VIEW: View = View::Albums;

    fn asks(loading: &mut ListLoading) -> &mut ListAsks {
        &mut loading.albums
    }

    fn load_rows(app: &mut Nokkvi, load: PagedLoad) -> Task<Message> {
        app.load_albums_rows(load)
    }

    fn reload(app: &mut Nokkvi, reload: Reload) -> Task<Message> {
        app.handle_load_albums(Some(reload))
    }
}

impl PagedTarget for ArtistsTarget {
    const PAGED_VIEW: View = View::Artists;

    fn asks(loading: &mut ListLoading) -> &mut ListAsks {
        &mut loading.artists
    }

    fn load_rows(app: &mut Nokkvi, load: PagedLoad) -> Task<Message> {
        app.load_artists_rows(load)
    }

    fn reload(app: &mut Nokkvi, reload: Reload) -> Task<Message> {
        app.handle_load_artists(Some(reload))
    }
}

/// The [`PagedTarget`] of a view, if it is one.
macro_rules! with_paged_target {
    ($view:expr, $target:ident => $body:expr, $not_paged:expr) => {
        match $view {
            View::Songs => {
                type $target = SongsTarget;
                $body
            }
            View::Albums => {
                type $target = AlbumsTarget;
                $body
            }
            View::Artists => {
                type $target = ArtistsTarget;
                $body
            }
            View::Queue
            | View::Genres
            | View::Playlists
            | View::Radios
            | View::Harbour
            | View::Settings
            | View::PlaylistEditor => $not_paged,
        }
    };
}

/// Rows the server has past the loaded ones (`ListTarget::missing`).
pub(crate) fn missing_rows<T: LoaderTarget + ?Sized>(app: &Nokkvi) -> usize {
    let library = T::library(app);
    library.total_count().saturating_sub(library.loaded_count())
}

/// Which rows a message acts on.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RowAct {
    /// The cursor's.
    Cursor,
    /// The ticked ones, else the cursor's.
    Ticked,
    /// The one clicked, and with Shift every row from the anchor to it.
    Click(usize, Modifiers),
    /// An album's, clicked on its header.
    Header(Range<usize>, Modifiers),
    /// The one clicked, played by the click (Stable Viewport off).
    Play(usize),
}

fn slot_list_act(message: &SlotListPageMessage) -> Option<RowAct> {
    match message {
        SlotListPageMessage::ActivateCenter(_) | SlotListPageMessage::AddCenterToQueue => {
            Some(RowAct::Ticked)
        }
        SlotListPageMessage::SetOffset(row, modifiers) => Some(RowAct::Click(*row, *modifiers)),
        SlotListPageMessage::SelectRange(rows, modifiers) => {
            Some(RowAct::Header(rows.clone(), *modifiers))
        }
        SlotListPageMessage::ClickPlay(row) => Some(RowAct::Play(*row)),
        _ => None,
    }
}

fn hotkey_act(message: &HotkeyMessage) -> Option<RowAct> {
    match message {
        HotkeyMessage::ToggleStar
        | HotkeyMessage::IncreaseRating
        | HotkeyMessage::DecreaseRating
        | HotkeyMessage::ExpandCenter
        | HotkeyMessage::GetInfo
        | HotkeyMessage::SimilarArtists => Some(RowAct::Cursor),
        HotkeyMessage::AddToQueue | HotkeyMessage::InstantMix => Some(RowAct::Ticked),
        _ => None,
    }
}

impl Nokkvi {
    /// Whether `T` shows as a scrolling list, whose loading is this file's.
    pub(crate) fn loads_as_list<T: LoaderTarget + ?Sized>(&self) -> bool {
        T::page_common(self).slot_list.list().is_some()
    }

    /// The view `message` is for and the rows it acts on, for the paged views.
    fn row_act(&self, message: &Message) -> Option<(View, RowAct)> {
        let (view, act) = match message {
            Message::Songs(SongsMessage::SlotList(message)) => {
                (View::Songs, slot_list_act(message)?)
            }
            Message::Albums(AlbumsMessage::SlotList(message)) => {
                (View::Albums, slot_list_act(message)?)
            }
            Message::Artists(ArtistsMessage::SlotList(message)) => {
                (View::Artists, slot_list_act(message)?)
            }
            Message::Albums(AlbumsMessage::ExpandCenter) => (View::Albums, RowAct::Cursor),
            Message::Artists(ArtistsMessage::ExpandCenter) => (View::Artists, RowAct::Cursor),
            // A key is the modal's while one is open.
            Message::Hotkey(key) if self.top_modal().is_none() => {
                (self.current_target_view()?, hotkey_act(key)?)
            }
            _ => return None,
        };
        Some((view, act))
    }

    /// Hold back a `message` that acts on a row the list shows but the app has
    /// not loaded: it runs when the row is here ([`Self::settle_awaited_row`]).
    /// `None` for any other message, which is to be handled as always.
    ///
    /// Caught here once, so no view's handler ever sees a row it has no data
    /// for.
    pub(crate) fn await_missing_row(&mut self, message: &Message) -> Option<Task<Message>> {
        let (view, act) = self.row_act(message)?;
        with_paged_target!(view, T => self.await_row_of::<T>(act, message), None)
    }

    fn await_row_of<T: PagedTarget>(
        &mut self,
        act: RowAct,
        message: &Message,
    ) -> Option<Task<Message>> {
        let list = &T::page_common(self).slot_list;
        list.list()?;
        let loaded = T::flattened_len(self);
        let cursor = list.cursor();
        // A plain click only moves the cursor, unless clicks play here.
        let clicks_play =
            !self.settings.stable_viewport && !self.browsing_tab_shows(Some(T::PAGED_VIEW));
        let (row, plays) = match act {
            RowAct::Cursor => (cursor, None),
            RowAct::Ticked => (
                list.selected_indices.last().copied().unwrap_or(cursor),
                None,
            ),
            RowAct::Click(row, modifiers) if modifiers.shift() => (
                list.anchor_index.map_or(row, |anchor| anchor.max(row)),
                None,
            ),
            RowAct::Click(row, modifiers) if modifiers.control() => (row, None),
            RowAct::Click(row, _) if clicks_play => (row, Some(row)),
            RowAct::Click(..) => return None,
            RowAct::Header(rows, modifiers) => {
                let last = rows.end.checked_sub(1)?;
                let anchor = list.anchor_index.filter(|_| modifiers.shift());
                (anchor.map_or(last, |anchor| anchor.max(last)), None)
            }
            RowAct::Play(row) => (row, Some(row)),
        };
        if row < loaded || row >= list.reach(loaded) {
            return None;
        }

        // A click that plays its row puts the cursor on it at once.
        let message = match plays {
            Some(row) => {
                let list = &mut T::common_mut(self)?;
                list.handle_slot_click(row, loaded, Modifiers::default());
                self.view_page(T::PAGED_VIEW)?
                    .slot_list_message(SlotListPageMessage::ActivateCenter(false))
            }
            None => message.clone(),
        };
        debug!(
            " Row {row} of {:?} is not loaded yet: waiting for it",
            T::PAGED_VIEW
        );
        self.list_loading.awaited = Some(AwaitedRow {
            view: T::PAGED_VIEW,
            message,
            row,
            cursor: T::page_common(self).slot_list.cursor(),
            list: T::library(self).page_slot(0),
        });
        // The user asks for it again, whatever failed before.
        T::asks(&mut self.list_loading).failed = None;
        Some(Task::none())
    }

    /// Run what waited for a row that is here now, or forget it: the cursor
    /// moved on, the view was left, or another list took this one's place.
    fn settle_awaited_row(&mut self) -> Option<Task<Message>> {
        let awaited = self.list_loading.awaited.take()?;
        let view = awaited.view;
        if with_paged_target!(view, T => self.is_awaited::<T>(&awaited), false) {
            let loaded = with_paged_target!(view, T => T::flattened_len(self), 0);
            if awaited.row < loaded {
                return Some(self.update(awaited.message));
            }
            self.list_loading.awaited = Some(awaited);
        } else {
            debug!(
                " Row {} of {view:?} is not waited for any more",
                awaited.row
            );
        }
        None
    }

    fn is_awaited<T: PagedTarget>(&mut self, awaited: &AwaitedRow) -> bool {
        let library = T::library(self);
        let same_list = library.page_slot(0) == awaited.list && !library.shows_loading();
        // A key acts on the view the keyboard is on when it runs.
        let same_place = self.list_on_screen(Some(T::PAGED_VIEW))
            && (!matches!(awaited.message, Message::Hotkey(_))
                || self.current_target_view() == Some(T::PAGED_VIEW))
            && self.top_modal().is_none();
        let list = &T::page_common(self).slot_list;
        let same_row = list.list().is_some()
            && list.cursor() == awaited.cursor
            && awaited.row < list.reach(T::flattened_len(self));
        same_list && same_place && same_row && !self.failed_since_a_scroll::<T>()
    }

    /// Whether the rows on show failed to load since the last scroll.
    fn failed_since_a_scroll<T: PagedTarget>(&mut self) -> bool {
        let slot = T::library(self).page_slot(0);
        let at = T::page_common(self).slot_list.scroll_generation_id;
        T::asks(&mut self.list_loading).failed == Some((slot, at))
    }

    /// `T`'s request for more rows failed: nobody asks again before the next
    /// scroll, or every update would.
    pub(super) fn rows_failed<T: PagedTarget>(&mut self) {
        let failed = (
            T::library(self).page_slot(0),
            T::page_common(self).slot_list.scroll_generation_id,
        );
        T::asks(&mut self.list_loading).failed = Some(failed);
    }

    /// The watchdog gave up on the loads that are out (`PagedBuffer::
    /// is_stale_loading`). A late answer still lands.
    pub(crate) fn list_rows_timed_out(&mut self) {
        self.rows_failed::<SongsTarget>();
        self.rows_failed::<AlbumsTarget>();
        self.rows_failed::<ArtistsTarget>();
    }

    /// The rows `T`'s list lacks for what it shows, and for the row something
    /// waits for.
    pub(crate) fn list_ask<T: PagedTarget>(&mut self) -> Option<RowsAsk> {
        let library = T::library(self);
        if library.is_empty() || library.fully_loaded() || library.is_loading() {
            return None;
        }
        let list = &T::page_common(self).slot_list;
        let view = list.list()?.viewport();
        let spins = (self.roulette.as_ref()).is_some_and(|spin| spin.view == T::PAGED_VIEW);
        if spins || list.list_is_sought() || !self.list_on_screen(Some(T::PAGED_VIEW)) {
            return None;
        }
        let shown = view.visible_items();
        let last = self
            .list_loading
            .awaited
            .as_ref()
            .filter(|awaited| awaited.view == T::PAGED_VIEW)
            .map(|awaited| awaited.row)
            .max(shown.end.checked_sub(1));
        let through = last.map_or(0, |last| view.layout().own_row(last) + 1);
        let ask = rows_to_ask(
            through,
            shown.len(),
            library.loaded_count(),
            library.total_count(),
            self.settings.library_page_size.to_usize(),
        )?;
        (!self.failed_since_a_scroll::<T>()).then_some(ask)
    }

    fn list_loads<T: PagedTarget>(&mut self) -> Option<Task<Message>> {
        if let Some(ask) = self.list_ask::<T>() {
            return Some(T::load_rows(self, PagedLoad::Rows(ask)));
        }
        let library = T::library(self);
        let (busy, now) = (library.is_loading(), library.page_slot(0));
        let waits = T::asks(&mut self.list_loading).reload_waits;
        if waits.is_none() || busy {
            return None;
        }
        T::asks(&mut self.list_loading).reload_waits = None;
        // A list the user had replaced meanwhile is new already.
        if waits != Some(now) || T::page_common(self).current_sort_mode == SortMode::Random {
            return None;
        }
        let reload = self.background_reload::<T>()?;
        Some(T::reload(self, reload))
    }

    /// The end of every update: run what waited for a row, then ask the server
    /// for what each list lacks.
    pub(crate) fn lists_load(&mut self) -> Vec<Task<Message>> {
        [
            self.settle_awaited_row(),
            self.list_loads::<SongsTarget>(),
            self.list_loads::<AlbumsTarget>(),
            self.list_loads::<ArtistsTarget>(),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// Whether a background reload of `T` is to wait: rows its list asked for
    /// are on their way, and would be asked for again after it.
    pub(super) fn reload_waits<T: PagedTarget>(&mut self) -> bool {
        let library = T::library(self);
        let now = library.page_slot(0);
        let loading = library.is_loading();
        let end = library.page_slot(library.loaded_count());
        let list = self.loads_as_list::<T>();
        let asks = T::asks(&mut self.list_loading);
        let waits = list && loading && asks.out == Some(end);
        if waits {
            asks.reload_waits = Some(now);
        }
        waits
    }

    /// Ready `T`'s page for a find that goes on from the rows it has: a list
    /// that is not narrowed keeps them on show and loads on after them. `false`
    /// for the slots and a list under a search, which start again from the top.
    /// `close` closes the open row, as a find always does.
    pub(crate) fn keep_rows_for_find<T: LoaderTarget + ListTarget>(
        &mut self,
        close: impl FnOnce(&mut Self),
    ) -> bool {
        let page = T::page_common(self);
        let Some(list) = page.slot_list.list() else {
            return false;
        };
        if T::library(self).is_empty()
            || !page.search_query.is_empty()
            || page.active_filter.is_some()
        {
            return false;
        }
        // The cursor stays on its row, or on the parent it was in.
        let cursor = list.viewport().layout().own_row(page.slot_list.cursor());
        close(self);
        if let Some(page) = T::common_mut(self) {
            page.search_input_focused = false;
            page.clear_selection_for_expand_prime();
            page.slot_list.viewport_offset = cursor;
        }
        true
    }

    /// Rows a request asks for from `offset` on in a find chain: a list keeps
    /// the rows it has and doubles them each time, the slots go page by page.
    pub(super) fn find_chain_rows<T: PagedTarget>(&self, offset: usize) -> usize {
        let page_size = self.settings.library_page_size.to_usize();
        if self.loads_as_list::<T>() {
            offset.max(page_size)
        } else {
            page_size
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: usize = 500;

    #[test]
    fn one_request_reaches_the_rows_on_show() {
        // Dropped in the middle of 18,291: 27 rows on show from 9,680.
        assert_eq!(
            rows_to_ask(9_707, 27, 500, 18_291, PAGE),
            Some(RowsAsk {
                from: 500,
                rows: 9_500
            })
        );
        // At the very end the last page is asked for whole.
        assert_eq!(
            rows_to_ask(18_291, 27, 500, 18_291, PAGE),
            Some(RowsAsk {
                from: 500,
                rows: 18_000
            })
        );
    }

    #[test]
    fn a_page_is_asked_for_a_hundred_rows_or_three_screens_ahead() {
        assert_eq!(rows_to_ask(399, 27, 500, 1_000, PAGE), None);
        let next = Some(RowsAsk {
            from: 500,
            rows: 500,
        });
        assert_eq!(rows_to_ask(400, 27, 500, 1_000, PAGE), next);
        assert_eq!(rows_to_ask(259, 80, 500, 1_000, PAGE), None);
        assert_eq!(rows_to_ask(260, 80, 500, 1_000, PAGE), next);
    }

    #[test]
    fn nothing_is_asked_for_past_the_last_row() {
        assert_eq!(rows_to_ask(500, 27, 500, 500, PAGE), None);
        assert_eq!(rows_to_ask(10, 27, 40, 40, PAGE), None);
        assert_eq!(
            rows_to_ask(usize::MAX, 27, 40, 41, 0).map(|a| a.rows),
            Some(1)
        );
    }
}
