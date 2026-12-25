//! The look the settings choose, written to the theme atomics in one place.
//!
//! The views draw from the atomics, not from `Nokkvi.settings`, so every
//! settings load goes through [`apply_settings_look`]
//! (`handle_player_settings_loaded`), and so does the launch, before the
//! window opens: the static initializers in `ui_mode.rs` are only what a
//! process holds before either, and a launch that lands on the login screen
//! loads no settings. It drew square corners and the old row density there
//! until the first login (until 2026-12-12).
//!
//! Light mode is not here: it comes from config.toml's own key
//! (`theme_config::load_light_mode_from_config`).

use nokkvi_data::types::player_settings::{
    AUTOHIDE_TOOLBAR_HEIGHT_MAX, AUTOHIDE_TOOLBAR_HEIGHT_MIN, LivePlayerSettings,
};

/// Put every look flag `settings` holds on the theme atomics.
pub(crate) fn apply_settings_look(settings: &LivePlayerSettings) {
    super::set_rounded_mode(settings.rounded_mode);
    super::set_nav_layout(settings.nav_layout);
    super::set_nav_display_mode(settings.nav_display_mode);
    super::set_track_info_display(settings.track_info_display);
    super::set_slot_row_height(settings.slot_row_height);
    super::set_opacity_gradient(settings.opacity_gradient);
    super::set_slot_text_links(settings.slot_text_links);
    super::set_scrollbar_visibility(settings.scrollbar_visibility);
    super::set_icon_set(settings.icon_set);
    super::set_horizontal_volume(settings.horizontal_volume);

    super::set_autohide_toolbar(settings.autohide_toolbar);
    // Clamped on load too: a hand-edited config.toml could hold an
    // out-of-range value that would wrap on the u8 cast (256 → 0, an
    // invisible, unhittable strip). The setter clamps on write; this guards
    // the read path.
    super::set_autohide_toolbar_height_px(
        settings
            .autohide_toolbar_height
            .clamp(AUTOHIDE_TOOLBAR_HEIGHT_MIN, AUTOHIDE_TOOLBAR_HEIGHT_MAX) as u8,
    );
    super::set_autohide_toolbar_grip(settings.autohide_toolbar_grip);
    super::set_autohide_collapsed_appearance(settings.autohide_collapsed_appearance);
    super::set_toolbar_style(settings.toolbar_style);

    super::set_mini_player_show_volume(settings.mini_player_show_volume);
    super::set_mini_player_show_modes(settings.mini_player_show_modes);
    super::set_mini_player_show_artwork(settings.mini_player_show_artwork);
    // The player's style is the app's to say (`Nokkvi::sync_player_style`): a
    // pane of the layout that holds the player comes before the pick.
    super::set_seekbar_style(settings.seekbar_style);
    super::set_mini_player_seekbar_style(settings.mini_player_seekbar_style);

    super::set_font_family(settings.font_family.clone());

    super::set_strip_show_title(settings.strip_show_title);
    super::set_strip_show_artist(settings.strip_show_artist);
    super::set_strip_show_album(settings.strip_show_album);
    super::set_strip_show_format_info(settings.strip_show_format_info);
    super::set_strip_merged_mode(settings.strip_merged_mode);
    super::set_strip_click_action(settings.strip_click_action);
    super::set_strip_show_labels(settings.strip_show_labels);
    super::set_strip_separator(settings.strip_separator);

    super::set_albums_artwork_overlay(settings.albums_artwork_overlay);
    super::set_artists_artwork_overlay(settings.artists_artwork_overlay);
    super::set_songs_artwork_overlay(settings.songs_artwork_overlay);
    super::set_playlists_artwork_overlay(settings.playlists_artwork_overlay);

    super::set_artwork_column_mode(settings.artwork_column_mode);
    super::set_artwork_column_stretch_fit(settings.artwork_column_stretch_fit);
    super::set_artwork_cover(settings.artwork_cover);
    super::set_cover_pane_fit(settings.cover_pane_fit);
    super::set_theater_cover_fit(settings.theater_cover_fit);
    super::set_cover_extend_edges(settings.cover_extend_edges);
    super::set_track_artwork(settings.track_artwork);
    super::set_artwork_column_width_pct(settings.artwork_column_width_pct);
    super::set_artwork_auto_max_pct(settings.artwork_auto_max_pct);
    super::set_artwork_vertical_height_pct(settings.artwork_vertical_height_pct);
}
