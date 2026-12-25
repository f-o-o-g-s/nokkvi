use anyhow::Result;

use crate::{
    services::{
        state_storage::StateStorage,
        toml_settings_io::{
            AllSections, SectionImages, write_all_toml_sections, write_toml_hotkeys,
            write_toml_settings, write_toml_views, write_toml_visualizer,
        },
    },
    types::{
        hotkey_config::{HotkeyAction, HotkeyConfig, KeyCombo},
        player_settings::{
            ArtworkColumnMode, ArtworkCover, ArtworkResolution, ArtworkStretchFit, BitPerfectMode,
            CoverPaneFit, EnterBehavior, LyricsAlignment, LyricsBackdropBlur, LyricsMode,
            LyricsOtherLines, LyricsWordHighlight, NavDisplayMode, NavLayout, NormalizationLevel,
            RatingReminderTrigger, RoundedMode, SkipLowRated, SlotRowHeight,
            SongChangeNotification, StreamFormat, StreamMaxBitrate, StripClickAction,
            TheaterControls, TrackArtwork, TrackInfoDisplay, VolumeNormalizationMode,
        },
        queue::{QueueSortPreferences, SortPreferences},
        queue_sort_mode::QueueSortMode,
        settings::UserSettings,
        sort_mode::SortMode,
        toml_settings::TomlSettings,
        toml_views::TomlViewPreferences,
    },
};

/// The saved settings didn't read whole ([`SettingsManager::read_saved`]).
struct Unread {
    /// What the user is told: with nothing left of them, what that costs.
    notice: Option<String>,
}

/// Manages user settings persistence with hybrid storage:
///
/// - **config.toml** (`[settings]`, `[hotkeys]`, `[views]`): Source of truth for
///   user-facing preferences. Human-readable, hot-reloadable, version-controllable.
/// - **redb** (`user_settings` key): Backward compat + high-frequency data (volume,
///   active playlist, credentials).
///
/// On startup, config.toml is read first. If absent, redb values are auto-exported
/// (one-time migration). All writes go to both stores (dual-write).
pub struct SettingsManager {
    settings: UserSettings,
    /// In-memory visualizer config, sourced from config.toml `[visualizer]`
    /// ONLY (startup phase 1 + `reload_from_toml`). NEVER serialized to redb —
    /// it is deliberately not part of `UserSettings`, and
    /// `persisted_player_settings_json_has_no_visualizer_key` pins that.
    /// Mirrored wholesale onto `LivePlayerSettings.visualizer` by
    /// `get_player_settings`.
    visualizer: crate::types::visualizer_config::VisualizerConfig,
    storage: StateStorage,
    /// When true, `save()` skips writing `config.toml`. Test-only knob — keeps
    /// `cargo test` from clobbering the developer's real settings file when
    /// exercising setters that go through `save()`. Production paths always
    /// take the default `false`.
    skip_toml_writes: bool,
    /// `[settings]`, `[hotkeys]` and `[views]` as memory held them when it last
    /// matched config.toml (a load, or the last write of each). A write over
    /// a file edited from outside since writes only the keys that differ from
    /// these, so the edit is not put back to what memory still holds for it.
    loaded: parking_lot::Mutex<SectionImages>,
    /// The file the sections are written to: `None` is the app's
    /// config.toml; a test points it at a file of its own.
    toml_path: Option<std::path::PathBuf>,
    /// What this launch couldn't load from config.toml, for the user
    /// ([`Self::take_load_notice`]).
    load_notice: Option<String>,
}

impl std::fmt::Debug for SettingsManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsManager")
            .field("volume", &self.settings.player.volume)
            .field("light_mode", &self.settings.player.light_mode)
            .finish()
    }
}

/// Whether startup exports the redb settings to config.toml: the file parsed
/// and simply has no `[settings]`. One that couldn't be read is the user's to
/// fix, never ours to write over.
fn needs_migration(sections: &Result<crate::services::toml_settings_io::TomlSections>) -> bool {
    sections
        .as_ref()
        .is_ok_and(|s| s.settings.is_none() && s.malformed.is_empty() && s.rejected.is_empty())
}

impl SettingsManager {
    pub fn new(storage: StateStorage) -> Result<Self> {
        Ok(Self::open(storage, None))
    }

    /// [`Self::new`] on the config.toml at `toml_path` (a test's own).
    fn open(storage: StateStorage, toml_path: Option<std::path::PathBuf>) -> Self {
        // Phase 1: redb (always needed for volume, playlist IDs, etc.)
        let saved = Self::load_saved(&storage);
        let first_run = saved.is_none();
        let mut manager = Self {
            settings: saved.unwrap_or_default(),
            visualizer: crate::types::visualizer_config::VisualizerConfig::default(),
            storage,
            skip_toml_writes: false,
            loaded: parking_lot::Mutex::default(),
            toml_path,
            load_notice: None,
        };

        // Phase 2: config.toml, the source of truth for user-facing settings
        // (redb retains volume, playlist IDs and other runtime state). One file
        // read + one parse for all four sections (review #10).
        // With nothing in redb, the settings in effect are a new install's: a
        // `[settings]` value that can't be read then means what leaving it out
        // does, as whoever wrote the file has used nokkvi before.
        let sections = if first_run {
            manager.read_sections_over(TomlSettings::default())
        } else {
            manager.read_sections()
        };
        if let Err(e) = &sections {
            tracing::warn!("Error reading config.toml: {e}");
        }
        let unreadable = sections.as_ref().map_or(true, |read| {
            read.malformed
                .contains(&crate::services::toml_settings_io::TomlSection::Settings)
        });
        if first_run && unreadable {
            apply_toml_settings_to_internal(&TomlSettings::default(), &mut manager.settings.player);
        }
        let migrate = needs_migration(&sections);
        let sections = sections.unwrap_or_default();
        // Neither file says nokkvi ran here before, so the visualizer is a new
        // install's too, written out below like the rest of its look.
        let new_visualizer = first_run && migrate && sections.visualizer.is_none();
        manager.load_notice = sections.load_notice();
        tracing::debug!(
            "⚙️ [SETTINGS] TOML sections: [settings]={}, [hotkeys]={}, [views]={}",
            sections.settings.is_some(),
            sections.hotkeys.is_some(),
            sections.views.is_some()
        );
        if let Some(ts) = sections.settings {
            apply_toml_settings_to_internal(&ts, &mut manager.settings.player);
        }
        if let Some(hk) = sections.hotkeys {
            manager.settings.hotkeys = hk;
        } else {
            // No `[hotkeys]` table: the redb copy is authoritative, and a
            // pre-upgrade blob has no key at all for an action added since it
            // was written. Bring it up to date in memory — the next settings
            // write persists it. Deliberately NOT written here: creating the
            // table would undo a user who deleted it on purpose.
            manager.settings.hotkeys.normalize();
        }
        if let Some(tv) = sections.views {
            manager.settings.views = tv.to_all_view_prefs().into();
        }
        manager.visualizer = if new_visualizer {
            crate::types::visualizer_config::VisualizerConfig::shipped()
        } else {
            sections.visualizer.unwrap_or_default()
        };

        // Phase 3a: the `[hotkeys]` table still names a default that has moved
        // (every `verbose_config = "on"` file written before the move does).
        // `normalize` already fixed it in memory; rewrite the section ONCE so
        // the file stops claiming something untrue. `write_atomic` registers
        // the write, so the config watcher recognises it as ours. A table with
        // a value that can't be read is the user's to fix first.
        if sections.hotkeys_normalized && sections.rejected.is_empty() {
            tracing::info!("[hotkeys] in config.toml named a moved default — rewriting it once");
            if let Err(e) = manager.write_hotkeys_toml() {
                tracing::warn!("Failed to rewrite [hotkeys] after normalizing: {e}");
            }
        }

        // Phase 3b: Migration — if config.toml had no [settings], export redb values
        if migrate {
            tracing::info!("No [settings] section in config.toml — migrating from redb");
            if let Err(e) = manager.write_all_toml(new_visualizer) {
                tracing::error!("Failed to migrate settings to config.toml: {e}");
            }
        }

        manager.note_loaded();
        manager
    }

    /// What couldn't be loaded from config.toml, a sentence for the user.
    /// Handed out once, to the login that stands.
    pub fn take_load_notice(&mut self) -> Option<String> {
        self.load_notice.take()
    }

    /// The settings redb holds ([`Self::read_saved`]). Of a blob that doesn't
    /// read whole the original is kept before what could be read replaces it
    /// ([`unreadable`](crate::services::unreadable)).
    fn load_saved(storage: &StateStorage) -> Option<UserSettings> {
        use crate::services::{
            storage_keys::{USER_SETTINGS, USER_SETTINGS_UNREADABLE},
            unreadable,
        };

        let (settings, unread) = Self::read_saved(storage)?;
        if let Some(Unread { notice }) = unread {
            let replaced = unreadable::set_aside(
                storage,
                &[(USER_SETTINGS, USER_SETTINGS_UNREADABLE)],
                notice,
            )
            .and_then(|()| storage.save(USER_SETTINGS, &settings));
            if let Err(e) = replaced {
                tracing::warn!("Could not keep a copy of the unreadable settings: {e:#}");
            }
        }
        Some(settings)
    }

    /// The settings redb holds, and what of them did not read. Value by value
    /// when the blob doesn't read whole: one written by a newer nokkvi can name
    /// a mode, a sort or a hotkey this build lacks, and the volume and the
    /// default playlist are stored nowhere else. `None` when it holds none: a
    /// first run, or a deleted app.redb. Every number comes clamped to its
    /// setting's range, as config.toml's do: the load may find no `[settings]`
    /// there to clamp them by. Only reads, for the first frame too
    /// ([`startup_settings`]), which must show what the load then brings.
    fn read_saved(storage: &StateStorage) -> Option<(UserSettings, Option<Unread>)> {
        use crate::services::{storage_keys::USER_SETTINGS, unreadable};

        let whole = match storage.load::<UserSettings>(USER_SETTINGS) {
            Ok(saved) => {
                return saved.map(|mut settings| {
                    settings.player.validate();
                    (settings, None)
                });
            }
            Err(e) => e,
        };
        tracing::warn!("The saved settings don't read whole, trying value by value: {whole:#}");

        let mut rejected = Vec::new();
        let read = storage
            .load::<serde_json::Value>(USER_SETTINGS)
            .ok()
            .flatten()
            .and_then(|value| {
                unreadable::readable_part(
                    value,
                    "",
                    &|v| serde_json::from_value::<UserSettings>(v).is_ok(),
                    &mut rejected,
                )
            })
            .and_then(|value| serde_json::from_value::<UserSettings>(value).ok());
        let notice = match &read {
            Some(_) => {
                tracing::warn!(
                    "Saved settings left at their defaults: {}",
                    rejected.join(", ")
                );
                None
            }
            None => Some(
                "Couldn't read the saved volume and default playlist, so they are back to their \
                 defaults. The old data is kept in app.redb."
                    .to_owned(),
            ),
        };
        // Whoever saved them has used nokkvi, so what is lost of their look
        // means what leaving it out of config.toml does, not a new install's.
        let look_lost = read.is_none() || rejected.iter().any(|path| path == "player");
        let mut settings = read.unwrap_or_default();
        if look_lost {
            apply_toml_settings_to_internal(&TomlSettings::default(), &mut settings.player);
        }
        settings.player.validate();
        Some((settings, Some(Unread { notice })))
    }

    /// Read config.toml over the settings now in effect.
    fn read_sections(&self) -> Result<crate::services::toml_settings_io::TomlSections> {
        self.read_sections_over(TomlSettings::from_player_settings_with_existing(
            &self.get_player_settings(),
            None,
        ))
    }

    /// [`Self::read_sections`] with `settings` for the `[settings]` values
    /// that can't be read.
    fn read_sections_over(
        &self,
        settings: TomlSettings,
    ) -> Result<crate::services::toml_settings_io::TomlSections> {
        crate::services::toml_settings_io::read_all_toml_sections(
            &self.toml_path()?,
            &crate::services::toml_settings_io::CurrentSections {
                settings,
                hotkeys: self.settings.hotkeys.to_toml_map(true),
                views: TomlViewPreferences::from_all_view_prefs(&self.get_view_preferences()),
                visualizer: self.visualizer.clone(),
            },
        )
    }

    /// Test-only constructor — uses defaults for `UserSettings`, an
    /// in-memory `StateStorage`, and skips `config.toml` writes so unit
    /// tests don't trample the developer's real settings file.
    #[cfg(test)]
    pub(crate) fn for_test(storage: StateStorage) -> Self {
        Self {
            settings: UserSettings::default(),
            visualizer: crate::types::visualizer_config::VisualizerConfig::default(),
            storage,
            skip_toml_writes: true,
            loaded: parking_lot::Mutex::default(),
            toml_path: None,
            load_notice: None,
        }
    }

    /// Test-only constructor — starts from default `UserSettings` but
    /// overrides the `player` substruct with the caller-supplied value, so
    /// round-trip tests can inject an exhaustive non-default
    /// `PersistedPlayerSettings` without driving every setter individually.
    #[cfg(test)]
    pub(crate) fn for_test_with_player(
        storage: StateStorage,
        player: crate::types::settings::PersistedPlayerSettings,
    ) -> Self {
        let mut settings = UserSettings::default();
        settings.player = player;
        Self {
            settings,
            visualizer: crate::types::visualizer_config::VisualizerConfig::default(),
            storage,
            skip_toml_writes: true,
            loaded: parking_lot::Mutex::default(),
            toml_path: None,
            load_notice: None,
        }
    }

    /// Save to redb (always) + config.toml sections (for user-facing settings).
    fn save(&self) -> Result<()> {
        // 1. Always write to redb (volume, playlist IDs, backward compat)
        self.storage
            .save(crate::services::storage_keys::USER_SETTINGS, &self.settings)?;
        // 2. Write user-facing settings to config.toml (skipped in unit tests)
        if !self.skip_toml_writes {
            self.write_settings_toml()?;
        }
        Ok(())
    }

    /// Save only to redb — used for high-frequency operations (volume) and
    /// runtime state (active playlist) that don't belong in config.toml.
    fn save_redb_only(&self) -> Result<()> {
        self.storage
            .save(crate::services::storage_keys::USER_SETTINGS, &self.settings)?;
        Ok(())
    }

    /// Where `[settings]`, `[hotkeys]` and `[views]` are written.
    fn toml_path(&self) -> Result<std::path::PathBuf> {
        match &self.toml_path {
            Some(path) => Ok(path.clone()),
            None => crate::utils::paths::get_config_path(),
        }
    }

    /// Point the config.toml writes at `path`, for a test in another crate
    /// that needs a file of its own (every test in a process shares one).
    #[cfg(any(test, feature = "hermetic-test-dirs"))]
    pub fn write_toml_to(&mut self, path: std::path::PathBuf) {
        self.toml_path = Some(path);
    }

    /// The four sections as memory holds them now.
    fn section_images(&self) -> SectionImages {
        SectionImages::of(
            &TomlSettings::from_player_settings(&self.get_player_settings()),
            &self.settings.hotkeys,
            &TomlViewPreferences::from_all_view_prefs(&self.get_view_preferences()),
            &self.visualizer,
        )
    }

    /// Memory has just been loaded from config.toml: what it holds now is
    /// what later writes are compared against.
    fn note_loaded(&self) {
        *self.loaded.lock() = self.section_images();
    }

    /// Write `[settings]` section to config.toml from current internal state.
    fn write_settings_toml(&self) -> Result<()> {
        let ts = TomlSettings::from_player_settings(&self.get_player_settings());
        let mut loaded = self.loaded.lock();
        loaded.settings = Some(write_toml_settings(
            &self.toml_path()?,
            &ts,
            self.is_verbose_config(),
            loaded.settings.as_ref(),
        )?);
        Ok(())
    }

    /// Write `[hotkeys]` section to config.toml from current internal state.
    fn write_hotkeys_toml(&self) -> Result<()> {
        let mut loaded = self.loaded.lock();
        loaded.hotkeys = Some(write_toml_hotkeys(
            &self.toml_path()?,
            &self.settings.hotkeys,
            self.is_verbose_config(),
            loaded.hotkeys.as_ref(),
        )?);
        Ok(())
    }

    /// Write `[views]` section to config.toml from current internal state.
    fn write_views_toml(&self) -> Result<()> {
        let tv = TomlViewPreferences::from_all_view_prefs(&self.get_view_preferences());
        let mut loaded = self.loaded.lock();
        loaded.views = Some(write_toml_views(
            &self.toml_path()?,
            &tv,
            self.is_verbose_config(),
            loaded.views.as_ref(),
        )?);
        Ok(())
    }

    /// Write `[visualizer]` to config.toml from memory. `describe` puts a
    /// `# description` above one key (its dotted path inside the section)
    /// when this write adds it.
    pub fn write_visualizer_toml(&self, describe: Option<(&str, &str)>) -> Result<()> {
        if self.skip_toml_writes {
            return Ok(());
        }
        let mut loaded = self.loaded.lock();
        loaded.visualizer = Some(write_toml_visualizer(
            &self.toml_path()?,
            &self.visualizer,
            self.is_verbose_config(),
            loaded.visualizer.as_ref(),
            describe,
        )?);
        Ok(())
    }

    /// Restore Defaults on the Visualizer tab: every visualizer setting back
    /// to what a new install has, in memory and in config.toml. What nokkvi doesn't model
    /// in `[visualizer]` (the old color palettes) and the comments stay.
    /// A write that fails changes nothing, memory included, so a reload
    /// can't put the old values back behind a reset the user saw land.
    pub fn reset_visualizer(&mut self) -> Result<()> {
        let previous = std::mem::replace(
            &mut self.visualizer,
            crate::types::visualizer_config::VisualizerConfig::shipped(),
        );
        let written = self.write_visualizer_toml(None);
        if written.is_err() {
            self.visualizer = previous;
        }
        written
    }

    /// Write `[settings]`, `[hotkeys]` and `[views]` at once, and
    /// `[visualizer]` too when `visualizer` (the startup migration leaves it
    /// as the file has it, unless this is a new install). Under `Clean` a written `[visualizer]` loses its
    /// comments.
    fn write_all_toml(&self, visualizer: bool) -> Result<()> {
        let ts = TomlSettings::from_player_settings(&self.get_player_settings());
        let tv = TomlViewPreferences::from_all_view_prefs(&self.get_view_preferences());
        let mut loaded = self.loaded.lock();
        *loaded = write_all_toml_sections(
            &self.toml_path()?,
            AllSections {
                settings: &ts,
                hotkeys: &self.settings.hotkeys,
                views: &tv,
                visualizer: visualizer.then_some(&self.visualizer),
                verbose: self.is_verbose_config(),
                clear_visualizer_comments: !self.settings.player.verbose_config.writes_comments(),
            },
            &loaded,
        )?;
        Ok(())
    }

    /// Rewrite config.toml for the `verbose_config` mode now in effect: `On`
    /// writes every key with its default, `Off` and `Clean` drop the defaults,
    /// and `Clean` also clears the comments inside `[visualizer]`.
    pub fn write_all_toml_public(&self) -> Result<()> {
        self.write_all_toml(true)
    }

    /// Read access to the in-memory visualizer config (config.toml
    /// `[visualizer]`-sourced; never redb).
    pub fn visualizer(&self) -> &crate::types::visualizer_config::VisualizerConfig {
        &self.visualizer
    }

    /// Mutate the in-memory visualizer config under the standard contract:
    /// apply the closure, then re-validate (the same range clamps the legacy
    /// hot-reload applied on read-back). Every Visualizer-table setter routes
    /// through here. Deliberately NO redb write, and no config.toml write
    /// either: the caller writes `[visualizer]` once its change has landed
    /// ([`Self::write_visualizer_toml`]).
    pub fn with_visualizer(
        &mut self,
        f: impl FnOnce(&mut crate::types::visualizer_config::VisualizerConfig),
    ) -> Result<()> {
        f(&mut self.visualizer);
        self.visualizer.validate();
        Ok(())
    }

    /// Hot-reload settings from config.toml and update the in-memory state.
    /// Does NOT save to redb, to prevent feedback loops where a TOML read
    /// triggers a database write. The new values will be propagated to redb
    /// automatically whenever the user next modifies a setting.
    ///
    /// A file that can't be read or parsed (e.g. saved mid-edit with a typo)
    /// returns `Err` and changes nothing: the current in-memory settings stay
    /// until the next save of a valid file triggers another reload. `Ok`
    /// carries the sections and single values that couldn't be read
    /// ([`TomlSections::problems`]), which also kept their current values.
    ///
    /// [`TomlSections::problems`]: crate::services::toml_settings_io::TomlSections::problems
    /// The caller reports both to the user.
    pub fn reload_from_toml(&mut self) -> Result<Vec<String>> {
        // One file read + one parse for all four sections (the per-section
        // readers each re-parse the whole file).
        let sections = self.read_sections();
        self.apply_reloaded_sections(sections)
    }

    /// The in-memory half of [`Self::reload_from_toml`], split out so tests
    /// can feed it a read result without touching the real config.toml.
    fn apply_reloaded_sections(
        &mut self,
        sections: Result<crate::services::toml_settings_io::TomlSections>,
    ) -> Result<Vec<String>> {
        let sections = sections?;
        let problems = sections.problems();
        if let Some(ts) = sections.settings {
            apply_toml_settings_to_internal(&ts, &mut self.settings.player);
        }
        if let Some(hk) = sections.hotkeys {
            self.settings.hotkeys = hk;
        }
        if let Some(tv) = sections.views {
            self.settings.views = tv.to_all_view_prefs().into();
        }
        // [visualizer] is config.toml-only: a deleted/absent section resets
        // the in-memory config to defaults (matching the legacy
        // load_visualizer_config hot-reload behavior). A section that is
        // present but malformed keeps the current config, like the other
        // three sections above.
        if !sections
            .malformed
            .contains(&crate::services::toml_settings_io::TomlSection::Visualizer)
        {
            self.visualizer = sections.visualizer.unwrap_or_default();
        }
        self.note_loaded();
        tracing::debug!(" [SETTINGS] Manager state hot-reloaded from config.toml");
        Ok(problems)
    }

    // -------------------------------------------------------------------------
    // Player Settings
    // -------------------------------------------------------------------------

    pub fn set_volume(&mut self, volume: f64) -> Result<()> {
        self.settings.player.volume = volume;
        self.save_redb_only()
    }

    pub fn set_sfx_volume(&mut self, sfx_volume: f64) -> Result<()> {
        use crate::types::player_settings::{SFX_VOLUME_MAX, SFX_VOLUME_MIN};
        self.settings.player.sfx_volume = sfx_volume.clamp(SFX_VOLUME_MIN, SFX_VOLUME_MAX);
        self.save()
    }

    pub fn set_sound_effects_enabled(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.sound_effects_enabled = enabled;
        self.save()
    }

    pub fn set_visualization_mode(
        &mut self,
        mode: crate::types::player_settings::VisualizationMode,
    ) -> Result<()> {
        self.settings.player.visualization_mode = mode;
        self.save()
    }

    pub fn set_scrobbling_enabled(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.scrobbling_enabled = enabled;
        self.save()
    }

    pub fn set_scrobble_threshold(&mut self, threshold: f64) -> Result<()> {
        use crate::types::player_settings::{SCROBBLE_THRESHOLD_MAX, SCROBBLE_THRESHOLD_MIN};
        self.settings.player.scrobble_threshold =
            threshold.clamp(SCROBBLE_THRESHOLD_MIN, SCROBBLE_THRESHOLD_MAX);
        self.save()
    }

    pub fn set_radio_scrobbling_enabled(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.radio_scrobbling_enabled = enabled;
        self.save()
    }

    pub fn set_radio_scrobble_threshold_secs(&mut self, secs: i64) -> Result<()> {
        use crate::types::settings::{RADIO_SCROBBLE_THRESHOLD_MAX, RADIO_SCROBBLE_THRESHOLD_MIN};
        self.settings.player.radio_scrobble_threshold_secs = secs.clamp(
            i64::from(RADIO_SCROBBLE_THRESHOLD_MIN),
            i64::from(RADIO_SCROBBLE_THRESHOLD_MAX),
        ) as u32;
        self.save()
    }

    pub fn set_radio_now_playing_enabled(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.radio_now_playing_enabled = enabled;
        self.save()
    }

    pub fn set_start_view(&mut self, view: &str) -> Result<()> {
        self.settings.player.start_view = view.to_string();
        self.save()
    }

    pub fn set_stable_viewport(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.stable_viewport = enabled;
        self.save()
    }

    pub fn set_enter_shuffle(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.enter_shuffle = enabled;
        self.save()
    }

    pub fn set_harbour_expandable_shelves(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.harbour_expandable_shelves = enabled;
        self.save()
    }

    pub fn set_show_album_artists_only(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.show_album_artists_only = enabled;
        self.save()
    }

    pub fn set_suppress_library_refresh_toasts(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.suppress_library_refresh_toasts = enabled;
        self.save()
    }

    pub fn set_show_tray_icon(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.show_tray_icon = enabled;
        self.save()
    }

    pub fn set_close_to_tray(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.close_to_tray = enabled;
        self.save()
    }

    pub fn set_rounded_mode(&mut self, mode: RoundedMode) -> Result<()> {
        self.settings.player.rounded_mode = mode;
        self.save()
    }

    pub fn set_nav_layout(&mut self, layout: NavLayout) -> Result<()> {
        self.settings.player.nav_layout = layout;
        self.save()
    }

    pub fn set_nav_display_mode(&mut self, mode: NavDisplayMode) -> Result<()> {
        self.settings.player.nav_display_mode = mode;
        self.save()
    }

    pub fn set_track_info_display(&mut self, mode: TrackInfoDisplay) -> Result<()> {
        self.settings.player.track_info_display = mode;
        // The mini player is the bar's own style, never a place for the strip.
        self.settings.player.settle_player_bar_style();
        self.save()
    }

    pub fn set_auto_follow_playing(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.auto_follow_playing = enabled;
        self.save()
    }

    pub fn set_enter_behavior(&mut self, behavior: EnterBehavior) -> Result<()> {
        self.settings.player.enter_behavior = behavior;
        self.save()
    }

    pub fn set_local_music_path(&mut self, path: String) -> Result<()> {
        self.settings.player.local_music_path = path;
        self.save()
    }

    pub fn set_discord_presence(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.discord_presence = enabled;
        self.save()
    }

    pub fn set_discord_app_id(&mut self, id: String) -> Result<()> {
        self.settings.player.discord_app_id = id;
        self.save()
    }

    pub fn set_slot_row_height(&mut self, height: SlotRowHeight) -> Result<()> {
        self.settings.player.slot_row_height = height;
        self.save()
    }

    pub fn set_opacity_gradient(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.opacity_gradient = enabled;
        self.save()
    }

    pub fn set_dynamic_accent(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.dynamic_accent = enabled;
        self.save()
    }

    pub fn set_dynamic_visualizer(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.dynamic_visualizer = enabled;
        self.save()
    }

    pub fn set_slot_text_links(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.slot_text_links = enabled;
        self.save()
    }

    pub fn set_crossfade_enabled(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.crossfade_enabled = enabled;
        self.save()
    }

    pub fn set_lyrics_mode(&mut self, mode: LyricsMode) -> Result<()> {
        self.settings.player.lyrics_mode = mode;
        self.save()
    }

    pub fn set_similar_artists_online(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.similar_artists_online = enabled;
        self.save()
    }

    pub fn set_similar_artists_deezer(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.similar_artists_deezer = enabled;
        self.save()
    }

    pub fn set_group_artist_albums(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.group_artist_albums = enabled;
        self.save()
    }

    pub fn set_lyrics_fetch_online(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.lyrics_fetch_online = enabled;
        self.save()
    }

    pub fn set_bit_perfect(&mut self, mode: BitPerfectMode) -> Result<()> {
        self.settings.player.bit_perfect = mode;
        self.save()
    }

    /// Seconds the Seek Backward / Seek Forward keys jump. Clamped to the
    /// shared bounds (which `validate()` also applies to a hand-edited config)
    /// so the keys never get a 0 (which would make them do nothing) or an hour.
    pub fn set_seek_step(&mut self, step_secs: u32) -> Result<()> {
        use crate::types::player_settings::{SEEK_STEP_MAX_SECS, SEEK_STEP_MIN_SECS};
        self.settings.player.seek_step_secs =
            step_secs.clamp(SEEK_STEP_MIN_SECS, SEEK_STEP_MAX_SECS);
        self.save()
    }

    pub fn set_crossfade_duration(&mut self, duration_secs: u32) -> Result<()> {
        use crate::types::player_settings::{
            CROSSFADE_DURATION_MAX_SECS, CROSSFADE_DURATION_MIN_SECS,
        };
        self.settings.player.crossfade_duration_secs =
            duration_secs.clamp(CROSSFADE_DURATION_MIN_SECS, CROSSFADE_DURATION_MAX_SECS);
        self.save()
    }

    pub fn set_crossfade_curve(
        &mut self,
        curve: crate::types::player_settings::CrossfadeCurve,
    ) -> Result<()> {
        self.settings.player.crossfade_curve = curve;
        self.save()
    }

    pub fn set_crossfade_min_track(&mut self, secs: u32) -> Result<()> {
        use crate::types::player_settings::{
            CROSSFADE_MIN_TRACK_MAX_SECS, CROSSFADE_MIN_TRACK_MIN_SECS,
        };
        self.settings.player.crossfade_min_track_secs =
            secs.clamp(CROSSFADE_MIN_TRACK_MIN_SECS, CROSSFADE_MIN_TRACK_MAX_SECS);
        self.save()
    }

    pub fn set_crossfade_album_gapless(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.crossfade_album_gapless = enabled;
        self.save()
    }

    pub fn set_smooth_track_starts(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.smooth_track_starts = enabled;
        self.save()
    }

    pub fn set_fade_on_pause(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.fade_on_pause = enabled;
        self.save()
    }

    pub fn set_fade_pause_ms(&mut self, ms: u32) -> Result<()> {
        use crate::types::player_settings::{TRANSPORT_FADE_MS_MAX, TRANSPORT_FADE_MS_MIN};
        self.settings.player.fade_pause_ms = ms.clamp(TRANSPORT_FADE_MS_MIN, TRANSPORT_FADE_MS_MAX);
        self.save()
    }

    pub fn set_fade_on_stop(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.fade_on_stop = enabled;
        self.save()
    }

    pub fn set_fade_stop_ms(&mut self, ms: u32) -> Result<()> {
        use crate::types::player_settings::{TRANSPORT_FADE_MS_MAX, TRANSPORT_FADE_MS_MIN};
        self.settings.player.fade_stop_ms = ms.clamp(TRANSPORT_FADE_MS_MIN, TRANSPORT_FADE_MS_MAX);
        self.save()
    }

    pub fn set_fade_radio_transitions(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.fade_radio_transitions = enabled;
        self.save()
    }

    pub fn set_fade_on_skip(
        &mut self,
        mode: crate::types::player_settings::FadeOnSkip,
    ) -> Result<()> {
        self.settings.player.fade_on_skip = mode;
        self.save()
    }

    pub fn set_fade_skip_secs(&mut self, secs: u32) -> Result<()> {
        use crate::types::player_settings::{FADE_SKIP_SECS_MAX, FADE_SKIP_SECS_MIN};
        self.settings.player.fade_skip_secs = secs.clamp(FADE_SKIP_SECS_MIN, FADE_SKIP_SECS_MAX);
        self.save()
    }

    pub fn set_skip_silence(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.skip_silence = enabled;
        self.save()
    }

    pub fn set_crossfade_offset_secs(&mut self, secs: i32) -> Result<()> {
        use crate::types::player_settings::{CROSSFADE_OFFSET_MAX_SECS, CROSSFADE_OFFSET_MIN_SECS};
        self.settings.player.crossfade_offset_secs =
            secs.clamp(CROSSFADE_OFFSET_MIN_SECS, CROSSFADE_OFFSET_MAX_SECS);
        self.save()
    }

    pub fn set_crossfade_bar_snap(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.crossfade_bar_snap = enabled;
        self.save()
    }

    pub fn set_rating_reminder_enabled(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.rating_reminder_enabled = enabled;
        self.save()
    }

    pub fn set_rating_change_notification_enabled(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.rating_change_notification_enabled = enabled;
        self.save()
    }

    pub fn set_love_change_notification_enabled(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.love_change_notification_enabled = enabled;
        self.save()
    }

    pub fn set_song_change_notification(&mut self, when: SongChangeNotification) -> Result<()> {
        self.settings.player.song_change_notification = when;
        self.save()
    }

    pub fn set_rating_reminder_trigger(&mut self, trigger: RatingReminderTrigger) -> Result<()> {
        self.settings.player.rating_reminder_trigger = trigger;
        self.save()
    }

    pub fn set_rating_reminder_percent(&mut self, percent: u32) -> Result<()> {
        use crate::types::player_settings::{
            RATING_REMINDER_PERCENT_MAX, RATING_REMINDER_PERCENT_MIN,
        };
        self.settings.player.rating_reminder_percent =
            percent.clamp(RATING_REMINDER_PERCENT_MIN, RATING_REMINDER_PERCENT_MAX);
        self.save()
    }

    pub fn set_default_playlist(&mut self, id: Option<String>, name: String) -> Result<()> {
        self.settings.player.default_playlist_id = id;
        self.settings.player.default_playlist_name = name;
        self.save()
    }

    pub fn set_quick_add_to_playlist(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.quick_add_to_playlist = enabled;
        self.save()
    }

    pub fn set_autoplay_enabled(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.autoplay_enabled = enabled;
        self.save()
    }

    /// Whether Autoplay is on, without projecting the whole live settings.
    pub fn autoplay_enabled(&self) -> bool {
        self.settings.player.autoplay_enabled
    }

    pub fn set_skip_low_rated(&mut self, skip: SkipLowRated) -> Result<()> {
        self.settings.player.skip_low_rated = skip;
        self.save()
    }

    /// The Skip Low-Rated Songs cutoff Autoplay and Instant Mix filter by,
    /// without projecting the whole live settings.
    pub fn skip_low_rated(&self) -> SkipLowRated {
        self.settings.player.skip_low_rated
    }

    pub fn set_rewind_on_previous(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.rewind_on_previous = enabled;
        self.save()
    }

    pub fn set_stream_format(&mut self, format: StreamFormat) -> Result<()> {
        self.settings.player.stream_format = format;
        self.save()
    }

    pub fn set_stream_max_bitrate(&mut self, cap: StreamMaxBitrate) -> Result<()> {
        self.settings.player.stream_max_bitrate = cap;
        self.save()
    }

    /// The Streaming Quality setting the queue's stream URLs start from.
    pub fn stream_quality(&self) -> crate::types::stream_quality::StreamQuality {
        crate::types::stream_quality::StreamQuality {
            format: self.settings.player.stream_format,
            max_bitrate: self.settings.player.stream_max_bitrate,
        }
    }

    pub fn set_queue_show_default_playlist(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.queue_show_default_playlist = enabled;
        self.save()
    }

    pub fn set_horizontal_volume(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.horizontal_volume = enabled;
        self.save()
    }

    pub fn set_autohide_toolbar(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.autohide_toolbar = enabled;
        self.save()
    }

    pub fn set_autohide_toolbar_height(&mut self, px: u32) -> Result<()> {
        use crate::types::player_settings::{
            AUTOHIDE_TOOLBAR_HEIGHT_MAX, AUTOHIDE_TOOLBAR_HEIGHT_MIN,
        };
        self.settings.player.autohide_toolbar_height =
            px.clamp(AUTOHIDE_TOOLBAR_HEIGHT_MIN, AUTOHIDE_TOOLBAR_HEIGHT_MAX);
        self.save()
    }

    pub fn set_autohide_toolbar_grip(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.autohide_toolbar_grip = enabled;
        self.save()
    }

    pub fn set_autohide_collapsed_appearance(
        &mut self,
        mode: crate::types::player_settings::CollapsedAppearance,
    ) -> Result<()> {
        self.settings.player.autohide_collapsed_appearance = mode;
        self.save()
    }

    pub fn set_toolbar_style(
        &mut self,
        style: crate::types::player_settings::ToolbarStyle,
    ) -> Result<()> {
        self.settings.player.toolbar_style = style;
        self.save()
    }

    pub fn set_scrollbar_visibility(
        &mut self,
        mode: crate::types::player_settings::ScrollbarVisibility,
    ) -> Result<()> {
        self.settings.player.scrollbar_visibility = mode;
        self.save()
    }

    pub fn set_queue_layout(
        &mut self,
        layout: crate::types::player_settings::QueueLayout,
    ) -> Result<()> {
        self.settings.player.queue_layout = layout;
        self.save()
    }

    pub fn set_list_row_height(
        &mut self,
        height: crate::types::player_settings::ListRowHeight,
    ) -> Result<()> {
        self.settings.player.list_row_height = height;
        self.save()
    }

    pub fn set_list_spacing(
        &mut self,
        spacing: crate::types::player_settings::ListSpacing,
    ) -> Result<()> {
        self.settings.player.list_spacing = spacing;
        self.save()
    }

    pub fn set_library_lists(&mut self, lists: crate::types::name_set::NameSet) -> Result<()> {
        self.settings.player.library_lists = lists;
        self.save()
    }

    pub fn set_icon_set(&mut self, set: crate::types::player_settings::IconSet) -> Result<()> {
        self.settings.player.icon_set = set;
        self.save()
    }

    pub fn set_number_keys_follow_tab_order(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.number_keys_follow_tab_order = enabled;
        self.save()
    }

    pub fn set_nav_tab_order(&mut self, order: Vec<String>) -> Result<()> {
        self.settings.player.nav_tab_order = order;
        self.save()
    }

    pub fn set_nav_hidden_items(&mut self, hidden: Vec<String>) -> Result<()> {
        self.settings.player.nav_hidden_items = hidden;
        self.save()
    }

    pub fn set_player_bar_menu_modes(&mut self, modes: Vec<String>) -> Result<()> {
        self.settings.player.player_bar_menu_modes = modes;
        self.save()
    }

    pub fn set_pane_layout(&mut self, spec: String) -> Result<()> {
        self.settings.player.pane_layout = spec;
        self.save()
    }

    pub fn set_saved_layouts(&mut self, entries: Vec<String>) -> Result<()> {
        self.settings.player.saved_layouts = entries;
        self.save()
    }

    pub fn set_layout_rules(&mut self, entries: Vec<String>) -> Result<()> {
        self.settings.player.layout_rules = entries;
        self.save()
    }

    pub fn set_player_bar_show_active_modes(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.player_bar_show_active_modes = enabled;
        self.save()
    }

    pub fn set_player_bar_over_cover(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.player_bar_over_cover = enabled;
        self.save()
    }

    pub fn set_player_bar_over_cover_style(
        &mut self,
        style: crate::types::player_settings::OverCoverStyle,
    ) -> Result<()> {
        self.settings.player.player_bar_over_cover_style = style;
        self.save()
    }

    pub fn set_player_bar_card_surface(
        &mut self,
        surface: crate::types::player_settings::CoverCardSurface,
    ) -> Result<()> {
        self.settings.player.player_bar_card_surface = surface;
        self.save()
    }

    pub fn set_player_bar_card_corners(
        &mut self,
        corners: crate::types::player_settings::CoverCardCorners,
    ) -> Result<()> {
        self.settings.player.player_bar_card_corners = corners;
        self.save()
    }

    pub fn set_player_bar_card_position(
        &mut self,
        position: crate::types::player_settings::CoverCardPosition,
    ) -> Result<()> {
        self.settings.player.player_bar_card_position = position;
        self.save()
    }

    pub fn set_player_bar_card_rating(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.player_bar_card_rating = enabled;
        self.save()
    }

    pub fn set_player_bar_card_keys(
        &mut self,
        keys: crate::types::player_settings::CoverCardKeys,
    ) -> Result<()> {
        self.settings.player.player_bar_card_keys = keys;
        self.save()
    }

    pub fn set_player_bar_over_cover_auto_hide(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.player_bar_over_cover_auto_hide = enabled;
        self.save()
    }

    pub fn set_lock_pane_sizes(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.lock_pane_sizes = enabled;
        self.save()
    }

    pub fn set_nav_one_strip(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.nav_one_strip = enabled;
        self.save()
    }

    pub fn set_nav_view_button(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.nav_view_button = enabled;
        self.save()
    }

    pub fn set_nav_menu_at_end(&mut self, at_end: bool) -> Result<()> {
        self.settings.player.nav_menu_at_end = at_end;
        self.save()
    }

    pub fn set_mini_player_show_volume(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.mini_player_show_volume = enabled;
        self.save()
    }

    pub fn set_mini_player_show_modes(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.mini_player_show_modes = enabled;
        self.save()
    }

    pub fn set_mini_player_show_artwork(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.mini_player_show_artwork = enabled;
        self.save()
    }

    /// Keep a pick of the Player Style that changed no layout.
    pub fn set_player_style(
        &mut self,
        style: crate::types::player_settings::PlayerStyle,
    ) -> Result<()> {
        let keys = style.keys(self.settings.player.player_bar_style);
        self.set_player_keys(keys, None, None)
    }

    /// Keep the two keys a pick of the Player Style is stored in
    /// (`player_bar_card`, `player_bar_style`), with the pane layout and the
    /// saved layouts it changed (`None`: unchanged): one save, so no load in
    /// between sees the new style over the old panes.
    pub fn set_player_keys(
        &mut self,
        keys: crate::types::player_settings::PlayerKeys,
        pane_layout: Option<String>,
        saved_layouts: Option<Vec<String>>,
    ) -> Result<()> {
        let player = &mut self.settings.player;
        (player.player_bar_card, player.player_bar_style) = keys;
        if let Some(spec) = pane_layout {
            self.settings.player.pane_layout = spec;
        }
        if let Some(entries) = saved_layouts {
            self.settings.player.saved_layouts = entries;
        }
        self.save()
    }

    pub fn set_seekbar_style(
        &mut self,
        style: crate::types::player_settings::SeekbarStyle,
    ) -> Result<()> {
        self.settings.player.seekbar_style = style;
        self.save()
    }

    pub fn set_mini_player_seekbar_style(
        &mut self,
        style: crate::types::player_settings::SeekbarStyle,
    ) -> Result<()> {
        self.settings.player.mini_player_seekbar_style = style;
        self.save()
    }

    pub fn set_font_family(&mut self, family: String) -> Result<()> {
        self.settings.player.font_family = family;
        self.save()
    }

    pub fn set_volume_normalization(&mut self, mode: VolumeNormalizationMode) -> Result<()> {
        self.settings.player.volume_normalization = mode;
        self.save()
    }

    pub fn set_normalization_level(&mut self, level: NormalizationLevel) -> Result<()> {
        self.settings.player.normalization_level = level;
        self.save()
    }

    pub fn set_replay_gain_preamp_db(&mut self, db: f32) -> Result<()> {
        use crate::types::player_settings::{REPLAY_GAIN_DB_MAX, REPLAY_GAIN_DB_MIN};
        self.settings.player.replay_gain_preamp_db =
            db.clamp(REPLAY_GAIN_DB_MIN, REPLAY_GAIN_DB_MAX);
        self.save()
    }

    pub fn set_replay_gain_fallback_db(&mut self, db: f32) -> Result<()> {
        use crate::types::player_settings::{REPLAY_GAIN_DB_MAX, REPLAY_GAIN_DB_MIN};
        self.settings.player.replay_gain_fallback_db =
            db.clamp(REPLAY_GAIN_DB_MIN, REPLAY_GAIN_DB_MAX);
        self.save()
    }

    pub fn set_replay_gain_fallback_to_agc(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.replay_gain_fallback_to_agc = enabled;
        self.save()
    }

    pub fn set_replay_gain_prevent_clipping(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.replay_gain_prevent_clipping = enabled;
        self.save()
    }

    pub fn set_strip_show_title(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.strip_show_title = enabled;
        self.save()
    }

    pub fn set_strip_show_artist(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.strip_show_artist = enabled;
        self.save()
    }

    pub fn set_strip_show_album(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.strip_show_album = enabled;
        self.save()
    }

    pub fn set_strip_show_format_info(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.strip_show_format_info = enabled;
        self.save()
    }

    pub fn set_strip_merged_mode(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.strip_merged_mode = enabled;
        self.save()
    }

    pub fn set_albums_artwork_overlay(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.albums_artwork_overlay = enabled;
        self.save()
    }

    pub fn set_artists_artwork_overlay(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.artists_artwork_overlay = enabled;
        self.save()
    }

    pub fn set_songs_artwork_overlay(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.songs_artwork_overlay = enabled;
        self.save()
    }

    pub fn set_playlists_artwork_overlay(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.playlists_artwork_overlay = enabled;
        self.save()
    }

    pub fn set_artwork_column_mode(&mut self, mode: ArtworkColumnMode) -> Result<()> {
        self.settings.player.artwork_column_mode = mode;
        self.save()
    }

    pub fn set_artwork_column_stretch_fit(&mut self, fit: ArtworkStretchFit) -> Result<()> {
        self.settings.player.artwork_column_stretch_fit = fit;
        self.save()
    }

    pub fn set_theater_controls(&mut self, controls: TheaterControls) -> Result<()> {
        self.settings.player.theater_controls = controls;
        self.save()
    }

    pub fn set_theater_window_fullscreen(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.theater_window_fullscreen = enabled;
        self.save()
    }

    pub fn set_artwork_cover(&mut self, cover: ArtworkCover) -> Result<()> {
        self.settings.player.artwork_cover = cover;
        self.save()
    }

    pub fn set_cover_pane_fit(&mut self, fit: CoverPaneFit) -> Result<()> {
        self.settings.player.cover_pane_fit = fit;
        self.save()
    }

    pub fn set_theater_cover_fit(&mut self, fit: CoverPaneFit) -> Result<()> {
        self.settings.player.theater_cover_fit = fit;
        self.save()
    }

    pub fn set_cover_extend_edges(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.cover_extend_edges = enabled;
        self.save()
    }

    pub fn set_artwork_column_width_pct(&mut self, pct: f32) -> Result<()> {
        use crate::types::player_settings::{
            ARTWORK_COLUMN_WIDTH_PCT_MAX, ARTWORK_COLUMN_WIDTH_PCT_MIN,
        };
        self.settings.player.artwork_column_width_pct =
            pct.clamp(ARTWORK_COLUMN_WIDTH_PCT_MIN, ARTWORK_COLUMN_WIDTH_PCT_MAX);
        self.save()
    }

    pub fn set_artwork_auto_max_pct(&mut self, pct: f32) -> Result<()> {
        use crate::types::player_settings::{ARTWORK_AUTO_MAX_PCT_MAX, ARTWORK_AUTO_MAX_PCT_MIN};
        self.settings.player.artwork_auto_max_pct =
            pct.clamp(ARTWORK_AUTO_MAX_PCT_MIN, ARTWORK_AUTO_MAX_PCT_MAX);
        self.save()
    }

    /// Set the Interface Scale (clamped and rounded to a whole percent by
    /// `settle_ui_scale`).
    pub fn set_ui_scale(&mut self, factor: f32) -> Result<()> {
        self.settings.player.ui_scale = crate::types::player_settings::settle_ui_scale(factor);
        self.save()
    }

    pub fn set_artwork_vertical_height_pct(&mut self, pct: f32) -> Result<()> {
        use crate::types::player_settings::{
            ARTWORK_VERTICAL_HEIGHT_PCT_MAX, ARTWORK_VERTICAL_HEIGHT_PCT_MIN,
        };
        self.settings.player.artwork_vertical_height_pct = pct.clamp(
            ARTWORK_VERTICAL_HEIGHT_PCT_MIN,
            ARTWORK_VERTICAL_HEIGHT_PCT_MAX,
        );
        self.save()
    }

    pub fn set_strip_click_action(&mut self, action: StripClickAction) -> Result<()> {
        self.settings.player.strip_click_action = action;
        self.save()
    }

    pub fn set_strip_show_labels(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.strip_show_labels = enabled;
        self.save()
    }

    pub fn set_strip_separator(
        &mut self,
        sep: crate::types::player_settings::StripSeparator,
    ) -> Result<()> {
        self.settings.player.strip_separator = sep;
        self.save()
    }

    pub fn set_queue_show_stars(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.queue_show_stars = enabled;
        self.save()
    }

    pub fn set_queue_show_album(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.queue_show_album = enabled;
        self.save()
    }

    pub fn set_queue_show_duration(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.queue_show_duration = enabled;
        self.save()
    }

    pub fn set_queue_show_love(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.queue_show_love = enabled;
        self.save()
    }

    pub fn set_queue_show_plays(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.queue_show_plays = enabled;
        self.save()
    }

    pub fn set_queue_show_index(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.queue_show_index = enabled;
        self.save()
    }

    pub fn set_queue_show_thumbnail(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.queue_show_thumbnail = enabled;
        self.save()
    }

    pub fn set_queue_show_genre(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.queue_show_genre = enabled;
        self.save()
    }

    pub fn set_queue_show_select(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.queue_show_select = enabled;
        self.save()
    }

    pub fn set_albums_show_stars(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.albums_show_stars = enabled;
        self.save()
    }

    pub fn set_albums_show_songcount(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.albums_show_songcount = enabled;
        self.save()
    }

    pub fn set_albums_show_plays(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.albums_show_plays = enabled;
        self.save()
    }

    pub fn set_albums_show_love(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.albums_show_love = enabled;
        self.save()
    }

    pub fn set_albums_show_index(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.albums_show_index = enabled;
        self.save()
    }

    pub fn set_albums_show_thumbnail(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.albums_show_thumbnail = enabled;
        self.save()
    }

    pub fn set_albums_show_select(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.albums_show_select = enabled;
        self.save()
    }

    pub fn set_songs_show_stars(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.songs_show_stars = enabled;
        self.save()
    }

    pub fn set_songs_show_album(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.songs_show_album = enabled;
        self.save()
    }

    pub fn set_songs_show_duration(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.songs_show_duration = enabled;
        self.save()
    }

    pub fn set_songs_show_plays(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.songs_show_plays = enabled;
        self.save()
    }

    pub fn set_songs_show_love(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.songs_show_love = enabled;
        self.save()
    }

    pub fn set_songs_show_index(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.songs_show_index = enabled;
        self.save()
    }

    pub fn set_songs_show_thumbnail(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.songs_show_thumbnail = enabled;
        self.save()
    }

    pub fn set_songs_show_genre(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.songs_show_genre = enabled;
        self.save()
    }

    pub fn set_songs_show_select(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.songs_show_select = enabled;
        self.save()
    }

    pub fn set_artists_show_stars(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.artists_show_stars = enabled;
        self.save()
    }

    pub fn set_artists_show_albumcount(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.artists_show_albumcount = enabled;
        self.save()
    }

    pub fn set_artists_show_songcount(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.artists_show_songcount = enabled;
        self.save()
    }

    pub fn set_artists_show_plays(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.artists_show_plays = enabled;
        self.save()
    }

    pub fn set_artists_show_love(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.artists_show_love = enabled;
        self.save()
    }

    pub fn set_artists_show_index(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.artists_show_index = enabled;
        self.save()
    }

    pub fn set_artists_show_thumbnail(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.artists_show_thumbnail = enabled;
        self.save()
    }

    pub fn set_artists_show_select(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.artists_show_select = enabled;
        self.save()
    }

    pub fn set_genres_show_index(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.genres_show_index = enabled;
        self.save()
    }

    pub fn set_genres_show_thumbnail(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.genres_show_thumbnail = enabled;
        self.save()
    }

    pub fn set_genres_show_albumcount(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.genres_show_albumcount = enabled;
        self.save()
    }

    pub fn set_genres_show_songcount(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.genres_show_songcount = enabled;
        self.save()
    }

    pub fn set_genres_show_select(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.genres_show_select = enabled;
        self.save()
    }

    pub fn set_playlists_show_index(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.playlists_show_index = enabled;
        self.save()
    }

    pub fn set_playlists_show_thumbnail(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.playlists_show_thumbnail = enabled;
        self.save()
    }

    pub fn set_playlists_show_songcount(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.playlists_show_songcount = enabled;
        self.save()
    }

    pub fn set_playlists_show_duration(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.playlists_show_duration = enabled;
        self.save()
    }

    pub fn set_playlists_show_updatedat(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.playlists_show_updatedat = enabled;
        self.save()
    }

    pub fn set_playlists_show_stars(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.playlists_show_stars = enabled;
        self.save()
    }

    pub fn set_playlists_show_love(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.playlists_show_love = enabled;
        self.save()
    }

    pub fn set_playlists_show_select(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.playlists_show_select = enabled;
        self.save()
    }

    pub fn set_similar_show_index(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.similar_show_index = enabled;
        self.save()
    }

    pub fn set_similar_show_thumbnail(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.similar_show_thumbnail = enabled;
        self.save()
    }

    pub fn set_similar_show_album(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.similar_show_album = enabled;
        self.save()
    }

    pub fn set_similar_show_duration(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.similar_show_duration = enabled;
        self.save()
    }

    pub fn set_similar_show_love(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.similar_show_love = enabled;
        self.save()
    }

    pub fn set_similar_show_select(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.similar_show_select = enabled;
        self.save()
    }

    pub fn set_preview_show_stars(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.preview_show_stars = enabled;
        self.save()
    }

    pub fn set_preview_show_love(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.preview_show_love = enabled;
        self.save()
    }

    pub fn set_preview_show_plays(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.preview_show_plays = enabled;
        self.save()
    }

    pub fn set_preview_show_genre(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.preview_show_genre = enabled;
        self.save()
    }

    pub fn set_preview_show_duration(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.view_columns.preview_show_duration = enabled;
        self.save()
    }

    /// Store the active-playlist context, or clear it with `None`.
    pub fn set_active_playlist(
        &mut self,
        record: Option<crate::types::active_playlist::ActivePlaylistRecord>,
    ) -> Result<()> {
        let (id, record) = match record {
            Some(r) => (Some(r.id.clone()), r),
            None => (None, Default::default()),
        };
        let crate::types::active_playlist::ActivePlaylistRecord {
            id: _,
            name,
            comment,
            duration_secs,
            updated,
            public,
            song_count,
        } = record;
        let p = &mut self.settings.player;
        p.active_playlist_id = id;
        p.active_playlist_name = name;
        p.active_playlist_comment = comment;
        p.active_playlist_duration = duration_secs;
        p.active_playlist_updated = updated;
        p.active_playlist_public = public;
        p.active_playlist_song_count = song_count;
        self.save_redb_only()
    }

    pub fn set_eq_enabled(&mut self, enabled: bool) -> Result<()> {
        self.settings.player.eq_enabled = enabled;
        self.save()
    }

    pub fn set_eq_gains(&mut self, gains: [f32; 10]) -> Result<()> {
        self.settings.player.eq_gains = gains;
        self.save()
    }

    /// Which equalizer layout plays.
    pub fn set_eq_mode(&mut self, mode: crate::audio::eq::EqMode) -> Result<()> {
        self.settings.player.eq_mode = mode;
        self.save()
    }

    /// Replace the Parametric layout's band list: every band clamped, the
    /// list cut at `EQ_MAX_BANDS` (the same hold `validate` puts on a load).
    pub fn set_eq_bands(&mut self, mut bands: Vec<crate::audio::eq::EqBand>) -> Result<()> {
        crate::audio::eq::clamp_bands(&mut bands);
        self.settings.player.eq_bands = bands;
        self.save()
    }

    pub fn save_custom_eq_preset(&mut self, name: String, gains: [f32; 10]) -> Result<()> {
        self.settings
            .player
            .custom_eq_presets
            .push(crate::audio::eq::CustomEqPreset { name, gains });
        self.save()
    }

    /// Save a Parametric band list as a named profile, appended to the
    /// saved ones: every band clamped, the list cut at `EQ_MAX_BANDS` (the
    /// hold `validate` puts on a load).
    pub fn save_eq_profile(
        &mut self,
        name: String,
        mut bands: Vec<crate::audio::eq::EqBand>,
    ) -> Result<()> {
        crate::audio::eq::clamp_bands(&mut bands);
        self.settings
            .player
            .eq_profiles
            .push(crate::audio::eq::EqProfile { name, bands });
        self.save()
    }

    /// Keep a loaded profile (an imported file, an AutoEq download) under
    /// `name`: in place of the saved profile of that name, else appended
    /// (`EqProfile::put`).
    pub fn put_eq_profile(
        &mut self,
        name: String,
        bands: Vec<crate::audio::eq::EqBand>,
    ) -> Result<()> {
        crate::audio::eq::EqProfile::put(&mut self.settings.player.eq_profiles, name, bands);
        self.save()
    }

    /// Delete the saved profile at `index` (nothing, past the list).
    pub fn delete_eq_profile(&mut self, index: usize) -> Result<()> {
        if index < self.settings.player.eq_profiles.len() {
            self.settings.player.eq_profiles.remove(index);
            self.save()
        } else {
            Ok(())
        }
    }

    pub fn delete_custom_eq_preset(&mut self, index: usize) -> Result<()> {
        if index < self.settings.player.custom_eq_presets.len() {
            self.settings.player.custom_eq_presets.remove(index);
            self.save()
        } else {
            Ok(())
        }
    }

    pub fn set_verbose_config(
        &mut self,
        mode: crate::types::player_settings::VerboseConfig,
    ) -> Result<()> {
        self.settings.player.verbose_config = mode;
        // Only persist to redb — the UI handler writes all TOML sections
        // in a single atomic pass to avoid racing with write_full_theme_and_visualizer.
        self.save_redb_only()
    }

    pub fn set_library_page_size(
        &mut self,
        size: crate::types::player_settings::LibraryPageSize,
    ) -> Result<()> {
        self.settings.player.library_page_size = size;
        self.save()
    }

    pub fn set_artwork_resolution(&mut self, resolution: ArtworkResolution) -> Result<()> {
        self.settings.player.artwork_resolution = resolution;
        self.save()
    }

    pub fn set_track_artwork(&mut self, mode: TrackArtwork) -> Result<()> {
        self.settings.player.track_artwork = mode;
        self.save()
    }

    pub fn set_lyrics_backdrop_blur(&mut self, blur: LyricsBackdropBlur) -> Result<()> {
        self.settings.player.lyrics_backdrop_blur = blur;
        self.save()
    }

    pub fn set_lyrics_word_highlight(&mut self, mode: LyricsWordHighlight) -> Result<()> {
        self.settings.player.lyrics_word_highlight = mode;
        self.save()
    }

    pub fn set_lyrics_alignment(&mut self, align: LyricsAlignment) -> Result<()> {
        self.settings.player.lyrics_alignment = align;
        self.save()
    }

    pub fn set_lyrics_text_size(&mut self, size: f32) -> Result<()> {
        use crate::{
            types::player_settings::{LYRICS_TEXT_SIZE_MAX, LYRICS_TEXT_SIZE_MIN},
            utils::clamp::finite_clamp32,
        };
        self.settings.player.lyrics_text_size =
            finite_clamp32(size, LYRICS_TEXT_SIZE_MIN, LYRICS_TEXT_SIZE_MAX);
        self.save()
    }

    pub fn set_lyrics_other_lines(&mut self, fade: LyricsOtherLines) -> Result<()> {
        self.settings.player.lyrics_other_lines = fade;
        self.save()
    }

    /// Whether the TOML section writers should emit every key (including
    /// unchanged defaults) rather than pruning to the non-default set. True
    /// only for `VerboseConfig::On`; both `Off` and `Clean` write sparse.
    pub(crate) fn is_verbose_config(&self) -> bool {
        self.settings.player.verbose_config.writes_all_defaults()
    }

    // -------------------------------------------------------------------------
    // View Sort Preferences
    // -------------------------------------------------------------------------

    pub fn set_albums_prefs(&mut self, sort_mode: SortMode, sort_ascending: bool) -> Result<()> {
        self.settings.views.albums = SortPreferences::new(sort_mode, sort_ascending);
        self.save_with_views()
    }

    pub fn set_artists_prefs(&mut self, sort_mode: SortMode, sort_ascending: bool) -> Result<()> {
        self.settings.views.artists = SortPreferences::new(sort_mode, sort_ascending);
        self.save_with_views()
    }

    pub fn set_songs_prefs(&mut self, sort_mode: SortMode, sort_ascending: bool) -> Result<()> {
        self.settings.views.songs = SortPreferences::new(sort_mode, sort_ascending);
        self.save_with_views()
    }

    pub fn set_genres_prefs(&mut self, sort_mode: SortMode, sort_ascending: bool) -> Result<()> {
        self.settings.views.genres = SortPreferences::new(sort_mode, sort_ascending);
        self.save_with_views()
    }

    pub fn set_playlists_prefs(&mut self, sort_mode: SortMode, sort_ascending: bool) -> Result<()> {
        self.settings.views.playlists = SortPreferences::new(sort_mode, sort_ascending);
        self.save_with_views()
    }

    pub fn set_queue_prefs(
        &mut self,
        sort_mode: QueueSortMode,
        sort_ascending: bool,
    ) -> Result<()> {
        self.settings.views.queue = QueueSortPreferences::new(sort_mode, sort_ascending);
        self.save_with_views()
    }

    /// Save redb + `[views]` section in config.toml.
    fn save_with_views(&self) -> Result<()> {
        self.storage
            .save(crate::services::storage_keys::USER_SETTINGS, &self.settings)?;
        self.write_views_toml()?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Hotkey Settings
    // -------------------------------------------------------------------------

    /// Get a reference to the current hotkey configuration.
    pub fn get_hotkey_config(&self) -> &HotkeyConfig {
        &self.settings.hotkeys
    }

    /// Get an owned clone of the hotkey configuration (for passing to the dispatcher).
    pub fn get_hotkey_config_owned(&self) -> HotkeyConfig {
        self.settings.hotkeys.clone()
    }

    /// Set a single hotkey binding and persist.
    pub fn set_hotkey_binding(&mut self, action: HotkeyAction, combo: KeyCombo) -> Result<()> {
        self.settings.hotkeys.set_binding(action, combo);
        self.save_with_hotkeys()
    }

    /// Reset a single hotkey to its default binding and persist.
    pub fn reset_hotkey(&mut self, action: &HotkeyAction) -> Result<()> {
        self.settings.hotkeys.reset_binding(action);
        self.save_with_hotkeys()
    }

    /// Reset all hotkeys to defaults and persist.
    pub fn reset_all_hotkeys(&mut self) -> Result<()> {
        self.settings.hotkeys.reset_all();
        self.save_with_hotkeys()
    }

    /// Save redb + `[hotkeys]` section in config.toml.
    fn save_with_hotkeys(&self) -> Result<()> {
        self.storage
            .save(crate::services::storage_keys::USER_SETTINGS, &self.settings)?;
        self.write_hotkeys_toml()?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Getters
    // -------------------------------------------------------------------------

    /// Get player settings for Message::PlayerSettingsLoaded
    /// ([`live_from_persisted`](crate::services::settings_tables::live_from_persisted)).
    pub fn get_player_settings(&self) -> crate::types::player_settings::LivePlayerSettings {
        crate::services::settings_tables::live_from_persisted(
            &self.settings.player,
            &self.visualizer,
        )
    }

    /// Get all view preferences
    pub fn get_view_preferences(&self) -> crate::types::view_preferences::AllViewPreferences {
        let v = &self.settings.views;
        crate::types::view_preferences::AllViewPreferences {
            albums: v.albums.clone(),
            artists: v.artists.clone(),
            songs: v.songs.clone(),
            genres: v.genres.clone(),
            playlists: v.playlists.clone(),
            queue: v.queue.clone(),
        }
    }
}

// =============================================================================
// Helpers
// =============================================================================

/// The settings a launch knows before any session, which the UI draws its
/// first frames and the login screen with: those the settings load will bring
/// ([`SettingsManager::open`]), so nothing jumps when it does.
///
/// config.toml's `[settings]` says it all when it reads whole. Where it doesn't
/// (no section, a value that can't be read), what app.redb saved stands, and
/// only with nothing there either is this a new install. app.redb is opened for
/// that alone, and closed again: redb locks the file, and the run's own handle
/// comes later (`credentials::open_session_storage`).
pub fn startup_settings() -> crate::types::player_settings::LivePlayerSettings {
    let paths = crate::utils::paths::get_config_path()
        .and_then(|config| Ok((config, crate::utils::paths::get_app_db_path()?)));
    match paths {
        Ok((config, db)) => startup_settings_at(&config, &db),
        Err(_) => startup_live_settings(None),
    }
}

/// [`startup_settings`] from the files at `config_path` and `db_path`.
fn startup_settings_at(
    config_path: &std::path::Path,
    db_path: &std::path::Path,
) -> crate::types::player_settings::LivePlayerSettings {
    use crate::services::toml_settings_io::read_toml_settings_over;

    let absent = TomlSettings::default();
    if let Ok(Some((settings, rejected))) = read_toml_settings_over(config_path, &absent)
        && rejected.is_empty()
    {
        return startup_live_settings(Some(&settings));
    }
    let saved = saved_at(db_path);
    let current = saved.as_ref().unwrap_or(&absent);
    match read_toml_settings_over(config_path, current) {
        Ok(Some((settings, _))) => startup_live_settings(Some(&settings)),
        Ok(None) => startup_live_settings(saved.as_ref()),
        Err(_) => startup_live_settings(Some(current)),
    }
}

/// The settings saved in the app.redb at `db_path`, without making one.
fn saved_at(db_path: &std::path::Path) -> Option<TomlSettings> {
    if !db_path.exists() {
        return None;
    }
    let storage = StateStorage::new(db_path.to_path_buf())
        .inspect_err(|e| {
            tracing::warn!("Could not open the saved settings for the first frame: {e:#}");
        })
        .ok()?;
    let (saved, _) = SettingsManager::read_saved(&storage)?;
    Some(TomlSettings::from_player_settings_with_existing(
        &crate::services::settings_tables::live_from_persisted(
            &saved.player,
            &crate::types::visualizer_config::VisualizerConfig::default(),
        ),
        None,
    ))
}

/// config.toml's `[settings]` (`config`) over what a fresh install has, clamped
/// as a load clamps them; a fresh install's own with `None`. The visualizer is
/// what no `[visualizer]` means: the file's own comes with the settings load.
pub fn startup_live_settings(
    config: Option<&TomlSettings>,
) -> crate::types::player_settings::LivePlayerSettings {
    let Some(ts) = config else {
        return crate::services::settings_tables::shipped_live_settings();
    };
    let mut p = crate::types::settings::PersistedPlayerSettings::default();
    apply_toml_settings_to_internal(ts, &mut p);
    crate::services::settings_tables::live_from_persisted(
        &p,
        &crate::types::visualizer_config::VisualizerConfig::default(),
    )
}

/// Apply TOML settings values onto the redb-backed
/// `PersistedPlayerSettings` struct.
///
/// Only overwrites user-facing preference fields — volume, playlist IDs, and
/// other runtime state are left untouched.
///
/// Composition: 3 per-tab `apply_toml_<tab>` macro-emitted helpers cover
/// every `define_settings!` entry (dispatchable and copy-only alike); the
/// consolidated `apply_toml_columns_tab` covers every column-toggle bool —
/// including `queue_show_genre` and `songs_show_genre` that the pre-macro
/// hand-written body silently dropped.
fn apply_toml_settings_to_internal(
    ts: &TomlSettings,
    p: &mut crate::types::settings::PersistedPlayerSettings,
) {
    // Per-tab macro-emitted appliers (define_settings! `toml_apply:` closures).
    crate::services::settings_tables::apply_toml_general_tab(ts, p);
    crate::services::settings_tables::apply_toml_interface_tab(ts, p);
    crate::services::settings_tables::apply_toml_playback_tab(ts, p);

    // Consolidated view-column applier (define_settings! `view_columns:`
    // clause) — all 57 column booleans, including queue_show_genre /
    // songs_show_genre whose silent drop the original hand-written body
    // caused (pinned by queue_and_songs_genre_columns_apply_correctly).
    crate::services::settings_tables::apply_toml_columns_tab(ts, p);

    // A hand-edited value never went through a setter's clamp — apply the
    // same ranges here (pinned by every_numeric_setting_is_clamped_on_load).
    p.validate();
}

/// Convert `AllViewPreferences` into the internal `ViewPreferences` for redb storage.
impl From<crate::types::view_preferences::AllViewPreferences>
    for crate::types::settings::ViewPreferences
{
    fn from(avp: crate::types::view_preferences::AllViewPreferences) -> Self {
        Self {
            albums: avp.albums,
            artists: avp.artists,
            songs: avp.songs,
            genres: avp.genres,
            playlists: avp.playlists,
            queue: avp.queue,
        }
    }
}

/// Implemented by column enums emitted by `define_view_columns!` (with `=> setter` annotations).
/// Routes a column variant + bool to its `SettingsManager` setter so `SettingsService::set_column_visibility`
/// can persist the toggle without per-view boilerplate.
pub trait ColumnPersist: Copy + Send + 'static {
    fn apply_to_settings(self, sm: &mut SettingsManager, value: bool) -> Result<()>;
}

/// A tick in a view's list. The set it changes is the store's, so the Queue's
/// first one copies what the store says Slots shows.
impl<C: crate::types::list_columns::ListColumn> ColumnPersist for C {
    fn apply_to_settings(self, sm: &mut SettingsManager, value: bool) -> Result<()> {
        self.tick_in(&mut sm.settings.player, value);
        sm.save()
    }
}

// =============================================================================
// Sentinel round-trip tests (Group G Phase 2 — PersistedPlayerSettings TOML compat)
// =============================================================================
//
// These tests pin the `PersistedPlayerSettings → TomlSettings → bytes →
// TomlSettings → PersistedPlayerSettings` round-trip semantics that the
// on-disk config.toml contract depends on. They guard subsequent commits
// that extend `define_view_columns!` and `define_settings!` to collapse the
// ~238 lines of hand-written field copies across `from_player_settings`,
// `get_player_settings`, and `apply_toml_settings_to_internal`.
//
// `build_exhaustive_persisted_player_settings()` deliberately lists every
// persisted field — `..Default::default()` is BANNED so a future field
// addition fails to compile here until the round-trip wiring is added.

#[cfg(test)]
mod sentinel_roundtrip_tests {
    use tempfile::TempDir;

    use super::*;
    use crate::{
        audio::eq::{CustomEqPreset, EqBand, EqBandKind, EqMode, EqProfile},
        types::{
            player_settings::{
                ArtworkColumnMode, ArtworkResolution, ArtworkStretchFit, CrossfadeCurve,
                EnterBehavior, LibraryPageSize, NavDisplayMode, NavLayout, NormalizationLevel,
                RoundedMode, SlotRowHeight, StripClickAction, StripSeparator, TrackInfoDisplay,
                VisualizationMode, VolumeNormalizationMode,
            },
            settings::PersistedPlayerSettings,
            toml_settings::TomlSettings,
        },
    };

    fn make_test_manager_with_player(
        player: PersistedPlayerSettings,
    ) -> (SettingsManager, TempDir) {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("test_settings.redb");
        let storage = StateStorage::new(path).expect("StateStorage::new");
        (SettingsManager::for_test_with_player(storage, player), tmp)
    }

    /// A list's set of columns that no longer follows Slots.
    fn own_columns(names: &[&str]) -> crate::types::name_set::NameSet {
        crate::types::name_set::NameSet(names.iter().map(ToString::to_string).collect())
    }

    /// The sentinel's Parametric band list.
    fn sentinel_eq_bands() -> Vec<EqBand> {
        vec![
            EqBand::new(EqBandKind::LowShelf, 105.0, 5.5, 0.7),
            EqBand {
                enabled: false,
                ..EqBand::new(EqBandKind::Peak, 3158.25, -1.75, 3.675)
            },
            EqBand::new(EqBandKind::HighPass, 25.0, 0.0, 0.5),
        ]
    }

    /// Exhaustive `PersistedPlayerSettings` with every persisted field set to
    /// a non-default sentinel. Listed without `..Default::default()` so a new
    /// field addition surfaces here as a missing-initializer compile error.
    ///
    /// Sentinels are chosen so that `field == Default::default()` is false
    /// for every field: bools flipped from their default; enums set to a
    /// non-`#[default]` variant; numerics offset; strings made non-empty.
    fn build_exhaustive_persisted_player_settings() -> PersistedPlayerSettings {
        PersistedPlayerSettings {
            // Runtime-only fields (excluded from the round-trip assertion):
            volume: 0.42,
            default_playlist_id: Some("playlist-42".to_string()),
            default_playlist_name: "My Default Playlist".to_string(),
            active_playlist_id: Some("playlist-99".to_string()),
            active_playlist_name: "Active Playlist".to_string(),
            active_playlist_comment: "comment text".to_string(),
            active_playlist_duration: 1234.5,
            active_playlist_updated: "2026-05-27T20:19:59-06:00".to_string(),
            active_playlist_public: true,
            active_playlist_song_count: 29,

            // Audio knobs
            sfx_volume: 0.3142,
            sound_effects_enabled: false,                 // default true
            visualization_mode: VisualizationMode::Lines, // default Bars
            light_mode: true, // default false; UI-PS lacks this field — excluded from the round-trip
            scrobbling_enabled: false, // default true
            scrobble_threshold: 0.8123, // default 0.50
            radio_scrobbling_enabled: true, // default false
            radio_scrobble_threshold_secs: 90, // default 60
            radio_now_playing_enabled: false, // default true

            // General
            start_view: "Albums".to_string(), // default "Harbour"
            stable_viewport: false,           // default true
            auto_follow_playing: false,       // default true
            enter_behavior: EnterBehavior::AppendAndPlay, // default PlayAll
            enter_shuffle: true,              // default false
            harbour_expandable_shelves: true, // default false
            similar_artists_online: false,    // default true
            similar_artists_deezer: false,    // default true
            group_artist_albums: false,       // default true
            local_music_path: "/tmp/sentinel/music".to_string(),
            rounded_mode: RoundedMode::PlayerOnly, // default On
            nav_layout: NavLayout::Side,           // default Top
            nav_display_mode: NavDisplayMode::IconsOnly, // default TextOnly
            track_info_display: TrackInfoDisplay::TopBar, // default Player Bar Above
            slot_row_height: SlotRowHeight::Spacious, // default Default
            opacity_gradient: false,               // default true
            dynamic_accent: true,                  // default false
            dynamic_visualizer: true,              // default false
            slot_text_links: true,                 // default false
            scrollbar_visibility: crate::types::player_settings::ScrollbarVisibility::Hidden, // default Always
            queue_layout: crate::types::player_settings::QueueLayout::Albums, // default Slots
            list_row_height: crate::types::player_settings::ListRowHeight::OneLine, // default Two Lines
            list_spacing: crate::types::player_settings::ListSpacing::Roomy,        // default Tight
            library_lists: own_columns(&["songs", "radios"]),                       // default empty
            queue_list_columns: crate::types::list_columns::QueueListColumns::Own(own_columns(&[
                "stars", "artist",
            ])), // default Same as Slots
            songs_list_columns: own_columns(&["artist", "plays"]),
            albums_list_columns: own_columns(&["songcount"]),
            artists_list_columns: own_columns(&["stars", "albumcount"]),
            genres_list_columns: own_columns(&["index"]),
            playlists_list_columns: own_columns(&["updatedat"]),
            similar_list_columns: own_columns(&["artist"]),
            icon_set: crate::types::player_settings::IconSet::Lucide, // default Phosphor
            nav_tab_order: vec!["radio".to_string(), "queue".to_string()], // default empty
            nav_hidden_items: vec!["genres".to_string(), "harbour".to_string()], // default empty
            player_bar_menu_modes: vec!["lyrics".to_string(), "sfx".to_string()], // default empty
            player_bar_show_active_modes: true,                       // default false
            player_bar_over_cover: true,                              // default false
            player_bar_over_cover_style: crate::types::player_settings::OverCoverStyle::Bar, // default Card
            player_bar_card_surface: crate::types::player_settings::CoverCardSurface::Theme, // default Tinted
            player_bar_card_corners: crate::types::player_settings::CoverCardCorners::Square, // default Match App
            player_bar_card_position: crate::types::player_settings::CoverCardPosition::Top, // default Bottom
            player_bar_card_rating: false, // default true
            player_bar_card_keys: crate::types::player_settings::CoverCardKeys::OnlyActive, // default All
            player_bar_over_cover_auto_hide: false, // default true
            number_keys_follow_tab_order: true,     // default false
            pane_layout: "row(62, main, queue)".to_string(), // default empty
            saved_layouts: vec!["Desk: row(62, main, queue)".to_string()], // default empty
            layout_rules: vec!["w<=900: Desk".to_string()], // default empty
            lock_pane_sizes: true,                  // default false
            nav_one_strip: false,                   // default true
            nav_view_button: true,                  // default false
            nav_menu_at_end: true,                  // default false

            // Playback / crossfade
            crossfade_enabled: true,                          // default false
            lyrics_mode: LyricsMode::On,                      // default Off
            lyrics_fetch_online: false,                       // default true
            lyrics_backdrop_blur: LyricsBackdropBlur::Light,  // default Off
            lyrics_word_highlight: LyricsWordHighlight::Word, // default Sweep
            lyrics_alignment: LyricsAlignment::Right,         // default Center
            lyrics_text_size: 1.35,                           // default 1.0
            lyrics_other_lines: LyricsOtherLines::Faint,      // default Normal
            bit_perfect: BitPerfectMode::Strict,              // default Off
            seek_step_secs: 17,                               // default 5
            crossfade_duration_secs: 9,                       // default 5
            crossfade_curve: CrossfadeCurve::Linear,          // default EqualPower
            crossfade_min_track_secs: 25,                     // default 10
            crossfade_album_gapless: true,                    // default false
            smooth_track_starts: false,                       // default true
            fade_on_pause: true,                              // default false
            fade_pause_ms: 250,                               // default 100
            fade_on_stop: true,                               // default false
            fade_stop_ms: 350,                                // default 100
            fade_radio_transitions: true,                     // default false
            fade_on_skip: crate::types::player_settings::FadeOnSkip::Crossfade, // default Off
            fade_skip_secs: 3,                                // default 2
            skip_silence: true,                               // default false
            crossfade_offset_secs: -2,                        // default 0
            crossfade_bar_snap: true,                         // default false
            rewind_on_previous: true,                         // default false
            autoplay_enabled: true,                           // default false
            skip_low_rated: SkipLowRated::ThreeStars,         // default OneStar
            stream_format: StreamFormat::Mp3,                 // default Original
            stream_max_bitrate: StreamMaxBitrate::Kbps320,    // default Kbps128

            // Playlists
            quick_add_to_playlist: true,       // default false
            queue_show_default_playlist: true, // default false
            horizontal_volume: true,           // default false
            autohide_toolbar: true,            // default false
            autohide_toolbar_height: 12,       // default 4
            autohide_toolbar_grip: false,      // default true
            autohide_collapsed_appearance:
                crate::types::player_settings::CollapsedAppearance::Hidden, // default Count strip
            toolbar_style: crate::types::player_settings::ToolbarStyle::Full, // default Compact
            mini_player_show_volume: false,    // default true
            mini_player_show_modes: false,     // default true
            mini_player_show_artwork: false,   // default true
            player_bar_card: false,            // default true
            player_bar_style: crate::types::player_settings::PlayerBarStyle::MiniPlayer, // default Standard
            seekbar_style: crate::types::player_settings::SeekbarStyle::Cells, // default Classic
            mini_player_seekbar_style: crate::types::player_settings::SeekbarStyle::Line, // default Capsule
            font_family: "Sentinel Mono".to_string(),

            // Volume normalization
            volume_normalization: VolumeNormalizationMode::ReplayGainAlbum, // default Off
            normalization_level: NormalizationLevel::Loud,                  // default Normal
            replay_gain_preamp_db: -3.2517,                                 // default 0.0
            replay_gain_fallback_db: 1.7384,                                // default 0.0
            replay_gain_fallback_to_agc: true,                              // default false
            replay_gain_prevent_clipping: false,                            // default true

            // Metadata strip
            strip_show_title: false,       // default true
            strip_show_artist: false,      // default true
            strip_show_album: false,       // default true
            strip_show_format_info: false, // default true
            strip_merged_mode: true,       // default false
            strip_click_action: StripClickAction::CopyTrackInfo, // default GoToQueue
            strip_show_labels: false,      // default true
            strip_separator: StripSeparator::Dot, // default Slash

            // EQ
            eq_enabled: true, // default false
            eq_gains: [4.0, 3.5, 1.5, 0.0, -1.5, -0.5, 0.5, 2.0, 3.5, 4.0],
            custom_eq_presets: vec![CustomEqPreset {
                name: "Sentinel Preset".to_string(),
                gains: [0.0, -3.5, 8.5, -8.25, 5.875, 0.0, 1.5, 3.0, 4.0, 5.0],
            }],
            eq_mode: EqMode::Parametric, // default Graphic
            // default empty. Three kinds, one band switched off; every value
            // sits on config.toml's written precision (`tidied`), so the TOML
            // round trips compare exactly.
            eq_bands: sentinel_eq_bands(),
            // default empty. One profile, two bands of different kinds, on
            // the written precision like `eq_bands`.
            eq_profiles: vec![EqProfile {
                name: "Sentinel Profile".to_string(),
                bands: vec![
                    EqBand::new(EqBandKind::HighShelf, 9500.5, -2.25, 0.85),
                    EqBand::new(EqBandKind::LowPass, 18_000.0, 0.0, 0.707),
                ],
            }],

            // Verbose / library
            verbose_config: crate::types::player_settings::VerboseConfig::On, // default Clean
            library_page_size: LibraryPageSize::Massive,                      // default Default
            artwork_resolution: ArtworkResolution::Original,                  // default Default
            track_artwork: TrackArtwork::OwnCover,                            // default AlbumCover
            show_album_artists_only: false,                                   // default true
            suppress_library_refresh_toasts: true,                            // default false

            // Per-view columns — nested exhaustive literal (no
            // `..Default::default()`) so a new column added to `ViewColumns`
            // surfaces here as a missing-initializer compile error too.
            view_columns: crate::types::view_columns::ViewColumns {
                // Queue columns
                queue_show_stars: false,     // default true
                queue_show_album: false,     // default true
                queue_show_duration: false,  // default true
                queue_show_love: false,      // default true
                queue_show_plays: true,      // default false
                queue_show_index: false,     // default true
                queue_show_thumbnail: false, // default true
                queue_show_genre: true,      // default false
                queue_show_select: true,     // default false

                // Albums columns
                albums_show_stars: true,      // default false
                albums_show_songcount: false, // default true
                albums_show_plays: true,      // default false
                albums_show_love: false,      // default true
                albums_show_index: false,     // default true
                albums_show_thumbnail: false, // default true
                albums_show_select: true,     // default false

                // Songs columns
                songs_show_stars: true,      // default false
                songs_show_album: false,     // default true
                songs_show_duration: false,  // default true
                songs_show_plays: true,      // default false
                songs_show_love: false,      // default true
                songs_show_index: false,     // default true
                songs_show_thumbnail: false, // default true
                songs_show_genre: true,      // default false
                songs_show_select: true,     // default false

                // Artists columns
                artists_show_stars: false,      // default true
                artists_show_albumcount: false, // default true
                artists_show_songcount: false,  // default true
                artists_show_plays: false,      // default true
                artists_show_love: false,       // default true
                artists_show_index: false,      // default true
                artists_show_thumbnail: false,  // default true
                artists_show_select: true,      // default false

                // Genres columns
                genres_show_index: false,      // default true
                genres_show_thumbnail: false,  // default true
                genres_show_albumcount: false, // default true
                genres_show_songcount: false,  // default true
                genres_show_select: true,      // default false

                // Playlists columns
                playlists_show_index: false,     // default true
                playlists_show_thumbnail: false, // default true
                playlists_show_songcount: true,  // default false
                playlists_show_duration: true,   // default false
                playlists_show_updatedat: true,  // default false
                playlists_show_select: true,     // default false
                playlists_show_stars: true,      // default false
                playlists_show_love: false,      // default true

                // Similar columns
                similar_show_index: false,     // default true
                similar_show_thumbnail: false, // default true
                similar_show_album: false,     // default true
                similar_show_duration: false,  // default true
                similar_show_love: false,      // default true
                similar_show_select: true,     // default false

                // Preview columns
                preview_show_stars: false,    // default true
                preview_show_love: false,     // default true
                preview_show_plays: false,    // default true
                preview_show_genre: false,    // default true
                preview_show_duration: false, // default true
            },

            // Per-view artwork overlay
            albums_artwork_overlay: false,    // default true
            artists_artwork_overlay: false,   // default true
            songs_artwork_overlay: false,     // default true
            playlists_artwork_overlay: false, // default true

            // Artwork column layout
            artwork_column_mode: ArtworkColumnMode::AlwaysStretched, // default Auto
            artwork_column_stretch_fit: ArtworkStretchFit::Fill,     // default Cover
            artwork_cover: ArtworkCover::HideEverywhere,             // default Show
            cover_pane_fit: CoverPaneFit::Stretch,                   // default Native
            theater_cover_fit: CoverPaneFit::Crop,                   // default Native
            cover_extend_edges: false,                               // default true
            theater_controls: TheaterControls::AlwaysHidden,         // default AutoHide
            theater_window_fullscreen: true,                         // default false
            artwork_column_width_pct: 0.6543,
            artwork_auto_max_pct: 0.5234,
            artwork_vertical_height_pct: 0.6789,
            ui_scale: 1.35, // default 1.0

            // System tray
            show_tray_icon: true, // default false
            close_to_tray: true,  // default false

            // Rating reminder
            rating_reminder_enabled: true,            // default false
            rating_change_notification_enabled: true, // default false
            love_change_notification_enabled: true,   // default false
            song_change_notification: SongChangeNotification::WhenUnfocused, // default Off
            rating_reminder_trigger: RatingReminderTrigger::PercentagePlayed, // default OnScrobble
            rating_reminder_percent: 85,              // default 75
            discord_presence: true,                   // default false
            discord_app_id: "1234567890".to_string(), // default ""
        }
    }

    /// Full-field round-trip: build exhaustive `PersistedPlayerSettings`, dump
    /// to UI-facing `LivePlayerSettings`, convert to `TomlSettings`,
    /// serialize, deserialize, apply back onto a fresh
    /// `PersistedPlayerSettings`, dump again — and confirm every persisted
    /// field survives. The 6 f32 fields routed through `round_f32` /
    /// `round_f32_array` use 1e-4 tolerance (they are quantized to 4 decimals
    /// on TOML emit).
    #[test]
    fn player_settings_toml_roundtrip_full_field_coverage() {
        let internal_src = build_exhaustive_persisted_player_settings();

        // Stamp the exhaustive sentinel onto a SettingsManager and dump.
        let (sm, _tmp) = make_test_manager_with_player(internal_src);
        let ui_ps1 = sm.get_player_settings();

        // UI → TOML → bytes → TOML.
        // The seedable `_with_existing(.., None)` variant keeps the round-trip
        // hermetic: the no-arg entry point reads `[settings].light_mode` off
        // the real on-disk config (see the light_mode no-leak test below).
        let ts1 = TomlSettings::from_player_settings_with_existing(&ui_ps1, None);
        let serialized = toml::to_string(&ts1).expect("serialize TomlSettings");
        let ts2: TomlSettings = toml::from_str(&serialized).expect("deserialize TomlSettings");

        // Apply onto a fresh `PersistedPlayerSettings`, then dump again via a
        // fresh manager — this exercises the same get_player_settings flow as
        // production startup.
        let mut internal_dst = PersistedPlayerSettings::default();
        apply_toml_settings_to_internal(&ts2, &mut internal_dst);
        let (sm2, _tmp2) = make_test_manager_with_player(internal_dst);
        let ui_ps2 = sm2.get_player_settings();

        // Field-by-field — every persisted UI field except the runtime ones
        // (volume / active_playlist_* / default_playlist_*, which live in
        // redb only).

        // Audio knobs
        assert!(
            (ui_ps1.sfx_volume - ui_ps2.sfx_volume).abs() < 1e-4,
            "sfx_volume: {} vs {}",
            ui_ps1.sfx_volume,
            ui_ps2.sfx_volume
        );
        assert_eq!(ui_ps1.sound_effects_enabled, ui_ps2.sound_effects_enabled);
        assert_eq!(ui_ps1.visualization_mode, ui_ps2.visualization_mode);
        assert_eq!(ui_ps1.scrobbling_enabled, ui_ps2.scrobbling_enabled);
        assert!(
            (ui_ps1.scrobble_threshold - ui_ps2.scrobble_threshold).abs() < 1e-4,
            "scrobble_threshold: {} vs {}",
            ui_ps1.scrobble_threshold,
            ui_ps2.scrobble_threshold
        );

        // General
        assert_eq!(ui_ps1.start_view, ui_ps2.start_view);
        assert_eq!(ui_ps1.stable_viewport, ui_ps2.stable_viewport);
        assert_eq!(ui_ps1.auto_follow_playing, ui_ps2.auto_follow_playing);
        assert_eq!(ui_ps1.enter_behavior, ui_ps2.enter_behavior);
        assert_eq!(ui_ps1.local_music_path, ui_ps2.local_music_path);
        assert_eq!(ui_ps1.rounded_mode, ui_ps2.rounded_mode);
        assert_eq!(ui_ps1.nav_layout, ui_ps2.nav_layout);
        assert_eq!(ui_ps1.nav_display_mode, ui_ps2.nav_display_mode);
        assert_eq!(ui_ps1.track_info_display, ui_ps2.track_info_display);
        assert_eq!(ui_ps1.slot_row_height, ui_ps2.slot_row_height);
        assert_eq!(ui_ps1.opacity_gradient, ui_ps2.opacity_gradient);
        assert_eq!(ui_ps1.dynamic_accent, ui_ps2.dynamic_accent);
        assert_eq!(ui_ps1.dynamic_visualizer, ui_ps2.dynamic_visualizer);
        assert_eq!(ui_ps1.slot_text_links, ui_ps2.slot_text_links);
        assert_eq!(
            ui_ps1.number_keys_follow_tab_order,
            ui_ps2.number_keys_follow_tab_order
        );
        assert_eq!(ui_ps1.scrollbar_visibility, ui_ps2.scrollbar_visibility);
        assert_eq!(ui_ps1.queue_layout, ui_ps2.queue_layout);
        assert_eq!(ui_ps1.list_row_height, ui_ps2.list_row_height);
        assert_eq!(ui_ps1.list_spacing, ui_ps2.list_spacing);
        assert_eq!(ui_ps1.icon_set, ui_ps2.icon_set);

        // Playback / crossfade
        assert_eq!(ui_ps1.crossfade_enabled, ui_ps2.crossfade_enabled);
        assert_eq!(
            ui_ps1.crossfade_duration_secs,
            ui_ps2.crossfade_duration_secs
        );
        assert_eq!(ui_ps1.crossfade_curve, ui_ps2.crossfade_curve);
        assert_eq!(
            ui_ps1.crossfade_min_track_secs,
            ui_ps2.crossfade_min_track_secs
        );
        assert_eq!(
            ui_ps1.crossfade_album_gapless,
            ui_ps2.crossfade_album_gapless
        );

        // Transport fades / smooth starts (M5)
        assert_eq!(ui_ps1.smooth_track_starts, ui_ps2.smooth_track_starts);
        assert_eq!(ui_ps1.fade_on_pause, ui_ps2.fade_on_pause);
        assert_eq!(ui_ps1.fade_pause_ms, ui_ps2.fade_pause_ms);
        assert_eq!(ui_ps1.fade_on_stop, ui_ps2.fade_on_stop);
        assert_eq!(ui_ps1.fade_stop_ms, ui_ps2.fade_stop_ms);
        assert_eq!(ui_ps1.fade_radio_transitions, ui_ps2.fade_radio_transitions);
        assert_eq!(ui_ps1.fade_on_skip, ui_ps2.fade_on_skip);
        assert_eq!(ui_ps1.fade_skip_secs, ui_ps2.fade_skip_secs);

        // Content-aware overlap (M8)
        assert_eq!(ui_ps1.skip_silence, ui_ps2.skip_silence);
        assert_eq!(ui_ps1.crossfade_offset_secs, ui_ps2.crossfade_offset_secs);
        assert_eq!(ui_ps1.crossfade_bar_snap, ui_ps2.crossfade_bar_snap);
        assert!(ui_ps1.autoplay_enabled);
        assert_eq!(ui_ps1.autoplay_enabled, ui_ps2.autoplay_enabled);
        assert_eq!(ui_ps1.skip_low_rated, ui_ps2.skip_low_rated);

        // Streaming quality: the sentinel's values reach the live settings
        // and survive config.toml.
        assert_eq!(ui_ps1.stream_format, StreamFormat::Mp3);
        assert_eq!(ui_ps1.stream_max_bitrate, StreamMaxBitrate::Kbps320);
        assert_eq!(ui_ps1.stream_format, ui_ps2.stream_format);
        assert_eq!(ui_ps1.stream_max_bitrate, ui_ps2.stream_max_bitrate);

        // Rating reminder
        assert_eq!(
            ui_ps1.rating_reminder_enabled,
            ui_ps2.rating_reminder_enabled
        );
        assert_eq!(
            ui_ps1.rating_change_notification_enabled,
            ui_ps2.rating_change_notification_enabled
        );
        assert_eq!(
            ui_ps1.love_change_notification_enabled,
            ui_ps2.love_change_notification_enabled
        );
        assert_eq!(
            ui_ps1.song_change_notification,
            ui_ps2.song_change_notification
        );
        assert_eq!(
            ui_ps1.rating_reminder_trigger,
            ui_ps2.rating_reminder_trigger
        );
        assert_eq!(
            ui_ps1.rating_reminder_percent,
            ui_ps2.rating_reminder_percent
        );
        assert_eq!(ui_ps1.discord_presence, ui_ps2.discord_presence);
        assert_eq!(ui_ps1.discord_app_id, ui_ps2.discord_app_id);

        // Playlists
        assert_eq!(ui_ps1.quick_add_to_playlist, ui_ps2.quick_add_to_playlist);
        assert_eq!(
            ui_ps1.queue_show_default_playlist,
            ui_ps2.queue_show_default_playlist
        );
        assert_eq!(ui_ps1.horizontal_volume, ui_ps2.horizontal_volume);
        assert_eq!(ui_ps1.autohide_toolbar, ui_ps2.autohide_toolbar);
        assert_eq!(
            ui_ps1.autohide_toolbar_height,
            ui_ps2.autohide_toolbar_height
        );
        assert_eq!(ui_ps1.autohide_toolbar_grip, ui_ps2.autohide_toolbar_grip);
        assert_eq!(
            ui_ps1.autohide_collapsed_appearance,
            ui_ps2.autohide_collapsed_appearance
        );
        assert_eq!(ui_ps1.toolbar_style, ui_ps2.toolbar_style);
        assert_eq!(
            ui_ps1.mini_player_show_volume,
            ui_ps2.mini_player_show_volume
        );
        assert_eq!(ui_ps1.mini_player_show_modes, ui_ps2.mini_player_show_modes);
        assert_eq!(
            ui_ps1.mini_player_show_artwork,
            ui_ps2.mini_player_show_artwork
        );
        assert_eq!(ui_ps1.seekbar_style, ui_ps2.seekbar_style);
        assert_eq!(
            ui_ps1.mini_player_seekbar_style,
            ui_ps2.mini_player_seekbar_style
        );
        assert_eq!(
            ui_ps1.player_bar_over_cover_style,
            ui_ps2.player_bar_over_cover_style
        );
        assert_eq!(
            ui_ps1.player_bar_card_surface,
            ui_ps2.player_bar_card_surface
        );
        assert_eq!(
            ui_ps1.player_bar_card_corners,
            ui_ps2.player_bar_card_corners
        );
        assert_eq!(
            ui_ps1.player_bar_card_position,
            ui_ps2.player_bar_card_position
        );
        assert_eq!(ui_ps1.player_bar_card_rating, ui_ps2.player_bar_card_rating);
        assert_eq!(ui_ps1.player_bar_card_keys, ui_ps2.player_bar_card_keys);
        assert_eq!(
            ui_ps1.player_bar_over_cover_auto_hide,
            ui_ps2.player_bar_over_cover_auto_hide
        );
        assert_eq!(ui_ps1.font_family, ui_ps2.font_family);

        // Volume normalization
        assert_eq!(ui_ps1.volume_normalization, ui_ps2.volume_normalization);
        assert_eq!(ui_ps1.normalization_level, ui_ps2.normalization_level);
        assert!(
            (ui_ps1.replay_gain_preamp_db - ui_ps2.replay_gain_preamp_db).abs() < 1e-4,
            "replay_gain_preamp_db: {} vs {}",
            ui_ps1.replay_gain_preamp_db,
            ui_ps2.replay_gain_preamp_db
        );
        assert!(
            (ui_ps1.replay_gain_fallback_db - ui_ps2.replay_gain_fallback_db).abs() < 1e-4,
            "replay_gain_fallback_db: {} vs {}",
            ui_ps1.replay_gain_fallback_db,
            ui_ps2.replay_gain_fallback_db
        );
        assert_eq!(
            ui_ps1.replay_gain_fallback_to_agc,
            ui_ps2.replay_gain_fallback_to_agc
        );
        assert_eq!(
            ui_ps1.replay_gain_prevent_clipping,
            ui_ps2.replay_gain_prevent_clipping
        );

        // Metadata strip
        assert_eq!(ui_ps1.strip_show_title, ui_ps2.strip_show_title);
        assert_eq!(ui_ps1.strip_show_artist, ui_ps2.strip_show_artist);
        assert_eq!(ui_ps1.strip_show_album, ui_ps2.strip_show_album);
        assert_eq!(ui_ps1.strip_show_format_info, ui_ps2.strip_show_format_info);
        assert_eq!(ui_ps1.strip_merged_mode, ui_ps2.strip_merged_mode);
        assert_eq!(ui_ps1.strip_click_action, ui_ps2.strip_click_action);
        assert_eq!(ui_ps1.strip_show_labels, ui_ps2.strip_show_labels);
        assert_eq!(ui_ps1.strip_separator, ui_ps2.strip_separator);

        // EQ
        assert_eq!(ui_ps1.eq_enabled, ui_ps2.eq_enabled);
        for (i, (a, b)) in ui_ps1
            .eq_gains
            .iter()
            .zip(ui_ps2.eq_gains.iter())
            .enumerate()
        {
            assert!((a - b).abs() < 1e-4, "eq_gains[{i}]: {a} vs {b}");
        }
        assert_eq!(
            ui_ps1.custom_eq_presets.len(),
            ui_ps2.custom_eq_presets.len(),
            "custom_eq_presets length"
        );
        for (idx, (pa, pb)) in ui_ps1
            .custom_eq_presets
            .iter()
            .zip(ui_ps2.custom_eq_presets.iter())
            .enumerate()
        {
            assert_eq!(pa.name, pb.name, "custom_eq_presets[{idx}].name");
            for (band, (a, b)) in pa.gains.iter().zip(pb.gains.iter()).enumerate() {
                assert!(
                    (a - b).abs() < 1e-4,
                    "custom_eq_presets[{idx}].gains[{band}]: {a} vs {b}",
                );
            }
        }
        assert_eq!(ui_ps1.eq_mode, ui_ps2.eq_mode, "eq_mode");
        assert_eq!(ui_ps1.eq_bands, ui_ps2.eq_bands, "eq_bands");
        assert_eq!(ui_ps1.eq_profiles, ui_ps2.eq_profiles, "eq_profiles");

        // Library / verbose
        assert_eq!(ui_ps1.verbose_config, ui_ps2.verbose_config);
        assert_eq!(ui_ps1.library_page_size, ui_ps2.library_page_size);
        assert_eq!(ui_ps1.artwork_resolution, ui_ps2.artwork_resolution);
        assert_eq!(
            ui_ps1.show_album_artists_only,
            ui_ps2.show_album_artists_only
        );
        assert_eq!(
            ui_ps1.suppress_library_refresh_toasts,
            ui_ps2.suppress_library_refresh_toasts
        );

        // Queue columns
        assert_eq!(
            ui_ps1.view_columns.queue_show_stars,
            ui_ps2.view_columns.queue_show_stars
        );
        assert_eq!(
            ui_ps1.view_columns.queue_show_album,
            ui_ps2.view_columns.queue_show_album
        );
        assert_eq!(
            ui_ps1.view_columns.queue_show_duration,
            ui_ps2.view_columns.queue_show_duration
        );
        assert_eq!(
            ui_ps1.view_columns.queue_show_love,
            ui_ps2.view_columns.queue_show_love
        );
        assert_eq!(
            ui_ps1.view_columns.queue_show_plays,
            ui_ps2.view_columns.queue_show_plays
        );
        assert_eq!(
            ui_ps1.view_columns.queue_show_index,
            ui_ps2.view_columns.queue_show_index
        );
        assert_eq!(
            ui_ps1.view_columns.queue_show_thumbnail,
            ui_ps2.view_columns.queue_show_thumbnail
        );
        // queue_show_genre was silently dropped on apply prior to commit 5
        // (the field ships in TomlSettings with serde wiring but was missing
        // from both the hand-written apply body and every per-tab macro
        // entry). Commit 5's macro-helper collapse picks it up through the
        // queue-columns helpers, closing the silent-drop bug. This assertion
        // is the fold-in: it now requires a real round-trip rather than
        // pinning the buggy default-snap-back behavior.
        assert!(
            ui_ps1.view_columns.queue_show_genre,
            "sentinel sets queue_show_genre=true"
        );
        assert_eq!(
            ui_ps1.view_columns.queue_show_genre, ui_ps2.view_columns.queue_show_genre,
            "queue_show_genre must round-trip through TOML→internal apply",
        );
        assert_eq!(
            ui_ps1.view_columns.queue_show_select,
            ui_ps2.view_columns.queue_show_select
        );

        // Albums columns
        assert_eq!(
            ui_ps1.view_columns.albums_show_stars,
            ui_ps2.view_columns.albums_show_stars
        );
        assert_eq!(
            ui_ps1.view_columns.albums_show_songcount,
            ui_ps2.view_columns.albums_show_songcount
        );
        assert_eq!(
            ui_ps1.view_columns.albums_show_plays,
            ui_ps2.view_columns.albums_show_plays
        );
        assert_eq!(
            ui_ps1.view_columns.albums_show_love,
            ui_ps2.view_columns.albums_show_love
        );
        assert_eq!(
            ui_ps1.view_columns.albums_show_index,
            ui_ps2.view_columns.albums_show_index
        );
        assert_eq!(
            ui_ps1.view_columns.albums_show_thumbnail,
            ui_ps2.view_columns.albums_show_thumbnail
        );
        assert_eq!(
            ui_ps1.view_columns.albums_show_select,
            ui_ps2.view_columns.albums_show_select
        );

        // Songs columns
        assert_eq!(
            ui_ps1.view_columns.songs_show_stars,
            ui_ps2.view_columns.songs_show_stars
        );
        assert_eq!(
            ui_ps1.view_columns.songs_show_album,
            ui_ps2.view_columns.songs_show_album
        );
        assert_eq!(
            ui_ps1.view_columns.songs_show_duration,
            ui_ps2.view_columns.songs_show_duration
        );
        assert_eq!(
            ui_ps1.view_columns.songs_show_plays,
            ui_ps2.view_columns.songs_show_plays
        );
        assert_eq!(
            ui_ps1.view_columns.songs_show_love,
            ui_ps2.view_columns.songs_show_love
        );
        assert_eq!(
            ui_ps1.view_columns.songs_show_index,
            ui_ps2.view_columns.songs_show_index
        );
        assert_eq!(
            ui_ps1.view_columns.songs_show_thumbnail,
            ui_ps2.view_columns.songs_show_thumbnail
        );
        // songs_show_genre was silently dropped on apply prior to commit 5
        // (same shape as queue_show_genre — the field ships in TomlSettings
        // with serde wiring but was missing from both the hand-written apply
        // body and every per-tab macro entry). The macro-helper collapse
        // picks it up through the songs-columns helpers. Fold-in: real
        // round-trip assertion instead of the buggy-default pin.
        assert!(
            ui_ps1.view_columns.songs_show_genre,
            "sentinel sets songs_show_genre=true"
        );
        assert_eq!(
            ui_ps1.view_columns.songs_show_genre, ui_ps2.view_columns.songs_show_genre,
            "songs_show_genre must round-trip through TOML→internal apply",
        );
        assert_eq!(
            ui_ps1.view_columns.songs_show_select,
            ui_ps2.view_columns.songs_show_select
        );

        // Artists columns
        assert_eq!(
            ui_ps1.view_columns.artists_show_stars,
            ui_ps2.view_columns.artists_show_stars
        );
        assert_eq!(
            ui_ps1.view_columns.artists_show_albumcount,
            ui_ps2.view_columns.artists_show_albumcount
        );
        assert_eq!(
            ui_ps1.view_columns.artists_show_songcount,
            ui_ps2.view_columns.artists_show_songcount
        );
        assert_eq!(
            ui_ps1.view_columns.artists_show_plays,
            ui_ps2.view_columns.artists_show_plays
        );
        assert_eq!(
            ui_ps1.view_columns.artists_show_love,
            ui_ps2.view_columns.artists_show_love
        );
        assert_eq!(
            ui_ps1.view_columns.artists_show_index,
            ui_ps2.view_columns.artists_show_index
        );
        assert_eq!(
            ui_ps1.view_columns.artists_show_thumbnail,
            ui_ps2.view_columns.artists_show_thumbnail
        );
        assert_eq!(
            ui_ps1.view_columns.artists_show_select,
            ui_ps2.view_columns.artists_show_select
        );

        // Genres columns
        assert_eq!(
            ui_ps1.view_columns.genres_show_index,
            ui_ps2.view_columns.genres_show_index
        );
        assert_eq!(
            ui_ps1.view_columns.genres_show_thumbnail,
            ui_ps2.view_columns.genres_show_thumbnail
        );
        assert_eq!(
            ui_ps1.view_columns.genres_show_albumcount,
            ui_ps2.view_columns.genres_show_albumcount
        );
        assert_eq!(
            ui_ps1.view_columns.genres_show_songcount,
            ui_ps2.view_columns.genres_show_songcount
        );
        assert_eq!(
            ui_ps1.view_columns.genres_show_select,
            ui_ps2.view_columns.genres_show_select
        );

        // Playlists columns
        assert_eq!(
            ui_ps1.view_columns.playlists_show_index,
            ui_ps2.view_columns.playlists_show_index
        );
        assert_eq!(
            ui_ps1.view_columns.playlists_show_thumbnail,
            ui_ps2.view_columns.playlists_show_thumbnail
        );
        assert_eq!(
            ui_ps1.view_columns.playlists_show_songcount,
            ui_ps2.view_columns.playlists_show_songcount
        );
        assert_eq!(
            ui_ps1.view_columns.playlists_show_duration,
            ui_ps2.view_columns.playlists_show_duration
        );
        assert_eq!(
            ui_ps1.view_columns.playlists_show_updatedat,
            ui_ps2.view_columns.playlists_show_updatedat
        );
        assert_eq!(
            ui_ps1.view_columns.playlists_show_select,
            ui_ps2.view_columns.playlists_show_select
        );
        assert_eq!(
            ui_ps1.view_columns.playlists_show_stars,
            ui_ps2.view_columns.playlists_show_stars
        );
        assert_eq!(
            ui_ps1.view_columns.playlists_show_love,
            ui_ps2.view_columns.playlists_show_love
        );

        // Similar columns
        assert_eq!(
            ui_ps1.view_columns.similar_show_index,
            ui_ps2.view_columns.similar_show_index
        );
        assert_eq!(
            ui_ps1.view_columns.similar_show_thumbnail,
            ui_ps2.view_columns.similar_show_thumbnail
        );
        assert_eq!(
            ui_ps1.view_columns.similar_show_album,
            ui_ps2.view_columns.similar_show_album
        );
        assert_eq!(
            ui_ps1.view_columns.similar_show_duration,
            ui_ps2.view_columns.similar_show_duration
        );
        assert_eq!(
            ui_ps1.view_columns.similar_show_love,
            ui_ps2.view_columns.similar_show_love
        );
        assert_eq!(
            ui_ps1.view_columns.similar_show_select,
            ui_ps2.view_columns.similar_show_select
        );

        // Per-view artwork overlay
        assert_eq!(ui_ps1.albums_artwork_overlay, ui_ps2.albums_artwork_overlay);
        assert_eq!(
            ui_ps1.artists_artwork_overlay,
            ui_ps2.artists_artwork_overlay
        );
        assert_eq!(ui_ps1.songs_artwork_overlay, ui_ps2.songs_artwork_overlay);
        assert_eq!(
            ui_ps1.playlists_artwork_overlay,
            ui_ps2.playlists_artwork_overlay
        );

        // Artwork column layout
        assert_eq!(ui_ps1.artwork_column_mode, ui_ps2.artwork_column_mode);
        assert_eq!(
            ui_ps1.artwork_column_stretch_fit,
            ui_ps2.artwork_column_stretch_fit
        );
        assert!(
            (ui_ps1.artwork_column_width_pct - ui_ps2.artwork_column_width_pct).abs() < 1e-4,
            "artwork_column_width_pct"
        );
        assert!(
            (ui_ps1.artwork_auto_max_pct - ui_ps2.artwork_auto_max_pct).abs() < 1e-4,
            "artwork_auto_max_pct"
        );
        assert!(
            (ui_ps1.artwork_vertical_height_pct - ui_ps2.artwork_vertical_height_pct).abs() < 1e-4,
            "artwork_vertical_height_pct"
        );
        assert!((ui_ps1.ui_scale - ui_ps2.ui_scale).abs() < 1e-4, "ui_scale");

        // System tray
        assert_eq!(ui_ps1.show_tray_icon, ui_ps2.show_tray_icon);
        assert_eq!(ui_ps1.close_to_tray, ui_ps2.close_to_tray);
    }

    /// Current real-world `config.toml` shape (sanitized: paths/font/etc.
    /// redacted to neutral placeholders). The snapshot guards against
    /// field-rename / default-change regressions that would silently break
    /// existing users' config files.
    ///
    /// Two-stage assertion:
    /// 1. Parse → apply to fresh `PersistedPlayerSettings` → no panic.
    /// 2. Reserialize the parsed `TomlSettings` and re-parse — both rounds
    ///    must produce equal `TomlSettings` (modulo f32 quantization, which
    ///    is absorbed by going through one parse-reparse cycle then comparing).
    #[test]
    fn current_user_config_toml_snapshot_parses() {
        // Sanitized snapshot of the on-disk [settings] table at the time the
        // sentinel test was authored. Personal values redacted to neutral
        // placeholders (path → /tmp/test_library, font → "Default",
        // start_view → "Albums"). Test exists to catch field-name / serde-
        // attribute regressions, not to mirror the user's literal config.
        const SNAPSHOT_TOML: &str = r#"
albums_artwork_overlay = true
albums_show_index = true
albums_show_love = true
albums_show_plays = false
albums_show_select = false
albums_show_songcount = true
albums_show_stars = false
albums_show_thumbnail = true
artists_artwork_overlay = true
artists_show_albumcount = true
artists_show_index = false
artists_show_love = true
artists_show_plays = false
artists_show_select = false
artists_show_songcount = true
artists_show_stars = false
artists_show_thumbnail = true
artwork_auto_max_pct = 0.7
artwork_column_mode = "auto"
artwork_column_stretch_fit = "fill"
artwork_column_width_pct = 0.2345
artwork_resolution = "original"
artwork_vertical_height_pct = 0.4686
auto_follow_playing = true
close_to_tray = false
crossfade_duration_secs = 10
crossfade_enabled = true
enter_behavior = "play_all"
eq_enabled = true
eq_gains = [
    4.0,
    3.5,
    1.5,
    0.0,
    -1.5,
    -0.5,
    0.5,
    2.0,
    3.5,
    4.0,
]
font_family = "Default"
genres_show_albumcount = true
genres_show_index = false
genres_show_select = false
genres_show_songcount = true
genres_show_thumbnail = true
horizontal_volume = false
library_page_size = "massive"
light_mode = false
local_music_path = "/tmp/test_library"
mini_player_show_modes = true
mini_player_show_volume = true
nav_display_mode = "icons_only"
nav_layout = "none"
normalization_level = "normal"
opacity_gradient = false
playlists_artwork_overlay = true
playlists_show_duration = true
playlists_show_index = true
playlists_show_select = false
playlists_show_songcount = true
playlists_show_thumbnail = true
playlists_show_updatedat = true
queue_show_album = false
queue_show_default_playlist = false
queue_show_duration = true
queue_show_genre = false
queue_show_index = true
queue_show_love = true
queue_show_plays = false
queue_show_select = false
queue_show_stars = false
queue_show_thumbnail = true
quick_add_to_playlist = false
replay_gain_fallback_db = 0.0
replay_gain_fallback_to_agc = false
replay_gain_preamp_db = 0.0
replay_gain_prevent_clipping = true
rounded_mode = true
scrobble_threshold = 0.9
scrobbling_enabled = true
sfx_volume = 0.2253
show_album_artists_only = true
show_tray_icon = true
similar_show_album = true
similar_show_duration = true
similar_show_index = true
similar_show_love = true
similar_show_select = false
similar_show_thumbnail = true
slot_row_height = "compact"
slot_text_links = true
songs_artwork_overlay = true
songs_show_album = false
songs_show_duration = true
songs_show_genre = false
songs_show_index = true
songs_show_love = true
songs_show_plays = false
songs_show_select = false
songs_show_stars = true
songs_show_thumbnail = true
sound_effects_enabled = true
stable_viewport = true
start_view = "Albums"
strip_click_action = "go_to_queue"
strip_merged_mode = true
strip_separator = "slash"
strip_show_album = true
strip_show_artist = true
strip_show_format_info = true
strip_show_labels = true
strip_show_title = true
suppress_library_refresh_toasts = true
track_info_display = "top_bar"
verbose_config = true
visualization_mode = "lines"
volume_normalization_mode = "agc"

[[custom_eq_presets]]
gains = [
    0.0,
    -3.113941192626953,
    8.52574348449707,
    -8.307605743408203,
    5.890437126159668,
    0.0,
    1.5,
    3.0,
    4.0,
    5.0,
]
name = "sentinel preset"
"#;

        // 1. Parse must succeed.
        let ts1: TomlSettings =
            toml::from_str(SNAPSHOT_TOML).expect("parse sanitized config.toml [settings] snapshot");

        // 2. Apply must succeed (no field type mismatches).
        let mut internal = PersistedPlayerSettings::default();
        apply_toml_settings_to_internal(&ts1, &mut internal);

        // 3. Reserialize and re-parse — produces a stable `TomlSettings`.
        //    The first round absorbs any f32 → 4-decimal quantization; the
        //    second round must be byte-identical to the first round's value.
        let serialized1 = toml::to_string(&ts1).expect("first serialize");
        let ts2: TomlSettings = toml::from_str(&serialized1).expect("reparse first serialize");
        let serialized2 = toml::to_string(&ts2).expect("second serialize");
        assert_eq!(
            serialized1, serialized2,
            "TomlSettings must reach a stable serialized form after one reparse"
        );

        // Spot-check that key sanitized values landed where expected.
        assert_eq!(ts1.start_view, "Albums");
        assert_eq!(ts1.local_music_path, "/tmp/test_library");
        assert_eq!(ts1.font_family, "Default");
        assert_eq!(ts1.library_page_size, LibraryPageSize::Massive);
        assert_eq!(ts1.volume_normalization, VolumeNormalizationMode::Agc);
        assert_eq!(ts1.visualization_mode, VisualizationMode::Lines);
        assert_eq!(ts1.nav_layout, NavLayout::None);
        assert_eq!(ts1.strip_separator, StripSeparator::Slash);
        assert_eq!(ts1.custom_eq_presets.len(), 1);
        assert_eq!(ts1.custom_eq_presets[0].name, "sentinel preset");
    }

    /// The UI-facing `LivePlayerSettings` carries no `light_mode` field (it
    /// lives on a theme atomic + `config.toml`, not on `LivePlayerSettings`),
    /// so an internal redb-backed `light_mode = true` must NOT leak through
    /// the `LivePlayerSettings -> TomlSettings` conversion.
    ///
    /// We assert that through `from_player_settings_with_existing(.., None)`:
    /// with no on-disk override, `light_mode` stays at its
    /// `TomlSettings::default()` value (`false`) even though the source redb
    /// value was `true`. The `_with_existing` variant is used DELIBERATELY —
    /// the no-arg `from_player_settings` reads `[settings].light_mode` off the
    /// real `config.toml` (`read_toml_settings`) to preserve it across
    /// whole-section writes, so calling it from a test makes the assertion
    /// depend on the shared on-disk config and flake under parallel
    /// `cargo test` (it reads whatever a sibling test last wrote there). The
    /// on-disk truth is owned by the `SetLightModeAtomic` side-effect handler
    /// in the UI crate (a targeted `update_config_value` write).
    #[test]
    fn from_player_settings_writes_light_mode_false_regardless_of_internal_value() {
        let mut internal = PersistedPlayerSettings::default();
        internal.light_mode = true;

        let (sm, _tmp) = make_test_manager_with_player(internal);
        let ui_ps = sm.get_player_settings();
        let ts = TomlSettings::from_player_settings_with_existing(&ui_ps, None);
        assert!(
            !ts.light_mode,
            "internal redb light_mode=true must not leak through UI-PS (no on-disk override)"
        );
    }

    /// Pin the persistence invariant for `PersistedPlayerSettings`: the
    /// rename in Group 3.5 Lane 1 is byte-stable because `state_storage::
    /// StateStorage::save` writes `serde_json::to_vec(&UserSettings)` and
    /// serde_json keys by field name, never by struct name. This test
    /// exercises the production save → reopen → load path with a
    /// non-default sentinel and asserts every persisted field survives.
    ///
    /// If a future change reroutes `UserSettings` persistence through
    /// `save_binary` (bincode-next) instead of `save` (serde_json), bincode
    /// IS sensitive to struct names — this test will then need to be paired
    /// with a migration. Today the path is JSON, so the rename is safe.
    /// A settings blob as a newer nokkvi would leave it: `edit` changes the
    /// JSON of settings whose volume and default playlist are the user's.
    fn saved_settings_with(
        edit: impl FnOnce(&mut serde_json::Value),
    ) -> (StateStorage, Vec<u8>, tempfile::TempDir) {
        let temp = tempfile::tempdir().expect("tempdir");
        let storage = StateStorage::new(temp.path().join("settings.redb")).expect("redb");
        let mut user = UserSettings::default();
        user.player.volume = 0.31;
        user.player.default_playlist_id = Some("pl-1".to_owned());
        user.player.default_playlist_name = "Evening".to_owned();
        user.views.albums = SortPreferences::new(SortMode::Name, true);
        user.hotkeys.set_binding(
            HotkeyAction::ToggleRandom,
            KeyCombo::key(crate::types::hotkey_config::KeyCode::Char('q')),
        );
        let mut json = serde_json::to_value(&user).expect("to json");
        edit(&mut json);
        storage
            .save(crate::services::storage_keys::USER_SETTINGS, &json)
            .expect("save");
        let raw = storage
            .load_raw(crate::services::storage_keys::USER_SETTINGS)
            .expect("read")
            .expect("blob");
        (storage, raw, temp)
    }

    fn kept_settings(storage: &StateStorage) -> Option<Vec<u8>> {
        storage
            .load_raw(crate::services::storage_keys::USER_SETTINGS_UNREADABLE)
            .expect("read")
    }

    /// The bug: one value this build doesn't know (a visualizer mode, a sort
    /// or a hotkey added by a newer nokkvi) reset every saved setting, and
    /// the volume and the default playlist are saved nowhere else.
    #[test]
    fn a_saved_value_that_cant_be_read_costs_that_value_only() {
        let (storage, raw, _temp) = saved_settings_with(|json| {
            json["player"]["visualization_mode"] = "hologram".into();
            json["views"]["songs"]["sort_mode"] = "by_smell".into();
            json["hotkeys"]["bindings"]["BrewCoffee"] =
                json["hotkeys"]["bindings"]["ToggleRandom"].clone();
        });

        let loaded = SettingsManager::load_saved(&storage).expect("saved settings");

        let defaults = UserSettings::default();
        assert_eq!(loaded.player.volume, 0.31);
        assert_eq!(loaded.player.default_playlist_id.as_deref(), Some("pl-1"));
        assert_eq!(loaded.player.default_playlist_name, "Evening");
        assert_eq!(
            loaded.player.visualization_mode,
            defaults.player.visualization_mode
        );
        assert_eq!(loaded.views.albums.sort_mode, SortMode::Name);
        assert_eq!(loaded.views.songs.sort_mode, defaults.views.songs.sort_mode);
        assert_eq!(
            loaded.hotkeys.get_binding(&HotkeyAction::ToggleRandom),
            KeyCombo::key(crate::types::hotkey_config::KeyCode::Char('q'))
        );
        assert_eq!(kept_settings(&storage), Some(raw), "the original is kept");
        assert!(
            crate::services::unreadable::take_notices(&storage).is_empty(),
            "nothing the user would miss"
        );
        let saved: UserSettings = storage
            .load(crate::services::storage_keys::USER_SETTINGS)
            .expect("reads whole from now on")
            .expect("saved");
        assert_eq!(saved.player.volume, 0.31);
    }

    #[test]
    fn a_settings_blob_that_is_no_settings_is_kept_and_the_user_is_told() {
        let (storage, raw, _temp) = saved_settings_with(|json| *json = "gibberish".into());

        let loaded = SettingsManager::load_saved(&storage).expect("saved settings");

        assert_eq!(loaded.player.volume, UserSettings::default().player.volume);
        assert_eq!(kept_settings(&storage), Some(raw));
        let notices = crate::services::unreadable::take_notices(&storage);
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert!(notices[0].contains("volume"), "{notices:?}");
    }

    #[test]
    fn unreadable_settings_that_could_not_be_copied_are_left_alone() {
        let (storage, raw, _temp) = saved_settings_with(|json| *json = "gibberish".into());
        let save = storage.session_view();
        save.retire();

        // A retired view reads and refuses to write, like a full disk.
        let _ = SettingsManager::load_saved(&save).expect("saved settings");

        assert_eq!(
            storage
                .load_raw(crate::services::storage_keys::USER_SETTINGS)
                .expect("read"),
            Some(raw)
        );
    }

    #[test]
    fn readable_settings_are_not_copied() {
        let (storage, _raw, _temp) = saved_settings_with(|_| {});

        assert_eq!(
            SettingsManager::load_saved(&storage)
                .expect("saved settings")
                .player
                .volume,
            0.31
        );

        assert_eq!(kept_settings(&storage), None);
    }

    #[test]
    fn persisted_player_settings_redb_roundtrip() {
        use crate::types::settings::UserSettings;

        let sentinel = build_exhaustive_persisted_player_settings();
        let user = UserSettings {
            player: sentinel,
            ..UserSettings::default()
        };

        // Save through a real StateStorage, reopen, load. Mirrors the
        // production startup path in SettingsManager::new() at line 81.
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("persisted_roundtrip.redb");
        {
            let storage = StateStorage::new(path.clone()).expect("create redb");
            storage
                .save(crate::services::storage_keys::USER_SETTINGS, &user)
                .expect("save UserSettings");
        }
        let storage = StateStorage::new(path).expect("reopen redb");
        let loaded: UserSettings = storage
            .load(crate::services::storage_keys::USER_SETTINGS)
            .expect("load result")
            .expect("UserSettings present after save");

        let lhs = &user.player;
        let rhs = &loaded.player;

        // Spot-check fields drawn from every "section" of the exhaustive
        // sentinel — covers bools, strings, enums, f32/f64, Option, Vec,
        // and the array-of-f32 (eq_gains). A full field-by-field walk
        // already exists in player_settings_toml_roundtrip_full_field_coverage;
        // here we just need to prove the redb wire format survives the
        // struct rename.
        assert_eq!(lhs.volume, rhs.volume, "volume (f64)");
        assert_eq!(lhs.sfx_volume, rhs.sfx_volume, "sfx_volume");
        assert_eq!(lhs.scrobbling_enabled, rhs.scrobbling_enabled);
        assert_eq!(lhs.scrobble_threshold, rhs.scrobble_threshold);
        assert_eq!(lhs.start_view, rhs.start_view);
        assert_eq!(lhs.stable_viewport, rhs.stable_viewport);
        assert_eq!(lhs.light_mode, rhs.light_mode);
        assert_eq!(lhs.enter_behavior, rhs.enter_behavior);
        assert_eq!(lhs.nav_layout, rhs.nav_layout);
        assert_eq!(lhs.volume_normalization, rhs.volume_normalization);
        assert_eq!(lhs.default_playlist_id, rhs.default_playlist_id);
        assert_eq!(lhs.local_music_path, rhs.local_music_path);
        assert_eq!(lhs.font_family, rhs.font_family);
        assert_eq!(lhs.eq_gains, rhs.eq_gains, "eq_gains [f32; 10]");
        assert_eq!(
            lhs.custom_eq_presets.len(),
            rhs.custom_eq_presets.len(),
            "custom_eq_presets Vec<>"
        );
        assert_eq!(
            lhs.custom_eq_presets[0].name, rhs.custom_eq_presets[0].name,
            "custom_eq_presets[0].name"
        );
        assert_eq!(lhs.eq_mode, rhs.eq_mode, "eq_mode");
        assert_eq!(lhs.eq_bands, rhs.eq_bands, "eq_bands Vec<EqBand>");
        assert_eq!(
            lhs.eq_profiles, rhs.eq_profiles,
            "eq_profiles Vec<EqProfile>"
        );
        assert_eq!(
            lhs.view_columns.queue_show_genre, rhs.view_columns.queue_show_genre,
            "queue_show_genre (the silent-drop sentinel)"
        );
        assert_eq!(lhs.artwork_column_mode, rhs.artwork_column_mode);
        assert_eq!(lhs.show_tray_icon, rhs.show_tray_icon);
        assert_eq!(lhs.song_change_notification, rhs.song_change_notification);
        assert_eq!(lhs.rating_reminder_trigger, rhs.rating_reminder_trigger);
        assert_eq!(lhs.rating_reminder_percent, rhs.rating_reminder_percent);
        assert_eq!(lhs.discord_presence, rhs.discord_presence);
        assert_eq!(lhs.discord_app_id, rhs.discord_app_id);
    }

    /// M3-S3: `get_player_settings` mirrors the manager's in-memory
    /// `visualizer` field (config.toml-sourced) onto
    /// `LivePlayerSettings.visualizer` wholesale.
    #[test]
    fn visualizer_mirrors_to_live_player_settings() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("test_settings.redb");
        let storage = StateStorage::new(path).expect("StateStorage::new");
        let mut sm = SettingsManager::for_test(storage);

        sm.visualizer.noise_reduction = 0.42;
        sm.visualizer.waves = true;
        sm.visualizer.bars.led_bars = true;
        sm.visualizer.scope.point_count = 128;

        let live = sm.get_player_settings();
        assert_eq!(live.visualizer.noise_reduction, 0.42);
        assert!(live.visualizer.waves);
        assert!(live.visualizer.bars.led_bars);
        assert_eq!(live.visualizer.scope.point_count, 128);
    }

    /// M3-S3: visualizer config NEVER lands in redb — the serialized
    /// `PersistedPlayerSettings` JSON has no `visualizer` key (and no
    /// `visualizer.`-prefixed key). `visualization_mode` (the audio-visualizer
    /// on/off selector) is a different, legitimate key.
    #[test]
    fn persisted_player_settings_json_has_no_visualizer_key() {
        let sentinel = build_exhaustive_persisted_player_settings();
        let json = serde_json::to_value(&sentinel).expect("serialize to JSON");
        let obj = json.as_object().expect("JSON object");
        assert!(
            obj.get("visualizer").is_none(),
            "PersistedPlayerSettings must NOT gain a visualizer key (config.toml is the sole store)"
        );
        for key in obj.keys() {
            assert!(
                !key.starts_with("visualizer."),
                "unexpected visualizer sub-key {key} in PersistedPlayerSettings JSON"
            );
        }
    }

    /// M3-S8g per-mode round-trip helper: parse a `[visualizer]` TOML
    /// document, seed a test manager's in-memory config with it, and return
    /// the LivePlayerSettings projection (the full config.toml → in-memory →
    /// Live chain; redb is deliberately not involved — visualizer config
    /// never lands there).
    fn visualizer_toml_to_live(
        toml_doc: &str,
    ) -> crate::types::player_settings::LivePlayerSettings {
        let cf: crate::types::visualizer_config::ConfigFile =
            toml::from_str(toml_doc).expect("parse [visualizer] document");
        let mut parsed = cf.visualizer;
        parsed.validate();

        let tmp = tempfile::tempdir().expect("tempdir");
        let storage =
            StateStorage::new(tmp.path().join("test_settings.redb")).expect("StateStorage::new");
        let mut sm = SettingsManager::for_test(storage);
        sm.visualizer = parsed;
        sm.get_player_settings()
    }

    /// M3-S8g: a non-default Bars config survives config.toml → in-memory →
    /// LivePlayerSettings.
    #[test]
    fn bars_mode_config_toml_live_roundtrip() {
        let live = visualizer_toml_to_live(
            "[visualizer.bars]\nmax_bars = 128\nled_bars = true\ngradient_mode = \"static\"\npeak_mode = \"fade\"\nbar_width_min = 4\ntrails = 0.5\nplacement = \"bottom_band\"\n",
        );
        let bars = &live.visualizer.bars;
        assert_eq!(bars.max_bars, 128);
        assert!(bars.led_bars);
        assert_eq!(
            bars.gradient_mode,
            crate::types::visualizer_config::BarsGradientMode::Static
        );
        assert_eq!(
            bars.peak_mode,
            crate::types::visualizer_config::BarsPeakMode::Fade
        );
        assert_eq!(bars.bar_width_min, 4.0);
        assert_eq!(bars.trails, 0.5);
        assert_eq!(
            bars.placement,
            crate::types::visualizer_config::VisualizerPlacement::BottomBand
        );
    }

    /// M3-S8g: a non-default Lines config survives config.toml → in-memory →
    /// LivePlayerSettings.
    #[test]
    fn lines_mode_config_toml_live_roundtrip() {
        let live = visualizer_toml_to_live(
            "[visualizer.lines]\npoint_count = 256\nstyle = \"angular\"\ngradient_mode = \"position\"\nmirror = true\nboat = false\nfill_opacity = 0.25\n",
        );
        let lines = &live.visualizer.lines;
        assert_eq!(lines.point_count, 256);
        assert_eq!(
            lines.style,
            crate::types::visualizer_config::LinesStyle::Angular
        );
        assert_eq!(
            lines.gradient_mode,
            crate::types::visualizer_config::LinesGradientMode::Position
        );
        assert!(lines.mirror);
        assert!(!lines.boat);
        assert_eq!(lines.fill_opacity, 0.25);
    }

    /// M3-S8g: a non-default Scope config survives config.toml → in-memory →
    /// LivePlayerSettings (validate() clamps ride along: 9000 points → 512).
    #[test]
    fn scope_mode_config_toml_live_roundtrip() {
        let live = visualizer_toml_to_live(
            "[visualizer.scope]\npoint_count = 9000\nradius = 0.5\nsensitivity = 2.5\nbeam = false\nparticle_count = 1024\necho = 0.25\ngradient_mode = \"breathing\"\n",
        );
        let scope = &live.visualizer.scope;
        assert_eq!(scope.point_count, 512, "validate() must clamp on read");
        assert_eq!(scope.radius, 0.5);
        assert_eq!(scope.sensitivity, 2.5);
        assert!(!scope.beam);
        assert_eq!(scope.particle_count, 1024);
        assert_eq!(scope.echo, 0.25);
        assert_eq!(
            scope.gradient_mode,
            crate::types::visualizer_config::LinesGradientMode::Breathing
        );
    }

    /// A non-default MilkDrop config survives config.toml → in-memory →
    /// LivePlayerSettings; validate() clamps the interval and a typo in an
    /// enum falls back to its default instead of dropping the section.
    #[test]
    fn milkdrop_mode_config_toml_live_roundtrip() {
        use crate::types::visualizer_config::{MilkdropPresetSource, MilkdropRenderQuality};
        let live = visualizer_toml_to_live(
            "[visualizer.milkdrop]\npreset_interval_secs = 9000\nswitch_on_track_change = false\npreset_source = \"favorites_only\"\nrender_quality = \"native\"\nshow_preset_names = false\n",
        );
        let md = &live.visualizer.milkdrop;
        assert_eq!(
            md.preset_interval_secs, 600,
            "validate() must clamp on read"
        );
        assert!(!md.switch_on_track_change);
        assert_eq!(md.preset_source, MilkdropPresetSource::FavoritesOnly);
        assert_eq!(md.render_quality, MilkdropRenderQuality::Native);
        assert!(!md.show_preset_names);

        let live = visualizer_toml_to_live(
            "[visualizer.milkdrop]\nrender_quality = \"ultra\"\npreset_interval_secs = 45\n",
        );
        assert_eq!(
            live.visualizer.milkdrop.render_quality,
            MilkdropRenderQuality::Medium,
            "a typo falls back to the default"
        );
        assert_eq!(live.visualizer.milkdrop.preset_interval_secs, 45);
        assert_eq!(
            live.visualizer.milkdrop.preset_crossfade_secs, 2.0,
            "an absent crossfade keeps its default"
        );

        for (raw, want) in [("99.0", 10.0), ("-3.0", 0.0), ("nan", 0.0), ("4.5", 4.5)] {
            let live = visualizer_toml_to_live(&format!(
                "[visualizer.milkdrop]\npreset_crossfade_secs = {raw}\n"
            ));
            assert_eq!(
                live.visualizer.milkdrop.preset_crossfade_secs, want,
                "preset_crossfade_secs = {raw}"
            );
        }
    }

    // ── M4 golden-bytes harness ─────────────────────────────────────────
    //
    // These four tests pin the EXACT serde_json bytes PersistedPlayerSettings
    // writes to redb, captured on the post-M3 tree. NOTE: they make struct
    // FIELD DECLARATION ORDER load-bearing (serde_json emits in declaration
    // order; the #[serde(flatten)] view_columns routes through serde's
    // Content buffer). An order-only golden diff is a CONSERVATIVE tripwire,
    // NOT a real redb-read compat break (serde_json reads are name-keyed).
    // How to tell: a diff that is purely a reordering of identical
    // "name": value pairs is order-only and safe (fix the declaration order,
    // do NOT regenerate the golden to mask it); a changed key name, changed
    // default value, or dropped/added key is a REAL break.

    const SENTINEL_GOLDEN: &str = include_str!("testdata/persisted_sentinel.golden.json");
    const DEFAULT_GOLDEN: &str = include_str!("testdata/persisted_default.golden.json");

    /// The exhaustive sentinel serializes to the exact golden bytes — every
    /// field name, serde attr, and declaration position pinned.
    #[test]
    fn persisted_sentinel_serializes_to_golden_json() {
        let sentinel = build_exhaustive_persisted_player_settings();
        assert_eq!(
            serde_json::to_string_pretty(&sentinel).expect("serialize sentinel"),
            SENTINEL_GOLDEN,
            "PersistedPlayerSettings sentinel bytes drifted from the golden (see harness note)"
        );
    }

    /// The golden bytes parse back and re-serialize byte-identically — a
    /// rename/attr change that survives serialization is caught on the read
    /// side too.
    #[test]
    fn golden_json_reserializes_byte_identical() {
        let parsed: PersistedPlayerSettings =
            serde_json::from_str(SENTINEL_GOLDEN).expect("golden must deserialize");
        assert_eq!(
            serde_json::to_string_pretty(&parsed).expect("re-serialize"),
            SENTINEL_GOLDEN,
            "golden re-serialization drifted (rename or attr change)"
        );
    }

    /// `PersistedPlayerSettings::default()` serializes to the default golden —
    /// pins every default VALUE (the compat surface for old configs missing
    /// keys).
    #[test]
    fn persisted_default_serializes_to_default_golden_json() {
        assert_eq!(
            serde_json::to_string_pretty(&PersistedPlayerSettings::default())
                .expect("serialize default"),
            DEFAULT_GOLDEN,
            "a default VALUE changed (compat surface for old stores)"
        );
    }

    /// A legacy partial redb JSON (old app version: few keys, legacy bool
    /// forms for the three shimmed enums and the Lyrics mode) fills every
    /// missing field from Default and maps the legacy bools to their modes.
    #[test]
    fn legacy_partial_redb_json_fills_defaults() {
        let legacy = r#"{
            "volume": 0.5,
            "start_view": "Artists",
            "rounded_mode": true,
            "bit_perfect": true,
            "verbose_config": true,
            "lyrics_enabled": true,
            "queue_show_genre": true
        }"#;
        let parsed: PersistedPlayerSettings =
            serde_json::from_str(legacy).expect("legacy partial JSON must parse");
        assert_eq!(parsed.volume, 0.5);
        assert_eq!(parsed.start_view, "Artists");
        // Legacy bools map through the compat shims.
        assert_eq!(parsed.rounded_mode, RoundedMode::On);
        assert_eq!(
            parsed.bit_perfect,
            crate::types::player_settings::BitPerfectMode::Strict
        );
        assert_eq!(
            parsed.verbose_config,
            crate::types::player_settings::VerboseConfig::On
        );
        // The Lyrics bool reads as the mode it meant.
        assert_eq!(parsed.lyrics_mode, LyricsMode::On);
        // Flattened view-column key lands on the flattened struct.
        assert!(parsed.view_columns.queue_show_genre);
        // Missing fields fill from Default.
        let d = PersistedPlayerSettings::default();
        assert_eq!(parsed.scrobble_threshold, d.scrobble_threshold);
        assert_eq!(parsed.font_family, d.font_family);
        assert_eq!(parsed.eq_gains, d.eq_gains);
        assert!(!parsed.light_mode);
        // A store from before the Parametric layout plays the sliders.
        assert_eq!(parsed.eq_mode, EqMode::Graphic);
        assert!(parsed.eq_bands.is_empty());
    }

    /// A `[settings]` table written before the Parametric layout (only the
    /// graphic EQ keys) loads as the Graphic layout with no bands, its sliders
    /// and presets intact.
    #[test]
    fn a_settings_table_with_only_the_old_eq_keys_loads_the_graphic_layout() {
        let ts: TomlSettings = toml::from_str(
            r#"
eq_enabled = true
eq_gains = [4.0, 3.5, 1.5, 0.0, -1.5, -0.5, 0.5, 2.0, 3.5, 4.0]

[[custom_eq_presets]]
name = "Mine"
gains = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0]
"#,
        )
        .expect("an old [settings] table parses");
        let mut internal = PersistedPlayerSettings::default();
        apply_toml_settings_to_internal(&ts, &mut internal);
        assert_eq!(internal.eq_mode, EqMode::Graphic);
        assert!(internal.eq_bands.is_empty());
        assert!(internal.eq_profiles.is_empty(), "no saved profiles");
        assert!(internal.eq_enabled);
        assert_eq!(
            internal.eq_gains,
            [4.0, 3.5, 1.5, 0.0, -1.5, -0.5, 0.5, 2.0, 3.5, 4.0]
        );
        assert_eq!(internal.custom_eq_presets.len(), 1);
    }

    /// The graphic EQ keys keep their names and shapes and are still written
    /// next to the Parametric ones, so a released nokkvi (which knows only
    /// those three) reads a `[settings]` this build wrote.
    #[test]
    fn the_graphic_eq_keys_are_still_written_beside_the_parametric_ones() {
        let (sm, _tmp) =
            make_test_manager_with_player(build_exhaustive_persisted_player_settings());
        let ts = TomlSettings::from_player_settings_with_existing(&sm.get_player_settings(), None);
        let table = toml::Value::try_from(&ts).expect("serialize [settings]");
        let table = table.as_table().expect("table");
        assert!(table.get("eq_enabled").is_some_and(toml::Value::is_bool));
        assert_eq!(
            table
                .get("eq_gains")
                .and_then(toml::Value::as_array)
                .map(Vec::len),
            Some(crate::audio::eq::EQ_BAND_COUNT)
        );
        assert!(
            table
                .get("custom_eq_presets")
                .is_some_and(toml::Value::is_array)
        );
        assert_eq!(
            table.get("eq_mode").and_then(toml::Value::as_str),
            Some("parametric")
        );
        assert!(table.get("eq_bands").is_some_and(toml::Value::is_array));
        // The profiles ride on a key of their own: every preset entry keeps
        // the `gains` a released nokkvi requires of it.
        assert!(table.get("eq_profiles").is_some_and(toml::Value::is_array));
        let presets = table
            .get("custom_eq_presets")
            .and_then(toml::Value::as_array)
            .expect("presets");
        assert!(
            presets
                .iter()
                .all(|preset| preset.get("gains").is_some() && preset.get("bands").is_none())
        );
    }

    /// A `[settings]` table from the Parametric layout's first release (a
    /// band list, no saved profiles) loads with no profiles.
    #[test]
    fn a_settings_table_without_eq_profiles_loads_none() {
        let ts: TomlSettings = toml::from_str(
            r#"
eq_mode = "parametric"

[[eq_bands]]
kind = "peak"
freq = 1000
gain = -3
q = 2
"#,
        )
        .expect("a [settings] table without eq_profiles parses");
        let mut internal = build_exhaustive_persisted_player_settings();
        apply_toml_settings_to_internal(&ts, &mut internal);
        assert!(internal.eq_profiles.is_empty());
        assert_eq!(internal.eq_bands.len(), 1);
    }

    /// A config.toml written while Lyrics was a bool loads as the mode it
    /// meant, and this version writes Off and On back as that same bool, so
    /// the file reads the same in an older nokkvi.
    #[test]
    fn config_toml_lyrics_bool_loads_and_writes_as_before() {
        for (line, mode) in [
            ("lyrics_enabled = true", LyricsMode::On),
            ("lyrics_enabled = false", LyricsMode::Off),
        ] {
            let ts: TomlSettings = toml::from_str(line).expect("parse [settings]");
            assert_eq!(ts.lyrics_mode, mode, "{line}");
            let mut internal = PersistedPlayerSettings::default();
            apply_toml_settings_to_internal(&ts, &mut internal);
            assert_eq!(internal.lyrics_mode, mode, "{line} applied");

            let written = toml::to_string(&ts).expect("serialize [settings]");
            assert!(
                written.lines().any(|l| l == line),
                "{mode:?} writes `{line}`"
            );
        }
    }

    /// M4: both twins emit from the ONE `player_settings_schema!` table with
    /// the declared divergences — a `same` field exists on both, each split
    /// field carries f64 on Persisted / f32 on Live, `light_mode` exists on
    /// Persisted only and `visualizer` on Live only (reading them here is the
    /// compile-time proof; the golden + overlap tests pin the rest).
    #[test]
    fn twin_schema_field_parity_compiles() {
        let p = PersistedPlayerSettings::default();
        let l = crate::types::player_settings::LivePlayerSettings::default();

        // same field on both.
        assert_eq!(p.start_view, "Harbour");
        assert_eq!(l.start_view, "");

        // splits: f64 on Persisted, f32 on Live.
        let _pv: f64 = p.volume;
        let _lv: f32 = l.volume;
        let _ps: f64 = p.sfx_volume;
        let _ls: f32 = l.sfx_volume;
        let _pt: f64 = p.scrobble_threshold;
        let _lt: f32 = l.scrobble_threshold;

        // divergences: persist_only / live_only.
        let _light: bool = p.light_mode;
        let _viz: crate::types::visualizer_config::VisualizerConfig = l.visualizer;
    }

    /// M2 structural sentinel (Part A): every residual key is published in
    /// its tab's copy-only registry, is NOT a dispatchable settings-table
    /// entry, and is invisible to the containment helpers — proving the
    /// residuals are macro-owned without phantom dispatch arms or UI rows.
    #[test]
    fn residual_fields_are_macro_owned() {
        use crate::services::settings_tables::{
            general::tab_general_contains,
            interface::{TAB_INTERFACE_COPY_ONLY_KEYS, tab_interface_contains},
            playback::{TAB_PLAYBACK_COPY_ONLY_KEYS, tab_playback_contains},
        };

        const RESIDUAL_KEYS: &[&str] = &[
            "interface.font_family",
            "interface.artwork_column_width_pct",
            "interface.nav_tab_order",
            "interface.nav_hidden_items",
            "interface.library_lists",
            "interface.queue_list_columns",
            "interface.songs_list_columns",
            "interface.albums_list_columns",
            "interface.artists_list_columns",
            "interface.genres_list_columns",
            "interface.playlists_list_columns",
            "interface.similar_list_columns",
            "interface.player_bar_menu_modes",
            "interface.player_bar_card",
            "interface.pane_layout",
            "interface.saved_layouts",
            "interface.layout_rules",
            "playback.visualization_mode",
            "playback.sound_effects_enabled",
            "playback.eq_enabled",
            "playback.eq_gains",
            "playback.custom_eq_presets",
            "playback.eq_mode",
            "playback.eq_bands",
            "playback.eq_profiles",
        ];

        let registry: Vec<&str> = TAB_INTERFACE_COPY_ONLY_KEYS
            .iter()
            .chain(TAB_PLAYBACK_COPY_ONLY_KEYS.iter())
            .copied()
            .collect();
        for key in RESIDUAL_KEYS {
            assert!(
                registry.contains(key),
                "{key} must be published in a TAB_*_COPY_ONLY_KEYS registry"
            );
            let in_settings_table = crate::services::settings_tables::TAB_GENERAL_SETTINGS
                .iter()
                .chain(crate::services::settings_tables::TAB_INTERFACE_SETTINGS.iter())
                .chain(crate::services::settings_tables::TAB_PLAYBACK_SETTINGS.iter())
                .any(|d| d.key == *key);
            assert!(
                !in_settings_table,
                "{key} must NOT appear in any TAB_*_SETTINGS table (phantom dispatch/UI row)"
            );
            assert!(
                !tab_general_contains(key)
                    && !tab_interface_contains(key)
                    && !tab_playback_contains(key),
                "{key} must be invisible to every tab containment helper"
            );
        }
        assert_eq!(
            registry.len(),
            RESIDUAL_KEYS.len(),
            "copy-only registries must contain exactly the residual keys listed here"
        );
    }

    /// M2 behavioral sentinel (Part B): the residual fields survive the
    /// FULL orchestrator round-trip, asserted against the SOURCE sentinel
    /// values — NOT pipeline-vs-pipeline (a copy-step deleted from both dump
    /// passes would make ui_ps1 == ui_ps2 vacuously equal; anchoring on the
    /// exhaustive builder's values catches exactly that). 1e-4 tolerance for
    /// the `round_f32`-quantized `sfx_volume` / `eq_gains`.
    #[test]
    fn residual_fields_round_trip() {
        let src = build_exhaustive_persisted_player_settings();

        let (sm, _tmp) = make_test_manager_with_player(src.clone());
        let live = sm.get_player_settings();
        let ts = TomlSettings::from_player_settings_with_existing(&live, None);
        let serialized = toml::to_string(&ts).expect("serialize TomlSettings");
        let parsed: TomlSettings = toml::from_str(&serialized).expect("parse TomlSettings");
        let mut dst = PersistedPlayerSettings::default();
        apply_toml_settings_to_internal(&parsed, &mut dst);
        let (sm2, _tmp2) = make_test_manager_with_player(dst);
        let out = sm2.get_player_settings();

        // 1. font_family (String, Interface).
        assert_eq!(out.font_family, src.font_family, "font_family residual");
        // 2. artwork_column_width_pct (f32, Interface).
        assert!(
            (out.artwork_column_width_pct - src.artwork_column_width_pct).abs() < 1e-4,
            "artwork_column_width_pct residual: {} vs {}",
            out.artwork_column_width_pct,
            src.artwork_column_width_pct
        );
        // nav_tab_order (Vec<String>, Interface).
        assert_eq!(
            out.nav_tab_order, src.nav_tab_order,
            "nav_tab_order residual"
        );
        // nav_hidden_items (Vec<String>, Interface).
        assert_eq!(
            out.nav_hidden_items, src.nav_hidden_items,
            "nav_hidden_items residual"
        );
        assert_eq!(
            out.library_lists, src.library_lists,
            "library_lists residual"
        );
        // The *_list_columns (Interface).
        assert_eq!(
            out.queue_list_columns, src.queue_list_columns,
            "queue_list_columns residual"
        );
        assert_eq!(
            out.songs_list_columns, src.songs_list_columns,
            "songs_list_columns residual"
        );
        assert_eq!(
            out.albums_list_columns, src.albums_list_columns,
            "albums_list_columns residual"
        );
        assert_eq!(
            out.artists_list_columns, src.artists_list_columns,
            "artists_list_columns residual"
        );
        assert_eq!(
            out.genres_list_columns, src.genres_list_columns,
            "genres_list_columns residual"
        );
        assert_eq!(
            out.playlists_list_columns, src.playlists_list_columns,
            "playlists_list_columns residual"
        );
        assert_eq!(
            out.similar_list_columns, src.similar_list_columns,
            "similar_list_columns residual"
        );
        // player_bar_menu_modes (Vec<String>, Interface).
        assert_eq!(
            out.player_bar_menu_modes, src.player_bar_menu_modes,
            "player_bar_menu_modes residual"
        );
        // pane_layout (String, Interface).
        assert_eq!(out.pane_layout, src.pane_layout, "pane_layout residual");
        // saved_layouts (Vec<String>, Interface).
        assert_eq!(
            out.saved_layouts, src.saved_layouts,
            "saved_layouts residual"
        );
        // layout_rules (Vec<String>, Interface).
        assert_eq!(out.layout_rules, src.layout_rules, "layout_rules residual");
        // 3. visualization_mode (Copy enum, Playback).
        assert_eq!(
            out.visualization_mode, src.visualization_mode,
            "visualization_mode residual"
        );
        // 4. sound_effects_enabled (bool, Playback).
        assert_eq!(
            out.sound_effects_enabled, src.sound_effects_enabled,
            "sound_effects_enabled residual"
        );
        // 5. sfx_volume (f64 Persisted / f32 Live+Toml, Playback).
        assert!(
            (f64::from(out.sfx_volume) - src.sfx_volume).abs() < 1e-4,
            "sfx_volume residual: {} vs {}",
            out.sfx_volume,
            src.sfx_volume
        );
        // 6. eq_enabled (bool, Playback).
        assert_eq!(out.eq_enabled, src.eq_enabled, "eq_enabled residual");
        // 7. eq_gains ([f32; 10], Playback).
        for (i, (a, b)) in out.eq_gains.iter().zip(src.eq_gains.iter()).enumerate() {
            assert!((a - b).abs() < 1e-4, "eq_gains[{i}] residual: {a} vs {b}");
        }
        // 8. custom_eq_presets (Vec<CustomEqPreset>, Playback).
        assert_eq!(
            out.custom_eq_presets.len(),
            src.custom_eq_presets.len(),
            "custom_eq_presets residual length"
        );
        for (o, s) in out
            .custom_eq_presets
            .iter()
            .zip(src.custom_eq_presets.iter())
        {
            assert_eq!(o.name, s.name, "custom_eq_presets name");
            for (i, (a, b)) in o.gains.iter().zip(s.gains.iter()).enumerate() {
                assert!(
                    (a - b).abs() < 1e-4,
                    "custom_eq_presets gains[{i}]: {a} vs {b}"
                );
            }
        }
        // 9. eq_mode (Copy enum, Playback).
        assert_eq!(out.eq_mode, src.eq_mode, "eq_mode residual");
        // 10. eq_bands (Vec<EqBand>, Playback). The sentinel's values sit on
        // the written precision, so they come back exactly.
        assert_eq!(out.eq_bands, src.eq_bands, "eq_bands residual");
        // 11. eq_profiles (Vec<EqProfile>, Playback), on the written
        // precision too.
        assert_eq!(out.eq_profiles, src.eq_profiles, "eq_profiles residual");

        // Bool residuals in BOTH polarities: the exhaustive builder flips
        // each bool from its Persisted default, but a flipped value can
        // coincide with LivePlayerSettings' DERIVED default (false) — e.g.
        // sound_effects_enabled's sentinel false == Live's default false, so
        // a dropped copy-step would pass vacuously on one polarity. Running
        // the chain with each bool at both values closes that hole.
        for polarity in [false, true] {
            let mut src2 = build_exhaustive_persisted_player_settings();
            src2.sound_effects_enabled = polarity;
            src2.eq_enabled = polarity;
            let (sm, _tmp) = make_test_manager_with_player(src2);
            let live = sm.get_player_settings();
            let ts = TomlSettings::from_player_settings_with_existing(&live, None);
            let serialized = toml::to_string(&ts).expect("serialize TomlSettings");
            let parsed: TomlSettings = toml::from_str(&serialized).expect("parse TomlSettings");
            let mut dst = PersistedPlayerSettings::default();
            apply_toml_settings_to_internal(&parsed, &mut dst);
            let (sm2, _tmp2) = make_test_manager_with_player(dst);
            let out = sm2.get_player_settings();
            assert_eq!(
                out.sound_effects_enabled, polarity,
                "sound_effects_enabled residual (polarity {polarity})"
            );
            assert_eq!(
                out.eq_enabled, polarity,
                "eq_enabled residual (polarity {polarity})"
            );
        }
    }

    /// Every `ViewColumns` field flipped from its shipped default. The full
    /// struct literal (no `..`) is deliberate: adding a `ViewColumns` field
    /// without flipping it here is a missing-initializer compile error.
    fn flipped_view_columns() -> crate::types::view_columns::ViewColumns {
        let d = crate::types::view_columns::ViewColumns::default();
        crate::types::view_columns::ViewColumns {
            queue_show_stars: !d.queue_show_stars,
            queue_show_album: !d.queue_show_album,
            queue_show_duration: !d.queue_show_duration,
            queue_show_love: !d.queue_show_love,
            queue_show_plays: !d.queue_show_plays,
            queue_show_index: !d.queue_show_index,
            queue_show_thumbnail: !d.queue_show_thumbnail,
            queue_show_genre: !d.queue_show_genre,
            queue_show_select: !d.queue_show_select,
            albums_show_stars: !d.albums_show_stars,
            albums_show_songcount: !d.albums_show_songcount,
            albums_show_plays: !d.albums_show_plays,
            albums_show_love: !d.albums_show_love,
            albums_show_index: !d.albums_show_index,
            albums_show_thumbnail: !d.albums_show_thumbnail,
            albums_show_select: !d.albums_show_select,
            songs_show_stars: !d.songs_show_stars,
            songs_show_album: !d.songs_show_album,
            songs_show_duration: !d.songs_show_duration,
            songs_show_plays: !d.songs_show_plays,
            songs_show_love: !d.songs_show_love,
            songs_show_index: !d.songs_show_index,
            songs_show_thumbnail: !d.songs_show_thumbnail,
            songs_show_genre: !d.songs_show_genre,
            songs_show_select: !d.songs_show_select,
            artists_show_stars: !d.artists_show_stars,
            artists_show_albumcount: !d.artists_show_albumcount,
            artists_show_songcount: !d.artists_show_songcount,
            artists_show_plays: !d.artists_show_plays,
            artists_show_love: !d.artists_show_love,
            artists_show_index: !d.artists_show_index,
            artists_show_thumbnail: !d.artists_show_thumbnail,
            artists_show_select: !d.artists_show_select,
            genres_show_index: !d.genres_show_index,
            genres_show_thumbnail: !d.genres_show_thumbnail,
            genres_show_albumcount: !d.genres_show_albumcount,
            genres_show_songcount: !d.genres_show_songcount,
            genres_show_select: !d.genres_show_select,
            playlists_show_index: !d.playlists_show_index,
            playlists_show_thumbnail: !d.playlists_show_thumbnail,
            playlists_show_songcount: !d.playlists_show_songcount,
            playlists_show_duration: !d.playlists_show_duration,
            playlists_show_updatedat: !d.playlists_show_updatedat,
            playlists_show_select: !d.playlists_show_select,
            playlists_show_stars: !d.playlists_show_stars,
            playlists_show_love: !d.playlists_show_love,
            similar_show_index: !d.similar_show_index,
            similar_show_thumbnail: !d.similar_show_thumbnail,
            similar_show_album: !d.similar_show_album,
            similar_show_duration: !d.similar_show_duration,
            similar_show_love: !d.similar_show_love,
            similar_show_select: !d.similar_show_select,
            preview_show_stars: !d.preview_show_stars,
            preview_show_love: !d.preview_show_love,
            preview_show_plays: !d.preview_show_plays,
            preview_show_genre: !d.preview_show_genre,
            preview_show_duration: !d.preview_show_duration,
        }
    }

    /// M1 characterization: every one of the 57 view-column booleans survives
    /// the FULL orchestrator round-trip — redb-backed Persisted →
    /// `get_player_settings` (dump) → `from_player_settings_with_existing`
    /// (write) → TOML bytes → parse → `apply_toml_settings_to_internal`
    /// (apply) → `get_player_settings` again. Written against the pre-rewire
    /// 7-helper path and kept green across the consolidated single-call
    /// rewire; `ViewColumns` derives `PartialEq`, so each whole-struct
    /// equality assert covers all 57 fields.
    #[test]
    fn all_view_columns_survive_full_orchestrator_roundtrip() {
        let flipped = flipped_view_columns();
        let mut persisted = PersistedPlayerSettings::default();
        persisted.view_columns = flipped.clone();

        // Persisted → Live (dump direction).
        let (sm, _tmp) = make_test_manager_with_player(persisted);
        let live = sm.get_player_settings();
        assert_eq!(
            live.view_columns, flipped,
            "dump direction must carry all 57 flipped columns onto LivePlayerSettings"
        );

        // Live → TOML (write direction) → bytes → parse.
        let ts = TomlSettings::from_player_settings_with_existing(&live, None);
        let toml_str = toml::to_string(&ts).expect("serialize TomlSettings");
        let parsed: TomlSettings = toml::from_str(&toml_str).expect("parse TomlSettings");
        assert_eq!(
            parsed.view_columns, flipped,
            "TOML round-trip must preserve all 57 flipped columns"
        );

        // TOML → Persisted (apply direction) → Live again.
        let mut p2 = PersistedPlayerSettings::default();
        apply_toml_settings_to_internal(&parsed, &mut p2);
        let (sm2, _tmp2) = make_test_manager_with_player(p2);
        let live2 = sm2.get_player_settings();
        assert_eq!(
            live2.view_columns, flipped,
            "apply direction must land all 57 flipped columns back on the live view"
        );
    }

    /// Field-mapping integrity test for the `define_settings!` `read:`
    /// closures: build a `PersistedPlayerSettings` with three sentinel
    /// values, run it through `get_player_settings()` (which exercises
    /// every per-tab `dump_*_player_settings` and the consolidated
    /// `dump_columns_tab_player_settings`), and assert the corresponding fields
    /// land on the resulting `LivePlayerSettings`. Pins that the rename
    /// didn't silently mismap any field across the redb↔UI boundary.
    #[test]
    fn live_and_persisted_field_overlap() {
        let mut persisted = PersistedPlayerSettings::default();
        // Pick one field from each of the 3 tabs the macro owns:
        //   General  — start_view
        //   Interface — nav_display_mode
        //   Playback  — crossfade_duration_secs
        // Plus one view-column field (Queue) so the consolidated
        // dump_columns_tab_player_settings path is also exercised end-to-end:
        //   queue_show_select
        persisted.start_view = "Albums".to_string();
        persisted.nav_display_mode = NavDisplayMode::IconsOnly;
        persisted.crossfade_duration_secs = 11;
        persisted.view_columns.queue_show_select = true;

        let (sm, _tmp) = make_test_manager_with_player(persisted);
        let live = sm.get_player_settings();

        assert_eq!(
            live.start_view, "Albums",
            "General tab read: closure must copy start_view"
        );
        assert_eq!(
            live.nav_display_mode,
            NavDisplayMode::IconsOnly,
            "Interface tab read: closure must copy nav_display_mode"
        );
        assert_eq!(
            live.crossfade_duration_secs, 11,
            "Playback tab read: closure must copy crossfade_duration_secs"
        );
        assert!(
            live.view_columns.queue_show_select,
            "Queue view-column dump must copy queue_show_select"
        );
    }
}

/// Hand-edited config.toml values must land in the same ranges the setters
/// enforce. Exhaustive over `[settings]`: every scalar numeric key that
/// `TomlSettings` serializes has to be listed in `ranges()`, so a new numeric
/// setting fails here until `PersistedPlayerSettings::validate` clamps it.
#[cfg(test)]
mod load_clamp_tests {
    use std::collections::BTreeSet;

    use super::apply_toml_settings_to_internal;
    use crate::types::{
        player_settings::{
            ARTWORK_AUTO_MAX_PCT_MAX, ARTWORK_AUTO_MAX_PCT_MIN, ARTWORK_COLUMN_WIDTH_PCT_MAX,
            ARTWORK_COLUMN_WIDTH_PCT_MIN, ARTWORK_VERTICAL_HEIGHT_PCT_MAX,
            ARTWORK_VERTICAL_HEIGHT_PCT_MIN, AUTOHIDE_TOOLBAR_HEIGHT_MAX,
            AUTOHIDE_TOOLBAR_HEIGHT_MIN, CROSSFADE_DURATION_MAX_SECS, CROSSFADE_DURATION_MIN_SECS,
            CROSSFADE_MIN_TRACK_MAX_SECS, CROSSFADE_MIN_TRACK_MIN_SECS, CROSSFADE_OFFSET_MAX_SECS,
            CROSSFADE_OFFSET_MIN_SECS, FADE_SKIP_SECS_MAX, FADE_SKIP_SECS_MIN,
            LYRICS_TEXT_SIZE_MAX, LYRICS_TEXT_SIZE_MIN, RATING_REMINDER_PERCENT_MAX,
            RATING_REMINDER_PERCENT_MIN, REPLAY_GAIN_DB_MAX, REPLAY_GAIN_DB_MIN,
            SCROBBLE_THRESHOLD_MAX, SCROBBLE_THRESHOLD_MIN, SEEK_STEP_MAX_SECS, SEEK_STEP_MIN_SECS,
            SFX_VOLUME_MAX, SFX_VOLUME_MIN, StreamMaxBitrate, TRANSPORT_FADE_MS_MAX,
            TRANSPORT_FADE_MS_MIN, UI_SCALE_MAX, UI_SCALE_MIN,
        },
        settings::{
            PersistedPlayerSettings, RADIO_SCROBBLE_THRESHOLD_MAX, RADIO_SCROBBLE_THRESHOLD_MIN,
        },
        toml_settings::TomlSettings,
    };

    /// `(config.toml key, min, max)` for every scalar numeric `[settings]` key.
    fn ranges() -> Vec<(&'static str, f64, f64)> {
        vec![
            ("sfx_volume", SFX_VOLUME_MIN, SFX_VOLUME_MAX),
            (
                "scrobble_threshold",
                SCROBBLE_THRESHOLD_MIN,
                SCROBBLE_THRESHOLD_MAX,
            ),
            (
                "radio_scrobble_threshold_secs",
                RADIO_SCROBBLE_THRESHOLD_MIN.into(),
                RADIO_SCROBBLE_THRESHOLD_MAX.into(),
            ),
            (
                "seek_step_secs",
                SEEK_STEP_MIN_SECS.into(),
                SEEK_STEP_MAX_SECS.into(),
            ),
            (
                "crossfade_duration_secs",
                CROSSFADE_DURATION_MIN_SECS.into(),
                CROSSFADE_DURATION_MAX_SECS.into(),
            ),
            (
                "crossfade_min_track_secs",
                CROSSFADE_MIN_TRACK_MIN_SECS.into(),
                CROSSFADE_MIN_TRACK_MAX_SECS.into(),
            ),
            (
                "fade_pause_ms",
                TRANSPORT_FADE_MS_MIN.into(),
                TRANSPORT_FADE_MS_MAX.into(),
            ),
            (
                "fade_stop_ms",
                TRANSPORT_FADE_MS_MIN.into(),
                TRANSPORT_FADE_MS_MAX.into(),
            ),
            (
                "fade_skip_secs",
                FADE_SKIP_SECS_MIN.into(),
                FADE_SKIP_SECS_MAX.into(),
            ),
            (
                "crossfade_offset_secs",
                CROSSFADE_OFFSET_MIN_SECS.into(),
                CROSSFADE_OFFSET_MAX_SECS.into(),
            ),
            (
                "autohide_toolbar_height",
                AUTOHIDE_TOOLBAR_HEIGHT_MIN.into(),
                AUTOHIDE_TOOLBAR_HEIGHT_MAX.into(),
            ),
            (
                "replay_gain_preamp_db",
                REPLAY_GAIN_DB_MIN.into(),
                REPLAY_GAIN_DB_MAX.into(),
            ),
            (
                "replay_gain_fallback_db",
                REPLAY_GAIN_DB_MIN.into(),
                REPLAY_GAIN_DB_MAX.into(),
            ),
            (
                "artwork_column_width_pct",
                ARTWORK_COLUMN_WIDTH_PCT_MIN.into(),
                ARTWORK_COLUMN_WIDTH_PCT_MAX.into(),
            ),
            (
                "artwork_auto_max_pct",
                ARTWORK_AUTO_MAX_PCT_MIN.into(),
                ARTWORK_AUTO_MAX_PCT_MAX.into(),
            ),
            (
                "artwork_vertical_height_pct",
                ARTWORK_VERTICAL_HEIGHT_PCT_MIN.into(),
                ARTWORK_VERTICAL_HEIGHT_PCT_MAX.into(),
            ),
            ("ui_scale", UI_SCALE_MIN.into(), UI_SCALE_MAX.into()),
            (
                "rating_reminder_percent",
                RATING_REMINDER_PERCENT_MIN.into(),
                RATING_REMINDER_PERCENT_MAX.into(),
            ),
            (
                "lyrics_text_size",
                LYRICS_TEXT_SIZE_MIN.into(),
                LYRICS_TEXT_SIZE_MAX.into(),
            ),
            // Snapped to a listed rate as it deserializes
            // (`StreamMaxBitrate::at_most`), not in `validate`.
            (
                "stream_max_bitrate",
                StreamMaxBitrate::Kbps64.kbps().into(),
                StreamMaxBitrate::Kbps320.kbps().into(),
            ),
        ]
    }

    fn default_settings_table() -> toml::Value {
        toml::Value::try_from(TomlSettings::default()).expect("serialize TomlSettings")
    }

    /// Load a `[settings]` table holding `key = probe` through the real TOML
    /// load path and read the persisted value back. `None` when `probe` doesn't
    /// deserialize into the field's type (a negative number into a `u32`).
    fn load_with(key: &str, probe: toml::Value) -> Option<f64> {
        let mut table = default_settings_table();
        table.as_table_mut()?.insert(key.to_string(), probe);
        let ts: TomlSettings = table.try_into().ok()?;
        let mut p = PersistedPlayerSettings::default();
        apply_toml_settings_to_internal(&ts, &mut p);
        let json = serde_json::to_value(&p).expect("serialize PersistedPlayerSettings");
        // serde_json writes NaN as null; keep it NaN so the range check names it.
        Some(
            json.get(key)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(f64::NAN),
        )
    }

    #[test]
    fn every_numeric_setting_is_clamped_on_load() {
        let defaults = default_settings_table();
        let numeric: BTreeSet<&str> = defaults
            .as_table()
            .expect("[settings] serializes as a table")
            .iter()
            .filter(|(_, v)| v.is_integer() || v.is_float())
            .map(|(k, _)| k.as_str())
            .collect();
        let ranges = ranges();
        let listed: BTreeSet<&str> = ranges.iter().map(|(k, _, _)| *k).collect();
        assert_eq!(
            numeric, listed,
            "every numeric [settings] key needs a load-time clamp: list it in ranges() and \
             clamp it in PersistedPlayerSettings::validate"
        );

        let mut escaped = Vec::new();
        for (key, min, max) in ranges {
            let probes = if defaults.get(key).is_some_and(toml::Value::is_float) {
                vec![
                    toml::Value::Float(1.0e6),
                    toml::Value::Float(-1.0e6),
                    toml::Value::Float(f64::NAN),
                ]
            } else {
                vec![
                    toml::Value::Integer(1_000_000),
                    toml::Value::Integer(-1_000_000),
                    toml::Value::Integer(0),
                ]
            };
            for (i, probe) in probes.into_iter().enumerate() {
                let shown = probe.to_string();
                let Some(loaded) = load_with(key, probe) else {
                    // Only a negative probe into an unsigned field may be
                    // rejected; the huge one must reach the clamp.
                    assert!(i != 0, "{key} = {shown} must deserialize");
                    continue;
                };
                if !(min..=max).contains(&loaded) {
                    escaped.push(format!(
                        "{key} = {shown} loaded as {loaded} (range {min}..={max})"
                    ));
                }
            }
        }
        assert!(
            escaped.is_empty(),
            "out-of-range values survived the load:\n{}",
            escaped.join("\n")
        );
    }

    /// `eq_gains` is the one numeric array in `[settings]`, so the scalar
    /// sweep above skips it.
    #[test]
    fn eq_gains_are_clamped_on_load() {
        use crate::audio::eq::{EQ_GAIN_DB_MAX, EQ_GAIN_DB_MIN};

        let mut table = default_settings_table();
        let probe: Vec<toml::Value> = [99.0, -99.0, f64::NAN, 3.5]
            .into_iter()
            .chain(std::iter::repeat(0.0))
            .take(crate::audio::eq::EQ_BAND_COUNT)
            .map(toml::Value::Float)
            .collect();
        table
            .as_table_mut()
            .expect("table")
            .insert("eq_gains".to_string(), toml::Value::Array(probe));
        let ts: TomlSettings = table.try_into().expect("eq_gains probe deserializes");
        let mut p = PersistedPlayerSettings::default();
        apply_toml_settings_to_internal(&ts, &mut p);

        assert_eq!(p.eq_gains[0], EQ_GAIN_DB_MAX);
        assert_eq!(p.eq_gains[1], EQ_GAIN_DB_MIN);
        assert!(p.eq_gains[2].is_finite(), "NaN must not survive the load");
        assert_eq!(p.eq_gains[3], 3.5, "in-range gains are left alone");
    }

    /// The Parametric band list is an array of tables, so the scalar sweep
    /// skips it too: every hand-written band is clamped and the list is cut at
    /// `EQ_MAX_BANDS`.
    #[test]
    fn eq_bands_are_clamped_on_load() {
        use crate::audio::eq::{
            EQ_BAND_GAIN_DB_MAX, EQ_DEFAULT_Q, EQ_FREQ_MAX, EQ_MAX_BANDS, EQ_Q_MIN, EqBand,
            EqBandKind,
        };

        let fine = EqBand::new(EqBandKind::LowShelf, 105.0, 5.5, 0.7);
        let wild = [
            EqBand::new(EqBandKind::Peak, 1.0e9, f64::NAN, -5.0),
            EqBand::new(EqBandKind::HighShelf, f64::NAN, 99.0, f64::NAN),
        ];
        let probe: Vec<toml::Value> = [fine]
            .into_iter()
            .chain(wild)
            .chain(std::iter::repeat(fine))
            .take(40)
            .map(|band| toml::Value::try_from(band).expect("band serializes"))
            .collect();
        let mut table = default_settings_table();
        table
            .as_table_mut()
            .expect("table")
            .insert("eq_bands".to_string(), toml::Value::Array(probe));
        let ts: TomlSettings = table.try_into().expect("eq_bands probe deserializes");
        let mut p = PersistedPlayerSettings::default();
        apply_toml_settings_to_internal(&ts, &mut p);

        assert_eq!(p.eq_bands.len(), EQ_MAX_BANDS, "40 bands cut at the limit");
        assert_eq!(p.eq_bands[0], fine, "in-range bands are left alone");
        assert_eq!(p.eq_bands[1].freq, EQ_FREQ_MAX);
        assert_eq!(p.eq_bands[1].gain, 0.0, "NaN must not survive the load");
        assert_eq!(p.eq_bands[1].q, EQ_Q_MIN);
        assert!(p.eq_bands[2].freq.is_finite());
        assert_eq!(p.eq_bands[2].gain, EQ_BAND_GAIN_DB_MAX);
        assert_eq!(p.eq_bands[2].q, EQ_DEFAULT_Q);
    }

    /// Saved profiles are arrays of tables too: every hand-written band in
    /// every profile is clamped and each list is cut at `EQ_MAX_BANDS`.
    #[test]
    fn eq_profiles_are_clamped_on_load() {
        use crate::audio::eq::{
            EQ_BAND_GAIN_DB_MAX, EQ_FREQ_MAX, EQ_MAX_BANDS, EQ_Q_MIN, EqBand, EqBandKind, EqProfile,
        };

        let fine = EqBand::new(EqBandKind::Peak, 250.0, -2.5, 1.2);
        let wild = EqBand::new(EqBandKind::Peak, 1.0e9, f64::NAN, -5.0);
        let loud = EqBand::new(EqBandKind::LowShelf, 80.0, 99.0, 0.7);
        let profiles = [
            EqProfile {
                name: "wild".to_string(),
                bands: vec![fine, wild, loud],
            },
            EqProfile {
                name: "long".to_string(),
                bands: vec![fine; 40],
            },
        ];
        let probe: Vec<toml::Value> = profiles
            .iter()
            .map(|profile| toml::Value::try_from(profile).expect("profile serializes"))
            .collect();
        let mut table = default_settings_table();
        table
            .as_table_mut()
            .expect("table")
            .insert("eq_profiles".to_string(), toml::Value::Array(probe));
        let ts: TomlSettings = table.try_into().expect("eq_profiles probe deserializes");
        let mut p = PersistedPlayerSettings::default();
        apply_toml_settings_to_internal(&ts, &mut p);

        assert_eq!(p.eq_profiles.len(), 2, "every profile kept");
        let wild = &p.eq_profiles[0];
        assert_eq!(wild.name, "wild");
        assert_eq!(wild.bands[0], fine, "in-range bands are left alone");
        assert_eq!(wild.bands[1].freq, EQ_FREQ_MAX);
        assert_eq!(wild.bands[1].gain, 0.0, "NaN must not survive the load");
        assert_eq!(wild.bands[1].q, EQ_Q_MIN);
        assert_eq!(wild.bands[2].gain, EQ_BAND_GAIN_DB_MAX);
        assert_eq!(
            p.eq_profiles[1].bands.len(),
            EQ_MAX_BANDS,
            "40 bands cut at the limit"
        );
    }
}

/// The Parametric layout's setters: what the EQ modal writes is clamped and
/// capped like a load, and lands in redb and the live settings.
#[cfg(test)]
mod eq_setter_tests {
    use super::SettingsManager;
    use crate::{
        audio::eq::{EQ_MAX_BANDS, EqBand, EqBandKind, EqMode},
        services::state_storage::StateStorage,
        types::settings::UserSettings,
    };

    fn manager() -> (SettingsManager, tempfile::TempDir) {
        let tmp = tempfile::tempdir().expect("tempdir");
        let storage = StateStorage::new(tmp.path().join("eq.redb")).expect("StateStorage::new");
        (SettingsManager::for_test(storage), tmp)
    }

    fn stored(sm: &SettingsManager) -> UserSettings {
        sm.storage
            .load(crate::services::storage_keys::USER_SETTINGS)
            .expect("load")
            .expect("settings saved")
    }

    #[test]
    fn set_eq_bands_clamps_caps_and_persists() {
        let (mut sm, _tmp) = manager();
        let wild = EqBand::new(EqBandKind::Peak, 1.0e9, f64::NAN, 0.0);
        sm.set_eq_bands(vec![wild; EQ_MAX_BANDS + 8])
            .expect("set_eq_bands");

        let live = sm.get_player_settings();
        assert_eq!(live.eq_bands.len(), EQ_MAX_BANDS);
        assert!(live.eq_bands.iter().all(|band| *band == wild.clamped()));
        assert_eq!(stored(&sm).player.eq_bands, live.eq_bands);
    }

    #[test]
    fn save_eq_profile_clamps_caps_and_persists() {
        let (mut sm, _tmp) = manager();
        let fine = EqBand::new(EqBandKind::HighShelf, 8_000.0, 3.0, 0.7);
        let wild = EqBand::new(EqBandKind::Peak, 1.0e9, f64::NAN, 0.0);
        sm.save_eq_profile("Speakers".to_string(), vec![fine])
            .expect("save_eq_profile");
        sm.save_eq_profile("HD 650".to_string(), vec![wild; EQ_MAX_BANDS + 8])
            .expect("save_eq_profile");

        let live = sm.get_player_settings();
        assert_eq!(live.eq_profiles.len(), 2, "appended in order");
        assert_eq!(live.eq_profiles[0].name, "Speakers");
        assert_eq!(live.eq_profiles[0].bands, [fine]);
        assert_eq!(live.eq_profiles[1].name, "HD 650");
        assert_eq!(live.eq_profiles[1].bands.len(), EQ_MAX_BANDS);
        assert!(
            live.eq_profiles[1]
                .bands
                .iter()
                .all(|band| *band == wild.clamped())
        );
        assert_eq!(stored(&sm).player.eq_profiles, live.eq_profiles);
    }

    /// A loaded profile takes the place of the one saved under its name
    /// (any case), where that one sits: the UI deletes by index, so the
    /// order here and in its own list must stay the same.
    #[test]
    fn put_eq_profile_replaces_its_namesake_in_place_or_appends() {
        let (mut sm, _tmp) = manager();
        let old = EqBand::new(EqBandKind::Peak, 1_000.0, -3.0, 1.0);
        let new = EqBand::new(EqBandKind::LowShelf, 105.0, 6.5, 0.7);
        let wild = EqBand::new(EqBandKind::Peak, 1.0e9, f64::NAN, 0.0);
        for name in ["Speakers", "hd 650", "Desk"] {
            sm.save_eq_profile(name.to_string(), vec![old])
                .expect("save_eq_profile");
        }

        sm.put_eq_profile("HD 650".to_string(), vec![new])
            .expect("put_eq_profile");
        sm.put_eq_profile("Momentum 5".to_string(), vec![wild; EQ_MAX_BANDS + 8])
            .expect("put_eq_profile");

        let live = sm.get_player_settings();
        let names: Vec<&str> = live.eq_profiles.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Speakers", "HD 650", "Desk", "Momentum 5"]);
        assert_eq!(live.eq_profiles[1].bands, [new]);
        assert_eq!(live.eq_profiles[3].bands.len(), EQ_MAX_BANDS);
        assert!(
            live.eq_profiles[3]
                .bands
                .iter()
                .all(|band| *band == wild.clamped())
        );
        assert_eq!(stored(&sm).player.eq_profiles, live.eq_profiles);
    }

    #[test]
    fn delete_eq_profile_removes_one_and_ignores_a_stale_index() {
        let (mut sm, _tmp) = manager();
        let band = EqBand::new(EqBandKind::Peak, 1_000.0, -3.0, 1.0);
        for name in ["A", "B", "C"] {
            sm.save_eq_profile(name.to_string(), vec![band])
                .expect("save_eq_profile");
        }
        sm.delete_eq_profile(1).expect("delete_eq_profile");
        let names: Vec<String> = sm
            .get_player_settings()
            .eq_profiles
            .into_iter()
            .map(|profile| profile.name)
            .collect();
        assert_eq!(names, ["A", "C"]);
        sm.delete_eq_profile(7).expect("a stale index is a no-op");
        assert_eq!(sm.get_player_settings().eq_profiles.len(), 2);
        assert_eq!(stored(&sm).player.eq_profiles.len(), 2);
    }

    #[test]
    fn set_eq_mode_persists() {
        let (mut sm, _tmp) = manager();
        sm.set_eq_mode(EqMode::Parametric).expect("set_eq_mode");
        assert_eq!(sm.get_player_settings().eq_mode, EqMode::Parametric);
        assert_eq!(stored(&sm).player.eq_mode, EqMode::Parametric);
    }
}

#[cfg(test)]
mod reload_tests {
    use super::SettingsManager;
    use crate::{
        services::{state_storage::StateStorage, toml_settings_io::TomlSections},
        types::{
            player_settings::RoundedMode, settings::UserSettings, toml_settings::TomlSettings,
        },
    };

    fn manager() -> (SettingsManager, tempfile::TempDir) {
        let tmp = tempfile::tempdir().expect("tempdir");
        let storage = StateStorage::new(tmp.path().join("test_settings.redb")).expect("storage");
        (SettingsManager::for_test(storage), tmp)
    }

    /// The value a launch could not read is told once, and a file it could
    /// read says nothing.
    #[test]
    fn a_launch_tells_once_which_values_it_could_not_read() {
        for (radius, told) in [("\"big\"", true), ("0.4", false)] {
            let tmp = tempfile::tempdir().expect("tempdir");
            let path = tmp.path().join("config.toml");
            std::fs::write(
                &path,
                format!("[settings]\n\n[visualizer.scope]\nradius = {radius}\n"),
            )
            .expect("seed");
            let storage = StateStorage::new(tmp.path().join("test.redb")).expect("storage");
            let mut manager = SettingsManager::open(storage, Some(path));
            let notice = manager.take_load_notice();
            assert_eq!(notice.is_some(), told, "{radius}: {notice:?}");
            assert!(notice.is_none_or(|text| text.contains("scope.radius")));
            assert_eq!(manager.take_load_notice(), None, "once");
        }
    }

    fn opened(redb: &std::path::Path, toml: &std::path::Path) -> SettingsManager {
        let storage = StateStorage::new(redb.to_path_buf()).expect("storage");
        SettingsManager::open(storage, Some(toml.to_path_buf()))
    }

    /// The Player Style over restarts, in the config.toml of someone who has
    /// used nokkvi for a while: their bar stays until they pick the card,
    /// nothing is written by a launch, and going back leaves the file as it
    /// was, comments and all.
    #[test]
    fn a_player_style_pick_and_back_leaves_config_toml_as_it_was() {
        use crate::types::player_settings::PlayerStyle::{Bar, Card, MiniPlayer};
        let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
        for (start, seeded) in [
            (
                Bar,
                "[settings]\n# mine\nqueue_layout = \"list\"\npane_layout = \"row(60, main, queue)\"\n",
            ),
            (
                MiniPlayer,
                "[settings]\nplayer_bar_style = \"mini_player\" # small\nqueue_layout = \"list\"\n",
            ),
        ] {
            let tmp = tempfile::tempdir().expect("tempdir");
            let (redb, path) = (tmp.path().join("a.redb"), tmp.path().join("config.toml"));
            std::fs::write(&path, seeded).expect("seed");
            let read = || std::fs::read_to_string(&path).expect("config.toml");
            let style = |manager: &SettingsManager| manager.get_player_settings().player_style();

            let mut manager = opened(&redb, &path);
            assert_eq!(style(&manager), start);
            // A save of anything else first: the stamp a from-memory write adds.
            manager.set_volume(0.5).expect("a save");
            manager.set_player_style(start).expect("a save");
            let before = read();
            assert!(!before.contains("player_bar_card"), "{before}");

            manager.set_player_style(Card).expect("a save");
            assert!(read().contains("player_bar_card = true"), "{}", read());
            drop(manager);
            let mut manager = opened(&redb, &path);
            assert_eq!(style(&manager), Card, "after a restart");
            // The keyboard walks through the bar on its way.
            for step in [Bar, MiniPlayer, Bar, start] {
                manager.set_player_style(step).expect("a save");
                assert_eq!(style(&manager), step);
            }
            drop(manager);
            assert_eq!(style(&opened(&redb, &path)), start);
            if start == Bar {
                assert_eq!(read(), before);
            } else {
                assert!(read().contains("player_bar_style = \"mini_player\""));
            }
            assert!(!read().contains("player_bar_card"), "{}", read());
        }
    }

    /// A new install writes the look it starts with out in full, so a nokkvi
    /// that ships another one, older or newer, leaves it as it is.
    #[test]
    fn a_new_install_writes_out_the_look_it_starts_with() {
        let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
        let tmp = tempfile::tempdir().expect("tempdir");
        let (redb, path) = (tmp.path().join("a.redb"), tmp.path().join("config.toml"));
        // The login writes the server before the settings are first opened.
        std::fs::write(&path, "server_url = \"http://a\"\n").expect("seed");
        drop(opened(&redb, &path));

        let doc: toml::Table =
            toml::from_str(&std::fs::read_to_string(&path).expect("read")).expect("parse");
        let written = doc["settings"].as_table().expect("[settings]");
        let absent = toml::Value::try_from(TomlSettings::default()).expect("serialize");
        let shipped = TomlSettings::from_player_settings(
            &crate::services::settings_tables::shipped_live_settings(),
        );
        let shipped = toml::Value::try_from(shipped).expect("serialize");
        for (key, value) in shipped.as_table().expect("a table") {
            if absent.get(key) != Some(value) {
                assert_eq!(written.get(key), Some(value), "{key}");
            }
        }
        assert_eq!(
            written["pane_layout"].as_str(),
            Some(crate::types::pane_layout::SHIPPED_LAYOUT)
        );
    }

    /// The bars a new install starts with are written out too. Whoever used
    /// nokkvi before keeps theirs, and so does a `[visualizer]` that was
    /// written by hand before the first launch.
    #[test]
    fn a_new_install_writes_out_the_bars_it_starts_with() {
        use crate::types::visualizer_config::VisualizerConfig;

        let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
        let used_before = |redb: &std::path::Path| {
            StateStorage::new(redb.to_path_buf())
                .and_then(|storage| {
                    storage.save(
                        crate::services::storage_keys::USER_SETTINGS,
                        &UserSettings::default(),
                    )
                })
                .expect("save");
        };
        let mut by_hand = VisualizerConfig::default();
        by_hand.bars.max_bars = 90;
        for (config, before, starts) in [
            (
                "server_url = \"http://a\"\n",
                false,
                VisualizerConfig::shipped(),
            ),
            (
                "server_url = \"http://a\"\n",
                true,
                VisualizerConfig::default(),
            ),
            (
                "[settings]\nlight_mode = true\n",
                false,
                VisualizerConfig::default(),
            ),
            ("[settings\n", false, VisualizerConfig::default()),
            ("[visualizer.bars]\nmax_bars = 90\n", false, by_hand),
        ] {
            let tmp = tempfile::tempdir().expect("tempdir");
            let (redb, path) = (tmp.path().join("a.redb"), tmp.path().join("config.toml"));
            std::fs::write(&path, config).expect("seed");
            if before {
                used_before(&redb);
            }
            let first = opened(&redb, &path);
            assert_eq!(*first.visualizer(), starts, "{config}, before: {before}");
            assert_eq!(first.get_player_settings().visualizer, starts);
            drop(first);
            assert_eq!(*opened(&redb, &path).visualizer(), starts, "{config}");
        }
    }

    /// Restore Defaults gives an old user the bars a new install has, and they
    /// hold through a restart.
    #[test]
    fn restore_defaults_gives_the_bars_a_new_install_has() {
        use crate::types::visualizer_config::VisualizerConfig;

        let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
        let tmp = tempfile::tempdir().expect("tempdir");
        let (redb, path) = (tmp.path().join("a.redb"), tmp.path().join("config.toml"));
        std::fs::write(
            &path,
            "[settings]\nlight_mode = true\n\n[visualizer]\nopacity = 0.4\n",
        )
        .expect("seed");
        let mut mgr = opened(&redb, &path);
        mgr.reset_visualizer().expect("reset");
        assert_eq!(*mgr.visualizer(), VisualizerConfig::shipped());
        drop(mgr);
        assert_eq!(
            *opened(&redb, &path).visualizer(),
            VisualizerConfig::shipped()
        );
    }

    /// Someone who used nokkvi before the look moved keeps theirs, whichever
    /// of their two files is left and whatever in config.toml can't be read.
    #[test]
    fn whoever_used_nokkvi_before_keeps_the_look_they_had() {
        let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
        let look = |manager: &SettingsManager| {
            let live = manager.get_player_settings();
            (
                live.pane_layout,
                live.rounded_mode,
                live.view_columns.queue_show_index,
                live.library_lists,
            )
        };
        let theirs = (
            String::new(),
            RoundedMode::On,
            true,
            crate::types::name_set::NameSet::default(),
        );
        for config in [
            "[settings]\nlight_mode = true\n",
            "config_format = 1\n\n[settings]\nlight_mode = true\n",
            "[settings]\nrounded_mode = 3\npane_layout = 7\nqueue_show_index = \"x\"\n",
            "[settings\nlight_mode = true\n",
        ] {
            let tmp = tempfile::tempdir().expect("tempdir");
            let path = tmp.path().join("config.toml");
            std::fs::write(&path, config).expect("seed");
            assert_eq!(
                look(&opened(&tmp.path().join("a.redb"), &path)),
                theirs,
                "{config}"
            );
        }

        // app.redb alone, from a nokkvi that had none of these settings.
        let tmp = tempfile::tempdir().expect("tempdir");
        let redb = tmp.path().join("a.redb");
        {
            let storage = StateStorage::new(redb.clone()).expect("storage");
            let mut saved = serde_json::to_value(UserSettings::default()).expect("serialize");
            let player = saved["player"].as_object_mut().expect("player");
            for key in [
                "pane_layout",
                "rounded_mode",
                "queue_show_index",
                "library_lists",
            ] {
                assert!(player.remove(key).is_some(), "{key}");
            }
            storage
                .save(crate::services::storage_keys::USER_SETTINGS, &saved)
                .expect("save");
        }
        assert_eq!(
            look(&opened(&redb, &tmp.path().join("config.toml"))),
            theirs
        );

        // app.redb alone, and nothing of the look in it can be read.
        for saved in [
            serde_json::json!("not settings"),
            serde_json::json!({ "player": 3 }),
        ] {
            let tmp = tempfile::tempdir().expect("tempdir");
            let redb = tmp.path().join("a.redb");
            StateStorage::new(redb.clone())
                .and_then(|to| to.save(crate::services::storage_keys::USER_SETTINGS, &saved))
                .expect("save");
            let manager = opened(&redb, &tmp.path().join("config.toml"));
            assert_eq!(look(&manager), theirs, "{saved}");
        }
    }

    /// The Queue's list columns through both files and a restart: they follow
    /// Slots until a tick made in the list, which stores the whole set, an
    /// empty one too.
    #[test]
    fn the_queues_list_columns_hold_through_a_restart() {
        use super::ColumnPersist as _;
        use crate::types::{
            list_columns::{QueueListColumn, QueueListColumns},
            name_set::Named as _,
        };

        let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
        let tmp = tempfile::tempdir().expect("tempdir");
        let (redb, path) = (tmp.path().join("a.redb"), tmp.path().join("config.toml"));
        std::fs::write(&path, "[settings]\nqueue_show_plays = true\n").expect("seed");
        let shown = |mgr: &SettingsManager| {
            let live = mgr.get_player_settings();
            QueueListColumn::ALL
                .iter()
                .copied()
                .filter(|&column| {
                    live.queue_list_columns
                        .shows(column, |each| each.in_slots(&live.view_columns))
                })
                .map(QueueListColumn::key)
                .collect::<Vec<_>>()
        };
        let line = || {
            std::fs::read_to_string(&path)
                .expect("read")
                .lines()
                .find(|line| line.starts_with("queue_list_columns"))
                .map(str::to_string)
        };

        let mut mgr = opened(&redb, &path);
        let slots = [
            "index",
            "thumbnail",
            "stars",
            "artist",
            "album",
            "duration",
            "love",
        ];
        assert_eq!(shown(&mgr), [&slots[..], &["plays"]].concat());
        // A tick in Slots: the list follows it, and says so nowhere.
        mgr.set_queue_show_plays(false).expect("save");
        assert_eq!(shown(&mgr), slots);
        assert_eq!(line(), None);

        // The first tick in the list stores the set as it stands, artist off.
        QueueListColumn::Artist
            .apply_to_settings(&mut mgr, false)
            .expect("save");
        mgr.set_queue_show_plays(true).expect("save");
        drop(mgr);
        let mut mgr = opened(&redb, &path);
        let own: Vec<_> = slots.into_iter().filter(|name| *name != "artist").collect();
        assert_eq!(shown(&mgr), own);
        assert!(mgr.get_player_settings().view_columns.queue_show_plays);

        // Every tick off is a choice of its own, never "nothing chosen yet".
        for &column in QueueListColumn::ALL {
            column.apply_to_settings(&mut mgr, false).expect("save");
        }
        drop(mgr);
        assert_eq!(line().as_deref(), Some("queue_list_columns = []"));
        let mut mgr = opened(&redb, &path);
        assert!(shown(&mgr).is_empty());

        // Verbose writes a set left alone by its word, and reads it back so.
        mgr.settings.player.queue_list_columns = QueueListColumns::SameAsSlots;
        mgr.set_verbose_config(crate::types::player_settings::VerboseConfig::On)
            .expect("save");
        mgr.write_all_toml_public().expect("write");
        assert_eq!(
            line().as_deref(),
            Some("queue_list_columns = \"same_as_slots\"")
        );
        drop(mgr);
        assert_eq!(
            opened(&redb, &path)
                .get_player_settings()
                .queue_list_columns,
            QueueListColumns::SameAsSlots
        );
    }

    /// Each view's list has a set of its own: a tick made there is stored under
    /// the view's own key, holds through a restart, and changes neither what its
    /// Slots shows nor any other list. A library view's list starts with its own
    /// set and not with what Slots shows, which here is everything.
    #[test]
    fn a_tick_in_one_views_list_is_that_lists_alone() {
        use super::ColumnPersist as _;
        use crate::types::{
            list_columns::{
                AlbumsListColumn, ArtistsListColumn, GenresListColumn, LibraryListColumn,
                ListColumn, PlaylistsListColumn, QueueListColumn, SimilarListColumn,
                SongsListColumn,
            },
            name_set::Named as _,
        };

        /// Every list's set, by its key.
        fn sets(mgr: &SettingsManager) -> std::collections::BTreeMap<String, serde_json::Value> {
            let player = serde_json::to_value(&mgr.settings.player).expect("serialize");
            let player = player.as_object().expect("a map").clone();
            player
                .into_iter()
                .filter(|(key, _)| key.ends_with("_list_columns"))
                .collect()
        }

        /// Untick Thumbnail or, off from the start in Genres, tick it.
        fn flip<C: ListColumn>(starts_with: &[&str]) {
            let tmp = tempfile::tempdir().expect("tempdir");
            let (redb, path) = (tmp.path().join("a.redb"), tmp.path().join("config.toml"));
            let flags = serde_json::to_value(crate::types::view_columns::ViewColumns::default());
            let flags = flags.expect("serialize");
            let flags = flags.as_object().expect("flat flags").keys();
            let slots: String = flags.map(|flag| format!("{flag} = true\n")).collect();
            std::fs::write(&path, format!("[settings]\n{slots}")).expect("seed");
            let mut mgr = opened(&redb, &path);
            let (before, slots) = (sets(&mgr), mgr.settings.player.view_columns.clone());
            assert_eq!(before.len(), 7);

            let column = *C::ALL
                .iter()
                .find(|column| column.key() == "thumbnail")
                .expect("a thumbnail column");
            let shown = !starts_with.contains(&"thumbnail");
            let now: Vec<_> = C::ALL
                .iter()
                .map(|each| each.key())
                .filter(|key| match *key {
                    "thumbnail" => shown,
                    key => starts_with.contains(&key),
                })
                .collect();
            column.apply_to_settings(&mut mgr, shown).expect("save");
            drop(mgr);

            let mut mgr = opened(&redb, &path);
            assert_eq!(sets(&mgr)[C::SETTING], serde_json::json!(now));
            assert_eq!(mgr.settings.player.view_columns, slots, "{}", C::SETTING);
            let changed = |mgr: &SettingsManager| -> Vec<String> {
                sets(mgr)
                    .into_iter()
                    .filter(|(key, set)| before[key] != *set)
                    .map(|(key, _)| key)
                    .collect()
            };
            assert_eq!(changed(&mgr), [C::SETTING]);

            // Back to what a library list starts with, through a restart.
            if C::SETTING != QueueListColumn::SETTING {
                column.apply_to_settings(&mut mgr, !shown).expect("save");
                drop(mgr);
                assert!(changed(&opened(&redb, &path)).is_empty());
            }
        }

        fn flip_library<C: LibraryListColumn>() {
            let starting = C::starting();
            let names: Vec<&str> = starting.0.iter().map(String::as_str).collect();
            flip::<C>(&names);
        }

        let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
        let every: Vec<_> = QueueListColumn::ALL
            .iter()
            .map(|column| column.key())
            .collect();
        flip::<QueueListColumn>(&every);
        flip_library::<SongsListColumn>();
        flip_library::<AlbumsListColumn>();
        flip_library::<ArtistsListColumn>();
        flip_library::<GenresListColumn>();
        flip_library::<PlaylistsListColumn>();
        flip_library::<SimilarListColumn>();
    }

    /// Both of the Queue's list settings from an app.redb or a config.toml that
    /// is older than they are, and One Line through a restart and back.
    #[test]
    fn an_older_store_opens_the_queue_as_it_was() {
        use crate::types::{list_columns::QueueListColumns, player_settings::ListRowHeight};

        let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
        let look = |mgr: &SettingsManager| {
            let live = mgr.get_player_settings();
            (live.list_row_height, live.queue_list_columns)
        };
        let as_before = (ListRowHeight::TwoLines, QueueListColumns::SameAsSlots);
        for (redb_too, config) in [
            (true, None),
            (false, Some("[settings]\nqueue_layout = \"albums\"\n")),
            (true, Some("[settings]\nqueue_layout = \"albums\"\n")),
        ] {
            let tmp = tempfile::tempdir().expect("tempdir");
            let (redb, path) = (tmp.path().join("a.redb"), tmp.path().join("config.toml"));
            if redb_too {
                let mut saved = serde_json::to_value(UserSettings::default()).expect("serialize");
                let player = saved["player"].as_object_mut().expect("player");
                for key in ["list_row_height", "queue_list_columns"] {
                    assert!(player.remove(key).is_some(), "{key}");
                }
                StateStorage::new(redb.clone())
                    .and_then(|storage| {
                        storage.save(crate::services::storage_keys::USER_SETTINGS, &saved)
                    })
                    .expect("save");
            }
            if let Some(config) = config {
                std::fs::write(&path, config).expect("seed");
            }
            let mut mgr = opened(&redb, &path);
            assert_eq!(look(&mgr), as_before, "{redb_too} {config:?}");

            mgr.set_list_row_height(ListRowHeight::OneLine)
                .expect("save");
            drop(mgr);
            let mut mgr = opened(&redb, &path);
            assert_eq!(look(&mgr).0, ListRowHeight::OneLine);
            mgr.set_list_row_height(ListRowHeight::TwoLines)
                .expect("save");
            drop(mgr);
            assert_eq!(look(&opened(&redb, &path)), as_before);
        }
    }

    /// The row height was the Queue's own key before it was every list's, in
    /// both stores: what stands under it still counts, and a save writes the new
    /// key alone.
    #[test]
    fn the_queues_old_row_height_is_every_lists_now() {
        use crate::types::player_settings::ListRowHeight;

        let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
        for (redb_too, config, height) in [
            (true, None, ListRowHeight::OneLine),
            (
                false,
                Some("config_format = 1\n[settings]\nqueue_row_height = \"one_line\"\n"),
                ListRowHeight::OneLine,
            ),
            (
                false,
                Some(
                    "config_format = 1\n[settings]\nqueue_row_height = \"one_line\"\n\
                     list_row_height = \"two_lines\"\n",
                ),
                ListRowHeight::TwoLines,
            ),
        ] {
            let tmp = tempfile::tempdir().expect("tempdir");
            let (redb, path) = (tmp.path().join("a.redb"), tmp.path().join("config.toml"));
            if redb_too {
                let mut saved = serde_json::to_value(UserSettings::default()).expect("serialize");
                let player = saved["player"].as_object_mut().expect("player");
                player.remove("list_row_height").expect("the new key");
                player.insert("queue_row_height".to_string(), "one_line".into());
                StateStorage::new(redb.clone())
                    .and_then(|storage| {
                        storage.save(crate::services::storage_keys::USER_SETTINGS, &saved)
                    })
                    .expect("save");
            }
            if let Some(config) = config {
                std::fs::write(&path, config).expect("seed");
            }
            let mut mgr = opened(&redb, &path);
            assert_eq!(
                mgr.get_player_settings().list_row_height,
                height,
                "{config:?}"
            );
            mgr.set_slot_text_links(true).expect("save");
            drop(mgr);
            let written = std::fs::read_to_string(&path).expect("read");
            assert!(!written.contains("queue_row_height"), "{written}");
            assert_eq!(
                opened(&redb, &path).get_player_settings().list_row_height,
                height
            );
        }
    }

    /// A value typed wrong costs that key alone: the ticks in effect stay and
    /// the reload names it.
    #[test]
    fn a_mistyped_list_of_columns_keeps_the_ones_in_effect() {
        use crate::types::{list_columns::QueueListColumns, name_set::NameSet};

        let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
        let tmp = tempfile::tempdir().expect("tempdir");
        let (redb, path) = (tmp.path().join("a.redb"), tmp.path().join("config.toml"));
        let write = |columns: &str| {
            std::fs::write(
                &path,
                format!("[settings]\nqueue_list_columns = {columns}\nqueue_layout = \"list\"\n"),
            )
            .expect("write");
        };
        write("[\"stars\", \"bpm\"]");
        let mut mgr = opened(&redb, &path);
        let own = QueueListColumns::Own(NameSet(vec!["stars".to_string(), "bpm".to_string()]));
        assert_eq!(mgr.get_player_settings().queue_list_columns, own);

        write("\"stars, artist\"");
        let problems = mgr.reload_from_toml().expect("reload");
        assert!(
            problems
                .iter()
                .any(|text| text.contains("queue_list_columns")),
            "{problems:?}"
        );
        assert_eq!(mgr.get_player_settings().queue_list_columns, own);
        assert_eq!(
            mgr.get_player_settings().queue_layout,
            crate::types::player_settings::QueueLayout::List
        );
    }

    /// The first frame is drawn with the settings the load brings a moment
    /// later, whatever config.toml says, whether nokkvi ran here before and
    /// however much of what it saved then still reads.
    #[test]
    fn a_launch_starts_on_the_settings_its_load_brings() {
        let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
        let as_toml = |live: &crate::types::player_settings::LivePlayerSettings| {
            let settings = TomlSettings::from_player_settings_with_existing(live, None);
            toml::Value::try_from(settings).expect("serialize")
        };
        let json = |saved: &UserSettings| serde_json::to_value(saved).expect("json");
        let before = {
            let mut saved = UserSettings::default();
            super::apply_toml_settings_to_internal(&TomlSettings::default(), &mut saved.player);
            saved.player.pane_layout = "row(60, main, queue)".to_string();
            saved.player.nav_view_button = false;
            json(&saved)
        };
        let with = |path: &str, value: serde_json::Value| {
            let mut saved = before.clone();
            *saved.pointer_mut(path).expect("a saved key") = value;
            saved
        };
        for (who, saved) in [
            ("nobody", None),
            ("an old look", Some(before.clone())),
            ("the new look", Some(json(&UserSettings::default()))),
            ("nothing that reads", Some("not settings".into())),
            ("no player that reads", Some(with("/player", 3.into()))),
            (
                "a newer nokkvi's mode",
                Some(with("/player/visualization_mode", "kaleidoscope".into())),
            ),
            (
                "a number past its range",
                Some(with("/player/fade_pause_ms", 99_999.into())),
            ),
        ] {
            for config in [
                None,
                Some("theme = \"svalbard\"\n"),
                Some("[settings]\nlight_mode = true\n"),
                Some(
                    "[settings]\npane_layout = 7\nqueue_show_index = \"x\"\nseek_step_secs = 12\n",
                ),
                Some("settings = 5\n"),
                Some("[settings\nlight_mode = true\n"),
            ] {
                let tmp = tempfile::tempdir().expect("tempdir");
                let (redb, path) = (tmp.path().join("a.redb"), tmp.path().join("config.toml"));
                if let Some(saved) = &saved {
                    StateStorage::new(redb.clone())
                        .and_then(|storage| {
                            storage.save(crate::services::storage_keys::USER_SETTINGS, saved)
                        })
                        .expect("save");
                }
                if let Some(config) = config {
                    std::fs::write(&path, config).expect("seed");
                }
                let first = super::startup_settings_at(&path, &redb);
                assert_eq!(redb.exists(), saved.is_some(), "no app.redb is made for it");
                if saved.is_some() {
                    let kept = StateStorage::new(redb.clone())
                        .and_then(|storage| {
                            storage.load::<serde_json::Value>(
                                crate::services::storage_keys::USER_SETTINGS,
                            )
                        })
                        .expect("load");
                    assert_eq!(kept, saved, "{who}: the first frame only reads");
                }
                let loaded = opened(&redb, &path).get_player_settings();
                assert_eq!(as_toml(&first), as_toml(&loaded), "{who}, {config:?}");
            }
        }
    }

    /// A config.toml saved mid-edit with a syntax error must leave the live
    /// settings alone. The hot-reload used to fall back to all-empty sections,
    /// which reset the live visualizer to defaults.
    #[test]
    fn reload_of_an_unparseable_config_keeps_the_current_settings() {
        let (mut mgr, _tmp) = manager();
        mgr.with_visualizer(|v| v.opacity = 0.4)
            .expect("with_visualizer");
        mgr.settings.player.seek_step_secs = 17;
        let visualizer_before = mgr.visualizer().clone();

        let result = mgr.apply_reloaded_sections(Err(anyhow::anyhow!(
            "Failed to parse config.toml: TOML parse error at line 3"
        )));

        assert!(result.is_err(), "the caller reports the failure");

        assert_eq!(
            *mgr.visualizer(),
            visualizer_before,
            "a failed reload must not reset the visualizer"
        );
        assert_eq!(mgr.settings.player.seek_step_secs, 17);
    }

    /// A `[visualizer]` section that parses as TOML but not as a
    /// `VisualizerConfig` (e.g. `opacity = "loud"`) also leaves the live
    /// visualizer alone; it used to read as an absent section and reset it.
    #[test]
    fn reload_with_a_malformed_visualizer_section_keeps_the_visualizer() {
        let (mut mgr, _tmp) = manager();
        mgr.with_visualizer(|v| v.opacity = 0.4)
            .expect("with_visualizer");
        let visualizer_before = mgr.visualizer().clone();

        let skipped = mgr
            .apply_reloaded_sections(Ok(TomlSections {
                malformed: vec![crate::services::toml_settings_io::TomlSection::Visualizer],
                ..TomlSections::default()
            }))
            .expect("the file parsed");

        assert_eq!(*mgr.visualizer(), visualizer_before);
        assert_eq!(
            skipped,
            vec!["[visualizer]"],
            "the caller is told which section kept its values"
        );
    }

    #[test]
    fn only_a_readable_file_without_settings_is_migrated() {
        use crate::services::toml_settings_io::TomlSection;

        assert!(super::needs_migration(&Ok(TomlSections::default())));
        assert!(!super::needs_migration(&Ok(TomlSections {
            settings: Some(crate::types::toml_settings::TomlSettings::default()),
            ..TomlSections::default()
        })));
        assert!(!super::needs_migration(&Ok(TomlSections {
            malformed: vec![TomlSection::Settings],
            ..TomlSections::default()
        })));
        assert!(!super::needs_migration(&Ok(TomlSections {
            rejected: vec!["[views] albums_ascending".into()],
            ..TomlSections::default()
        })));
        assert!(!super::needs_migration(&Err(anyhow::anyhow!("syntax"))));
    }

    /// The counterpart that stays: a file that parses but has no
    /// `[visualizer]` section resets the visualizer to defaults (deleting the
    /// section is how a user opts back into them).
    #[test]
    fn reload_without_a_visualizer_section_resets_it_to_defaults() {
        let (mut mgr, _tmp) = manager();
        mgr.with_visualizer(|v| v.opacity = 0.4)
            .expect("with_visualizer");

        let skipped = mgr
            .apply_reloaded_sections(Ok(TomlSections::default()))
            .expect("the file parsed");
        assert!(skipped.is_empty());

        assert_eq!(
            *mgr.visualizer(),
            crate::types::visualizer_config::VisualizerConfig::default()
        );
    }

    /// What a reload put in memory is what the next write is compared against
    /// (`loaded`): a key the reload brought in must not read as one the app
    /// changed, or a write over a later outside edit would put it back.
    #[test]
    fn a_reload_is_what_later_writes_are_compared_against() {
        let (mut mgr, _tmp) = manager();
        let before = mgr.loaded.lock().clone();
        assert_eq!(before.settings, None, "nothing loaded yet");

        mgr.apply_reloaded_sections(Ok(TomlSections {
            settings: Some(crate::types::toml_settings::TomlSettings {
                start_view: "Albums".to_string(),
                ..Default::default()
            }),
            ..TomlSections::default()
        }))
        .expect("the file parsed");

        let loaded = mgr.loaded.lock().clone();
        assert_eq!(loaded, mgr.section_images());
        assert_eq!(
            loaded
                .settings
                .as_ref()
                .and_then(|s| s.get("start_view"))
                .and_then(toml::Value::as_str),
            Some("Albums")
        );

        // A failed reload changes nothing, the images included.
        mgr.settings.player.seek_step_secs = 17;
        assert!(
            mgr.apply_reloaded_sections(Err(anyhow::anyhow!("parse error")))
                .is_err()
        );
        assert_eq!(*mgr.loaded.lock(), loaded);
    }

    /// After each write the manager keeps the section as it wrote it, so a
    /// key it wrote and someone then edited by hand is not "changed here" at
    /// the next write before the reload. Without that, the second write put
    /// the old value back over the hand edit (the bug the images exist for).
    #[test]
    fn a_write_keeps_its_image_so_a_later_hand_edit_of_that_key_stands() {
        use crate::types::{hotkey_config::HotkeyAction, sort_mode::SortMode};

        fn writing_manager(seed: &str) -> (SettingsManager, std::path::PathBuf, tempfile::TempDir) {
            let (mut mgr, tmp) = manager();
            let path = tmp.path().join("config.toml");
            std::fs::write(&path, seed).expect("seed");
            crate::utils::paths::record_loaded(&path, seed);
            mgr.skip_toml_writes = false;
            mgr.toml_path = Some(path.clone());
            mgr.note_loaded();
            (mgr, path, tmp)
        }
        fn hand_edit(path: &std::path::Path, from: &str, to: &str) {
            let text = std::fs::read_to_string(path).expect("read");
            assert!(text.contains(from), "{from:?} not in:\n{text}");
            std::fs::write(path, text.replace(from, to)).expect("hand edit");
        }
        let on_file = |path: &std::path::Path| std::fs::read_to_string(path).expect("read");
        let seed = "[settings]\nverbose_config = \"clean\"\n";

        // [settings]
        let (mut mgr, path, _tmp) = writing_manager(seed);
        mgr.set_pane_layout("row(50, main, queue)".to_string())
            .expect("write");
        hand_edit(&path, "row(50, main, queue)", "row(30, main, queue)");
        mgr.set_start_view("Albums").expect("write");
        let text = on_file(&path);
        assert!(
            text.contains("pane_layout = \"row(30, main, queue)\""),
            "{text}"
        );
        assert!(text.contains("start_view = \"Albums\""), "{text}");

        // [hotkeys]
        let (mut mgr, path, _tmp) = writing_manager(seed);
        let [first, second] = [HotkeyAction::ALL[0], HotkeyAction::ALL[1]];
        let combo =
            |text: &str| -> crate::types::hotkey_config::KeyCombo { text.parse().expect("combo") };
        let [written, by_hand, other] =
            ["Ctrl+Alt+F9", "Ctrl+Alt+F10", "Ctrl+Alt+F11"].map(|text| combo(text).to_string());
        mgr.set_hotkey_binding(first, combo("Ctrl+Alt+F9"))
            .expect("write");
        hand_edit(&path, &written, &by_hand);
        mgr.set_hotkey_binding(second, combo("Ctrl+Alt+F11"))
            .expect("write");
        let text = on_file(&path);
        assert!(
            text.contains(&format!("{} = \"{by_hand}\"", first.to_toml_key())),
            "{text}"
        );
        assert!(text.contains(&other), "{text}");

        // [views]
        let (mut mgr, path, _tmp) = writing_manager(seed);
        mgr.set_albums_prefs(SortMode::Name, true).expect("write");
        hand_edit(&path, "albums_sort = \"name\"", "albums_sort = \"random\"");
        mgr.set_songs_prefs(SortMode::Name, true).expect("write");
        let text = on_file(&path);
        assert!(text.contains("albums_sort = \"random\""), "{text}");
        assert!(text.contains("songs_sort = \"name\""), "{text}");

        // All three at once (the verbose_config toggle's flush).
        let (mut mgr, path, _tmp) = writing_manager(seed);
        mgr.settings.player.start_view = "Songs".to_string();
        mgr.write_all_toml_public().expect("write");
        hand_edit(&path, "start_view = \"Songs\"", "start_view = \"Artists\"");
        mgr.set_pane_layout("row(50, main, queue)".to_string())
            .expect("write");
        let text = on_file(&path);
        assert!(text.contains("start_view = \"Artists\""), "{text}");
        assert!(
            text.contains("pane_layout = \"row(50, main, queue)\""),
            "{text}"
        );

        // [visualizer]
        let (mut mgr, path, _tmp) = writing_manager(seed);
        mgr.with_visualizer(|v| v.opacity = 0.5).expect("set");
        mgr.write_visualizer_toml(None).expect("write");
        hand_edit(&path, "opacity = 0.5", "opacity = 0.25");
        mgr.with_visualizer(|v| v.bars.bar_spacing = 7.0)
            .expect("set");
        mgr.write_visualizer_toml(None).expect("write");
        let text = on_file(&path);
        assert!(text.contains("opacity = 0.25"), "{text}");
        assert!(text.contains("bar_spacing = 7"), "{text}");
    }

    /// One visualizer save writes every key the setter changed: Monstercat
    /// turns Waves off, and config.toml must say both, since it wins on
    /// reload.
    #[test]
    fn a_visualizer_save_writes_the_exclusive_partner_too() {
        use crate::{
            services::settings_tables::dispatch_visualizer_tab_setting,
            types::{setting_value::SettingValue, visualizer_config::keys},
        };
        let (mut mgr, tmp) = manager();
        let path = tmp.path().join("config.toml");
        let seed = "[visualizer]\nwaves = true\n";
        std::fs::write(&path, seed).expect("seed");
        crate::utils::paths::record_loaded(&path, seed);
        mgr.skip_toml_writes = false;
        mgr.toml_path = Some(path.clone());
        mgr.with_visualizer(|v| v.waves = true).expect("set");
        mgr.note_loaded();

        let monstercat = SettingValue::Float {
            val: 2.0,
            min: 0.0,
            max: 10.0,
            step: 0.1,
            unit: "",
        };
        dispatch_visualizer_tab_setting(keys::MONSTERCAT, monstercat, &mut mgr)
            .expect("claimed")
            .expect("set");
        mgr.write_visualizer_toml(None).expect("write");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.contains("monstercat = 2.0"), "{text}");
        assert!(!text.contains("waves = true"), "{text}");
    }

    /// A reset whose write fails changes nothing, memory included, so a
    /// reload can't bring the old values back behind a reset that seemed to
    /// land.
    #[test]
    fn a_reset_that_cannot_be_written_changes_nothing() {
        let (mut mgr, tmp) = manager();
        let path = tmp.path().join("config.toml");
        std::fs::write(&path, "[visualizer\nbroken").expect("seed");
        mgr.skip_toml_writes = false;
        mgr.toml_path = Some(path);
        mgr.with_visualizer(|v| v.opacity = 0.5).expect("set");
        assert!(mgr.reset_visualizer().is_err());
        assert!((mgr.visualizer().opacity - 0.5).abs() < f32::EPSILON);
    }
}
