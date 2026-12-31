//! Playback tab setting entries.
//!
//! Contains eleven sections: Transitions (crossfade), Fading (smooth track
//! starts + pause/resume/stop transport fades + the M8 content-aware overlap
//! knobs — skip-silence, gap/overlap trim, bar-snap), Volume Normalization
//! (mode dropdown + AGC target knob + ReplayGain knobs), Streaming Quality
//! (stream format + max bitrate, then a read-only row for what nokkvi's
//! player row on the server forces, only while it forces something),
//! Scrobbling, Radio Scrobbling, UI Sounds (their volume), Notifications (song change), Rating
//! Reminder (enable + conditional timing/percentage), Playlists, and Discord. Flat
//! rows come from `define_settings!` via `build_playback_tab_settings_items`.
//! The conditional AGC target-level knob, the four ReplayGain knobs (only
//! shown in RG modes), the Rating Reminder timing/percentage rows (only shown
//! when the reminder is enabled / in percentage mode), and the
//! `default_playlist_name` dialog sentinel row stay hand-written so the
//! conditional logic and the picker dialog construction live next to the rows
//! they gate. The three fade duration rows follow the same
//! take-unconditionally-push-conditionally convention (shown only while
//! their enable / skip mode is on).

// See `items_general.rs` for why the data struct lives in the data crate.
pub(crate) use nokkvi_data::types::settings_data::PlaybackSettingsData;
use nokkvi_data::{
    services::{
        radio_scrobble::source::CredSource,
        settings_tables::playback::build_playback_tab_settings_items,
    },
    types::player_settings::{NormalizationLevel, REPLAY_GAIN_DB_MAX, REPLAY_GAIN_DB_MIN},
};

use super::{
    items::{ActivateKind, MacroRows, SettingItem, SettingMeta, SettingsEntry},
    sentinel::SentinelKind,
};

/// Status value for a radio-scrobble credential row. Config.toml is the GUI
/// write target, so Config/Redb read as "Saved"; an env var overrides config,
/// so it's called out (review #2).
fn radio_cred_value(source: CredSource) -> &'static str {
    match source {
        CredSource::Unset => "Not set · Enter to set",
        CredSource::Redb | CredSource::Config => "Saved · Enter to replace",
        CredSource::Env => "Set via env var (overrides config.toml)",
    }
}

/// Build settings entries for the Playback tab.
pub(crate) fn build_playback_items(data: &PlaybackSettingsData) -> Vec<SettingsEntry> {
    const TRANSITIONS: &str = "assets/icons/audio-waveform.svg";
    const FADING: &str = "assets/icons/blend.svg";
    const NORMALIZATION: &str = "assets/icons/sliders-vertical.svg";
    const STREAMING: &str = "assets/icons/globe.svg";
    const SCR: &str = "assets/icons/radio-tower.svg";
    const CHECK: &str = "assets/icons/check.svg";
    const LOGOUT: &str = "assets/icons/log-out.svg";
    const BELL: &str = "assets/icons/bell.svg";
    const SOUNDS: &str = "assets/icons/volume-2.svg";
    const REMIND: &str = "assets/icons/star.svg";
    const LIST: &str = "assets/icons/list-music.svg";
    const DISCORD: &str = "assets/icons/monitor.svg";

    // Status-aware values for the radio-scrobble action rows so the user can
    // see what's configured (and from which source) at a glance.
    let lb_token_val = radio_cred_value(data.listenbrainz_source);
    let lf_creds_val = radio_cred_value(data.lastfm_credentials_source);
    let lf_connect_val = if data.lastfm_username.is_empty() {
        "Not connected · Enter to connect".to_string()
    } else {
        format!("Connected as {} · Enter to reconnect", data.lastfm_username)
    };

    let mut macro_rows = MacroRows::new(build_playback_tab_settings_items(data));

    let mut items: Vec<SettingsEntry> = vec![
        // --- Transitions ---
        SettingsEntry::Header {
            label: "Transitions",
            icon: TRANSITIONS,
        },
        macro_rows.take("general.crossfade_enabled"),
        macro_rows.take("general.lyrics_mode"),
        macro_rows.take("general.lyrics_fetch_online"),
        macro_rows.take("general.lyrics_backdrop_blur"),
        macro_rows.take("general.lyrics_word_highlight"),
        macro_rows.take("general.lyrics_alignment"),
        macro_rows.take("general.lyrics_text_size"),
        macro_rows.take("general.lyrics_other_lines"),
        macro_rows.take("general.crossfade_duration"),
        macro_rows.take("general.crossfade_curve"),
        macro_rows.take("general.crossfade_min_track"),
        macro_rows.take("general.crossfade_album_gapless"),
        macro_rows.take("general.bit_perfect"),
        macro_rows.take("general.rewind_on_previous"),
        macro_rows.take("general.autoplay_enabled"),
        macro_rows.take("general.skip_low_rated"),
        // --- Fading ---
        SettingsEntry::Header {
            label: "Fading",
            icon: FADING,
        },
        macro_rows.take("general.smooth_track_starts"),
        macro_rows.take("general.fade_on_pause"),
    ];

    // Each fade duration knob only matters while its enable is on. Taken
    // unconditionally, pushed conditionally — same convention as the Rating
    // Reminder timing rows, so `finish()` stays data-independent.
    let pause_ms_row = macro_rows.take("general.fade_pause_ms");
    if data.fade_on_pause {
        items.push(pause_ms_row);
    }
    items.push(macro_rows.take("general.fade_on_stop"));
    let stop_ms_row = macro_rows.take("general.fade_stop_ms");
    if data.fade_on_stop {
        items.push(stop_ms_row);
    }
    // The skip-fade duration knob only matters while a skip-fade mode is
    // selected — same take-unconditionally-push-conditionally convention.
    // Matched positively against the two real modes (not `!= "Off"`) so the
    // test-default sentinel data keeps the row gated off too.
    items.push(macro_rows.take("general.fade_on_skip"));
    let skip_secs_row = macro_rows.take("general.fade_skip_secs");
    if matches!(data.fade_on_skip.as_ref(), "Boundary Fade" | "Crossfade") {
        items.push(skip_secs_row);
    }
    items.push(macro_rows.take("general.fade_radio_transitions"));
    // M8 content-aware overlap knobs close out the Fading section.
    items.push(macro_rows.take("general.skip_silence"));
    items.push(macro_rows.take("general.crossfade_offset"));
    items.push(macro_rows.take("general.crossfade_bar_snap"));

    items.extend([
        // --- Volume Normalization ---
        SettingsEntry::Header {
            label: "Volume Normalization",
            icon: NORMALIZATION,
        },
        macro_rows.take("general.volume_normalization"),
    ]);

    // AGC-only knob: target loudness applies only when AGC is selected.
    if data.volume_normalization.as_ref() == "AGC" {
        items.push(SettingItem::enum_val(
            SettingMeta::new(
                "general.normalization_level",
                "AGC Target Level",
                "Volume Normalization",
            )
            .with_subtitle("Quiet (headroom) · Normal · Loud (boost)"),
            data.normalization_level.as_ref(),
            "Normal",
            NormalizationLevel::LABELS.to_vec(),
        ));
    }

    // ReplayGain-only knobs: appear when either RG mode is selected.
    let is_rg = matches!(
        data.volume_normalization.as_ref(),
        "ReplayGain (Track)" | "ReplayGain (Album)"
    );
    if is_rg {
        items.push(SettingItem::int(
            SettingMeta::new(
                "general.replay_gain_preamp_db",
                "ReplayGain Pre-amp",
                "Volume Normalization",
            )
            .with_subtitle(
                "Boost on top of the tag value · 0 dB matches reference, +6 is typical \
                 for modern listeners",
            ),
            data.replay_gain_preamp_db,
            0,
            REPLAY_GAIN_DB_MIN as i64,
            REPLAY_GAIN_DB_MAX as i64,
            1,
            "dB",
        ));
        items.push(SettingItem::int(
            SettingMeta::new(
                "general.replay_gain_fallback_db",
                "Untagged Track Fallback",
                "Volume Normalization",
            )
            .with_subtitle(
                "dB applied when a track has no ReplayGain tags · ignored if Use AGC \
                 for Untagged is on",
            ),
            data.replay_gain_fallback_db,
            0,
            REPLAY_GAIN_DB_MIN as i64,
            REPLAY_GAIN_DB_MAX as i64,
            1,
            "dB",
        ));
        items.push(SettingItem::bool_val(
            SettingMeta::new(
                "general.replay_gain_fallback_to_agc",
                "Use AGC for Untagged Tracks",
                "Volume Normalization",
            )
            .with_subtitle("Falls through to real-time AGC when a track has no ReplayGain tags"),
            data.replay_gain_fallback_to_agc,
            false,
        ));
        items.push(SettingItem::bool_val(
            SettingMeta::new(
                "general.replay_gain_prevent_clipping",
                "Prevent Clipping",
                "Volume Normalization",
            )
            .with_subtitle("Clamp gain so track peak × gain ≤ 1.0"),
            data.replay_gain_prevent_clipping,
            true,
        ));
    }

    items.extend([
        // --- Streaming Quality ---
        // Max Bitrate shows whatever the format: its subtitle says it is
        // used only when the format isn't Original.
        SettingsEntry::Header {
            label: "Streaming Quality",
            icon: STREAMING,
        },
        macro_rows.take("general.stream_format"),
        macro_rows.take("general.stream_max_bitrate"),
    ]);

    // What nokkvi's own player row on the server forces (a transcoding, a
    // max bit rate) beats the two rows above for every stream: say so,
    // read-only, only while it forces something. nokkvi never writes the
    // row; the subtitle says where to change it.
    if let Some(found) = &data.server_player_override {
        items.push(SettingItem::text(
            SettingMeta::new(
                "general.server_player_override",
                "Set by Your Server",
                "Streaming Quality",
            )
            .with_subtitle(found.description()),
            &found.summary(),
            "",
        ));
    }

    items.extend([
        // --- Scrobbling ---
        SettingsEntry::Header {
            label: "Scrobbling",
            icon: SCR,
        },
        macro_rows.take("general.scrobbling_enabled"),
        macro_rows.take("general.scrobble_threshold"),
        macro_rows.take("general.keep_listening_time"),
        // --- Radio Scrobbling (direct to ListenBrainz) ---
        SettingsEntry::Header {
            label: "Radio Scrobbling",
            icon: SCR,
        },
        macro_rows.take("general.radio_scrobbling_enabled"),
        macro_rows.take("general.radio_scrobble_threshold_secs"),
        macro_rows.take("general.radio_now_playing_enabled"),
        SettingItem::text_with_icon(
            SettingMeta::new(
                SentinelKind::SetListenBrainzToken.to_key(),
                "ListenBrainz Token",
                "Radio Scrobbling",
            )
            .with_subtitle(
                "Paste your token from listenbrainz.org/settings (empty to disconnect). \
                 Saved to config.toml's [radio_scrobble] (plaintext, like navidrome.toml); a \
                 $NOKKVI_RADIO_LISTENBRAINZ_TOKEN env var overrides it. It sends radio plays \
                 (library scrobbling uses Navidrome's keys) and lets History show your \
                 ListenBrainz plays.",
            ),
            lb_token_val,
            "",
            SCR,
        ),
        SettingItem::text_with_icon(
            SettingMeta::new(
                SentinelKind::VerifyListenBrainz.to_key(),
                "Verify ListenBrainz",
                "Radio Scrobbling",
            )
            .with_subtitle("Check the saved token and show your username."),
            "Press Enter to verify",
            "",
            CHECK,
        ),
        SettingItem::text_with_icon(
            SettingMeta::new(
                SentinelKind::SetLastfmCredentials.to_key(),
                "Last.fm API Credentials",
                "Radio Scrobbling",
            )
            .with_subtitle(
                "Enter your Last.fm app API key + secret (from last.fm/api). Saved to \
                 config.toml's [radio_scrobble] (plaintext); the $NOKKVI_RADIO_LASTFM_API_KEY/SECRET \
                 env vars override them. Radio only — library scrobbling uses Navidrome's keys.",
            ),
            lf_creds_val,
            "",
            SCR,
        ),
        SettingItem::text_with_icon(
            SettingMeta::new(
                SentinelKind::ConnectLastfm.to_key(),
                "Connect Last.fm",
                "Radio Scrobbling",
            )
            .with_subtitle("Authorize nokkvi in your browser to link your Last.fm account."),
            lf_connect_val.as_str(),
            "",
            CHECK,
        ),
        SettingItem::text_with_icon(
            SettingMeta::new(
                SentinelKind::DisconnectLastfm.to_key(),
                "Disconnect Last.fm",
                "Radio Scrobbling",
            )
            .with_subtitle("Clear the stored Last.fm session."),
            "Press Enter to disconnect",
            "",
            LOGOUT,
        ),
        // --- UI Sounds ---
        SettingsEntry::Header {
            label: "UI Sounds",
            icon: SOUNDS,
        },
        macro_rows.take("general.sfx_volume"),
        // --- Notifications ---
        SettingsEntry::Header {
            label: "Notifications",
            icon: BELL,
        },
        macro_rows.take("general.song_change_notification"),
        // --- Rating Reminder ---
        SettingsEntry::Header {
            label: "Rating Reminder",
            icon: REMIND,
        },
        macro_rows.take("general.rating_reminder_enabled"),
        macro_rows.take("general.rating_change_notification_enabled"),
        macro_rows.take("general.love_change_notification_enabled"),
    ]);

    // The timing controls only matter once the reminder is enabled; the
    // percentage knob is further gated to the percentage trigger. The two
    // rows are taken unconditionally and pushed conditionally so `finish()`
    // can assert full consumption regardless of data — rows not pushed just
    // drop, emitting the same UI as before.
    let trigger_row = macro_rows.take("general.rating_reminder_trigger");
    let percent_row = macro_rows.take("general.rating_reminder_percent");
    if data.rating_reminder_enabled {
        items.push(trigger_row);
        if data.rating_reminder_trigger.as_ref() == "Percentage Played" {
            items.push(percent_row);
        }
    }

    items.extend([
        // --- Playlists ---
        SettingsEntry::Header {
            label: "Playlists",
            icon: LIST,
        },
        macro_rows.take("general.quick_add_to_playlist"),
        // `general.default_playlist_name` opens a picker dialog (sentinel
        // path); kept hand-written so the empty/Not-set fallback lives at
        // the row construction site.
        SettingItem::text(
            SettingMeta::new(
                "general.default_playlist_name",
                "Default Playlist",
                "Playlists",
            )
            .with_subtitle(
                "Click to choose a playlist · also settable from the Playlists header \
                     chip or right-click menu",
            ),
            if data.default_playlist_name.is_empty() {
                "Not set"
            } else {
                data.default_playlist_name.as_ref()
            },
            "Not set",
        )
        .with_enter_hint()
        .with_activate(ActivateKind::PlaylistPicker),
        macro_rows.take("general.queue_show_default_playlist"),
        // --- Discord ---
        SettingsEntry::Header {
            label: "Discord",
            icon: DISCORD,
        },
        macro_rows.take("general.discord_presence"),
        // Opens the free-text input dialog, like the Local Music Path row.
        macro_rows
            .take("general.discord_app_id")
            .with_enter_hint()
            .with_activate(ActivateKind::TextInputDialog),
    ]);

    macro_rows.finish();
    items
}
