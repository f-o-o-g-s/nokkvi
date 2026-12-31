//! Text Input Dialog
//!
//! A reusable overlay dialog with a text input field, submit/cancel buttons,
//! and keyboard handling (Enter to submit, Escape to cancel).
//!
//! Used for Rename Playlist, Save Queue as Playlist, and similar flows
//! that need a single text input from the user, and in confirmation-only
//! mode for deletes, resets, and the add-conflict confirm (a song the
//! target playlist already has, with a "Skip the N already there" box).

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{button, checkbox, column, combo_box, container, row, text, text_input},
};
use nokkvi_data::{
    types::radio_station::RadioStation,
    utils::{dedupe::without_present, noun::Noun},
};

use crate::{theme, widgets::text_field::text_field};

/// What action should happen when the dialog is submitted.
#[derive(Debug, Clone)]
pub enum TextInputDialogAction {
    /// Rename an existing playlist (holds playlist_id)
    RenamePlaylist(String),
    /// Create a new playlist from the current queue
    CreatePlaylistFromQueue,
    /// Overwrite an existing playlist with the current queue (holds playlist_id)
    OverwritePlaylistFromQueue(String),
    /// Delete a playlist (holds playlist_id, playlist_name)
    DeletePlaylist(String, String),
    /// Create a new playlist from specific song IDs ("Add to Playlist" flow)
    CreatePlaylistWithSongs(Vec<String>),
    /// Append song IDs to an existing playlist (playlist_id, song_ids)
    AppendToPlaylist(String, Vec<String>),
    /// Confirm an add whose target already holds some of the batch
    /// (`present`, each id once): with `skip_duplicates` only the missing
    /// songs are added, without it all of them.
    AppendToPlaylistConfirmed {
        playlist_id: String,
        playlist_name: String,
        song_ids: Vec<String>,
        present: Vec<String>,
    },
    /// Write a free-text general setting identified by key (e.g. "general.local_music_path")
    WriteGeneralSetting { key: String },
    /// Reset all non-color visualizer settings to defaults
    ResetVisualizerSettings,
    /// Reset all hotkey bindings to defaults
    ResetAllHotkeys,
    /// Save the pane layout on screen under the typed name (the layout
    /// editor's Save chip).
    SaveLayout,
    /// Create a new internet radio station
    CreateRadioStation,
    /// Delete an internet radio station (holds station id, station name)
    DeleteRadioStation(String, String),
    /// Edit an internet radio station (holds the whole station: the
    /// dialog shows its name and stream, and a save sends its home page back)
    EditRadioStation(RadioStation),
    /// Save (or clear, with an empty value) the ListenBrainz scrobble token to
    /// redb, then validate it.
    WriteListenBrainzToken,
    /// Save the Last.fm app key (primary field) + secret (secondary field).
    WriteLastfmCredentials,
    /// Complete Last.fm desktop auth: exchange the held request token (after the
    /// user authorized in the browser) for a session key.
    CompleteLastfmAuth(String),
    /// M7 Trawl bridge — save the resolved mix as an ordinary playlist
    /// (pre-resolved song ids in blend order; name from the input, public
    /// from the toggle). Cancel reopens the Trawl modal.
    CreatePlaylistFromTrawl(Vec<String>),
    /// M6 .nsp import — create a NEW smart playlist from the imported file
    /// (name from the input, public from the toggle, comment/rules from the
    /// file).
    ImportNspCreate {
        comment: String,
        rules: serde_json::Value,
    },
    /// M6 .nsp import — replace the RULES of an EXISTING owned smart
    /// playlist. `comment`/`public` carry the TARGET's current metadata
    /// (not the file's) so a rules-only update never silently blanks the
    /// comment or flips visibility; the name follows the (editable) input.
    /// `detach_sync` = also PUT `sync: false` (caps-gated at dialog-open on
    /// `sync_via_put`).
    ImportNspUpdate {
        playlist_id: String,
        detach_sync: bool,
        comment: String,
        public: bool,
        rules: serde_json::Value,
    },
    /// Forget a saved account (the account switcher's X). Never the one in
    /// use: the switcher draws no X there.
    RemoveAccount(nokkvi_data::credentials::SessionOwner),
    /// Delete nokkvi's own play record of the account in use.
    ClearPlayRecord,
}

/// An option in the playlist selection combo_box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaylistOption {
    /// Create a brand new playlist
    NewPlaylist,
    /// Overwrite an existing playlist
    Existing { id: String, name: String },
}

impl std::fmt::Display for PlaylistOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NewPlaylist => write!(f, "+ New playlist"),
            Self::Existing { name, .. } => write!(f, "{name}"),
        }
    }
}

/// State for the text input dialog overlay.
#[derive(Debug, Clone)]
pub struct TextInputDialogState {
    pub visible: bool,
    /// Opened, and the keyboard not handed over yet
    /// (`Nokkvi::focus_opened_dialog`).
    pub just_opened: bool,
    pub title: String,
    pub value: String,
    pub placeholder: String,
    pub action: Option<TextInputDialogAction>,
    /// combo_box state for playlist selection (only used in save-as-playlist flow)
    pub playlist_combo_state: combo_box::State<PlaylistOption>,
    /// Currently selected playlist option
    pub selected_playlist: Option<PlaylistOption>,
    /// Whether the dialog is in "save as playlist" mode (shows combo_box)
    pub save_playlist_mode: bool,
    /// Whether a newly created playlist is public. Visible in save-playlist mode
    /// when creating (not overwriting). Defaults to `true` per project policy.
    pub public: bool,
    /// Whether the dialog is in confirmation-only mode (no text input, just message + buttons)
    pub confirmation_only: bool,
    /// Warning/description message shown in confirmation-only mode
    pub confirmation_message: String,

    // Optional secondary input (for radio stations)
    pub secondary_value: Option<String>,
    pub secondary_placeholder: String,
    /// Mask the primary input (bullets) for secret entry, e.g. a scrobble token.
    pub secure: bool,
    /// Optional dimmed note rendered under the input/message — honesty copy
    /// for file-backed playlists (resurrect-on-scan, rules re-sync).
    pub note: Option<String>,
    /// The names of the playlists on the server, for the note that a new
    /// one's name is taken.
    pub taken_names: Vec<String>,
    /// Optional THIRD button `(label, action)` rendered between Cancel and
    /// the primary Submit — the .nsp-import collision dialog's "Create new"
    /// alternative. `SubmitExtra` swaps it in and submits.
    pub extra_action: Option<(String, TextInputDialogAction)>,
    /// The add-conflict confirm's "Skip the N already there" box. Checked
    /// by default.
    pub skip_duplicates: bool,
}

impl Default for TextInputDialogState {
    fn default() -> Self {
        Self {
            visible: false,
            just_opened: false,
            title: String::new(),
            value: String::new(),
            placeholder: String::new(),
            action: None,
            playlist_combo_state: combo_box::State::new(Vec::new()),
            selected_playlist: None,
            save_playlist_mode: false,
            public: true,
            confirmation_only: false,
            confirmation_message: String::new(),
            secondary_value: None,
            secondary_placeholder: String::new(),
            secure: false,
            note: None,
            taken_names: Vec::new(),
            extra_action: None,
            skip_duplicates: true,
        }
    }
}

impl TextInputDialogState {
    /// Reset all transient fields to defaults. Called at the start of every `open_*` method
    /// so each opener only needs to set the fields unique to its mode.
    fn reset_fields(&mut self) {
        self.visible = true;
        self.just_opened = true;
        self.title.clear();
        self.value.clear();
        self.placeholder.clear();
        self.action = None;
        self.playlist_combo_state = combo_box::State::new(Vec::new());
        self.selected_playlist = None;
        self.save_playlist_mode = false;
        self.public = true;
        self.confirmation_only = false;
        self.confirmation_message.clear();
        self.secondary_value = None;
        self.secondary_placeholder.clear();
        self.secure = false;
        self.note = None;
        self.taken_names.clear();
        self.extra_action = None;
        self.skip_duplicates = true;
    }

    /// Attach the dimmed note line to an already-opened dialog (the `open_*`
    /// helpers reset it, so call this after opening).
    pub fn set_note(&mut self, note: impl Into<String>) {
        self.note = Some(note.into());
    }

    /// Open the dialog with the given configuration.
    pub fn open(
        &mut self,
        title: impl Into<String>,
        value: impl Into<String>,
        placeholder: impl Into<String>,
        action: TextInputDialogAction,
    ) {
        self.reset_fields();
        self.title = title.into();
        self.value = value.into();
        self.placeholder = placeholder.into();
        self.action = Some(action);
    }

    /// Open the dialog with two input fields.
    pub fn open_two_fields(
        &mut self,
        title: impl Into<String>,
        value1: impl Into<String>,
        placeholder1: impl Into<String>,
        value2: impl Into<String>,
        placeholder2: impl Into<String>,
        action: TextInputDialogAction,
    ) {
        self.reset_fields();
        self.title = title.into();
        self.value = value1.into();
        self.placeholder = placeholder1.into();
        self.secondary_value = Some(value2.into());
        self.secondary_placeholder = placeholder2.into();
        self.action = Some(action);
    }

    /// Open the "Save Queue as Playlist" dialog. `playlists`: see
    /// [`Self::open_playlist_choice`].
    pub fn open_save_playlist(&mut self, playlists: &[(String, String, bool)]) {
        self.open_playlist_choice(
            "Save Queue as Playlist",
            TextInputDialogAction::CreatePlaylistFromQueue,
            playlists,
        );
    }

    /// Open the "Add to Playlist" dialog for the pre-resolved `song_ids`.
    /// `playlists`: see [`Self::open_playlist_choice`].
    pub fn open_add_to_playlist(
        &mut self,
        playlists: &[(String, String, bool)],
        song_ids: Vec<String>,
    ) {
        self.open_playlist_choice(
            "Add to Playlist",
            TextInputDialogAction::CreatePlaylistWithSongs(song_ids),
            playlists,
        );
    }

    /// A new playlist or one of those there are. `playlists` is every one on
    /// the server as `(id, name, is_smart)`, by name: each name is taken
    /// ([`Self::taken_names`]), but a smart playlist can't be picked, since
    /// its songs are not the user's to set.
    fn open_playlist_choice(
        &mut self,
        title: &str,
        action: TextInputDialogAction,
        playlists: &[(String, String, bool)],
    ) {
        self.reset_fields();
        self.title = title.to_owned();
        self.placeholder = "Playlist name...".to_string();
        self.action = Some(action);
        self.taken_names = playlists.iter().map(|(_, name, _)| name.clone()).collect();

        let mut options = vec![PlaylistOption::NewPlaylist];
        options.extend(playlists.iter().filter(|(_, _, is_smart)| !is_smart).map(
            |(id, name, _)| PlaylistOption::Existing {
                id: id.clone(),
                name: name.clone(),
            },
        ));
        self.playlist_combo_state = combo_box::State::new(options);
        self.selected_playlist = Some(PlaylistOption::NewPlaylist);
        self.save_playlist_mode = true;
    }

    /// Open a confirmation-only dialog (no text input, just a message + Delete/Cancel).
    pub fn open_delete_confirmation(
        &mut self,
        playlist_id: String,
        playlist_name: String,
        file_backed: bool,
    ) {
        self.reset_fields();
        self.title = "Delete Playlist".to_string();
        self.confirmation_message = format!("This will permanently delete \"{playlist_name}\".");
        if file_backed {
            // Honest resurrect copy — verified against the server's scan
            // import: a deleted row leaves nothing for the path lookup to
            // find, so the backing file re-imports unconditionally. No
            // client-side action prevents it while the file exists.
            self.note = Some(
                "This playlist is backed by a file on the server — it will return \
                 on the next scan unless that file is removed."
                    .to_owned(),
            );
        }
        self.action = Some(TextInputDialogAction::DeletePlaylist(
            playlist_id,
            playlist_name,
        ));
        self.confirmation_only = true;
    }

    /// Open a confirmation-only dialog for deleting a radio station.
    pub fn open_delete_radio_confirmation(&mut self, station_id: String, station_name: String) {
        self.reset_fields();
        self.title = "Delete Radio Station".to_string();
        self.confirmation_message = format!("This will permanently delete \"{station_name}\".");
        self.action = Some(TextInputDialogAction::DeleteRadioStation(
            station_id,
            station_name,
        ));
        self.confirmation_only = true;
    }

    /// Open the confirm for forgetting the saved account `owner`, whose
    /// `user@host` name is `label`.
    pub fn open_remove_account_confirmation(
        &mut self,
        owner: nokkvi_data::credentials::SessionOwner,
        label: &str,
    ) {
        self.reset_fields();
        self.title = format!("Remove {label}");
        crate::state::REMOVE_ACCOUNT_NOTE.clone_into(&mut self.confirmation_message);
        self.action = Some(TextInputDialogAction::RemoveAccount(owner));
        self.confirmation_only = true;
    }

    /// Open the confirm for deleting nokkvi's own play record: what goes, and
    /// what stays.
    pub fn open_clear_play_record_confirmation(&mut self) {
        self.reset_fields();
        self.title = "Clear This Record".to_string();
        self.confirmation_message =
            "This deletes what nokkvi kept on this PC: how long each song and station played, \
             and what you skipped. It can't be brought back.\n\nThe play log on the server and \
             your ListenBrainz listens stay as they are."
                .to_string();
        self.action = Some(TextInputDialogAction::ClearPlayRecord);
        self.confirmation_only = true;
    }

    /// Open the "authorize then confirm" dialog for Last.fm desktop auth,
    /// carrying the request `token` to exchange on confirm.
    pub fn open_lastfm_auth_confirmation(&mut self, token: String) {
        self.reset_fields();
        self.title = "Connect Last.fm".to_string();
        self.confirmation_message =
            "Authorize nokkvi in the browser window that just opened, then click Confirm."
                .to_string();
        self.action = Some(TextInputDialogAction::CompleteLastfmAuth(token));
        self.confirmation_only = true;
    }

    /// Open a confirmation dialog for resetting visualizer settings.
    pub fn open_reset_visualizer_confirmation(&mut self) {
        self.reset_fields();
        self.title = "Reset Visualizer Settings".to_string();
        self.confirmation_message =
            "This will reset all non-color visualizer settings to their defaults.".to_string();
        self.action = Some(TextInputDialogAction::ResetVisualizerSettings);
        self.confirmation_only = true;
    }

    /// Open a confirmation dialog for resetting all hotkey bindings.
    pub fn open_reset_hotkeys_confirmation(&mut self) {
        self.reset_fields();
        self.title = "Reset All Hotkeys".to_string();
        self.confirmation_message =
            "This will restore all hotkey bindings to their defaults.".to_string();
        self.action = Some(TextInputDialogAction::ResetAllHotkeys);
        self.confirmation_only = true;
    }

    /// Open the confirm for an add whose target already holds some of the
    /// batch (`present`: those ids, each once).
    pub fn open_add_conflict(
        &mut self,
        playlist_id: String,
        playlist_name: String,
        song_ids: Vec<String>,
        present: Vec<String>,
    ) {
        self.reset_fields();
        self.title = "Add to Playlist".to_string();
        let (already_there, total) = add_conflict_counts(&song_ids, &present);
        self.confirmation_message = if already_there < total {
            let verb = if already_there == 1 { "is" } else { "are" };
            format!("{already_there} of {total} songs {verb} already in \"{playlist_name}\".")
        } else if total == 1 {
            format!("This song is already in \"{playlist_name}\".")
        } else {
            format!("All {total} songs are already in \"{playlist_name}\".")
        };
        self.action = Some(TextInputDialogAction::AppendToPlaylistConfirmed {
            playlist_id,
            playlist_name,
            song_ids,
            present,
        });
        self.confirmation_only = true;
    }

    /// How many songs the add-conflict confirm's box would skip, when the
    /// box is offered: `None` for any other dialog, and when every song is
    /// already there (the confirm then offers "Add anyway" alone).
    pub(crate) fn skip_duplicates_offer(&self) -> Option<usize> {
        match &self.action {
            Some(TextInputDialogAction::AppendToPlaylistConfirmed {
                song_ids, present, ..
            }) => {
                let (already_there, total) = add_conflict_counts(song_ids, present);
                (already_there < total).then_some(already_there)
            }
            _ => None,
        }
    }

    /// Close and reset the dialog.
    pub fn close(&mut self) {
        self.reset_fields();
        self.visible = false;
        self.just_opened = false;
    }

    /// The playlist picker names an existing playlist (overwrite / append).
    fn is_overwrite(&self) -> bool {
        matches!(
            self.selected_playlist,
            Some(PlaylistOption::Existing { .. })
        )
    }

    /// Whether the primary button is drawn in the destructive red: only a
    /// delete confirmation (removing a saved account deletes its saved
    /// login). Exhaustive on purpose, like the confirmation labels in
    /// [`Self::submit_label`]: a new action has to pick a side, so a new
    /// confirm can't inherit the red by default.
    pub(crate) fn is_destructive(&self) -> bool {
        use TextInputDialogAction as A;
        self.confirmation_only
            && match &self.action {
                Some(
                    A::DeletePlaylist(..)
                    | A::DeleteRadioStation(..)
                    | A::RemoveAccount(_)
                    | A::ClearPlayRecord,
                ) => true,
                Some(
                    A::RenamePlaylist(_)
                    | A::CreatePlaylistFromQueue
                    | A::OverwritePlaylistFromQueue(_)
                    | A::CreatePlaylistWithSongs(_)
                    | A::AppendToPlaylist(..)
                    | A::AppendToPlaylistConfirmed { .. }
                    | A::WriteGeneralSetting { .. }
                    | A::ResetVisualizerSettings
                    | A::ResetAllHotkeys
                    | A::SaveLayout
                    | A::CreateRadioStation
                    | A::EditRadioStation(_)
                    | A::WriteListenBrainzToken
                    | A::WriteLastfmCredentials
                    | A::CompleteLastfmAuth(_)
                    | A::CreatePlaylistFromTrawl(_)
                    | A::ImportNspCreate { .. }
                    | A::ImportNspUpdate { .. },
                )
                | None => false,
            }
    }

    /// The primary button's label.
    pub(crate) fn submit_label(&self) -> &'static str {
        let is_add_to_playlist = matches!(
            self.action,
            Some(
                TextInputDialogAction::CreatePlaylistWithSongs(_)
                    | TextInputDialogAction::AppendToPlaylist(_, _)
            )
        );
        if self.confirmation_only {
            // Exhaustive: "Delete" only where the action deletes.
            use TextInputDialogAction as A;
            match &self.action {
                Some(A::DeletePlaylist(..) | A::DeleteRadioStation(..)) => "Delete",
                Some(A::RemoveAccount(_)) => "Remove",
                Some(A::ClearPlayRecord) => "Clear",
                Some(A::ResetVisualizerSettings | A::ResetAllHotkeys) => "Reset",
                Some(A::AppendToPlaylistConfirmed { .. }) => {
                    if self.skip_duplicates_offer().is_some() {
                        "Add"
                    } else {
                        "Add anyway"
                    }
                }
                Some(
                    A::CompleteLastfmAuth(_)
                    | A::RenamePlaylist(_)
                    | A::CreatePlaylistFromQueue
                    | A::OverwritePlaylistFromQueue(_)
                    | A::CreatePlaylistWithSongs(_)
                    | A::AppendToPlaylist(..)
                    | A::WriteGeneralSetting { .. }
                    | A::SaveLayout
                    | A::CreateRadioStation
                    | A::EditRadioStation(_)
                    | A::WriteListenBrainzToken
                    | A::WriteLastfmCredentials
                    | A::CreatePlaylistFromTrawl(_)
                    | A::ImportNspCreate { .. }
                    | A::ImportNspUpdate { .. },
                )
                | None => "Confirm",
            }
        } else if self.is_overwrite() {
            if is_add_to_playlist {
                "Add"
            } else {
                "Overwrite"
            }
        } else if self.save_playlist_mode {
            if is_add_to_playlist { "Add" } else { "Create" }
        } else if matches!(
            self.action,
            Some(
                TextInputDialogAction::CreatePlaylistFromTrawl(_)
                    | TextInputDialogAction::ImportNspCreate { .. }
            )
        ) {
            "Create"
        } else if matches!(
            self.action,
            Some(TextInputDialogAction::ImportNspUpdate { .. })
        ) {
            "Update"
        } else {
            "Submit"
        }
    }
}

/// Messages emitted by the text input dialog.
#[derive(Debug, Clone)]
pub enum TextInputDialogMessage {
    /// Text input value changed
    ValueChanged(String),
    /// Secondary text input value changed
    SecondaryValueChanged(String),
    /// User submitted (Enter key or Submit button)
    Submit,
    /// User pressed the optional third button — submit `extra_action`
    /// instead of the primary action.
    SubmitExtra,

    /// User cancelled (Escape key or Cancel button)
    Cancel,
    /// User selected a playlist option from the combo_box
    PlaylistSelected(PlaylistOption),
    /// User toggled the "Public" checkbox in save-as-playlist mode
    PublicToggled(bool),
    /// User toggled the add-conflict confirm's "Skip the N already there" box
    SkipDuplicatesToggled(bool),
}

/// `(songs already there, songs in the batch)` for an add conflict. A
/// repeat inside the batch counts as a song of its own. The skip box is
/// offered while the first is below the second (see
/// [`TextInputDialogState::skip_duplicates_offer`]).
pub(crate) fn add_conflict_counts(song_ids: &[String], present: &[String]) -> (usize, usize) {
    let total = song_ids.len();
    (total - without_present(song_ids, present).len(), total)
}

/// Unique text_input ID for the dialog (for focus management)
pub(crate) const DIALOG_INPUT_ID: &str = "text_input_dialog_input";

/// Shared text_input styling for all dialog input fields (primary, secondary, combo_box).
fn dialog_input_style(_theme: &iced::Theme, status: text_input::Status) -> text_input::Style {
    text_input::Style {
        background: theme::bg0_soft().into(),
        border: iced::Border {
            color: if matches!(status, text_input::Status::Focused { .. }) {
                theme::accent_bright()
            } else {
                iced::Color::TRANSPARENT
            },
            width: 2.0,
            radius: theme::ui_border_radius(),
        },
        placeholder: theme::fg4(),
        value: theme::fg0(),
        selection: theme::selection_color(),
    }
}

/// Shared checkbox styling for the dialog's boxes (Public, Skip duplicates).
fn dialog_checkbox_style(_theme: &iced::Theme, status: checkbox::Status) -> checkbox::Style {
    let is_checked = matches!(
        status,
        checkbox::Status::Active { is_checked: true }
            | checkbox::Status::Hovered { is_checked: true }
            | checkbox::Status::Disabled { is_checked: true }
    );
    checkbox::Style {
        background: if is_checked {
            theme::accent_fill_calm().into()
        } else {
            theme::bg0_soft().into()
        },
        // The check mark sits on the accent fill, so it takes that fill's own
        // legible ink (black or white), on static themes too.
        icon_color: theme::legible_text_on(theme::accent_fill_calm()),
        border: iced::Border {
            color: if is_checked {
                theme::accent_fill()
            } else {
                theme::bg3()
            },
            width: 1.0,
            radius: theme::ui_border_radius(),
        },
        text_color: Some(theme::fg2()),
    }
}

/// Render the dialog overlay. Returns `None` if not visible.
///
/// The returned Element should be pushed onto the Stack in `home_view`.
pub(crate) fn text_input_dialog_overlay<'a>(
    state: &'a TextInputDialogState,
) -> Option<Element<'a, TextInputDialogMessage>> {
    if !state.visible {
        return None;
    }

    let title_text = text(&state.title)
        .size(16)
        .font(theme::ui_font())
        .color(theme::fg0());

    let is_overwrite = state.is_overwrite();

    // Build dialog content elements
    let mut content = column![title_text]
        .spacing(12)
        .padding(20)
        .width(Length::Fixed(360.0));

    // Playlist selection combo_box (only for save-as-playlist flow)
    if state.save_playlist_mode {
        let combo = combo_box(
            &state.playlist_combo_state,
            "Search playlists...",
            state.selected_playlist.as_ref(),
            TextInputDialogMessage::PlaylistSelected,
        )
        .width(Length::Fill)
        .size(13.0)
        .font(theme::ui_font())
        .padding([8, 8])
        .input_style(dialog_input_style)
        .menu_style(|_theme| iced::widget::overlay::menu::Style {
            text_color: theme::fg0(),
            background: theme::bg1().into(),
            border: iced::Border {
                color: theme::accent_bright(),
                width: 2.0,
                radius: theme::ui_border_radius(),
            },
            selected_text_color: theme::on_accent_fill(),
            selected_background: theme::accent_fill().into(),
            shadow: iced::Shadow::default(),
        });

        // Icon label next to combo_box: list-plus for new, list-music for existing
        let icon_path = if matches!(state.selected_playlist, Some(PlaylistOption::NewPlaylist)) {
            "assets/icons/list-plus.svg"
        } else {
            "assets/icons/list-music.svg"
        };
        let combo_icon = crate::embedded_svg::svg_widget(icon_path)
            .width(Length::Fixed(16.0))
            .height(Length::Fixed(16.0))
            .style(|_theme, _status| iced::widget::svg::Style {
                color: Some(theme::accent()),
            });

        content = content.push(
            row![combo_icon, combo]
                .spacing(8)
                .align_y(Alignment::Center)
                .boxed(),
        );
    }

    // Confirmation-only mode: show warning message, no text input
    if state.confirmation_only {
        let warning = text(&state.confirmation_message)
            .size(13)
            .font(theme::ui_font())
            .color(theme::fg3());
        content = content.push(warning.boxed());
        // The add-conflict confirm's box: skip the songs already there.
        if let Some(already_there) = state.skip_duplicates_offer() {
            let skip_check = checkbox(state.skip_duplicates)
                .label(format!("Skip the {already_there} already there"))
                .on_toggle(TextInputDialogMessage::SkipDuplicatesToggled)
                .size(14)
                .text_size(13)
                .font(theme::ui_font())
                .style(dialog_checkbox_style);
            content = content.push(skip_check.boxed());
        }
    } else if !is_overwrite {
        // An empty token forgets the saved one, which a second tap of the Enter
        // that opened the dialog must not do: that takes the button. Enter
        // leaves the field empty then; one with nothing to send types a line
        // break.
        let empty_token = state.value.trim().is_empty()
            && matches!(
                state.action,
                Some(TextInputDialogAction::WriteListenBrainzToken)
            );
        let on_enter = if empty_token {
            TextInputDialogMessage::ValueChanged(String::new())
        } else {
            TextInputDialogMessage::Submit
        };
        // Text input — shown when creating a new playlist (not overwriting) or for non-playlist flows
        let input = text_field(
            &state.placeholder,
            &state.value,
            theme::ui_font(),
            |input| {
                input
                    .id(DIALOG_INPUT_ID)
                    .on_input(TextInputDialogMessage::ValueChanged)
                    .on_submit(on_enter)
                    .secure(state.secure)
                    .padding(8)
                    .size(14)
                    .width(Length::Fill)
                    .style(dialog_input_style)
            },
        );
        // In any playlist-creation flow, prefix the input with a pencil glyph.
        // For save-as-playlist this aligns with the combo_box's leading icon;
        // for the standalone Create-New-Playlist flow it just signals intent.
        // Other dialog flows (radio station, settings) render the input naked.
        let is_playlist_naming_flow = state.save_playlist_mode
            || matches!(
                state.action,
                Some(
                    TextInputDialogAction::CreatePlaylistFromTrawl(_)
                        | TextInputDialogAction::ImportNspCreate { .. }
                        | TextInputDialogAction::ImportNspUpdate { .. }
                )
            );
        if is_playlist_naming_flow {
            let input_icon = crate::embedded_svg::svg_widget("assets/icons/pencil-line.svg")
                .width(Length::Fixed(16.0))
                .height(Length::Fixed(16.0))
                .style(|_theme, _status| iced::widget::svg::Style {
                    color: Some(theme::accent()),
                });
            content = content.push(
                row![input_icon, input]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .boxed(),
            );
        } else {
            content = content.push(input.boxed());
        }

        if let Some(sec_val) = &state.secondary_value {
            let input2 = text_field(
                &state.secondary_placeholder,
                sec_val,
                theme::ui_font(),
                |input| {
                    input
                        .on_input(TextInputDialogMessage::SecondaryValueChanged)
                        .on_submit(TextInputDialogMessage::Submit)
                        .secure(state.secure)
                        .padding(8)
                        .size(14)
                        .width(Length::Fill)
                        .style(dialog_input_style)
                },
            );
            content = content.push(input2.boxed());
        }
    }

    // Public/Private toggle — shown for any playlist-creation flow that's
    // not overwriting an existing playlist. Default-public.
    // Note: ImportNspUpdate deliberately omitted — a rules-only update keeps
    // the target's visibility, so no toggle is shown.
    let public_toggle_visible = !is_overwrite
        && !state.confirmation_only
        && (state.save_playlist_mode
            || matches!(
                state.action,
                Some(
                    TextInputDialogAction::CreatePlaylistFromTrawl(_)
                        | TextInputDialogAction::ImportNspCreate { .. }
                )
            ));
    if public_toggle_visible {
        let public_check = checkbox(state.public)
            .label("Public")
            .on_toggle(TextInputDialogMessage::PublicToggled)
            .size(14)
            .text_size(13)
            .font(theme::ui_font())
            .style(dialog_checkbox_style);
        // Indent to align with the input content (16px icon + 8px spacing).
        content = content.push(
            container(public_check)
                .padding(iced::Padding {
                    left: 24.0,
                    ..Default::default()
                })
                .boxed(),
        );
    }

    // Overwrite/append confirmation message
    if is_overwrite && let Some(PlaylistOption::Existing { name, .. }) = &state.selected_playlist {
        let is_append = matches!(
            state.action,
            Some(TextInputDialogAction::AppendToPlaylist(_, _))
        );
        let warning_text = if is_append {
            let count = match &state.action {
                Some(TextInputDialogAction::AppendToPlaylist(_, ids)) => ids.len(),
                _ => 0,
            };
            format!("Will add {} to \"{name}\".", Noun::SONG.count(count))
        } else {
            format!("This will replace all tracks in \"{name}\".")
        };
        let warning = text(warning_text)
            .size(12)
            .font(theme::ui_font())
            .color(theme::fg3());
        content = content.push(warning.boxed());
    }

    // Dimmed note line (file-backed honesty copy) — rendered after the
    // input/message in every mode, capped to the dialog's width.
    if let Some(note) = &state.note {
        let note_text = text(note)
            .size(12)
            .font(theme::ui_font())
            .color(theme::fg3());
        content = content.push(container(note_text).width(Length::Fixed(340.0)).boxed());
    }

    // Submit / Cancel buttons
    let is_destructive = state.is_destructive();
    let submit_label = state.submit_label();

    let submit_btn = button(
        container(
            text(submit_label)
                .size(13)
                .font(theme::ui_font())
                .color(theme::fg0()),
        )
        .padding([4, 16]),
    )
    .on_press(TextInputDialogMessage::Submit)
    .style(move |_theme, status| {
        let (bg, border_color) = if is_destructive {
            // Destructive red-tinted style for delete actions
            let red = iced::Color::from_rgb(0.8, 0.2, 0.2);
            let red_bright = iced::Color::from_rgb(0.9, 0.3, 0.3);
            match status {
                button::Status::Hovered | button::Status::Pressed => (theme::bg2(), red_bright),
                _ => (theme::bg3(), red),
            }
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => {
                    (theme::bg2(), theme::accent())
                }
                _ => (theme::bg3(), theme::accent_bright()),
            }
        };
        button::Style {
            background: Some(bg.into()),
            text_color: theme::fg0(),
            border: iced::Border {
                color: border_color,
                width: 1.0,
                radius: theme::ui_border_radius(),
            },
            ..Default::default()
        }
    });

    let cancel_btn = button(
        container(
            text("Cancel")
                .size(13)
                .font(theme::ui_font())
                .color(theme::fg2()),
        )
        .padding([4, 16]),
    )
    .on_press(TextInputDialogMessage::Cancel)
    .style(|_theme, status| {
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => Some(theme::bg2().into()),
            _ => None,
        };
        button::Style {
            background: bg,
            text_color: theme::fg2(),
            border: iced::Border {
                color: theme::bg3(),
                width: 1.0,
                radius: theme::ui_border_radius(),
            },
            ..Default::default()
        }
    });

    // Optional third button (the .nsp-import "Create new" alternative) —
    // between Cancel and the primary Submit, so the overwriting primary
    // stays LAST. Styled like the primary's non-destructive look.
    let mut button_row = row![cancel_btn].spacing(8).align_y(Alignment::Center);
    if let Some((label, _)) = &state.extra_action {
        let extra_btn = button(
            container(
                text(label.as_str())
                    .size(13)
                    .font(theme::ui_font())
                    .color(theme::fg0()),
            )
            .padding([4, 16]),
        )
        .on_press(TextInputDialogMessage::SubmitExtra)
        .style(|_theme, status| {
            let (bg, border_color) = match status {
                button::Status::Hovered | button::Status::Pressed => {
                    (theme::bg2(), theme::accent())
                }
                _ => (theme::bg3(), theme::accent_bright()),
            };
            button::Style {
                background: Some(bg.into()),
                text_color: theme::fg0(),
                border: iced::Border {
                    color: border_color,
                    width: 1.0,
                    radius: theme::ui_border_radius(),
                },
                ..Default::default()
            }
        });
        button_row = button_row.push(extra_btn.boxed());
    }
    button_row = button_row.push(submit_btn.boxed());

    content = content.push(button_row.boxed());

    // Shared modal frame: bg0_hard fill + 1 px accent_bright outline +
    // ui_radius_lg corners. Five overlay modals route through this helper.
    let dialog_box = container(content)
        .style(theme::modal_frame_style)
        .width(Length::Shrink);

    // ── Backdrop + opaque wrapper (prevents click-through) ───────
    // Backdrop click fires Cancel — matches about/info/eq modal pattern.
    Some(theme::modal_scaffold(
        dialog_box.boxed(),
        TextInputDialogMessage::Cancel,
        theme::MODAL_BACKDROP_ALPHA,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(open: impl FnOnce(&mut TextInputDialogState)) -> TextInputDialogState {
        let mut state = TextInputDialogState::default();
        open(&mut state);
        state
    }

    fn existing() -> PlaylistOption {
        PlaylistOption::Existing {
            id: "pl1".into(),
            name: "Road Trip".into(),
        }
    }

    /// Every confirmation the app opens today: its label, and whether it is
    /// drawn in the destructive red.
    #[test]
    fn confirmation_labels_and_destructive_flags() {
        let cases: [(TextInputDialogState, &str, bool); 7] = [
            (
                opened(TextInputDialogState::open_clear_play_record_confirmation),
                "Clear",
                true,
            ),
            (
                opened(|s| {
                    s.open_remove_account_confirmation(
                        nokkvi_data::credentials::SessionOwner {
                            server_url: "http://localhost:4533".into(),
                            username: "foogs".into(),
                        },
                        "foogs@localhost:4533",
                    );
                }),
                "Remove",
                true,
            ),
            (
                opened(|s| s.open_delete_confirmation("pl1".into(), "Road Trip".into(), false)),
                "Delete",
                true,
            ),
            (
                opened(|s| s.open_delete_radio_confirmation("r1".into(), "KEXP".into())),
                "Delete",
                true,
            ),
            (
                opened(TextInputDialogState::open_reset_visualizer_confirmation),
                "Reset",
                false,
            ),
            (
                opened(TextInputDialogState::open_reset_hotkeys_confirmation),
                "Reset",
                false,
            ),
            (
                opened(|s| s.open_lastfm_auth_confirmation("tok".into())),
                "Confirm",
                false,
            ),
        ];
        for (state, label, destructive) in cases {
            assert_eq!(state.submit_label(), label, "{}", state.title);
            assert_eq!(state.is_destructive(), destructive, "{}", state.title);
        }
    }

    #[tokio::test]
    async fn the_dialogs_buttons_do_what_they_say() {
        let renderer = crate::test_helpers::software_renderer().await;
        let state = opened(|s| s.open_delete_confirmation("pl1".into(), "Road Trip".into(), false));
        let dialog = text_input_dialog_overlay(&state).expect("an open dialog");
        let mut hand = crate::test_helpers::Hand::new(&renderer, dialog, (800.0, 600.0));
        for (says, sends) in [("Delete", "[Submit]"), ("Cancel", "[Cancel]")] {
            let sent = hand.click_on(says);
            assert_eq!(format!("{sent:?}"), sends, "{says}");
        }
    }

    /// Enter in the field submits. The repeats of the held Enter that opened
    /// the dialog do not, nor does Enter on an empty token, which would forget
    /// the saved one.
    #[tokio::test]
    async fn enter_submits_only_what_was_meant() {
        use TextInputDialogAction as A;
        use iced::{
            Rectangle, Size,
            advanced::{Layout, Widget as _, widget::operation as operations},
            keyboard::{self, key},
        };
        let renderer = crate::test_helpers::software_renderer().await;
        let sent = |action: A, value: &str, repeat: bool| {
            let state = opened(|s| s.open("Title", value, "", action));
            let mut dialog = text_input_dialog_overlay(&state).expect("an open dialog");
            let size = Size::new(800.0, 600.0);
            let bounds = Rectangle::with_size(size);
            let mut tree = crate::test_helpers::mount(&renderer, &mut dialog, size);
            let laid_out = Layout::new(tree.size);
            let mut focus = operations::focusable::focus::<()>(DIALOG_INPUT_ID.into());
            dialog.operate(&mut tree, laid_out, &bounds, &renderer, &mut focus);
            let enter = iced::Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key::Named::Enter),
                modified_key: keyboard::Key::Named(key::Named::Enter),
                physical_key: key::Physical::Code(key::Code::Enter),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::default(),
                text: Some("\r".into()),
                repeat,
            });
            let away = iced::mouse::Cursor::Unavailable;
            let pressed = crate::test_helpers::answer(|shell| {
                dialog.update(&mut tree, &enter, laid_out, away, &renderer, shell, &bounds);
            });
            format!("{:?}", pressed.sent)
        };
        let path = || A::WriteGeneralSetting { key: String::new() };
        assert_eq!(sent(path(), "/music", false), "[Submit]");
        assert_eq!(sent(path(), "", false), "[Submit]", "empty clears a path");
        assert_eq!(sent(path(), "/music", true), "[]", "a held Enter");
        assert_eq!(sent(A::WriteListenBrainzToken, "abc", false), "[Submit]");
        let cleared = r#"[ValueChanged("")]"#;
        assert_eq!(sent(A::WriteListenBrainzToken, " ", false), cleared);
    }

    /// The server rejects a change to a smart playlist's songs, so none is
    /// offered; its name is taken all the same.
    #[test]
    fn a_smart_playlist_is_not_offered_but_its_name_is_taken() {
        let playlists = [
            ("p1".to_owned(), "Road Trip".to_owned(), false),
            ("sp1".to_owned(), "Never Played".to_owned(), true),
        ];
        for state in [
            opened(|s| s.open_save_playlist(&playlists)),
            opened(|s| s.open_add_to_playlist(&playlists, vec!["s1".into()])),
        ] {
            assert_eq!(
                state.playlist_combo_state.options(),
                [
                    PlaylistOption::NewPlaylist,
                    PlaylistOption::Existing {
                        id: "p1".into(),
                        name: "Road Trip".into()
                    }
                ]
            );
            assert_eq!(state.taken_names, ["Road Trip", "Never Played"]);
        }
    }

    /// Every input dialog: its label, and never the destructive red.
    #[test]
    fn input_dialog_labels_are_never_destructive() {
        let mut overwrite = opened(|s| s.open_save_playlist(&[]));
        overwrite.selected_playlist = Some(existing());
        overwrite.action = Some(TextInputDialogAction::OverwritePlaylistFromQueue(
            "pl1".into(),
        ));
        let mut append = opened(|s| s.open_add_to_playlist(&[], vec!["s1".into()]));
        append.selected_playlist = Some(existing());
        append.action = Some(TextInputDialogAction::AppendToPlaylist(
            "pl1".into(),
            vec!["s1".into()],
        ));
        let cases: [(TextInputDialogState, &str); 9] = [
            (opened(|s| s.open_save_playlist(&[])), "Create"),
            (overwrite, "Overwrite"),
            (
                opened(|s| s.open_add_to_playlist(&[], vec!["s1".into()])),
                "Add",
            ),
            (append, "Add"),
            (
                opened(|s| {
                    s.open(
                        "Rename Playlist",
                        "Road Trip",
                        "Name",
                        TextInputDialogAction::RenamePlaylist("pl1".into()),
                    );
                }),
                "Submit",
            ),
            (
                opened(|s| {
                    s.open(
                        "Save Mix",
                        "",
                        "Name",
                        TextInputDialogAction::CreatePlaylistFromTrawl(vec![]),
                    );
                }),
                "Create",
            ),
            (
                opened(|s| {
                    s.open(
                        "Import",
                        "",
                        "Name",
                        TextInputDialogAction::ImportNspCreate {
                            comment: String::new(),
                            rules: serde_json::Value::Null,
                        },
                    );
                }),
                "Create",
            ),
            (
                opened(|s| {
                    s.open(
                        "Import",
                        "",
                        "Name",
                        TextInputDialogAction::ImportNspUpdate {
                            playlist_id: "sp1".into(),
                            detach_sync: false,
                            comment: String::new(),
                            public: true,
                            rules: serde_json::Value::Null,
                        },
                    );
                }),
                "Update",
            ),
            (
                opened(|s| {
                    s.open_two_fields(
                        "New Radio Station",
                        "",
                        "Name",
                        "",
                        "Stream URL",
                        TextInputDialogAction::CreateRadioStation,
                    );
                }),
                "Submit",
            ),
        ];
        for (state, label) in cases {
            assert_eq!(state.submit_label(), label, "{}", state.title);
            assert!(!state.is_destructive(), "{}", state.title);
        }
    }

    fn ids(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_string()).collect()
    }

    fn add_conflict(song_ids: &[&str], present: &[&str]) -> TextInputDialogState {
        opened(|s| {
            s.open_add_conflict(
                "pl1".into(),
                "Road Trip".into(),
                ids(song_ids),
                ids(present),
            );
        })
    }

    /// The add-conflict confirm is an add: it never reads "Delete" and is
    /// never drawn in the destructive red.
    #[test]
    fn add_conflict_confirm_reads_add_and_is_not_destructive() {
        let some = add_conflict(&["a", "b", "c", "d", "e"], &["b", "d"]);
        assert!(some.visible && some.confirmation_only);
        assert_eq!(some.submit_label(), "Add");
        assert!(!some.is_destructive());
        assert_eq!(some.skip_duplicates_offer(), Some(2));

        let all = add_conflict(&["a", "b"], &["a", "b"]);
        assert_eq!(all.submit_label(), "Add anyway");
        assert!(!all.is_destructive());
        assert_eq!(
            all.skip_duplicates_offer(),
            None,
            "no box when all are there"
        );
    }

    #[test]
    fn add_conflict_confirm_messages() {
        let cases = [
            (
                add_conflict(&["a", "b", "c", "d", "e"], &["b", "d"]),
                "2 of 5 songs are already in \"Road Trip\".",
            ),
            (
                add_conflict(&["a", "b", "c"], &["b"]),
                "1 of 3 songs is already in \"Road Trip\".",
            ),
            (
                add_conflict(&["a", "b", "c", "d", "e"], &["a", "b", "c", "d", "e"]),
                "All 5 songs are already in \"Road Trip\".",
            ),
            (
                add_conflict(&["a"], &["a"]),
                "This song is already in \"Road Trip\".",
            ),
        ];
        for (state, message) in cases {
            assert_eq!(state.title, "Add to Playlist");
            assert_eq!(state.confirmation_message, message);
        }
    }

    /// Repeats inside the batch count as songs of the batch: two copies of a
    /// song the playlist holds are two songs the box skips.
    #[test]
    fn add_conflict_counts_batch_repeats() {
        let state = add_conflict(&["a", "a", "b"], &["a"]);
        assert_eq!(
            state.confirmation_message,
            "2 of 3 songs are already in \"Road Trip\"."
        );
        assert_eq!(state.skip_duplicates_offer(), Some(2));
    }

    #[test]
    fn add_conflict_starts_with_the_box_checked() {
        let mut state = TextInputDialogState {
            skip_duplicates: false,
            ..Default::default()
        };
        state.open_add_conflict(
            "pl1".into(),
            "Road Trip".into(),
            ids(&["a", "b"]),
            ids(&["a"]),
        );
        assert!(state.skip_duplicates);
        state.close();
        assert!(state.skip_duplicates, "every opener resets the box");
    }
}
