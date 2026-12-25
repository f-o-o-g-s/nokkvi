//! Chrome-math regression tests for the redesign branch's new
//! `TrackInfoDisplay` × `NavLayout` matrix.
//!
//! `chrome_height_with_header(false)` (`src/widgets/slot_list.rs`) is the single
//! source of truth driving the slot-count math in every page view. Six of
//! its fan-outs depend on the active strip mode and nav layout, and an
//! off-by-one in any of them silently drops a partial slot at the bottom
//! of the list. The matrix below pins every combination so future agents
//! adding a new mode or layout fail loudly instead of silently shifting
//! one row by one pixel.
//!
//! Tests acquire `crate::theme::THEME_MODE_LOCK` to serialize against
//! other tests that mutate `UI_MODE` atomics, and restore the original
//! atomics on exit.
//!
//! Also pins `Nokkvi::mini_player_artwork`: in `MiniPlayer` mode the
//! resolver returns the cached large-artwork handle; in every other
//! `TrackInfoDisplay` mode it short-circuits to `None` (so other strip
//! modes don't pay the per-frame queue walk).
//!
//! And the lowered layout's geometry: the top chrome docked over the list
//! (`top_chrome_height`, `Nokkvi::artwork_bleed`), the full-height artwork
//! column beside it, and the bottom chrome (the toast strip, the bottom-band
//! visualizer and its boat) that follows the lowered bar.

use nokkvi_data::types::player_settings::{
    ArtworkColumnMode, NavLayout, RoundedMode, TrackInfoDisplay,
};

use crate::{
    test_helpers::{make_queue_song, test_app},
    theme::{
        THEME_MODE_LOCK, artwork_column_mode, is_rounded_for_player, is_rounded_mode, nav_layout,
        rounded_mode, set_artwork_column_mode, set_nav_layout, set_rounded_mode, set_strip_or_mini,
        track_info_display,
    },
    widgets::{
        player_bar::player_bar_height,
        slot_list::{chrome_height_with_header, top_chrome_height, view_header_chrome},
        track_info_strip::STRIP_HEIGHT_WITH_SEPARATOR,
    },
};

/// Snapshot relevant UI_MODE atomics so a test that mutates them leaves
/// the global state exactly as it found it — neighboring tests in the
/// same binary read the baseline.
struct UiModeGuard {
    saved_tid: TrackInfoDisplay,
    saved_nav: NavLayout,
    saved_rounded: RoundedMode,
    saved_artwork: ArtworkColumnMode,
}

impl UiModeGuard {
    fn snapshot() -> Self {
        Self {
            saved_tid: track_info_display(),
            saved_nav: nav_layout(),
            saved_rounded: rounded_mode(),
            saved_artwork: artwork_column_mode(),
        }
    }
}

impl Drop for UiModeGuard {
    fn drop(&mut self) {
        set_strip_or_mini(self.saved_tid);
        set_nav_layout(self.saved_nav);
        set_rounded_mode(self.saved_rounded);
        set_artwork_column_mode(self.saved_artwork);
    }
}

/// The chrome docked above the page: the top nav bar plus the strip row.
fn expected_top_chrome(tid: TrackInfoDisplay, layout: NavLayout) -> f32 {
    let nav = match layout {
        NavLayout::Top => crate::theme::nav_bar_height(),
        NavLayout::Side | NavLayout::None => 0.0,
    };
    let strip = match (tid, layout) {
        (TrackInfoDisplay::TopBarUnder, NavLayout::Top)
        | (
            TrackInfoDisplay::TopBar | TrackInfoDisplay::TopBarUnder,
            NavLayout::Side | NavLayout::None,
        ) => STRIP_HEIGHT_WITH_SEPARATOR,
        _ => 0.0,
    };
    nav + strip
}

fn expected_chrome(tid: TrackInfoDisplay, layout: NavLayout) -> f32 {
    let player = if matches!(
        tid,
        TrackInfoDisplay::PlayerBar | TrackInfoDisplay::PlayerBarAbove
    ) {
        // Base + 1 px top separator + strip-with-its-own-separator, whichever
        // edge of the control row the strip docks on.
        72.0 + 1.0 + STRIP_HEIGHT_WITH_SEPARATOR
    } else if tid == TrackInfoDisplay::MiniPlayer {
        // MiniPlayer is the capsule layout: 1px separator + capsule scrub (20) +
        // 1px separator + artwork content row (56) = 78 — taller than the base.
        78.0
    } else {
        72.0
    };
    expected_top_chrome(tid, layout) + player + view_header_chrome()
}

const LAYOUTS: [NavLayout; 3] = [NavLayout::Top, NavLayout::Side, NavLayout::None];

const MODES: [TrackInfoDisplay; 6] = [
    TrackInfoDisplay::Off,
    TrackInfoDisplay::PlayerBar,
    TrackInfoDisplay::PlayerBarAbove,
    TrackInfoDisplay::TopBar,
    TrackInfoDisplay::TopBarUnder,
    TrackInfoDisplay::MiniPlayer,
];

#[test]
fn chrome_matrix_flat_mode_pins_every_combination() {
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    set_rounded_mode(RoundedMode::Off);

    for layout in LAYOUTS {
        for mode in MODES {
            set_nav_layout(layout);
            set_strip_or_mini(mode);
            let got = chrome_height_with_header(false);
            let expected = expected_chrome(mode, layout);
            assert!(
                (got - expected).abs() < f32::EPSILON,
                "chrome drifted at ({mode:?}, {layout:?}): got {got}, expected {expected}",
            );
        }
    }
}

#[test]
fn top_chrome_matrix_pins_every_combination() {
    // `top_chrome_height()` pads the content clear of the nav bar and the
    // strip row, and beside the lowered artwork it is the list's top band
    // under that docked chrome. The slot-count chrome is built on it.
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();

    for rounded in [RoundedMode::Off, RoundedMode::On] {
        set_rounded_mode(rounded);
        for layout in LAYOUTS {
            for mode in MODES {
                set_nav_layout(layout);
                set_strip_or_mini(mode);
                let got = top_chrome_height();
                let expected = expected_top_chrome(mode, layout);
                assert!(
                    (got - expected).abs() < f32::EPSILON,
                    "top chrome drifted at ({mode:?}, {layout:?}, {rounded:?}): got {got}, \
                     expected {expected}",
                );
            }
        }
    }
}

#[test]
fn chrome_matrix_rounded_mode_swaps_nav_height_only() {
    // Rounded mode adds 12 px of padding around the nav-bar pill — every
    // other component is mode-invariant. Pinning the delta here catches
    // a future agent extending nav_bar_height with extra mode-conditional
    // chrome without updating the slot-count math.
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();

    set_nav_layout(NavLayout::Top);
    set_strip_or_mini(TrackInfoDisplay::Off);

    set_rounded_mode(RoundedMode::On);
    let rounded = chrome_height_with_header(false);

    set_rounded_mode(RoundedMode::Off);
    let flat = chrome_height_with_header(false);

    assert!(
        (rounded - flat - 12.0).abs() < f32::EPSILON,
        "rounded-vs-flat chrome delta drifted: rounded={rounded}, flat={flat}",
    );

    // PlayerOnly mode rounds the bottom playback chrome but leaves the
    // nav bar (and the rest of the UI) flat. Chrome height must match
    // the fully-flat baseline, not the fully-rounded one.
    set_rounded_mode(RoundedMode::PlayerOnly);
    let player_only = chrome_height_with_header(false);
    assert!(
        (player_only - flat).abs() < f32::EPSILON,
        "PlayerOnly must leave nav-bar height flat: got {player_only}, expected {flat}",
    );
}

#[test]
fn rounded_predicates_split_global_from_player_scope() {
    // Pin the contract that distinguishes the three rounded modes: `On`
    // rounds everything, `PlayerOnly` rounds only the bottom playback
    // chrome, `Off` rounds nothing. Future agents adding a new mode here
    // fail loudly instead of silently rewiring one predicate.
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();

    set_rounded_mode(RoundedMode::Off);
    assert!(!is_rounded_mode());
    assert!(!is_rounded_for_player());

    set_rounded_mode(RoundedMode::On);
    assert!(is_rounded_mode());
    assert!(is_rounded_for_player());

    set_rounded_mode(RoundedMode::PlayerOnly);
    assert!(
        !is_rounded_mode(),
        "global rounded must be false in PlayerOnly"
    );
    assert!(
        is_rounded_for_player(),
        "player-scope rounded must be true in PlayerOnly",
    );
}

#[test]
fn top_bar_under_strip_only_adds_height_in_top_nav() {
    // TopBarUnder is a Top-nav-only feature: in Side/None layouts it
    // falls through to the same above-content position as TopBar (so the
    // chrome height stays equal to TopBar's). In Top-nav layout it adds
    // its own row beneath the nav bar.
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    set_rounded_mode(RoundedMode::Off);

    set_nav_layout(NavLayout::Top);
    set_strip_or_mini(TrackInfoDisplay::Off);
    let top_off = chrome_height_with_header(false);
    set_strip_or_mini(TrackInfoDisplay::TopBarUnder);
    let top_under = chrome_height_with_header(false);
    assert!(
        (top_under - top_off - STRIP_HEIGHT_WITH_SEPARATOR).abs() < f32::EPSILON,
        "TopBarUnder in top-nav must add STRIP_HEIGHT_WITH_SEPARATOR; got delta {}",
        top_under - top_off,
    );

    set_nav_layout(NavLayout::Side);
    set_strip_or_mini(TrackInfoDisplay::TopBar);
    let side_top_bar = chrome_height_with_header(false);
    set_strip_or_mini(TrackInfoDisplay::TopBarUnder);
    let side_top_under = chrome_height_with_header(false);
    assert!(
        (side_top_bar - side_top_under).abs() < f32::EPSILON,
        "TopBar and TopBarUnder must have identical chrome in side-nav (both render above content)",
    );
}

#[test]
fn player_bar_strip_adds_top_separator_plus_strip_with_separator() {
    // Pins the fix from `fix(player-bar): use STRIP_HEIGHT_WITH_SEPARATOR
    // + drop -1px fudge` — switching from `Off` to `PlayerBar` must grow
    // player_bar_height() by 1 (top separator) + STRIP_HEIGHT_WITH_SEPARATOR.
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    set_strip_or_mini(TrackInfoDisplay::Off);
    let off = player_bar_height();
    set_strip_or_mini(TrackInfoDisplay::PlayerBar);
    let on = player_bar_height();
    let expected = 1.0 + STRIP_HEIGHT_WITH_SEPARATOR;
    assert!(
        (on - off - expected).abs() < f32::EPSILON,
        "PlayerBar strip delta drifted: got {} expected {expected}",
        on - off,
    );
}

#[test]
fn player_bar_above_strip_reserves_the_same_height_as_player_bar() {
    // The strip above the controls is the same three rows in another order:
    // `column![top_separator(1), strip(STRIP_HEIGHT), separator(1), main_row]`
    // against PlayerBar's `column![top_separator(1), main_row, separator(1),
    // strip(STRIP_HEIGHT)]`. The top chrome stays as it is in Off.
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    set_strip_or_mini(TrackInfoDisplay::Off);
    let off = player_bar_height();
    let off_top = top_chrome_height();
    set_strip_or_mini(TrackInfoDisplay::PlayerBarAbove);
    let above = player_bar_height();
    let expected = 1.0 + STRIP_HEIGHT_WITH_SEPARATOR;
    assert!(
        (above - off - expected).abs() < f32::EPSILON,
        "PlayerBarAbove strip delta drifted: got {} expected {expected}",
        above - off,
    );
    assert!(
        (top_chrome_height() - off_top).abs() < f32::EPSILON,
        "PlayerBarAbove must leave the top chrome alone",
    );
}

// ---------------------------------------------------------------------------
// MiniPlayer artwork resolver — pins that `Nokkvi::mini_player_artwork`
// is gated on `TrackInfoDisplay::MiniPlayer` and short-circuits to None
// in every other mode.

#[test]
fn mini_player_artwork_only_when_mini_player_mode_active() {
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();

    let mut app = test_app();
    let song_id = "s1";
    let song = make_queue_song(song_id, "T", "A", "Alb");
    let album_id = song.album_id.clone();
    app.scrobble.tracked_song_id = Some(song_id.to_string());
    app.library.queue_songs.push(song);
    let handle = iced::widget::image::Handle::from_bytes(vec![0u8; 64]);
    app.artwork.large_artwork.put(album_id, handle);

    // Mini-player mode: resolver returns the cached handle.
    set_strip_or_mini(TrackInfoDisplay::MiniPlayer);
    assert!(
        app.mini_player_artwork().is_some(),
        "MiniPlayer mode must surface the cached large artwork",
    );

    // Every other strip mode short-circuits before walking the queue.
    for mode in [
        TrackInfoDisplay::Off,
        TrackInfoDisplay::PlayerBar,
        TrackInfoDisplay::PlayerBarAbove,
        TrackInfoDisplay::TopBar,
        TrackInfoDisplay::TopBarUnder,
    ] {
        set_strip_or_mini(mode);
        assert!(
            app.mini_player_artwork().is_none(),
            "{mode:?}: mini-player artwork must be gated on TrackInfoDisplay::MiniPlayer",
        );
    }
}

#[test]
fn mini_player_artwork_none_without_current_song() {
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    set_strip_or_mini(TrackInfoDisplay::MiniPlayer);

    let app = test_app();
    assert!(
        app.scrobble.tracked_song_id.is_none(),
        "test_app baseline has no current song",
    );
    assert!(
        app.mini_player_artwork().is_none(),
        "no current song => resolver returns None even in MiniPlayer mode",
    );
}

#[test]
fn mini_player_artwork_uses_playing_radio_station_art() {
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    set_strip_or_mini(TrackInfoDisplay::MiniPlayer);

    let mut app = test_app();
    app.active_playback = crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
        station: nokkvi_data::types::radio_station::RadioStation {
            id: "st1".into(),
            name: "Groove".into(),
            stream_url: "http://s".into(),
            home_page_url: None,
            cover_art: None,
        },
        icy_artist: None,
        icy_title: None,
        icy_url: None,
    });

    // No cached art yet → None (player bar falls back to the tower glyph).
    assert!(
        app.mini_player_artwork().is_none(),
        "no cached radio art yet => None",
    );

    // Once the station's thumbnail is cached, the player bar surfaces it.
    app.artwork.radio_art.put(
        "st1".into(),
        iced::widget::image::Handle::from_bytes(vec![0u8; 64]),
    );
    assert!(
        app.mini_player_artwork().is_some(),
        "player bar must show the playing station's cached art",
    );
}

#[test]
fn side_nav_inset_follows_the_drawn_sidebar() {
    // The toast strip and the bottom-band visualizer start at this x. In
    // side-nav mode the sidebar runs the full window height on Home, so an
    // inset of 0 there paints the toast over the bottom tabs.
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    let mut app = test_app();
    app.screen = crate::Screen::Home;

    for rounded in [RoundedMode::Off, RoundedMode::On] {
        set_rounded_mode(rounded);
        set_nav_layout(NavLayout::Side);
        let sidebar = crate::widgets::side_nav_bar::side_nav_total_width();
        assert!(
            (app.side_nav_inset() - sidebar).abs() < f32::EPSILON,
            "side nav on Home ({rounded:?}) must inset by the sidebar's width",
        );

        for layout in [NavLayout::Top, NavLayout::None] {
            set_nav_layout(layout);
            assert!(
                app.side_nav_inset().abs() < f32::EPSILON,
                "{layout:?} has no sidebar to clear",
            );
        }
    }

    // Theater Mode and the login screen draw no sidebar.
    set_nav_layout(NavLayout::Side);
    app.theater.active = true;
    assert!(
        app.side_nav_inset().abs() < f32::EPSILON,
        "theater hides the sidebar"
    );
    app.theater.active = false;
    app.screen = crate::Screen::Login;
    assert!(
        app.side_nav_inset().abs() < f32::EPSILON,
        "login has no sidebar"
    );
}

/// A Home-screen app on the Queue view, sized so the Auto artwork column sits
/// beside the list (which lowers the player bar) in every nav layout.
fn lowered_queue_app() -> crate::Nokkvi {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = crate::View::Queue;
    app.window.width = 1600.0;
    app.window.height = 700.0;
    app
}

#[test]
fn toast_insets_follow_the_lowered_player_bar() {
    // The toast rides just above the player bar. Lowered, the bar spans the
    // slot list only and the artwork column runs down beside it, so a toast
    // at the full content width would cross the artwork.
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    let mut app = lowered_queue_app();
    set_artwork_column_mode(ArtworkColumnMode::Auto);

    for layout in [NavLayout::Side, NavLayout::Top, NavLayout::None] {
        set_nav_layout(layout);
        let bar = app
            .lowered_player_bar_width()
            .expect("setup invariant: the queue's artwork column lowers the bar");
        let (left, right) = app.toast_insets();
        assert!(
            (left - app.side_nav_inset()).abs() < f32::EPSILON,
            "{layout:?}: the toast starts clear of the sidebar",
        );
        assert!(
            (app.window.width - left - right - bar).abs() < 0.5,
            "{layout:?}: the toast must span the lowered bar ({bar}), got {left}..{right}",
        );
    }

    // No artwork column: the bar spans the content column, and so does the toast.
    set_nav_layout(NavLayout::Side);
    set_artwork_column_mode(ArtworkColumnMode::Never);
    assert!(app.toast_insets().1.abs() < f32::EPSILON);

    // Theater Mode draws its own full-width bar.
    set_artwork_column_mode(ArtworkColumnMode::Auto);
    app.theater.active = true;
    assert!(app.toast_insets().1.abs() < f32::EPSILON);
}

#[test]
fn theaters_bar_is_laid_out_across_the_window() {
    // The bar crosses the window there, over no list: laid out at the list's
    // width it folded its keys away with the room for them beside it.
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    let mut app = lowered_queue_app();
    set_artwork_column_mode(ArtworkColumnMode::Auto);
    set_nav_layout(NavLayout::Top);
    assert_eq!(app.docked_player_width(), app.lowered_player_bar_width());
    assert!(app.docked_player_width().is_some(), "setup: lowered");
    let _ = app.enter_theater();
    assert_eq!(app.docked_player_width(), None);
    let _ = app.exit_theater();
    assert!(app.docked_player_width().is_some());
}

#[test]
fn bottom_band_spans_the_lowered_player_bar() {
    // The bottom-band visualizer rides on the player bar. Lowered, the bar
    // spans the list only and the artwork column runs down beside it to the
    // window's bottom edge, so a window-wide band crossed the cover and its
    // lyrics with its floor a bar's height above the cover's.
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    let mut app = lowered_queue_app();
    set_artwork_column_mode(ArtworkColumnMode::Auto);

    for layout in [NavLayout::Side, NavLayout::Top, NavLayout::None] {
        set_nav_layout(layout);
        let bar = app
            .lowered_player_bar_width()
            .expect("setup invariant: the queue's artwork column lowers the bar");
        let span = app.bottom_chrome_span();
        assert!(
            (span.left - app.side_nav_inset()).abs() < f32::EPSILON,
            "{layout:?}: the band starts clear of the sidebar",
        );
        assert!(
            (span.width - bar).abs() < 0.5,
            "{layout:?}: the band must span the lowered bar ({bar}), got {}",
            span.width,
        );
    }

    // No artwork column: the bar, and the band, run to the window's right edge.
    set_nav_layout(NavLayout::Side);
    set_artwork_column_mode(ArtworkColumnMode::Never);
    let span = app.bottom_chrome_span();
    assert!(
        (span.left + span.width - app.window.width).abs() < 0.5,
        "unlowered, the band runs to the window's right edge, got {span:?}",
    );

    // Theater Mode's bar floats over a band the whole window wide, and the
    // toast strip on the login screen spans the window too.
    set_artwork_column_mode(ArtworkColumnMode::Auto);
    app.theater.active = true;
    let window_wide = |span: crate::app_view::BottomChromeSpan, width: f32| {
        span.left.abs() < f32::EPSILON && (span.width - width).abs() < f32::EPSILON
    };
    assert!(
        window_wide(app.bottom_chrome_span(), app.window.width),
        "theater: {:?}",
        app.bottom_chrome_span(),
    );
    app.theater.active = false;
    app.screen = crate::Screen::Login;
    assert!(
        window_wide(app.bottom_chrome_span(), app.window.width),
        "login: {:?}",
        app.bottom_chrome_span(),
    );
}

#[test]
fn bottom_band_boat_wraps_within_the_lowered_band() {
    // The Lines boat sails off one edge of the band and back in at the other.
    // Its wrap margin is a share of the band's width, so beside the lowered
    // artwork it must come from the list-wide band the boat is drawn in.
    use std::time::Instant;

    use nokkvi_data::types::player_settings::VisualizationMode;

    use crate::{
        app_message::Message,
        visualizer_config::VisualizerPlacement,
        widgets::{
            boat::{BOAT_WRAP_MARGIN_BOAT_WIDTHS, boat_pixel_size},
            visualizer::visualizer_area_height,
        },
    };

    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    let mut app = lowered_queue_app();
    set_artwork_column_mode(ArtworkColumnMode::Auto);
    set_nav_layout(NavLayout::Top);
    app.settings.visualization_mode = VisualizationMode::Lines;
    {
        let mut cfg = app.visualizer_config.write();
        cfg.lines.boat = true;
        cfg.lines.placement = VisualizerPlacement::BottomBand;
    }
    let band = app
        .lowered_player_bar_width()
        .expect("setup invariant: the queue's artwork column lowers the bar");
    assert!(
        band < app.window.width - 1.0,
        "setup invariant: the lowered band is narrower than the window",
    );

    let _ = app.update(Message::FrameTick(Instant::now()));

    assert!(
        app.boat.visible,
        "setup invariant: the band's boat is shown"
    );
    let hp = app.visualizer_config.read().height_percent;
    let area_h = visualizer_area_height(band, app.window.height, hp);
    let expected = (boat_pixel_size(area_h).0 * BOAT_WRAP_MARGIN_BOAT_WIDTHS) / band;
    assert!(
        (app.boat.x_wrap_margin - expected).abs() < 1e-6,
        "the wrap margin must come from the lowered band ({band} px): expected {expected}, got {}",
        app.boat.x_wrap_margin,
    );
}

#[test]
fn lowered_artwork_column_runs_the_full_window_height() {
    // Beside the lowered artwork the nav bar and the strip row dock over the
    // list in every nav layout and strip mode, so the Auto column's square
    // spans the window's whole height and the bar takes the width left of it.
    use crate::widgets::base_slot_list_layout::HORIZONTAL_ARTWORK_STRIPE;

    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    let app = lowered_queue_app();
    set_artwork_column_mode(ArtworkColumnMode::Auto);

    for rounded in [RoundedMode::Off, RoundedMode::On] {
        set_rounded_mode(rounded);
        for layout in LAYOUTS {
            for mode in MODES {
                set_nav_layout(layout);
                set_strip_or_mini(mode);
                let bar = app
                    .lowered_player_bar_width()
                    .expect("setup invariant: the queue's artwork column lowers the bar");
                let column = app.content_pane_width() - bar;
                let full_height = HORIZONTAL_ARTWORK_STRIPE + app.window.height;
                assert!(
                    (column - full_height).abs() < 0.5,
                    "({mode:?}, {layout:?}, {rounded:?}): the artwork column ({column}) must \
                     be a full-height square plus its stripe ({full_height})",
                );
            }
        }
    }
}

#[test]
fn artwork_bleed_keeps_the_top_chrome_band_beside_the_lowered_artwork() {
    // The list starts below the chrome docked over it (the nav bar and the
    // strip row) and ends at the bar's width. With the bar spanning the
    // content column, the artwork bleeds nowhere.
    use crate::widgets::base_slot_list_layout::ArtworkBleed;

    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    let mut app = lowered_queue_app();
    set_artwork_column_mode(ArtworkColumnMode::Auto);

    for layout in LAYOUTS {
        for mode in MODES {
            set_nav_layout(layout);
            set_strip_or_mini(mode);
            let bleed = app.artwork_bleed();
            assert!(
                bleed.bottom.is_some(),
                "setup invariant: the queue's artwork column lowers the bar"
            );
            assert_eq!(bleed.bottom, app.lowered_player_bar_width());
            assert_eq!(
                bleed.top,
                Some(top_chrome_height()),
                "({mode:?}, {layout:?}): the list's top band is the docked top chrome",
            );
        }
    }

    // No artwork column.
    set_artwork_column_mode(ArtworkColumnMode::Never);
    assert_eq!(app.artwork_bleed(), ArtworkBleed::NONE);

    // The split view keeps its own two-pane shape.
    set_artwork_column_mode(ArtworkColumnMode::Auto);
    app.browsing_panel = Some(crate::views::BrowsingPanel::new());
    assert_eq!(app.artwork_bleed(), ArtworkBleed::NONE);
}

#[test]
fn the_reflection_spill_stops_at_the_player_bar_under_the_artwork() {
    // The over-cover Reflection's water may hang below the cover down to
    // `reflection_spill_floor`. Beside the lowered bar the artwork column
    // runs to the window's bottom edge; a portrait window stacks the artwork
    // above the list, which ends at the bar's top, so the water stops there;
    // Theater Mode's bar slides in over the panel.
    let _guard = THEME_MODE_LOCK.lock();
    let _restore = UiModeGuard::snapshot();
    let mut app = lowered_queue_app();
    set_artwork_column_mode(ArtworkColumnMode::Auto);
    assert!(
        app.lowered_player_bar_width().is_some(),
        "setup invariant: the queue's artwork column lowers the bar"
    );
    assert_eq!(app.reflection_spill_floor(), app.window.height);

    app.window.width = 608.0;
    app.window.height = 1406.0;
    assert!(
        app.lowered_player_bar_width().is_none(),
        "setup invariant: a portrait window stacks the artwork above the list"
    );
    assert_eq!(
        app.reflection_spill_floor(),
        app.window.height - player_bar_height()
    );

    app.theater.active = true;
    assert_eq!(app.reflection_spill_floor(), app.window.height);
}
