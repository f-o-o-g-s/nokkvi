//! Loading for a paged library view shown as a scrolling list (Songs, Albums,
//! Artists). The list is as long as the server says from the first page on
//! (`ListTarget::missing`); a row that is not here yet shows its number.
//!
//! What to ask for follows the rows on show, looked at after every update
//! ([`Nokkvi::lists_load`]), one request at a time and as large as it takes to
//! reach them. Anything done to a missing row waits for it
//! ([`Nokkvi::await_missing_row`]). Slots load as they always did, by the
//! centred row and a page at a time (`LoaderTarget`).

use std::{collections::VecDeque, ops::Range, time::Duration};

use iced::{Task, keyboard::Modifiers};
use nokkvi_data::types::paged_buffer::PageSlot;
use tracing::debug;

use super::{
    AlbumsTarget, ArtistsTarget, SongsTarget,
    list_target::ListTarget,
    loader_target::{LoaderTarget, PagedLoad, Reload},
};
use crate::{
    Nokkvi, View,
    app_message::{HotkeyMessage, Message},
    state::{AwaitedAct, AwaitedRows, ListAsks, ListLoading, ListPlace},
    views::{AlbumsMessage, ArtistsMessage, SongsMessage},
    widgets::{
        SlotListPageMessage, context_menu::LibraryContextEntry, list_layout::ListLayout,
        view_header::SortMode,
    },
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

    /// Fetch the list again: behind the user's back, or with `None` a fresh one
    /// from its top.
    fn load_list(app: &mut Nokkvi, reload: Option<Reload>) -> Task<Message>;
}

impl PagedTarget for SongsTarget {
    const PAGED_VIEW: View = View::Songs;

    fn asks(loading: &mut ListLoading) -> &mut ListAsks {
        &mut loading.songs
    }

    fn load_rows(app: &mut Nokkvi, load: PagedLoad) -> Task<Message> {
        app.load_songs_rows(load)
    }

    fn load_list(app: &mut Nokkvi, reload: Option<Reload>) -> Task<Message> {
        app.handle_load_songs(reload)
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

    fn load_list(app: &mut Nokkvi, reload: Option<Reload>) -> Task<Message> {
        app.handle_load_albums(reload)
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

    fn load_list(app: &mut Nokkvi, reload: Option<Reload>) -> Task<Message> {
        app.handle_load_artists(reload)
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
            | View::History
            | View::Stats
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
    /// An album's, from its header's menu. Only the row after them tells
    /// whether they are all of it.
    Album(Range<usize>),
    /// The one clicked, played by the click (Stable Viewport off).
    Play(usize),
    /// The one whose box was clicked. Only a loaded row has a box.
    Tick(usize),
}

impl RowAct {
    /// Whether it adds one row to the ticked ones or takes it out.
    fn ticks_one(&self) -> bool {
        match self {
            Self::Click(_, modifiers) => modifiers.control(),
            Self::Tick(_) => true,
            Self::Cursor | Self::Ticked | Self::Header(..) | Self::Album(_) | Self::Play(_) => {
                false
            }
        }
    }
}

fn place_of(layout: &ListLayout, item: usize) -> ListPlace {
    let own = layout.own_row(item);
    let under = item - layout.item_at_own_row(own);
    ListPlace { own, under }
}

fn item_at(layout: &ListLayout, place: ListPlace) -> usize {
    layout.item_at_own_row(place.own) + place.under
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
        SlotListPageMessage::SelectionToggle(row) => Some(RowAct::Tick(*row)),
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
            Message::Songs(SongsMessage::AlbumMenuAction(rows, _)) => {
                (View::Songs, RowAct::Album(rows.clone()))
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
    /// not loaded: it runs when the row is here ([`Self::settle_awaited_rows`]).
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
        let plays = match act {
            RowAct::Click(row, modifiers)
                if clicks_play && !modifiers.shift() && !modifiers.control() =>
            {
                Some(row)
            }
            RowAct::Play(row) => Some(row),
            _ => None,
        };
        let mut anchor = None;
        let row = match &act {
            RowAct::Cursor => cursor,
            RowAct::Ticked => list.selected_indices.last().copied().unwrap_or(cursor),
            RowAct::Click(row, _) | RowAct::Tick(row) if act.ticks_one() => *row,
            RowAct::Click(row, modifiers) if modifiers.shift() => {
                anchor = list.anchor_index;
                anchor.map_or(*row, |anchor| anchor.max(*row))
            }
            RowAct::Click(row, _) | RowAct::Play(row) | RowAct::Tick(row) => {
                plays.is_some().then_some(*row)?
            }
            RowAct::Header(rows, modifiers) => {
                let last = rows.end.checked_sub(1)?;
                anchor = list.anchor_index.filter(|_| modifiers.shift());
                anchor.map_or(last, |anchor| anchor.max(last))
            }
            RowAct::Album(rows) => {
                // Ticked whole, its menu acts on the ticks, and those are here.
                let ticked = &list.selected_indices;
                if rows.clone().all(|row| ticked.contains(&row)) {
                    return None;
                }
                rows.end
            }
        };
        if row < loaded {
            self.tick_beside_waiting::<T>(&act);
            return None;
        }
        if row >= list.reach(loaded) {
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
        let insert_at = match act {
            RowAct::Ticked => (self.cross_pane_drag.pending_queue_insert_position.take())
                .map(|row| self.drop_place(row)),
            _ => None,
        };
        let common = T::page_common(self);
        let layout = common.slot_list.list()?.viewport().layout();
        let clicked = match act {
            RowAct::Click(row, _) if plays.is_none() => Some(place_of(layout, row)),
            _ => None,
        };
        let act = AwaitedAct {
            message,
            needs: place_of(layout, row),
            clicked,
            anchor,
            insert_at,
        };
        let new = AwaitedRows {
            view: T::PAGED_VIEW,
            acts: VecDeque::new(),
            cursor: place_of(layout, common.slot_list.cursor()),
            ticks: common.activation_batch(),
            settles: false,
            list: T::library(self).page_slot(0),
        };
        // The user asks for it again, whatever failed before.
        T::asks(&mut self.list_loading).failed = None;
        let mut waits = match self.list_loading.awaited.take() {
            Some(waits) if self.still_awaited::<T>(&waits) => waits,
            _ => new,
        };
        // Said twice while nothing happened, it is one wish. Messages have no
        // `Eq`: some carry what has none.
        let said = |act: &AwaitedAct| format!("{:?}{:?}", act.message, act.insert_at);
        if !waits.acts.iter().any(|other| said(other) == said(&act)) {
            waits.acts.push_back(act);
        }
        self.list_loading.awaited = Some(waits);
        Some(Task::none())
    }

    /// A loaded row ticked while nothing but ticks wait joins them: that is
    /// picking rows, not moving on.
    fn tick_beside_waiting<T: PagedTarget>(&mut self, act: &RowAct) {
        let ticks = |act: &AwaitedAct| {
            self.row_act(&act.message)
                .is_some_and(|(_, act)| act.ticks_one())
        };
        let joins =
            act.ticks_one()
                && self.list_loading.awaited.as_ref().is_some_and(|waits| {
                    waits.view == T::PAGED_VIEW && waits.acts.iter().all(ticks)
                });
        if joins && let Some(waits) = &mut self.list_loading.awaited {
            waits.settles = true;
        }
    }

    /// Whether `message`, done to a row of `view`, plays something else in place
    /// of what plays.
    fn takes_the_playback(&self, view: View, message: &Message) -> bool {
        match message {
            Message::Songs(SongsMessage::SlotList(SlotListPageMessage::ActivateCenter(_)))
            | Message::Albums(AlbumsMessage::SlotList(SlotListPageMessage::ActivateCenter(_)))
            | Message::Artists(ArtistsMessage::SlotList(SlotListPageMessage::ActivateCenter(_))) => {
                !self.library_play_adds_to_queue(view)
            }
            Message::Hotkey(HotkeyMessage::InstantMix)
            | Message::Songs(SongsMessage::AlbumMenuAction(
                _,
                LibraryContextEntry::ShufflePlay | LibraryContextEntry::InstantMix,
            )) => true,
            _ => false,
        }
    }

    /// Whether a play waits for its row.
    pub(crate) fn a_play_waits(&self) -> bool {
        (self.list_loading.awaited.as_ref()).is_some_and(|waits| {
            (waits.acts.iter()).any(|act| self.takes_the_playback(waits.view, &act.message))
        })
    }

    /// The user plays something else: a play that still waits for its row would
    /// take that away again. A star, a tick or an add waits on.
    pub(crate) fn forget_waiting_plays(&mut self) {
        // A play that waited is not among them while it runs
        // (`settle_awaited_rows`).
        if let Some(mut waits) = self.list_loading.awaited.take() {
            let view = waits.view;
            (waits.acts).retain(|act| !self.takes_the_playback(view, &act.message));
            self.list_loading.awaited = Some(waits).filter(|waits| !waits.acts.is_empty());
        }
    }

    /// Run what waited for rows that are here now, in the order it was done,
    /// or forget it all: the cursor moved on, the view was left, or another
    /// list took this one's place.
    fn settle_awaited_rows(&mut self) -> Vec<Task<Message>> {
        let mut tasks = Vec::new();
        while let Some(mut waits) = self.list_loading.awaited.take() {
            let view = waits.view;
            if !with_paged_target!(view, T => self.still_awaited::<T>(&waits), false) {
                debug!(" The rows of {view:?} are not waited for any more");
                break;
            }
            let act = with_paged_target!(view, T => self.next_arrived::<T>(&mut waits), None);
            let ran = act.is_some();
            if let Some(act) = act {
                if let Some(place) = &act.insert_at {
                    self.cross_pane_drag.pending_queue_insert_position = Some(self.drop_row(place));
                }
                tasks.push(self.update(act.message));
                waits.settles = true;
            }
            if !waits.acts.is_empty() {
                self.list_loading.awaited = Some(waits);
            }
            if !ran {
                break;
            }
        }
        tasks
    }

    /// The first thing that waits, when its rows are here. What it did to the
    /// cursor and the ticks is where the rest goes on from.
    fn next_arrived<T: PagedTarget>(&self, waits: &mut AwaitedRows) -> Option<AwaitedAct> {
        let common = T::page_common(self);
        let layout = common.slot_list.list()?.viewport().layout();
        if waits.settles {
            waits.settles = false;
            waits.cursor = place_of(layout, common.slot_list.cursor());
            waits.ticks = common.activation_batch();
            for act in &mut waits.acts {
                act.anchor = act.anchor.and(common.slot_list.anchor_index);
            }
        }
        let needs = item_at(layout, waits.acts.front()?.needs);
        if needs >= T::flattened_len(self) {
            return None;
        }
        let mut act = waits.acts.pop_front()?;
        if let Some(place) = act.clicked
            && let Some((view, RowAct::Click(_, modifiers))) = self.row_act(&act.message)
        {
            let click = SlotListPageMessage::SetOffset(item_at(layout, place), modifiers);
            act.message = self.view_page(view)?.slot_list_message(click);
        }
        // The album goes on in the rows that came.
        if let Message::Songs(SongsMessage::AlbumMenuAction(rows, _)) = &mut act.message
            && let Some(album) = (layout.groups().iter()).find(|g| g.items.contains(&rows.start))
        {
            *rows = album.items.clone();
        }
        Some(act)
    }

    fn still_awaited<T: PagedTarget>(&mut self, waits: &AwaitedRows) -> bool {
        let library = T::library(self);
        let same_list = waits.view == T::PAGED_VIEW
            && library.page_slot(0) == waits.list
            && !library.shows_loading();
        let same_target = (waits.acts.iter()).all(|act| {
            (act.insert_at.as_ref())
                .is_none_or(|place| place.in_editor == self.playlist_editor.is_some())
        });
        // A key acts on the view the keyboard is on when it runs.
        let keys = (waits.acts.iter()).any(|act| matches!(act.message, Message::Hotkey(_)));
        let same_place = self.list_on_screen(Some(T::PAGED_VIEW))
            && (!keys || self.current_target_view() == Some(T::PAGED_VIEW))
            && self.top_modal().is_none();
        let common = T::page_common(self);
        let slots = &common.slot_list;
        let Some(list) = slots.list() else {
            return false;
        };
        let layout = list.viewport().layout();
        let same_rows = waits.settles
            || (place_of(layout, slots.cursor()) == waits.cursor
                && common.activation_batch() == waits.ticks
                && (waits.acts.iter())
                    .all(|act| act.anchor.is_none() || act.anchor == slots.anchor_index));
        // A list that ended sooner than it said.
        let reach = slots.reach(T::flattened_len(self));
        let there = (waits.acts.iter()).all(|act| item_at(layout, act.needs) < reach);
        same_list
            && same_place
            && same_target
            && same_rows
            && there
            && !self.failed_since_a_scroll::<T>()
    }

    /// Whether the rows on show failed to load since the last scroll.
    fn failed_since_a_scroll<T: PagedTarget>(&mut self) -> bool {
        let slot = T::library(self).page_slot(0);
        let at = T::page_common(self).slot_list.scroll_generation_id;
        T::asks(&mut self.list_loading).failed == Some((slot, at))
    }

    /// Other rows took the place of those that were at `before`. The ones a
    /// background reload brings are the same to the user: what waits for a row
    /// goes on waiting.
    pub(super) fn list_replaced<T: LoaderTarget + ListTarget>(
        &mut self,
        before: PageSlot,
        background: bool,
    ) {
        let now = T::library(self).page_slot(0);
        if background
            && let Some(waits) = &mut self.list_loading.awaited
            && T::VIEW == Some(waits.view)
            && waits.list == before
        {
            waits.list = now;
        }
    }

    /// The load that was to replace `T`'s rows with another list failed.
    pub(super) fn list_replace_failed<T: LoaderTarget + ListTarget>(&mut self) {
        let now = T::library(self).page_slot(0);
        let slots = &T::page_common(self).slot_list;
        let failed = (slots.list().is_some()).then_some((now, slots.scroll_generation_id));
        if let Some(asks) = self.list_loading.asks_of(T::VIEW) {
            asks.outdated = Some(now);
            asks.failed = failed.or(asks.failed);
        }
    }

    /// `T`'s request for more rows failed: nobody asks again before the next
    /// scroll, or every update would.
    pub(super) fn rows_failed<T: PagedTarget>(&mut self) {
        let slots = &T::page_common(self).slot_list;
        if slots.list().is_some() {
            let failed = (T::library(self).page_slot(0), slots.scroll_generation_id);
            T::asks(&mut self.list_loading).failed = Some(failed);
        }
    }

    /// The watchdog is about to give up on loads that are out for longer than
    /// `after` (`PagedBuffer::is_stale_loading`). A late answer still lands.
    pub(crate) fn list_rows_timed_out(&mut self, after: Duration) {
        self.timed_out::<SongsTarget>(after);
        self.timed_out::<AlbumsTarget>(after);
        self.timed_out::<ArtistsTarget>(after);
    }

    fn timed_out<T: PagedTarget>(&mut self, after: Duration) {
        let library = T::library(self);
        if !library.is_stale_loading(after) {
            return;
        }
        if library.shows_loading() {
            self.list_replace_failed::<T>();
        } else {
            self.rows_failed::<T>();
        }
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
            .filter(|waits| waits.view == T::PAGED_VIEW)
            .and_then(|waits| waits.acts.iter().map(|act| act.needs.own).max())
            .max((shown.end.checked_sub(1)).map(|last| view.layout().own_row(last)));
        let through = last.map_or(0, |last| last + 1);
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
        let library = T::library(self);
        let (busy, now) = (library.is_loading(), library.page_slot(0));
        if let Some(ask) = self.list_ask::<T>() {
            return Some(if T::asks(&mut self.list_loading).outdated == Some(now) {
                T::load_list(self, None)
            } else {
                T::load_rows(self, PagedLoad::Rows(ask))
            });
        }
        let waits = T::asks(&mut self.list_loading).reload_waits;
        if waits.is_none() || busy || self.is_mid_gesture() {
            return None;
        }
        T::asks(&mut self.list_loading).reload_waits = None;
        // A list the user had replaced meanwhile is new already.
        if waits != Some(now) || T::page_common(self).current_sort_mode == SortMode::Random {
            return None;
        }
        let reload = self.background_reload::<T>();
        if reload.is_none() {
            // Too far down for one by now: the list keeps its rows.
            T::asks(&mut self.list_loading).asked_again = None;
        }
        Some(T::load_list(self, Some(reload?)))
    }

    /// Whether the `rows` rows a background reload brings, of `total`, lack
    /// some of the loaded ones a list has on show by now, or its open row: the
    /// user went on while it was out. Landed, it would turn them into bare
    /// numbers. It is sent again instead, as far down as the list is now
    /// ([`Self::list_loads`]), once: the answer to that one lands.
    pub(super) fn reload_falls_short<T: LoaderTarget + ListTarget>(
        &mut self,
        rows: usize,
        total: usize,
    ) -> bool {
        let library = T::library(self);
        let (now, loaded) = (library.page_slot(0), library.loaded_count());
        let Some(list) = T::page_common(self).slot_list.list() else {
            return false;
        };
        let view = list.viewport();
        let shown = view.visible_items();
        let own = |item: usize| view.layout().own_row(item);
        let on_show = !shown.is_empty()
            && own(shown.start) < loaded
            && own(shown.end - 1).min(loaded.saturating_sub(1)) >= rows;
        let lacks = rows < total && (on_show || T::last_open(self) >= Some(rows));
        let Some(asks) = self.list_loading.asks_of(T::VIEW) else {
            return false;
        };
        if asks.asked_again.take() == Some(now) || !lacks {
            return false;
        }
        asks.asked_again = Some(now);
        asks.reload_waits = Some(now);
        T::library_mut(self).set_loading(false);
        true
    }

    /// The end of every update: run what waited for a row, then ask the server
    /// for what each list lacks.
    pub(crate) fn lists_load(&mut self) -> Vec<Task<Message>> {
        let mut tasks = self.settle_awaited_rows();
        tasks.extend(self.list_loads::<SongsTarget>());
        tasks.extend(self.list_loads::<AlbumsTarget>());
        tasks.extend(self.list_loads::<ArtistsTarget>());
        tasks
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
    /// for the slots, a list under a search and one whose rows are outdated,
    /// which start again from the top.
    /// `close` closes the open row, as a find always does.
    pub(crate) fn keep_rows_for_find<T: LoaderTarget + ListTarget>(
        &mut self,
        close: impl FnOnce(&mut Self),
    ) -> bool {
        let now = T::library(self).page_slot(0);
        let asks = self.list_loading.asks_of(T::VIEW);
        let outdated = asks.is_some_and(|asks| asks.outdated == Some(now));
        let page = T::page_common(self);
        let Some(list) = page.slot_list.list() else {
            return false;
        };
        if outdated
            || T::library(self).is_empty()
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
