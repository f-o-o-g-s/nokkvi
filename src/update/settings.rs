//! Settings view handlers
//!
//! Handles SettingsAction values returned by `SettingsPage::update()`.
//! The main handler dispatches to sub-handlers by action category:
//! - Config writes: theme/visualizer TOML values
//! - Hotkey actions: binding writes, resets, steals
//! - General settings: redb-persisted app preferences
//! - System actions: artwork rebuild, logout

use iced::Task;
use nokkvi_data::types::{
    library_lists::LibraryList,
    player_settings::PlayerStyle,
    toast::{Toast, ToastLevel},
};

use super::dynamic_accent::COVER_NOTE_DURATION;
use crate::{Nokkvi, app_message::Message, views::settings::SettingsFocus};

impl Nokkvi {
    /// Build the settings view data, including the radio-scrobble connection
    /// status (read from `AppService`). This is always read — `data` is handed
    /// to `SettingsPage::update` on every non-nav message and is applied to the
    /// credential rows, so a status-less build would clobber a previously
    /// correct "Saved"/"Connected" badge with "Not set". Plain keystroke nav is
    /// already short-circuited before this is called (the nav-only fast path in
    /// `handle_settings`), so this is never on the per-frame hot path.
    pub(crate) fn build_settings_view_data(&self) -> crate::views::SettingsViewData {
        use nokkvi_data::types::settings_data::{
            GeneralSettingsData, InterfaceSettingsData, PlaybackSettingsData,
        };

        use crate::visualizer_config::SharedVisualizerConfigExt;
        let viz_config = self.visualizer_config.snapshot();
        let theme_file = crate::theme_config::load_active_theme_file();
        let active_theme_stem = nokkvi_data::services::theme_loader::read_theme_name_from_config();

        // The setting itself: a Navigation pane on screen hides the bar it
        // names, and the row still shows the user's choice.
        let nav_layout_label = crate::theme::nav_layout().as_label();

        let general = GeneralSettingsData {
            server_url: self.login_page.server_url.clone().into(),
            username: self.login_page.username.clone().into(),
            ..GeneralSettingsData::from_live(&self.settings)
        };

        let interface = InterfaceSettingsData {
            nav_layout: nav_layout_label.into(),
            nav_display_mode: crate::theme::nav_display_mode().as_label().into(),
            track_info_display: crate::theme::track_info_display().as_label().into(),
            slot_row_height: crate::theme::slot_row_height_variant().as_label().into(),
            horizontal_volume: crate::theme::is_horizontal_volume(),
            autohide_toolbar: crate::theme::is_autohide_toolbar(),
            autohide_toolbar_height: i64::from(crate::theme::autohide_toolbar_height_px()),
            autohide_toolbar_grip: crate::theme::is_autohide_toolbar_grip(),
            autohide_collapsed_appearance: crate::theme::autohide_collapsed_appearance()
                .as_label()
                .into(),
            toolbar_style: crate::theme::toolbar_style().as_label().into(),
            mini_player_show_volume: crate::theme::mini_player_show_volume(),
            mini_player_show_modes: crate::theme::mini_player_show_modes(),
            mini_player_show_artwork: crate::theme::mini_player_show_artwork(),
            seekbar_style: crate::theme::seekbar_style().as_label().into(),
            player_style: self.player_style().as_label().into(),
            mini_player_seekbar_style: crate::theme::mini_player_seekbar_style().as_label().into(),
            slot_text_links: crate::theme::is_slot_text_links(),
            number_keys_follow_tab_order: self.settings.number_keys_follow_tab_order,
            nav_tab_order: self.settings.nav_tab_order.clone(),
            nav_hidden_items: self.settings.nav_hidden_items.clone(),
            player_bar_menu_modes: self.settings.player_bar_menu_modes.clone(),
            player_bar_show_active_modes: self.settings.player_bar_show_active_modes,
            player_bar_over_cover: self.settings.player_bar_over_cover,
            player_bar_over_cover_style: self
                .settings
                .player_bar_over_cover_style
                .as_label()
                .into(),
            player_bar_card_surface: self.settings.player_bar_card_surface.as_label().into(),
            player_bar_card_corners: self.settings.player_bar_card_corners.as_label().into(),
            player_bar_card_position: self.settings.player_bar_card_position.as_label().into(),
            player_bar_card_rating: self.settings.player_bar_card_rating,
            player_bar_card_keys: self.settings.player_bar_card_keys.as_label().into(),
            player_bar_over_cover_auto_hide: self.settings.player_bar_over_cover_auto_hide,
            player_in_pane: self.layout.bar_panel().is_some(),
            lock_pane_sizes: self.settings.lock_pane_sizes,
            nav_one_strip: self.settings.nav_one_strip,
            nav_view_button: self.settings.nav_view_button,
            nav_menu_at_end: self.settings.nav_menu_at_end,
            scrollbar_visibility: crate::theme::scrollbar_visibility().as_label().into(),
            queue_layout: self.settings.queue_layout.as_label().into(),
            list_row_height: self.settings.list_row_height.as_label().into(),
            list_spacing: self.settings.list_spacing.as_label().into(),
            library_lists: self.settings.library_lists.clone(),
            icon_set: crate::theme::icon_set().as_label().into(),
            font_family: crate::theme::font_family().into(),
            strip_show_title: crate::theme::strip_show_title(),
            strip_show_artist: crate::theme::strip_show_artist(),
            strip_show_album: crate::theme::strip_show_album(),
            strip_show_format_info: crate::theme::strip_show_format_info(),
            strip_merged_mode: crate::theme::strip_merged_mode(),
            strip_show_labels: crate::theme::strip_show_labels(),
            strip_separator: crate::theme::strip_separator().as_label().into(),
            strip_click_action: crate::theme::strip_click_action().as_label().into(),
            albums_artwork_overlay: crate::theme::albums_artwork_overlay(),
            artists_artwork_overlay: crate::theme::artists_artwork_overlay(),
            songs_artwork_overlay: crate::theme::songs_artwork_overlay(),
            playlists_artwork_overlay: crate::theme::playlists_artwork_overlay(),
            artwork_column_mode: crate::theme::artwork_column_mode().as_label().into(),
            artwork_column_stretch_fit: crate::theme::artwork_column_stretch_fit()
                .as_label()
                .into(),
            artwork_cover: crate::theme::artwork_cover().as_label().into(),
            cover_pane_fit: crate::theme::cover_pane_fit().as_label().into(),
            theater_cover_fit: crate::theme::theater_cover_fit().as_label().into(),
            theater_lyrics: self.settings.theater_lyrics.as_label().into(),
            cover_extend_edges: crate::theme::cover_extend_edges(),
            theater_controls: self.settings.theater_controls.as_label().into(),
            theater_window_fullscreen: self.settings.theater_window_fullscreen,
            artwork_auto_max_pct: f64::from(crate::theme::artwork_auto_max_pct()),
            artwork_vertical_height_pct: f64::from(crate::theme::artwork_vertical_height_pct()),
            ui_scale: f64::from(self.ui_scale()),
        };

        // Radio-scrobble connection status, resolved from a SINGLE config.toml
        // read, reporting which layer (env / config.toml / redb) supplies each
        // credential so the rows can show the source and warn on a shadowed GUI
        // clear (review #2 / #11).
        use nokkvi_data::services::radio_scrobble::source::CredSource;
        let (listenbrainz_source, lastfm_credentials_source, lastfm_username) = self
            .app_service
            .as_ref()
            .map_or((CredSource::Unset, CredSource::Unset, String::new()), |s| {
                let creds = s.radio_credentials();
                (
                    creds.listenbrainz_source,
                    creds.lastfm_source,
                    creds.lastfm_username.unwrap_or_default(),
                )
            });

        let playback = PlaybackSettingsData {
            listenbrainz_source,
            lastfm_credentials_source,
            lastfm_username: lastfm_username.into(),
            server_player_override: self.server_player_override.clone(),
            ..PlaybackSettingsData::from_live(&self.settings)
        };

        crate::views::SettingsViewData {
            general,
            interface,
            playback,
            visualizer_config: viz_config,
            theme_file,
            active_theme_stem,
            hotkey_config: self.hotkey_config.clone(),
            tab_numbers: self.tab_numbers(),
            is_light_mode: crate::theme::is_light_mode(),
            rounded_mode: crate::theme::rounded_mode(),
            opacity_gradient: crate::theme::is_opacity_gradient(),
            dynamic_accent: self.settings.dynamic_accent,
            dynamic_visualizer: self.settings.dynamic_visualizer,
        }
    }

    /// Read what nokkvi's own player row on the server forces
    /// ([`Message::PlayerOverrideFetched`]). Asked at login and whenever the
    /// Settings view opens, never polled; a failed read is silent (the row
    /// stays hidden).
    pub(crate) fn fetch_player_override_task(&self) -> Task<Message> {
        self.shell_task(
            |shell| async move { shell.server_player_override().await },
            |result: anyhow::Result<_>| {
                Message::PlayerOverrideFetched(result.unwrap_or_else(|e| {
                    tracing::debug!(" [SETTINGS] Couldn't read nokkvi's player row: {e:#}");
                    None
                }))
            },
        )
    }

    /// Keep what the server's player row forces, for the read-only row in
    /// Settings → Playback → Streaming Quality.
    pub(crate) fn handle_player_override_fetched(
        &mut self,
        player_override: Option<nokkvi_data::types::player_override::PlayerOverride>,
    ) -> Task<Message> {
        if self.server_player_override != player_override {
            self.server_player_override = player_override;
            self.settings_page.config_dirty = true;
            self.refresh_settings_entries_if_dirty();
        }
        Task::none()
    }

    /// Close a number box the keyboard has left: for a menu, the tab highlight,
    /// Theater Mode or another view, whose keys would run while the box still
    /// looks open. Runs after every message, since each of those comes by many
    /// routes. A dialog over the page keeps the box as it is for the way back.
    pub(crate) fn settle_number_box(&mut self) -> Option<Task<Message>> {
        (self.keys_off_settings() && self.settings_page.open_number_box().is_some())
            .then(|| self.leave_number_box())
    }

    /// Whether the keyboard steers something other than the Settings page: a
    /// menu, the tab highlight, Theater Mode or another view.
    fn keys_off_settings(&self) -> bool {
        self.current_view != crate::View::Settings
            || self.open_menu.is_some()
            || self.nav_focus.is_some()
            || self.theater.active
    }

    /// Drop the drag of a Settings slider that will not come to its release:
    /// what [`Self::settle_number_box`] closes a box for, a dialog over the
    /// page, the window hidden to the tray, or a row no longer edited. Runs
    /// after every message for the same reason, so a value only shown so far is
    /// never applied by a button that comes up later.
    pub(crate) fn settle_held_slider(&mut self) {
        if self.settings_page.held_slider().is_none() {
            return;
        }
        let elsewhere = self.keys_off_settings()
            || self.screen != crate::Screen::Home
            || self.tray_window_hidden
            || self.top_modal().is_some();
        self.settings_page.settle_held_slider(elsewhere);
    }

    /// Save what is typed in an open number box and close it, as a text field
    /// would lose the keyboard.
    fn leave_number_box(&mut self) -> Task<Message> {
        if self.settings_page.open_number_box().is_none() {
            return Task::none();
        }
        let saved = self.handle_settings(crate::views::SettingsMessage::NumberBoxSave);
        self.settings_page.close_number_box();
        saved
    }

    /// [`Self::leave_number_box`] for a click that gave `focused` the keyboard.
    /// A saved Interface Scale can lay the page out another way, and the field
    /// built anew there would come up without the keyboard: what was typed next
    /// ran as hotkeys.
    pub(crate) fn leave_number_box_for(
        &mut self,
        focused: Option<iced::widget::Id>,
    ) -> Task<Message> {
        let unsaved = self.settings_page.number_box_unsaved();
        let saved = self.leave_number_box();
        match focused.filter(|_| unsaved) {
            // Beside the save's tasks, not after them: the resize starts a timer
            // and artwork loads, and letters typed meanwhile ran as hotkeys.
            Some(field) => Task::batch([crate::widgets::focus_text_input_id(field), saved]),
            None => saved,
        }
    }

    /// Central dispatcher for every Settings-view message: routes nav /
    /// search / activation to the page state, and every `SettingsAction`
    /// write to its typed handler (general dispatch chain, WriteConfig,
    /// hotkeys, presets, logout).
    pub(crate) fn handle_settings(&mut self, msg: crate::views::SettingsMessage) -> Task<Message> {
        use crate::{views::SettingsMessage, widgets::settings_slider::SliderDrag};

        // A click elsewhere, a step or another row: the number typed so far is
        // saved before the message has its turn, as a field left would be.
        if self.settings_page.saves_number_first(&msg) {
            let saved = self.handle_settings(SettingsMessage::NumberBoxSave);
            return Task::batch([saved, self.handle_settings(msg)]);
        }

        // Mini-index pill click: precision-jump the detail pane to the
        // clicked section's header. Intercepted before the nav/dispatch
        // paths since it neither rebuilds entries nor goes through
        // `SettingsPage::update`.
        if let SettingsMessage::JumpToSection(header_idx) = msg {
            return self.handle_jump_to_section(header_idx);
        }

        // Keyboard nav and scrollbar seek always auto-scroll the focused row
        // into view; click auto-scrolls only when stable_viewport is off
        // (legacy scroll-on-click). With stable_viewport on, the clicked row
        // is already visible by definition, so the view stays put. Up/Down
        // step the sidebar instead while it holds the keyboard, and Enter /
        // Right from there bring the rows' cursor back into view (the wheel
        // may have scrolled it away).
        let on_rows = self.settings_page.focus == SettingsFocus::Detail;
        let is_detail_nav = (on_rows
            && matches!(
                msg,
                SettingsMessage::SlotListUp | SettingsMessage::SlotListDown
            ))
            || (!on_rows
                && matches!(
                    msg,
                    SettingsMessage::EditActivate | SettingsMessage::EditRight
                ))
            || matches!(msg, SettingsMessage::SlotListSetOffset(..))
            || (matches!(msg, SettingsMessage::SlotListClickItem(_))
                && !self.settings.stable_viewport);

        // Fast path: pure navigation messages don't need SettingsViewData at all
        // when entries are already cached — avoid disk I/O for arrow key nav.
        // Nothing is being edited here (both cursors are None), so a move only
        // steps the list and snaps off section headers. With the sidebar on the
        // keyboard, Up/Down change category instead, which needs the full path.
        if on_rows
            && !self.settings_page.cached_entries.is_empty()
            && self.settings_page.sub_list.is_none()
            && self.settings_page.font_sub_list.is_none()
            && self.settings_page.theme_sub_list.is_none()
            && self.settings_page.toggle_cursor.is_none()
            && self.settings_page.editing_index.is_none()
        {
            let total = self.settings_page.cached_entries.len().max(1);
            let slot_list = &mut self.settings_page.slot_list;
            // `Some(forward)`: the message was a pure move, and which way
            // header-snapping should step.
            let moved = match &msg {
                SettingsMessage::SlotListUp => {
                    slot_list.move_up(total);
                    Some(false)
                }
                SettingsMessage::SlotListDown => {
                    slot_list.move_down(total);
                    Some(true)
                }
                &SettingsMessage::SlotListSetOffset(offset, _) => {
                    slot_list.set_offset(offset, total);
                    Some(true)
                }
                _ => None,
            };
            if let Some(forward) = moved {
                self.settings_page.snap_to_non_header(forward);
                return Self::detail_pane_scroll_task();
            }
        }

        // Full path: build SettingsViewData (reads from theme system + config.toml)
        let rebuilding =
            self.settings_page.config_dirty || self.settings_page.cached_entries.is_empty();
        let data = self.build_settings_view_data();

        // Only rebuild entries when config has changed or entries are empty
        if rebuilding {
            self.settings_page.refresh_entries(&data);
            self.settings_page.config_dirty = false;
        }
        let had_box = self.settings_page.open_number_box().is_some();
        let slider_pressed = matches!(msg, SettingsMessage::SliderDrag(SliderDrag::Pressed(_)));
        // Enter on a typed Interface Scale, or its slider let go, lays the rows
        // out anew, and the one being edited could end up below the window.
        let scale_before = ((had_box && matches!(msg, SettingsMessage::EditActivate))
            || matches!(msg, SettingsMessage::SliderDrag(SliderDrag::Released)))
        .then(|| self.ui_scale());
        let held_until = self.settings_page.presses_held_until;
        let action = self.settings_page.update(msg, &data);
        // A box opened with Enter from the search field takes the keyboard
        // from it, or the digits go on into the search.
        let box_takes_keys = !had_box && self.settings_page.open_number_box().is_some();
        if box_takes_keys || slider_pressed {
            // The click that opens it, or holds the slider, ends these too, one
            // message later.
            self.nav_focus = None;
            self.open_menu = None;
        }
        let task = match action {
            crate::views::SettingsAction::None if box_takes_keys => {
                super::components::unfocus_all()
            }
            crate::views::SettingsAction::None => Task::none(),
            crate::views::SettingsAction::ExitSettings => self.handle_close_settings(),
            crate::views::SettingsAction::FocusHexInput => {
                crate::widgets::focus_text_input(crate::views::settings::HEX_EDITOR_INPUT_ID)
            }
            crate::views::SettingsAction::FocusSearch => {
                crate::widgets::focus_text_input(crate::views::settings::SETTINGS_SEARCH_INPUT_ID)
            }
            // Config writes (theme/visualizer TOML values)
            crate::views::SettingsAction::WriteConfig {
                key,
                value,
                description,
            } => self.handle_settings_write_config(key, value, description),
            crate::views::SettingsAction::WriteColorEntry {
                key,
                index,
                hex_color,
            } => {
                let is_theme = key.is_theme();
                if let Err(e) = key.write_color(index, &hex_color) {
                    tracing::warn!(" [SETTINGS] Failed to write color entry: {e}");
                } else if is_theme {
                    crate::theme::reload_theme();
                    self.settings_page.config_dirty = true;
                } else {
                    // Non-theme color arrays live in config.toml sub-tables
                    // the behavior config doesn't model — refresh the cached
                    // entries so the GUI reflects the write.
                    self.settings_page.config_dirty = true;
                    self.refresh_settings_entries_if_dirty();
                }
                Task::done(Message::Playback(crate::app_message::PlaybackMessage::Tick))
            }
            crate::views::SettingsAction::ApplyPreset { stem, display_name } => {
                self.apply_theme_preset(&stem, &display_name);
                Task::done(Message::Playback(crate::app_message::PlaybackMessage::Tick))
            }
            crate::views::SettingsAction::WriteFontFamily(family) => {
                self.sfx_engine.play(nokkvi_data::audio::SfxType::Backspace);
                // Font is now an app-level setting, not part of the theme
                crate::theme::set_font_family(family.clone());
                let family_owned = family;
                self.shell_spawn("persist_font_family", move |shell| async move {
                    shell.settings().set_font_family(family_owned).await
                });
                self.settings_page.config_dirty = true;
                Task::done(Message::Playback(crate::app_message::PlaybackMessage::Tick))
            }

            // Hotkey actions
            crate::views::SettingsAction::WriteHotkeyBinding { action, combo } => {
                self.handle_settings_write_hotkey(action, combo)
            }
            crate::views::SettingsAction::StealHotkeyBinding {
                action,
                combo,
                conflicting_action,
                old_combo,
            } => self.handle_settings_steal_hotkey(action, combo, conflicting_action, old_combo),
            crate::views::SettingsAction::ResetHotkeyBinding(action) => {
                self.handle_settings_reset_hotkey(action)
            }

            // General settings (redb-persisted app preferences)
            crate::views::SettingsAction::WriteGeneralSetting { key, value } => {
                self.sfx_engine.play(nokkvi_data::audio::SfxType::Backspace);
                self.settings_page.config_dirty = true;
                self.handle_settings_general(key, value)
            }

            // System actions
            crate::views::SettingsAction::Logout => self.handle_settings_logout(),
            crate::views::SettingsAction::OpenTextInput {
                key,
                current_value,
                label,
            } => {
                let placeholder = if key == "general.discord_app_id" {
                    "Application ID, e.g. 1234567890123456789"
                } else {
                    "e.g. /music/Library"
                };
                self.text_input_dialog.open(
                    format!("Edit: {label}"),
                    current_value,
                    placeholder,
                    crate::widgets::text_input_dialog::TextInputDialogAction::WriteGeneralSetting {
                        key,
                    },
                );
                Task::none()
            }
            crate::views::SettingsAction::OpenResetVisualizerDialog => {
                self.text_input_dialog.open_reset_visualizer_confirmation();
                Task::none()
            }
            crate::views::SettingsAction::OpenResetHotkeysDialog => {
                self.text_input_dialog.open_reset_hotkeys_confirmation();
                Task::none()
            }
            crate::views::SettingsAction::ResetTabOrder => {
                self.handle_reset_nav_tab_order();
                Task::none()
            }
            crate::views::SettingsAction::EditLayout => self.open_layout_editor(),
            crate::views::SettingsAction::OpenDefaultPlaylistPicker => {
                Task::done(Message::DefaultPlaylistPicker(
                    crate::widgets::default_playlist_picker::DefaultPlaylistPickerMessage::Open,
                ))
            }
            crate::views::SettingsAction::OpenListenBrainzTokenDialog => {
                let saved = self
                    .app_service
                    .as_ref()
                    .is_some_and(|s| s.listenbrainz_token().is_some());
                let placeholder = if saved {
                    "A token is saved — paste a new one to replace, or leave empty to disconnect"
                } else {
                    "Paste your token (leave empty to disconnect)"
                };
                self.text_input_dialog.open(
                    "ListenBrainz Token",
                    "",
                    placeholder,
                    crate::widgets::text_input_dialog::TextInputDialogAction::WriteListenBrainzToken,
                );
                // Mask the input — it's a secret.
                self.text_input_dialog.secure = true;
                Task::none()
            }
            crate::views::SettingsAction::VerifyListenBrainz => self.shell_task(
                |shell| async move {
                    let Some(token) = shell.listenbrainz_token() else {
                        return Err("no token set".to_string());
                    };
                    // Shared validate→name mapping; Some(name) = connected.
                    shell
                        .validate_listenbrainz_token_to_name(token)
                        .await
                        .map(Some)
                },
                |result| {
                    Message::Scrobble(crate::app_message::ScrobbleMessage::RadioVerifyResult(
                        result,
                    ))
                },
            ),
            crate::views::SettingsAction::OpenLastfmCredentialsDialog => {
                let saved = self
                    .app_service
                    .as_ref()
                    .is_some_and(|s| s.lastfm_credentials().is_some());
                let (key_ph, secret_ph) = if saved {
                    ("API key (saved — paste to replace)", "API secret (saved)")
                } else {
                    ("API key", "API secret")
                };
                self.text_input_dialog.open_two_fields(
                    "Last.fm API Credentials",
                    "",
                    key_ph,
                    "",
                    secret_ph,
                    crate::widgets::text_input_dialog::TextInputDialogAction::WriteLastfmCredentials,
                );
                self.text_input_dialog.secure = true; // mask both fields
                Task::none()
            }
            crate::views::SettingsAction::ConnectLastfm => self.shell_task(
                |shell| async move { shell.lastfm_begin_auth().await.map_err(|e| e.to_string()) },
                |result| {
                    Message::Scrobble(crate::app_message::ScrobbleMessage::LastfmAuthStarted(
                        result,
                    ))
                },
            ),
            crate::views::SettingsAction::DisconnectLastfm => {
                // Sync redb clear — done inline so the row status refreshes
                // immediately via the tail `refresh_settings_entries_if_dirty`.
                let result = self.app_service.as_ref().map(|s| s.disconnect_lastfm());
                match result {
                    Some(Ok(())) => self.toast_success("Last.fm disconnected"),
                    Some(Err(e)) => self.toast_error(format!("Last.fm: {e}")),
                    None => {}
                }
                self.settings_page.config_dirty = true;
                Task::none()
            }
        };

        self.refresh_settings_entries_if_dirty();
        self.settings_page.count_hold_from_now(held_until);

        // Detail-pane nav (Tab / Backspace / click / scrollbar seek): chain
        // a scroll task so the focused row stays in view. The sidebar and
        // sub-list paths skip this — only the right pane needs auto-scroll
        // (an open picker would otherwise re-scroll the dimmed background pane
        // on every cursor move).
        let rescaled =
            scale_before.is_some_and(|before| (before - self.ui_scale()).abs() > f32::EPSILON);
        if (is_detail_nav || rescaled)
            && self.settings_page.sub_list.is_none()
            && self.settings_page.font_sub_list.is_none()
            && self.settings_page.theme_sub_list.is_none()
        {
            Task::batch([task, Self::detail_pane_scroll_task()])
        } else {
            task
        }
    }

    /// Wear the theme picked in Browse Themes. A pick leaves the album art
    /// switches alone (someone who likes the cover's colors picks themes too),
    /// so its toast says what they still color, with nothing playing too: the
    /// theme's own accent is on screen only until the next song.
    pub(super) fn apply_theme_preset(&mut self, stem: &str, display_name: &str) {
        if let Err(e) = crate::views::settings::presets::apply_theme(stem) {
            tracing::warn!(" [SETTINGS] Failed to apply theme '{display_name}': {e}");
            self.toast_warn(format!("Failed to apply theme '{display_name}': {e}"));
            return;
        }
        tracing::info!(" [SETTINGS] Applied theme: {display_name}");
        // Reload theme immediately (watcher suppresses internal writes)
        crate::theme::reload_theme();
        // This toast says it all: no notice for an edit it came on top of.
        self.dynamic_accent.theme_edit = None;
        self.settings_page.config_dirty = true;
        match self.cover_follow().note() {
            Some(note) => self.toast.push(
                Toast::new(
                    format!("Applied theme: {display_name}. {note}."),
                    ToastLevel::Success,
                )
                .lasting(COVER_NOTE_DURATION),
            ),
            None => self.toast_success(format!("Applied theme: {display_name}")),
        }
    }

    /// Center the currently-focused detail-pane row in the visible viewport.
    ///
    /// The detail pane has variable-height rows (wrapped subtitles, value
    /// badges, color swatches), so this dispatches a measured widget operation
    /// that reads the focused row's REAL laid-out bounds and the scrollable's
    /// real frame, then scrolls to center it. Any fixed per-row pixel estimate
    /// drifts cumulatively — undershooting on tall rows (Hotkeys) and
    /// overshooting on short ones (Theme) — and walks the focused row out of
    /// view. See [`crate::widgets::scroll_into_view`]. No-op when no row is
    /// focused (e.g. an empty list).
    pub(super) fn detail_pane_scroll_task() -> Task<Message> {
        crate::widgets::scroll_into_view::center_in_scrollable(
            iced::widget::Id::new(crate::views::settings::DETAIL_SCROLLABLE_ID),
            iced::widget::Id::new(crate::views::settings::DETAIL_FOCUSED_ROW_ID),
        )
    }

    /// Advance the keyboard focus to the first item under the clicked section
    /// header, then center it in the detail pane (which leaves the section
    /// header visible just above). Subsequent Tab/Backspace navigation
    /// continues from where the user landed.
    fn handle_jump_to_section(&mut self, header_idx: usize) -> Task<Message> {
        let entries = &self.settings_page.cached_entries;
        if header_idx >= entries.len() {
            return Task::none();
        }

        let target_focus = (header_idx + 1).min(entries.len() - 1);
        self.settings_page.slot_list.viewport_offset = target_focus;
        self.settings_page.focus = SettingsFocus::Detail;
        self.settings_page.editing_index = None;
        self.settings_page.toggle_cursor = None;

        Self::detail_pane_scroll_task()
    }

    /// Rebuild the settings page's cached entries when the Settings view is
    /// showing and `config_dirty` is set (or the cache is empty).
    ///
    /// The settings VIEW renders `cached_entries` verbatim — entries are
    /// rebuilt here in the update path, never per frame. Every mutation of
    /// settings-visible state must either run inside `handle_settings`
    /// (covered by its tail call) or mark `config_dirty` and call this
    /// helper (e.g. the default-playlist picker, the chrome light-mode /
    /// crossfade toggles, hot-reload handlers). Off-Settings callers
    /// cheaply no-op — the dirty flag survives until `handle_switch_view`
    /// refreshes on entry.
    pub(crate) fn refresh_settings_entries_if_dirty(&mut self) {
        if self.current_view != crate::View::Settings {
            return;
        }
        if self.settings_page.config_dirty || self.settings_page.cached_entries.is_empty() {
            let new_data = self.build_settings_view_data();
            self.settings_page.refresh_entries(&new_data);
            self.settings_page.config_dirty = false;
        }
    }

    // =========================================================================
    // Config Writes (theme/visualizer TOML values)
    // =========================================================================

    fn handle_settings_write_config(
        &mut self,
        key: crate::config_writer::ConfigKey,
        value: crate::views::settings::items::SettingValue,
        description: Option<String>,
    ) -> Task<Message> {
        self.sfx_engine.play(nokkvi_data::audio::SfxType::Backspace);

        let is_theme = key.is_theme();
        let key_str = key.as_str().to_string();

        // `visualizer.*` keys take the dispatch-first path: mutate the
        // manager's in-memory config, and only persist on success (a
        // dispatch miss or type error must not leave disk ahead of memory
        // until restart).
        if !is_theme && key_str.starts_with("visualizer.") {
            return self.handle_visualizer_config_write(key_str, value, description);
        }

        // In `Clean` verbose-config mode the writer adds no `# description`
        // comments (only `[visualizer]` keys carry them — theme writes never
        // pass a comment). `On`/`Off` keep the documentation.
        let comment = if self.settings.verbose_config.writes_comments() {
            description.as_deref()
        } else {
            None
        };

        if let Err(e) = key.write(&value, comment) {
            tracing::warn!(" [SETTINGS] Failed to write config: {e}");
            self.toast_warn(format!("Failed to save setting: {e}"));
        } else if is_theme {
            crate::theme::reload_theme();
            self.settings_page.config_dirty = true;
        }
        Task::done(Message::Playback(crate::app_message::PlaybackMessage::Tick))
    }

    /// A `visualizer.*` config write, dispatch-FIRST: the table setter
    /// mutates the manager's in-memory config (validating and applying
    /// monstercat↔waves exclusivity); only on success does the manager write
    /// `[visualizer]` from memory, key by key, so config.toml gets every key
    /// the setter changed (the exclusivity companion too: config.toml wins on
    /// reload) and nothing else in the file moves. A key this write adds gets
    /// the row's description above it, outside `Clean`. Finishes through the
    /// slim `apply_visualizer_settings` path.
    pub(super) fn handle_visualizer_config_write(
        &mut self,
        key_str: String,
        value: crate::views::settings::items::SettingValue,
        description: Option<String>,
    ) -> Task<Message> {
        let Some(shell) = self.app_service.as_ref() else {
            return Task::none();
        };
        let mgr_arc = shell.settings().settings_manager();
        let describe = description
            .as_deref()
            .filter(|_| self.settings.verbose_config.writes_comments());
        let path = key_str.strip_prefix("visualizer.").unwrap_or(&key_str);
        let result = {
            let mut mgr = mgr_arc.blocking_lock();
            nokkvi_data::services::settings_tables::dispatch_visualizer_tab_setting(
                &key_str, value, &mut mgr,
            )
            .map(|res| {
                res.map(|effect| {
                    let written = mgr.write_visualizer_toml(describe.map(|text| (path, text)));
                    (effect, mgr.visualizer().clone(), written)
                })
            })
        };
        match result {
            Some(Ok((effect, after, written))) => {
                let apply_task = self.apply_visualizer_write(after, written);
                let side_task = self.dispatch_settings_side_effect(effect);
                Task::batch([apply_task, side_task])
            }
            Some(Err(e)) => {
                tracing::warn!(" [SETTINGS] Visualizer dispatch failed for {key_str}: {e:#}");
                self.toast_warn(format!("Failed to apply setting: {e}"));
                Task::none()
            }
            None => {
                tracing::warn!(" [SETTINGS] Unhandled visualizer key: {key_str}");
                Task::none()
            }
        }
    }

    /// Several `visualizer.*` settings changed as one, for a menu entry that
    /// moves more than its own row: one save, one apply, and one toast when
    /// the save fails.
    pub(super) fn change_visualizer_settings(
        &mut self,
        change: impl FnOnce(&mut nokkvi_data::types::visualizer_config::VisualizerConfig),
    ) -> Task<Message> {
        let Some(shell) = self.app_service.as_ref() else {
            return Task::none();
        };
        let mgr_arc = shell.settings().settings_manager();
        let (after, written) = {
            let mut mgr = mgr_arc.blocking_lock();
            let written = mgr
                .with_visualizer(change)
                .and_then(|()| mgr.write_visualizer_toml(None));
            (mgr.visualizer().clone(), written)
        };
        self.apply_visualizer_write(after, written)
    }

    /// The visualizer the manager holds after a write is in effect whether or
    /// not it reached config.toml, and the user is told when it did not.
    fn apply_visualizer_write(
        &mut self,
        after: nokkvi_data::types::visualizer_config::VisualizerConfig,
        written: anyhow::Result<()>,
    ) -> Task<Message> {
        if let Err(e) = written {
            tracing::warn!(" [SETTINGS] Failed to write config: {e}");
            self.toast_warn(format!("Failed to save setting: {e}"));
        }
        self.apply_visualizer_settings(after)
    }

    /// Slim apply path for a visualizer-only change: mirror it onto
    /// `self.settings.visualizer`, push the shared render config
    /// (change-gated), and refresh the settings entries. Deliberately NOT
    /// `handle_player_settings_loaded` — that startup-grade handler
    /// re-applies playback/SFX volume, engine modes, and column state from
    /// the manager's snapshot, and would clobber an in-flight async persist
    /// (e.g. a just-released volume slider) with a stale value.
    pub(crate) fn apply_visualizer_settings(
        &mut self,
        visualizer: nokkvi_data::types::visualizer_config::VisualizerConfig,
    ) -> Task<Message> {
        self.push_visualizer_to_shared(&visualizer);
        self.settings.visualizer = visualizer;
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        Task::done(Message::Playback(crate::app_message::PlaybackMessage::Tick))
    }

    // =========================================================================
    // Hotkey Actions
    // =========================================================================

    /// Shared result mapper for hotkey shell_task calls: Ok → HotkeyConfigUpdated,
    /// Err → warn! + toast. `label` describes the operation for log/toast messages.
    fn hotkey_result_handler(
        label: &'static str,
    ) -> impl Fn(
        anyhow::Result<nokkvi_data::types::hotkey_config::HotkeyConfig>,
    ) -> crate::app_message::Message {
        move |result| match result {
            Ok(config) => crate::app_message::Message::HotkeyConfigUpdated(config),
            Err(e) => {
                tracing::warn!(" [SETTINGS] Failed to {label}: {e}");
                crate::app_message::Message::Toast(crate::app_message::ToastMessage::Push(
                    nokkvi_data::types::toast::Toast::new(
                        format!("Failed to {label}: {e}"),
                        nokkvi_data::types::toast::ToastLevel::Warning,
                    ),
                ))
            }
        }
    }

    fn handle_settings_write_hotkey(
        &self,
        action: nokkvi_data::types::hotkey_config::HotkeyAction,
        combo: nokkvi_data::types::hotkey_config::KeyCombo,
    ) -> Task<Message> {
        tracing::info!(
            " [SETTINGS] WriteHotkeyBinding: {:?} -> {:?}",
            action,
            combo
        );
        self.sfx_engine.play(nokkvi_data::audio::SfxType::Backspace);
        self.shell_task(
            move |shell| async move { shell.settings().set_hotkey_binding(action, combo).await },
            Self::hotkey_result_handler("save hotkey binding"),
        )
    }

    fn handle_settings_steal_hotkey(
        &self,
        action: nokkvi_data::types::hotkey_config::HotkeyAction,
        combo: nokkvi_data::types::hotkey_config::KeyCombo,
        conflicting_action: nokkvi_data::types::hotkey_config::HotkeyAction,
        old_combo: nokkvi_data::types::hotkey_config::KeyCombo,
    ) -> Task<Message> {
        tracing::info!(
            " [SETTINGS] SwapHotkeyBinding: {:?} -> {:?}, {:?} -> {:?}",
            action,
            combo,
            conflicting_action,
            old_combo
        );
        self.sfx_engine.play(nokkvi_data::audio::SfxType::Backspace);
        self.shell_task(
            move |shell| async move {
                shell
                    .settings()
                    .set_hotkey_binding(conflicting_action, old_combo)
                    .await?;
                shell.settings().set_hotkey_binding(action, combo).await
            },
            Self::hotkey_result_handler("swap hotkey bindings"),
        )
    }

    fn handle_settings_reset_hotkey(
        &self,
        action: nokkvi_data::types::hotkey_config::HotkeyAction,
    ) -> Task<Message> {
        self.sfx_engine.play(nokkvi_data::audio::SfxType::Backspace);
        self.shell_task(
            move |shell| async move { shell.settings().reset_hotkey(&action).await },
            Self::hotkey_result_handler("reset hotkey"),
        )
    }

    pub(crate) fn handle_settings_reset_all_hotkeys(&mut self) -> Task<Message> {
        self.sfx_engine.play(nokkvi_data::audio::SfxType::Backspace);
        let reset_task = self.shell_task(
            |shell| async move { shell.settings().reset_all_hotkeys().await },
            Self::hotkey_result_handler("reset hotkeys"),
        );
        self.toast_success("All hotkeys reset to defaults".to_string());
        reset_task
    }

    // =========================================================================
    // General Settings (redb-persisted app preferences)
    // =========================================================================

    pub(super) fn handle_settings_general(
        &mut self,
        key: String,
        value: crate::views::settings::items::SettingValue,
    ) -> Task<Message> {
        // Every general/interface/playback key is now declared via
        // `define_settings!` in `nokkvi_data::services::settings_tables`. We
        // lock the manager mutex synchronously (`blocking_lock`) and
        // dispatch + sync the UI cache on this same frame so the
        // toggle/arrow input gives immediate visual feedback — the legacy
        // match arms mutated `Nokkvi.<field>` synchronously and any async
        // hop showed one frame of stale state, which read as "the click did
        // nothing." The setters and `save()` are fast (redb write); the UI
        // thread blocks for sub-millisecond at most. Setters that need
        // iced-aware follow-up work (toasts, atomic flips, follow-up
        // `Message` dispatch, the verbose-config writer chain) declare an
        // `on_dispatch:` closure that returns a `SettingsSideEffect`; the
        // UI handler maps that to a `Task<Message>` and `Task::batch`es it
        // alongside `handle_player_settings_loaded` so both effects land in
        // the same frame.
        //
        // WATCHPOINT — sync setter contract.
        // Every `SettingsManager::set_*` reachable via the dispatch chain stays
        // synchronous so this `blocking_lock()` finishes in sub-ms. Adding
        // `.await` inside a setter would jank the iced UI thread for the
        // duration of that work. The `sync_setters_only_under_blocking_lock`
        // test in `data/src/services/settings_tables/lock_watchpoint_test.rs`
        // greps the `SettingsManager` source and fails the build if a
        // `pub async fn set_` slips in — when that test trips, audit this
        // dispatch block before relaxing it.
        //
        // The Visible Tabs / Visible Buttons badges are not table settings:
        // together they are one list (`nav_hidden_items`), which
        // `set_nav_item_hidden` owns, the tab's Hide Tab menu entry beside
        // them.
        // The same for the player bar's Mode Buttons badges
        // (`player_bar_menu_modes`, `set_bar_mode_shown`).
        if let Some(mode) = crate::widgets::player_bar::ModeId::from_setting_key(&key) {
            match value {
                crate::views::settings::items::SettingValue::Bool(shown) => {
                    self.set_bar_mode_shown(mode, shown);
                }
                other => {
                    tracing::warn!(" [SETTINGS] {key} takes on or off, got {other:?}");
                }
            }
            return Task::none();
        }
        // And for Show as a List (`library_lists`, `show_as_list`).
        if let Some(view) = LibraryList::from_setting_key(&key) {
            match value {
                crate::views::settings::items::SettingValue::Bool(list) => {
                    self.show_as_list(view, list);
                    return self.covers_for_slots(view);
                }
                other => {
                    tracing::warn!(" [SETTINGS] {key} takes on or off, got {other:?}");
                }
            }
            return Task::none();
        }
        if let Some(item) = crate::widgets::nav_bar::NavItem::from_setting_key(&key) {
            match value {
                crate::views::settings::items::SettingValue::Bool(shown) => {
                    self.set_nav_item_hidden(item, !shown);
                }
                other => {
                    tracing::warn!(" [SETTINGS] {key} takes on or off, got {other:?}");
                }
            }
            return Task::none();
        }
        // A pick of the Player Style can change the panes too, saved in the
        // same write (`pick_player_style`).
        if key == super::player_style::PLAYER_STYLE_KEY {
            return match value {
                crate::views::settings::items::SettingValue::Enum { val, .. } => {
                    self.pick_player_style(PlayerStyle::from_label(&val))
                }
                other => {
                    tracing::warn!(" [SETTINGS] {key} takes a style, got {other:?}");
                    Task::none()
                }
            };
        }
        // The lit choice too: the style is the user's own from here on.
        if key == super::player_style::OVER_COVER_STYLE_KEY {
            self.layout.over_cover_under_card = None;
        }
        let Some(shell) = self.app_service.as_ref() else {
            return Task::none();
        };

        use nokkvi_data::types::player_settings::BitPerfectMode;

        use crate::views::settings::items::SettingValue;

        let mgr_arc = shell.settings().settings_manager();
        // Crossfade and bit-perfect are mutually-exclusive modes: whichever the
        // user just turned ON wins, clearing the sibling. Compute the intent
        // BEFORE `value` is moved into dispatch; apply the sibling clear inside
        // the same lock so the `get_player_settings` snapshot carries it.
        let enabling_crossfade =
            key == "general.crossfade_enabled" && matches!(value, SettingValue::Bool(true));
        let enabling_bit_perfect = key == "general.bit_perfect"
            && matches!(&value, SettingValue::Enum { val, .. }
                if BitPerfectMode::from_label(val) != BitPerfectMode::Off);
        let autoplay_off = settings_row_turns_autoplay_off(&key, &value);
        let result = {
            let mut mgr = mgr_arc.blocking_lock();
            nokkvi_data::services::settings_tables::dispatch_general_tab_setting(
                &key,
                value.clone(),
                &mut mgr,
            )
            .or_else(|| {
                nokkvi_data::services::settings_tables::dispatch_interface_tab_setting(
                    &key,
                    value.clone(),
                    &mut mgr,
                )
            })
            .or_else(|| {
                nokkvi_data::services::settings_tables::dispatch_playback_tab_setting(
                    &key, value, &mut mgr,
                )
            })
            // Deliberately NO dispatch_visualizer_tab_setting here:
            // visualizer.* keys route through WriteConfig →
            // handle_visualizer_config_write (config.toml is their only
            // store — this redb-persisting chain would mutate in-memory
            // state that silently reverts on the next reload).
            .map(|res| {
                res.map(|effect| {
                    // The paired switch-off is already applied in memory; a
                    // failed save only fails to persist it.
                    if enabling_crossfade && let Err(e) = mgr.set_bit_perfect(BitPerfectMode::Off) {
                        tracing::warn!(" Saving Bit-Perfect Off (for Crossfade) failed: {e:#}");
                    }
                    if enabling_bit_perfect && let Err(e) = mgr.set_crossfade_enabled(false) {
                        tracing::warn!(" Saving Crossfade Off (for Bit-Perfect) failed: {e:#}");
                    }
                    (effect, mgr.get_player_settings())
                })
            })
        };
        match result {
            Some(Ok((effect, p))) => self.finish_general_setting(autoplay_off, effect, p),
            Some(Err(e)) => {
                tracing::warn!(" [SETTINGS] Macro dispatch failed for {key}: {e:#}");
                Task::none()
            }
            None => {
                tracing::warn!(" [SETTINGS] Unhandled general setting key: {key}");
                Task::none()
            }
        }
    }

    /// The tail of a Settings-tab write whose setter ran: apply the settings
    /// it left in memory, run its side effect, and, when the write was the
    /// Autoplay row going off, Autoplay's going-off cleanup (the setting is
    /// already persisted by the setter).
    pub(crate) fn finish_general_setting(
        &mut self,
        autoplay_off: bool,
        effect: nokkvi_data::services::settings_tables::SettingsSideEffect,
        settings: crate::app_message::LivePlayerSettings,
    ) -> Task<Message> {
        let layout = self.settings.queue_layout;
        let state_task = self.handle_player_settings_loaded(settings);
        self.queue_layout_changed(layout);
        let side_task = self.dispatch_settings_side_effect(effect);
        let autoplay_task = if autoplay_off {
            self.autoplay_went_off(false)
        } else {
            Task::none()
        };
        Task::batch([state_task, side_task, autoplay_task])
    }

    /// Run the iced-side follow-up work that a setting's `on_dispatch:`
    /// hook requested. Returning `Task::none()` for [`SettingsSideEffect::None`]
    /// is the common case — only the legacy strangler-fig keys
    /// (`light_mode`, `show_album_artists_only`, `artwork_resolution`,
    /// `verbose_config`) emit non-`None` variants today. Visible to
    /// `crate::update::tests::settings` for direct unit coverage of the
    /// toast / light-mode / `LoadArtists` / verbose-config routing without
    /// having to stand up a full `AppService`.
    ///
    /// [`SettingsSideEffect::None`]: nokkvi_data::types::settings_side_effect::SettingsSideEffect::None
    pub(crate) fn dispatch_settings_side_effect(
        &mut self,
        effect: nokkvi_data::services::settings_tables::SettingsSideEffect,
    ) -> Task<Message> {
        use nokkvi_data::{
            services::settings_tables::SettingsSideEffect, types::toast::ToastLevel,
        };

        match effect {
            SettingsSideEffect::None => Task::none(),
            SettingsSideEffect::SetLightModeAtomic(on) => {
                crate::theme::set_light_mode(on);
                self.write_light_mode(on);
                // `handle_player_settings_loaded` already rebuilt the cached
                // entries this frame — but against the OLD atomic (it re-reads
                // config.toml from BEFORE the write above), consuming the
                // dirty flag. Rebuild here against the just-flipped atomic so
                // the Mode row and the `dark.`/`light.` palette key prefixes
                // track the new mode — same pattern as the chrome-menu path
                // (`handle_toggle_light_mode`). The config write is
                // watcher-suppressed, so no reload fixes this up later.
                self.settings_page.config_dirty = true;
                self.refresh_settings_entries_if_dirty();
                Task::done(Message::Playback(crate::app_message::PlaybackMessage::Tick))
            }
            SettingsSideEffect::Toast { level, message } => {
                match level {
                    ToastLevel::Info => self.toast_info(message),
                    ToastLevel::Success => self.toast_success(message),
                    ToastLevel::Warning => self.toast_warn(message),
                    ToastLevel::Error => self.toast_error(message),
                }
                Task::none()
            }
            SettingsSideEffect::LoadArtists => Task::done(Message::LoadArtists),
            SettingsSideEffect::WriteVerboseConfig { mode } => {
                // The macro's setter already saved the mode to redb
                // (`set_verbose_config` → `save_redb_only`). config.toml
                // follows here, every section through the manager's writer,
                // synchronously so the toast says what happened.
                let Some(shell) = self.app_service.as_ref() else {
                    return Task::none();
                };
                let result = shell
                    .settings()
                    .settings_manager()
                    .blocking_lock()
                    .write_all_toml_public();
                if let Err(e) = &result {
                    tracing::warn!(" [SETTINGS] Failed to rewrite config.toml: {e}");
                }
                match verbose_rewrite_toast(mode, &result) {
                    Ok(message) => self.toast_success(message),
                    Err(message) => self.toast_warn(message),
                }
                Task::none()
            }
        }
    }

    // =========================================================================
    // System Actions
    // =========================================================================

    pub(crate) fn handle_settings_logout(&mut self) -> Task<Message> {
        tracing::info!(" [SETTINGS] Logout requested");
        // An explicit logout revokes the session's API key on the server (a
        // session that merely expires keeps it until the next login replaces
        // it). The revoke takes the key-write lock right here, before the
        // teardown, so a login started right after waits for it rather than
        // having its fresh key revoked. It must be built before the teardown,
        // which drops `app_service`. A failure only warns.
        let revoke = self.app_service.as_ref().map_or_else(Task::none, |shell| {
            Task::perform(shell.revoke_api_key(), |result| match result {
                Ok(()) => Message::NoOp,
                Err(_) => Message::Toast(crate::app_message::ToastMessage::Push(
                    nokkvi_data::types::toast::Toast::new(
                        "Couldn't revoke nokkvi's API key on the server. Revoke it on \
                         Navidrome's Players page, or log in again to replace it."
                            .to_string(),
                        nokkvi_data::types::toast::ToastLevel::Warning,
                    ),
                )),
            })
        });
        // The kept play log goes with the login; an expired session and a
        // switch to another account keep it. Also ahead of the teardown.
        let forget = self.app_service.clone().map_or_else(Task::none, |shell| {
            Task::perform(async move { shell.forget_history().await }, |result| {
                if let Err(e) = result {
                    tracing::warn!(" [HISTORY] The kept play log can't be deleted: {e:#}");
                }
                Message::NoOp
            })
        });
        // Shared session teardown — see `Nokkvi::reset_session_state` in
        // `update/components.rs`. Logout is silent (user took the action,
        // no toast); the helper handles the engine-stop Task + redb
        // session clear + storage caching for re-login.
        let teardown = self.reset_session_state(crate::update::components::SessionEnd::Ended);
        Task::batch([revoke, forget, teardown])
    }
}

/// What the user is told after a change of `verbose_config` rewrote
/// config.toml: `Ok` for a success toast, `Err` for a warning.
pub(crate) fn verbose_rewrite_toast(
    mode: nokkvi_data::types::player_settings::VerboseConfig,
    result: &anyhow::Result<()>,
) -> Result<String, String> {
    use nokkvi_data::types::player_settings::VerboseConfig;
    match result {
        Err(e) => Err(format!("Failed to rewrite config.toml: {e}")),
        Ok(()) => Ok(match mode {
            VerboseConfig::On => "Config expanded — all defaults written",
            VerboseConfig::Off => "Config stripped — only non-default values remain",
            VerboseConfig::Clean => "Config minimized — non-default values only, no comments",
        }
        .to_string()),
    }
}

/// Whether a Settings-tab write is the Autoplay row turning Autoplay off.
pub(crate) fn settings_row_turns_autoplay_off(
    key: &str,
    value: &crate::views::settings::items::SettingValue,
) -> bool {
    key == "general.autoplay_enabled"
        && matches!(
            value,
            crate::views::settings::items::SettingValue::Bool(false)
        )
}
