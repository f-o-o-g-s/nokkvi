//! Default-playlist picker handler — open from chip click, search-filter,
//! select playlist (or clear default), close on Escape/backdrop/X.
//!
//! State lives on `Nokkvi.default_playlist_picker`. The actual default-playlist
//! write reuses the path established by the right-click context menu
//! (`shell.settings().set_default_playlist`).

use iced::Task;
use nokkvi_data::backend::playlists::PlaylistUIViewData;
use tracing::{debug, info};

use crate::{
    Nokkvi,
    app_message::Message,
    widgets::default_playlist_picker::{
        DefaultPlaylistPickerMessage, DefaultPlaylistPickerState, PICKER_SEARCH_INPUT_ID,
        PickerEntry,
    },
};

impl Nokkvi {
    /// Dispatch a default-playlist picker message.
    pub(crate) fn handle_default_playlist_picker(
        &mut self,
        msg: DefaultPlaylistPickerMessage,
    ) -> Task<Message> {
        match msg {
            DefaultPlaylistPickerMessage::Open => self.open_default_playlist_picker(),
            DefaultPlaylistPickerMessage::Listed(playlists) => {
                self.refill_default_playlist_picker(&playlists);
                Task::none()
            }
            DefaultPlaylistPickerMessage::Close => {
                self.default_playlist_picker = None;
                Task::none()
            }
            DefaultPlaylistPickerMessage::SearchChanged(query) => {
                if let Some(state) = self.default_playlist_picker.as_mut() {
                    state.list.search_query = query;
                    state.refilter();
                }
                Task::none()
            }
            DefaultPlaylistPickerMessage::SlotListUp => {
                if let Some(state) = self.default_playlist_picker.as_mut() {
                    state.list.move_up();
                }
                Task::none()
            }
            DefaultPlaylistPickerMessage::SlotListDown => {
                if let Some(state) = self.default_playlist_picker.as_mut() {
                    state.list.move_down();
                }
                Task::none()
            }
            DefaultPlaylistPickerMessage::SlotListSetOffset(offset) => {
                if let Some(state) = self.default_playlist_picker.as_mut() {
                    state.list.set_offset(offset);
                }
                Task::none()
            }
            DefaultPlaylistPickerMessage::ClickItem(index) => self.select_picker_index(index),
            DefaultPlaylistPickerMessage::ActivateCenter => {
                let picker = self.default_playlist_picker.as_ref();
                let center_index = picker.filter(|s| !s.awaits_list).and_then(|s| {
                    s.list
                        .slot_list
                        .get_effective_center_index(s.list.filtered.len())
                });
                if let Some(idx) = center_index {
                    self.select_picker_index(idx)
                } else {
                    Task::none()
                }
            }
        }
    }

    fn open_default_playlist_picker(&mut self) -> Task<Message> {
        let mut tasks = vec![crate::widgets::focus_text_input(PICKER_SEARCH_INPUT_ID)];

        // Under a search the view's rows are only its matches: ask for all.
        if self.playlists_are_searched() {
            self.default_playlist_picker = Some(DefaultPlaylistPickerState {
                awaits_list: true,
                ..DefaultPlaylistPickerState::new(&[])
            });
            tasks.push(self.shell_task(
                |shell| async move { shell.playlists_api().await?.load_all_playlists().await },
                |result| match result {
                    Ok(playlists) => {
                        Message::DefaultPlaylistPicker(DefaultPlaylistPickerMessage::Listed(
                            playlists.into_iter().map(Into::into).collect(),
                        ))
                    }
                    Err(e) => super::components::playlists_fetch_failed_message(
                        &e,
                        "for the default-playlist picker",
                    ),
                },
            ));
            return Task::batch(tasks);
        }
        self.default_playlist_picker =
            Some(DefaultPlaylistPickerState::new(&self.library.playlists));

        // Playlists are loaded lazily on first navigation to the Playlists
        // view. If the user opens the picker from elsewhere (e.g. the queue
        // header chip) before that's happened, kick off a load so the picker
        // populates. `handle_playlists_loaded` rebuilds picker state when it
        // arrives. Skip the fetch when a load is already in flight.
        if self.library.playlists.is_empty() && !self.library.playlists.is_loading() {
            tasks.push(self.handle_load_playlists());
        }

        Task::batch(tasks)
    }

    /// Whether the Playlists view's rows are only what its search matches.
    fn playlists_are_searched(&self) -> bool {
        !self.playlists_page.common.search_query.is_empty()
    }

    /// Called from `handle_playlists_loaded` so a picker opened before the
    /// library was loaded refreshes seamlessly when the data arrives. A
    /// search's matches are not all of them, so those leave it alone.
    pub(crate) fn refresh_default_playlist_picker_after_load(&mut self) {
        if !self.playlists_are_searched() {
            let playlists = self.library.playlists.to_vec();
            self.refill_default_playlist_picker(&playlists);
        }
    }

    /// Rebuild the picker's entry list, preserving the user's search query
    /// and scroll position.
    fn refill_default_playlist_picker(&mut self, playlists: &[PlaylistUIViewData]) {
        let Some(picker) = self.default_playlist_picker.as_mut() else {
            return;
        };
        let saved_query = std::mem::take(&mut picker.list.search_query);
        let saved_offset = picker.list.slot_list.viewport_offset;

        let mut rebuilt = DefaultPlaylistPickerState::new(playlists);
        rebuilt.list.search_query = saved_query;
        rebuilt.refilter();
        let total = rebuilt.list.filtered.len();
        rebuilt.list.set_offset(saved_offset.min(total));

        self.default_playlist_picker = Some(rebuilt);
    }

    /// [`Self::follow_default_playlist_name`] with the playlists just loaded.
    pub(crate) fn refresh_default_playlist_name_after_load(&mut self) {
        let loaded = self.library.playlists.iter();
        let mut loaded = loaded.map(|p| (p.id.as_str(), p.name.as_str()));
        let id = self.settings.default_playlist_id.as_deref();
        let name = loaded.find(|(loaded, _)| Some(*loaded) == id);
        if let Some(name) = name.map(|(_, name)| name.to_owned()) {
            self.follow_default_playlist_name(name);
        }
    }

    /// The default playlist is called `name` on the server now: it may have
    /// been renamed, here or elsewhere. Its name is saved beside its id, and
    /// the row menus, the header chips and Settings read it.
    pub(crate) fn follow_default_playlist_name(&mut self, name: String) {
        let Some(id) = self.settings.default_playlist_id.clone() else {
            return;
        };
        if name == self.settings.default_playlist_name {
            return;
        }
        debug!(" The default playlist is now called '{name}'");
        self.settings.default_playlist_name = name.clone();
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        self.shell_spawn("persist_default_playlist", move |shell| async move {
            shell.settings().set_default_playlist(Some(id), name).await
        });
    }

    fn select_picker_index(&mut self, index: usize) -> Task<Message> {
        let entry = self
            .default_playlist_picker
            .as_ref()
            .and_then(|s| s.list.filtered.get(index).cloned());
        let Some(entry) = entry else {
            return Task::none();
        };
        self.default_playlist_picker = None;

        match entry {
            PickerEntry::Clear => {
                info!(" Clearing default playlist");
                self.settings.default_playlist_id = None;
                self.settings.default_playlist_name.clear();
                self.settings_page.config_dirty = true;
                self.toast_info("Default playlist cleared");
                self.shell_spawn("persist_default_playlist", |shell| async move {
                    shell
                        .settings()
                        .set_default_playlist(None, String::new())
                        .await
                });
            }
            PickerEntry::Playlist { id, name, .. } => {
                info!(" Setting default playlist: '{}' ({})", name, id);
                self.settings.default_playlist_id = Some(id.clone());
                self.settings.default_playlist_name = name.clone();
                self.settings_page.config_dirty = true;
                self.toast_success(format!("Default playlist set to '{name}'"));
                self.shell_spawn("persist_default_playlist", move |shell| async move {
                    shell.settings().set_default_playlist(Some(id), name).await
                });
            }
        }

        // Picker commits don't flow through `handle_settings`, so the
        // settings page's cached entry list (which carries the visible
        // "Default Playlist" badge text) won't pick up the new value
        // unless we nudge the refresh ourselves.
        self.refresh_settings_entries_if_dirty();

        Task::none()
    }
}
