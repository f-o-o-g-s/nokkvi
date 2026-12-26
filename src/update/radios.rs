//! Radio data loading and component message handlers

use iced::Task;
use nokkvi_data::types::library_lists::LibraryList;
use tracing::{debug, error, info};

use crate::{
    Nokkvi, View,
    app_message::Message,
    update::list_target::{ListTarget, RowKeys},
    views::{self, RadiosAction, RadiosMessage},
    widgets::{
        SlotListPageState,
        list_layout::{ListItem, ListShape},
    },
};

/// The Radios view's side of the shared list.
pub(crate) struct RadiosTarget;

impl ListTarget for RadiosTarget {
    const VIEW: Option<View> = Some(View::Radios);
    const SEARCHES_HERE: bool = true;

    fn common(app: &Nokkvi) -> Option<&SlotListPageState> {
        Some(&app.radios_page.common)
    }

    fn common_mut(app: &mut Nokkvi) -> Option<&mut SlotListPageState> {
        Some(&mut app.radios_page.common)
    }

    fn shape(app: &Nokkvi) -> Option<ListShape> {
        app.list_shape(LibraryList::Radios, false)
    }

    fn revision(app: &Nokkvi) -> (u64, u64) {
        (app.library.radio_stations.revision(), 0)
    }

    fn items(app: &Nokkvi) -> Vec<ListItem<'_>> {
        let mut keys = RowKeys::default();
        app.filter_radio_stations()
            .iter()
            .map(|station| ListItem {
                key: keys.of("", &station.id),
                ..ListItem::default()
            })
            .collect()
    }

    fn on_show(app: &mut Nokkvi) -> Task<Message> {
        app.prefetch_radio_logo_tasks()
    }
}

impl Nokkvi {
    pub(crate) fn handle_load_radio_stations(&self) -> Task<Message> {
        debug!(" LoadRadioStations message received, loading stations...");

        self.shell_task(
            move |shell| async move {
                let service = match shell.radios_api().await {
                    Ok(s) => s,
                    Err(e) => return (Err(format!("{e:#}")), 0),
                };

                match service.load_radio_stations().await {
                    Ok(stations) => {
                        let total_count = stations.len();
                        (Ok(stations), total_count)
                    }
                    Err(e) => (Err(format!("{e:#}")), 0),
                }
            },
            |(result, _total_count)| {
                // Wrap in RadiosMessage
                Message::Radios(views::RadiosMessage::RadioStationsLoaded(result))
            },
        )
    }

    /// The row a list's cursor is on, and the station there. `None` in slots
    /// and before the first load, which start at the top.
    fn radio_list_place(&self) -> Option<(usize, Option<String>)> {
        let slots = &self.radios_page.common.slot_list;
        if slots.list().is_none() || self.library.radio_stations.is_empty() {
            return None;
        }
        let row = slots.cursor();
        let station = self.filter_radio_stations().get(row).map(|s| s.id.clone());
        Some((row, station))
    }

    /// Put a list's cursor back on its station once the stations were loaded
    /// again, or on its row where that one is gone. Nothing scrolls. The ticks
    /// go: their numbers name other stations now.
    fn return_to_radio(&mut self, (row, station): (usize, Option<String>)) {
        let shown = self.filter_radio_stations();
        let row = station
            .and_then(|id| shown.iter().position(|s| s.id == id))
            .unwrap_or(row)
            .min(shown.len().saturating_sub(1));
        drop(shown);
        let common = &mut self.radios_page.common;
        common.clear_selection_for_refresh();
        common.slot_list.renumber_cursor(row);
    }

    pub(crate) fn handle_radio_stations_loaded(
        &mut self,
        result: Result<Vec<nokkvi_data::types::radio_station::RadioStation>, String>,
    ) -> Task<Message> {
        match result {
            Ok(new_stations) => {
                info!(" Loaded {} internet radio stations", new_stations.len());
                let place = self.radio_list_place();
                self.library.radio_stations = new_stations.into();
                // Invalidate the sort short-circuit: its `(ascending, len)`
                // signature can't see that the LIST was replaced, so a reload
                // with an unchanged count would silently keep the server's
                // raw order (queue twin: `revalidate_queue_sorted`).
                self.radios_page.last_sort_signature = None;
                match place {
                    Some(place) => {
                        self.order_radio_stations();
                        self.return_to_radio(place);
                    }
                    None => self.sort_radio_stations(),
                }
                // Refresh the active radio playback's station SNAPSHOT from
                // the fresh list. It was cloned at play time, so its coverArt
                // token goes stale the moment an upload/reset lands — and
                // both the panel re-warm below and the ICY-capture logo gate
                // read it. Without this, the primary flow (first upload to
                // the playing station) never warms the locked panel.
                if let crate::state::ActivePlayback::Radio(radio_state) = &mut self.active_playback
                    && let Some(fresh) = self
                        .library
                        .radio_stations
                        .iter()
                        .find(|s| s.id == radio_state.station.id)
                    && radio_state.station != *fresh
                {
                    radio_state.station = fresh.clone();
                }
            }
            Err(e) => {
                if nokkvi_data::types::error::NokkviError::is_unauthorized_str(&e) {
                    return self.handle_session_expired();
                }
                error!("Error loading radio stations: {}", e);
                self.toast_error(format!("Failed to load radio stations: {e}"));
                return Task::none();
            }
        }
        // Warm station logos for the first screen, and (once per session)
        // hydrate logo-less stations' remembered stream art from disk so they
        // show their last-played thumbnail without waiting to be played again.
        let mut tasks = vec![self.prefetch_radio_logo_tasks()];
        if !self.artwork.radio_art_hydrated {
            self.artwork.radio_art_hydrated = true;
            tasks.push(self.hydrate_radio_art());
        }
        // Re-warm the artwork PANEL's station too: the playing station (the
        // panel locks to it) and the centered one. Both are cache-gated
        // no-ops normally, but after a custom-artwork upload/reset the
        // invalidation popped the large handle and THIS reload carries the
        // fresh coverArt token — without this the panel would sit on the
        // tower glyph until the user re-navigates.
        tasks.push(self.ensure_playing_radio_logo_task());
        if let Some(task) = self.radio_center_large_load_task() {
            tasks.push(task);
        }
        Task::batch(tasks)
    }

    pub(crate) fn handle_radios(&mut self, msg: views::RadiosMessage) -> Task<Message> {
        if let Some(task) = crate::update::dispatch_view_chrome(self, &msg, crate::View::Radios) {
            return task;
        }
        if let views::RadiosMessage::List(pick) = msg {
            return self.handle_list_menu(pick);
        }

        // Inline the filter call to decouple borrows.
        // `filtered_stations` borrows `self.library.radio_stations` immutably,
        // which leaves `self.radios_page` free to be borrowed mutably below.
        let filtered_stations = nokkvi_data::utils::search::filter_items(
            &self.library.radio_stations,
            &self.radios_page.common.search_query,
        );

        // Capture data before passing slice
        let (cmd, action) = self.radios_page.update(msg.clone(), &filtered_stations);

        // Click/nav focus (carried as the slot-list `None` action) should load
        // the centered logo station's full-res logo, mirroring how Albums/Songs
        // load the clicked item's large art. Accumulated here, batched at the end.
        let mut center_large_task = Task::none();

        match action {
            RadiosAction::SortModeChanged(_) | RadiosAction::SortOrderChanged(_) => {
                self.sort_radio_stations();
                return Task::none();
            }
            RadiosAction::SearchChanged(_) => {
                self.sort_radio_stations(); // Re-sort and reset offset on search
                return Task::none();
            }
            RadiosAction::FocusOnStation(station_id) => {
                if let Some(idx) = filtered_stations.iter().position(|s| s.id == station_id) {
                    self.radios_page
                        .common
                        .slot_list
                        .set_offset(idx, filtered_stations.len());
                    self.radios_page.common.slot_list.flash_center();
                }
                return Task::none();
            }
            RadiosAction::RefreshViewData => {
                return self.handle_load_radio_stations();
            }
            RadiosAction::CenterOnPlaying => {
                return Task::done(Message::Hotkey(
                    crate::app_message::HotkeyMessage::CenterOnPlaying,
                ));
            }
            RadiosAction::AddRadioStation => {
                self.text_input_dialog.open_two_fields(
                    "Add Radio Station",
                    "",
                    "Station Name...",
                    "",
                    "Stream URL...",
                    crate::widgets::text_input_dialog::TextInputDialogAction::CreateRadioStation,
                );
                return Task::none();
            }
            RadiosAction::DeleteStation(id, name) => {
                self.text_input_dialog
                    .open_delete_radio_confirmation(id, name);
                return Task::none();
            }
            RadiosAction::EditRadioStation(station) => {
                self.text_input_dialog.open_two_fields(
                    "Edit Radio Station",
                    station.name.clone(),
                    "Station Name...",
                    station.stream_url.clone(),
                    "Stream URL...",
                    crate::widgets::text_input_dialog::TextInputDialogAction::EditRadioStation(
                        station,
                    ),
                );
                return Task::none();
            }
            RadiosAction::RefreshStationArtwork(station) => {
                return self.handle_refresh_radio_station_artwork(station);
            }
            RadiosAction::SetStationArtwork(station) => {
                return self.handle_set_radio_station_artwork(station);
            }
            RadiosAction::ResetStationArtwork(station) => {
                return self.handle_reset_radio_station_artwork(station);
            }
            RadiosAction::PlayRadioStation(station) => {
                return self.start_station(station, "play radio station");
            }
            // For data loading directly from the view
            RadiosAction::None => {
                // Click/nav focus loads the centered logo station's full-res
                // logo via the shared helper — same effective-center resolution
                // as the view-enter/resize prefetch, so the two paths can't drift.
                if let Some(task) = self.radio_center_large_load_task() {
                    center_large_task = task;
                }
            }
        }

        // Intercept RadiosLoaded message so we can process it in our state (to keep update() pure)
        if let RadiosMessage::RadioStationsLoaded(result) = msg {
            return self.handle_radio_stations_loaded(result);
        }

        Task::batch([cmd.map(Message::Radios), center_large_task])
    }
}
