//! Over the Cover: where the player bar goes (`Nokkvi::bar_place`), one test
//! per row of the plan's table (local/plans/cover-overlay-2026-12-14.md §8),
//! the Player Bar pane stepping aside, and the room the lifted bar gives
//! back.

use nokkvi_data::types::{
    pane_layout::{Chrome, ChromeDock, ChromeEdge, PaneLayout, PanelKind},
    player_settings::ArtworkColumnMode,
};

use crate::{
    View,
    app_message::LayoutMessage,
    test_helpers::*,
    update::{
        bar_over_cover::{BarHost, BarPlace, LIFTED_BAR_MIN_WIDTH, LiftEdge},
        layout::ChromePlace,
    },
};

/// The theme lock, with the artwork column on Auto at its shipped share.
/// The lifted-bar flag every settle writes is per thread in the test build
/// (`theme::bar_lifted`), cleared here all the same.
struct BarGuard(
    #[expect(dead_code, reason = "held for the lock")] parking_lot::MutexGuard<'static, ()>,
);

impl BarGuard {
    fn take() -> Self {
        let guard = crate::theme::THEME_MODE_LOCK.lock();
        crate::theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
        crate::theme::set_artwork_auto_max_pct(0.40);
        crate::theme::set_bar_lifted(false);
        Self(guard)
    }
}

impl Drop for BarGuard {
    fn drop(&mut self) {
        crate::theme::set_bar_lifted(false);
        crate::theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
        // No test here puts a strip or seek bar pane on screen; should one,
        // its global flag must not outlive it.
        crate::theme::set_strip_in_pane(false);
        crate::theme::set_seek_in_pane(false);
    }
}

/// An app showing `spec` in a 1920 x 1080 window, focused on `view`, with
/// Over the Cover on (`over`).
fn app(view: View, spec: &str, over: bool) -> crate::Nokkvi {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.settings.player_bar_over_cover = over;
    app.current_view = view;
    app.sync_main_view();
    let _ = app.handle_window_resized(1920.0, 1080.0);
    let _ = app.apply_pane_layout(&PaneLayout::parse(spec).expect("a spec"));
    let _ = app.settle_pane_layout();
    app
}

fn host_pane(app: &crate::Nokkvi, kind: PanelKind) -> BarPlace {
    BarPlace::OverCover(BarHost::Pane(
        app.layout.pane_of(kind).expect("the layout holds it"),
        kind,
    ))
}

const NOW_PLAYING_BESIDE: &str = "row(60, main, now-playing)";

// ============================================================================
// §8, one test per row
// ============================================================================

#[test]
fn a_shown_cover_pane_hosts_the_bar_which_takes_no_room_and_has_no_handle() {
    let _guard = BarGuard::take();
    let app = app(View::Albums, NOW_PLAYING_BESIDE, true);

    assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));
    assert!(crate::theme::bar_lifted());
    // No room: the docked bar has no height and the grid runs to the
    // window's bottom edge.
    assert_eq!(crate::Nokkvi::chrome_height(Chrome::PlayerBar), 0.0);
    assert_eq!(app.window_chrome_height(ChromeEdge::Bottom), 0.0);
    assert_eq!(app.bottom_chrome_reserve(), 0.0);
    // No dock to move.
    assert!(!app.chrome_movable(Chrome::PlayerBar));
    // Drawn over the pane's bottom edge, inside the pane.
    let (rect, edge) = app.lifted_bar_box().expect("drawn");
    let pane = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
    assert_eq!(rect, app.pane_body_rect(pane));
    assert_eq!(edge, LiftEdge::Bottom);
    assert!(rect.width >= LIFTED_BAR_MIN_WIDTH);
}

#[test]
fn a_cover_pane_behind_a_tab_leaves_the_bar_floating() {
    let _guard = BarGuard::take();
    let app = app(
        View::Queue,
        "row(60, main, tabs(*albums, now-playing))",
        true,
    );

    assert_eq!(app.bar_place(), BarPlace::Floating);
    assert_eq!(crate::Nokkvi::chrome_height(Chrome::PlayerBar), 0.0);
    let (rect, edge) = app.lifted_bar_box().expect("drawn");
    assert_eq!(edge, LiftEdge::Bottom);
    assert_eq!(rect.y + rect.height, app.window.height);
}

#[test]
fn a_floating_bar_stays_above_a_navigation_bar_on_the_bottom_edge() {
    let _guard = BarGuard::take();
    // The owner's narrow layout (less its Metadata Strip pane, whose flag
    // is global): the navigation under the main pane, along the window's
    // bottom edge.
    let spec = "col(square, browsing-art, col(7.4, player-bar, under(main, nav), line), line)";
    let mut app = app(View::Queue, spec, true);
    let _ = app.handle_window_resized(520.0, 1000.0);
    let _ = app.settle_pane_layout();

    assert_eq!(app.bar_place(), BarPlace::Floating);
    let nav = app.chrome_rect(Chrome::NavBar);
    assert!((nav.y + nav.height - app.window.height).abs() < 0.5);
    let (rect, _) = app.lifted_bar_box().expect("drawn");
    assert_eq!(rect.y + rect.height, nav.y);
}

#[test]
fn a_collapsed_square_cover_leaves_the_bar_floating() {
    let _guard = BarGuard::take();
    let mut app = app(View::Queue, "row(square, now-playing, main)", true);
    // Too narrow for the square beside the list.
    let _ = app.handle_window_resized(1100.0, 1000.0);
    let _ = app.settle_pane_layout();

    let pane = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
    assert!(app.layout.collapsed.contains(&pane));
    assert!(app.layout_active());
    assert_eq!(app.bar_place(), BarPlace::Floating);
}

#[test]
fn a_cover_pane_narrower_than_the_bar_leaves_it_floating() {
    let _guard = BarGuard::take();
    let app = app(View::Albums, "row(75, main, now-playing)", true);

    let pane = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
    assert!(app.pane_body_rect(pane).width < LIFTED_BAR_MIN_WIDTH);
    assert_eq!(app.bar_place(), BarPlace::Floating);
}

#[test]
fn a_layout_without_a_cover_pane_keeps_the_bar_docked_with_its_handle() {
    let _guard = BarGuard::take();
    let mut app = app(View::Albums, "row(60, main, queue)", true);

    assert_eq!(app.bar_place(), BarPlace::Docked);
    assert!(!crate::theme::bar_lifted());
    assert!(app.chrome_movable(Chrome::PlayerBar));
    assert!(crate::Nokkvi::chrome_height(Chrome::PlayerBar) > 0.0);
    let _ = app.handle_layout(LayoutMessage::ToggleEdit);
    assert!(app.chrome_handle_height(Chrome::PlayerBar) > 0.0);
}

#[test]
fn the_editor_on_an_eligible_layout_previews_the_bar_with_no_handle() {
    let _guard = BarGuard::take();
    let mut app = app(View::Albums, NOW_PLAYING_BESIDE, true);
    let _ = app.handle_layout(LayoutMessage::ToggleEdit);
    let _ = app.settle_pane_layout();

    assert!(app.layout.editing);
    assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));
    assert!(app.lifted_bar_box().is_some());
    assert_eq!(app.chrome_handle_height(Chrome::PlayerBar), 0.0);
    // A pane being re-picked has its body as the picker: no preview.
    let pane = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
    let _ = app.handle_layout(LayoutMessage::PickPanel(pane));
    assert!(app.lifted_bar_box().is_none());
}

#[test]
fn adding_a_cover_pane_in_the_editor_lifts_the_bar_at_once() {
    let _guard = BarGuard::take();
    let mut app = app(View::Albums, "row(60, main, empty)", true);
    let _ = app.handle_layout(LayoutMessage::ToggleEdit);
    assert_eq!(app.bar_place(), BarPlace::Docked);

    let pane = app.layout.pane_of(PanelKind::Empty).expect("an empty pane");
    let _ = app.handle_layout(LayoutMessage::SetPanel(pane, PanelKind::NowPlaying));
    let _ = app.settle_pane_layout();
    assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));
    assert!(crate::theme::bar_lifted());
}

#[test]
fn removing_the_last_cover_pane_brings_the_bar_back_to_its_saved_dock() {
    let _guard = BarGuard::take();
    // The bar docked on the window's top edge, kept while it is lifted.
    let mut app = app(
        View::Albums,
        "over(row(60, main, now-playing), player-bar)",
        true,
    );
    assert_eq!(
        app.layout.chrome.of(Chrome::PlayerBar),
        ChromeDock::Window(ChromeEdge::Top)
    );
    assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));
    assert_eq!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Window(ChromeEdge::Bottom),
        "kept and ignored while lifted"
    );

    let _ = app.handle_layout(LayoutMessage::ToggleEdit);
    let pane = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
    let _ = app.handle_layout(LayoutMessage::SetPanel(pane, PanelKind::Empty));
    let _ = app.settle_pane_layout();
    assert_eq!(app.bar_place(), BarPlace::Docked);
    assert!(!crate::theme::bar_lifted());
    assert_eq!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Window(ChromeEdge::Top)
    );
}

#[test]
fn settings_over_the_panes_docks_the_bar_and_its_saved_dock_holds() {
    let _guard = BarGuard::take();
    let mut app = app(
        View::Albums,
        "over(row(60, main, now-playing), player-bar)",
        true,
    );
    app.current_view = View::Settings;
    let _ = app.settle_pane_layout();

    assert!(!app.layout_active());
    assert_eq!(app.bar_place(), BarPlace::Docked);
    assert!(!crate::theme::bar_lifted());
    assert_eq!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Window(ChromeEdge::Top)
    );
}

#[test]
fn a_window_too_small_for_the_panes_applies_the_classic_rule_to_its_view() {
    let _guard = BarGuard::take();
    // Three columns that need more width than the window has.
    let spec = "row(40, main, row(50, now-playing, row(50, albums, artists)))";
    let mut app = app(View::Queue, spec, true);
    let _ = app.handle_window_resized(500.0, 900.0);
    let _ = app.settle_pane_layout();
    assert!(!app.layout_active());
    // The Queue fills the window: lifted (its column has no room: floating).
    assert_eq!(app.bar_place(), BarPlace::Floating);

    app.current_view = View::Albums;
    app.sync_main_view();
    let _ = app.settle_pane_layout();
    assert_eq!(app.bar_place(), BarPlace::Docked);
}

#[test]
fn the_classic_queue_hosts_the_bar_on_its_artwork_column() {
    let _guard = BarGuard::take();
    let app = app(View::Queue, "main", true);

    assert!(!app.layout_active());
    assert_eq!(app.bar_place(), BarPlace::OverCover(BarHost::QueueArtwork));
    let (rect, edge) = app.lifted_bar_box().expect("drawn");
    assert_eq!(edge, LiftEdge::Bottom);
    // The column on the right, the window's full height.
    assert_eq!(rect.y, 0.0);
    assert_eq!(rect.height, app.window.height);
    assert!((rect.x + rect.width - app.window.width).abs() < 0.5);
    let list = app
        .lowered_player_bar_width()
        .expect("lowered beside the column");
    assert!((rect.x - list - 1.0).abs() < 0.5);
}

#[test]
fn the_classic_queue_with_its_column_dropped_by_width_floats_the_bar() {
    let _guard = BarGuard::take();
    let mut app = app(View::Queue, "main", true);
    let _ = app.handle_window_resized(900.0, 800.0);
    let _ = app.settle_pane_layout();

    assert_eq!(app.lowered_player_bar_width(), None);
    assert_eq!(app.bar_place(), BarPlace::Floating);
    assert!(crate::theme::bar_lifted());
}

#[test]
fn the_classic_queue_with_its_column_never_shown_keeps_the_bar_docked() {
    let _guard = BarGuard::take();
    crate::theme::set_artwork_column_mode(ArtworkColumnMode::Never);
    let app = app(View::Queue, "main", true);

    assert_eq!(app.bar_place(), BarPlace::Docked);
    assert!(!crate::theme::bar_lifted());
}

#[test]
fn the_classic_queue_split_with_the_browsing_panel_keeps_the_bar_docked() {
    let _guard = BarGuard::take();
    let mut app = app(View::Queue, "main", true);
    app.browsing_panel = Some(crate::views::BrowsingPanel::new());
    let _ = app.settle_pane_layout();

    assert!(app.split_view_active());
    assert_eq!(app.bar_place(), BarPlace::Docked);
}

#[test]
fn a_classic_library_view_keeps_the_bar_docked() {
    let _guard = BarGuard::take();
    for view in [View::Albums, View::Artists, View::Songs, View::Playlists] {
        let app = app(view, "main", true);
        assert_eq!(app.bar_place(), BarPlace::Docked, "{view:?}");
    }
}

#[test]
fn theater_mode_keeps_its_own_bar() {
    let _guard = BarGuard::take();
    let mut app = app(View::Albums, NOW_PLAYING_BESIDE, true);
    app.theater.active = true;
    let _ = app.settle_pane_layout();

    assert_eq!(app.bar_place(), BarPlace::Docked);
    assert!(!crate::theme::bar_lifted());
}

#[test]
fn with_the_setting_off_nothing_changes() {
    let _guard = BarGuard::take();
    for (view, spec) in [
        (View::Albums, NOW_PLAYING_BESIDE),
        (View::Queue, "main"),
        (
            View::Albums,
            "row(60, main, col(90, browsing-art, player-bar))",
        ),
    ] {
        let app = app(view, spec, false);
        assert_eq!(app.bar_place(), BarPlace::Docked, "{spec}");
        assert!(!crate::theme::bar_lifted());
        assert!(app.chrome_movable(Chrome::PlayerBar));
        assert!(app.layout.collapsed.is_empty());
    }
}

// ============================================================================
// The Player Bar pane, hosts' edges, and P3
// ============================================================================

/// The owner's own layout shape: Browsing Art over a Player Bar pane.
const ART_OVER_BAR_PANE: &str = "row(40, main, col(90, browsing-art, player-bar))";

#[test]
fn a_player_bar_pane_steps_aside_while_the_bar_is_lifted() {
    let _guard = BarGuard::take();
    let mut app = app(View::Queue, ART_OVER_BAR_PANE, true);

    let bar_pane = app.layout.pane_of(PanelKind::PlayerBar).expect("held");
    assert!(app.layout.collapsed.contains(&bar_pane));
    let art = app.layout.pane_of(PanelKind::Artwork).expect("held");
    // The art takes the whole column, less the split's gap (as beside a
    // square without room).
    assert_eq!(
        app.pane_body_rect(art).height,
        app.layout_grid_size().height - crate::state::PANE_SPACING
    );
    assert_eq!(app.bar_place(), host_pane(&app, PanelKind::Artwork));
    assert_ne!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Panel(bar_pane)
    );

    // Off again: the pane draws the bar as before.
    app.settings.player_bar_over_cover = false;
    let _ = app.settle_pane_layout();
    assert!(app.layout.collapsed.is_empty());
    assert_eq!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Panel(bar_pane)
    );
}

#[test]
fn a_player_bar_pane_carrying_the_navigation_stays_on_screen() {
    let _guard = BarGuard::take();
    let mut app = app(
        View::Queue,
        "row(40, main, col(90, browsing-art, under(player-bar, nav)))",
        true,
    );
    let _ = app.settle_pane_layout();

    let bar_pane = app.layout.pane_of(PanelKind::PlayerBar).expect("held");
    assert!(app.pane_carries_chrome(bar_pane));
    assert!(!app.layout.collapsed.contains(&bar_pane));
    assert_eq!(app.bar_place(), host_pane(&app, PanelKind::Artwork));
}

#[test]
fn the_player_bar_pane_is_drawn_short_under_the_open_editor() {
    let _guard = BarGuard::take();
    let mut app = app(View::Queue, ART_OVER_BAR_PANE, true);
    let _ = app.handle_layout(LayoutMessage::ToggleEdit);
    let _ = app.settle_pane_layout();

    let bar_pane = app.layout.pane_of(PanelKind::PlayerBar).expect("held");
    assert!(!app.layout.collapsed.contains(&bar_pane));
    assert!(app.pane_body_rect(bar_pane).height > 0.0);
}

#[test]
fn browsing_art_following_a_view_hosts_the_bar_from_its_top_edge() {
    let _guard = BarGuard::take();
    let app = app(View::Albums, "row(60, main, browsing-art)", true);

    let place = app.bar_place();
    assert_eq!(place, host_pane(&app, PanelKind::Artwork));
    let BarPlace::OverCover(host) = place else {
        unreachable!()
    };
    assert!(!app.artwork_pane_shows_playing());
    assert_eq!(app.lifted_bar_edge(host), LiftEdge::Top);
}

#[test]
fn now_playing_comes_before_browsing_art_in_the_host_order() {
    let _guard = BarGuard::take();
    let app = app(
        View::Albums,
        "row(40, main, col(50, browsing-art, now-playing))",
        true,
    );
    assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));
}

/// P3: whether the bar is lifted never reads where it is drawn, so the room
/// it gives back cannot dock it again.
#[test]
fn eligibility_ignores_the_bar() {
    let _guard = BarGuard::take();
    for (view, spec) in [
        (View::Albums, NOW_PLAYING_BESIDE),
        (View::Queue, "row(square, now-playing, main)"),
        (View::Queue, ART_OVER_BAR_PANE),
        (View::Queue, "main"),
        (View::Albums, "row(60, main, queue)"),
    ] {
        let mut app = app(view, spec, true);
        for (width, height) in [(1920.0, 1080.0), (1100.0, 1000.0), (900.0, 800.0)] {
            let _ = app.handle_window_resized(width, height);
            let _ = app.settle_pane_layout();
            let settled = app.bar_lift_eligible();
            let fits = app.layout_fits();
            // Flip what the bar reserves and ask again.
            crate::theme::set_bar_lifted(!settled);
            assert_eq!(
                app.bar_lift_eligible(),
                settled,
                "{spec} at {width}x{height}"
            );
            assert_eq!(app.layout_fits(), fits, "{spec} at {width}x{height}");
            crate::theme::set_bar_lifted(settled);
        }
    }
}

#[test]
fn the_lifted_bar_gives_its_room_to_the_pages() {
    let _guard = BarGuard::take();
    let docked = app(View::Albums, NOW_PLAYING_BESIDE, false);
    let docked_box = docked.view_box(View::Albums);
    let docked_grid = docked.layout_grid_size().height;
    let lifted = app(View::Albums, NOW_PLAYING_BESIDE, true);
    let lifted_box = lifted.view_box(View::Albums);
    // The pane is taller by the bar's height, and the virtual height the
    // slot-list arithmetic reads keeps the same total.
    assert_eq!(lifted_box.height, docked_box.height);
    assert_eq!(
        lifted.layout_grid_size().height,
        docked_grid + crate::widgets::player_bar::docked_player_bar_height()
    );
}
