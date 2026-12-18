//! Over the Cover: where the player bar goes (`Nokkvi::bar_place`), one test
//! per screen state, the Player Bar pane stepping aside, and the room the
//! lifted bar gives back; then when it shows (`mod motion`), the menus that
//! list it, the Now Playing card, Auto-Hide and the card's own menu
//! (ui-bar-over-cover.md "Tests").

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
/// The strip mode and the bar style a test may change are put back on drop.
struct BarGuard {
    #[expect(dead_code, reason = "held for the lock")]
    lock: parking_lot::MutexGuard<'static, ()>,
    strip_mode: nokkvi_data::types::player_settings::TrackInfoDisplay,
    bar_style: nokkvi_data::types::player_settings::PlayerBarStyle,
    cover_fit: nokkvi_data::types::player_settings::CoverPaneFit,
}

impl BarGuard {
    fn take() -> Self {
        let lock = crate::theme::THEME_MODE_LOCK.lock();
        crate::theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
        crate::theme::set_artwork_auto_max_pct(0.40);
        crate::theme::set_bar_lifted(false);
        Self {
            lock,
            strip_mode: crate::theme::track_info_display(),
            bar_style: crate::theme::player_bar_style(),
            cover_fit: crate::theme::cover_pane_fit(),
        }
    }
}

impl Drop for BarGuard {
    fn drop(&mut self) {
        crate::theme::set_track_info_display(self.strip_mode);
        crate::theme::set_player_bar_style(self.bar_style);
        crate::theme::set_cover_pane_fit(self.cover_fit);
        crate::theme::set_bar_lifted(false);
        crate::theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
        // No test here puts a strip or seek bar pane on screen; should one,
        // its global flag must not outlive it.
        crate::theme::set_strip_in_pane(false);
        crate::theme::set_seek_in_pane(false);
    }
}

/// An app showing `spec` in a 1920 x 1080 window, focused on `view`, with
/// Over the Cover on (`over`) in its Bar style: these tests are the bar's
/// (the card's, the shipped style, are [`card::card_app`]'s).
fn app(view: View, spec: &str, over: bool) -> crate::Nokkvi {
    styled_app(
        view,
        spec,
        over,
        nokkvi_data::types::player_settings::OverCoverStyle::Bar,
    )
}

/// [`app`] in the Over the Cover style `style`.
fn styled_app(
    view: View,
    spec: &str,
    over: bool,
    style: nokkvi_data::types::player_settings::OverCoverStyle,
) -> crate::Nokkvi {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.settings.player_bar_over_cover = over;
    app.settings.player_bar_over_cover_style = style;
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
// Where the bar goes, one test per screen state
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
        let mut app = app(view, spec, false);
        assert_eq!(app.bar_place(), BarPlace::Docked, "{spec}");
        assert!(!crate::theme::bar_lifted());
        assert!(app.chrome_movable(Chrome::PlayerBar));
        assert!(app.layout.collapsed.is_empty());
        // The bar keeps its room, and is drawn at the height it keeps.
        assert_eq!(
            crate::widgets::player_bar::player_bar_reserve(),
            crate::widgets::player_bar::player_bar_height(),
            "{spec}"
        );
        assert_eq!(app.lifted_bar_box(), None, "{spec}");
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0, "{spec}");
        if let Some(pane) = app.layout.pane_of(PanelKind::PlayerBar) {
            assert!(!app.bar_pane_steps_aside(pane), "{spec}");
        }
        // The editor, a held pane and a picker draw the docked bar as ever.
        app.layout.editing = true;
        app.layout.choosing_panel = app.layout.pane_of(PanelKind::NowPlaying);
        assert!(!app.bar_withheld(), "{spec}");
        assert!(app.chrome_movable(Chrome::PlayerBar));
    }
}

// ============================================================================
// The Player Bar pane, hosts' edges, and eligibility that never reads the bar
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

/// The owner's layout puts the Player Bar pane under a short pane (their
/// Metadata Strip; a Track Info pane here, whose minimum is the same kind of
/// fixed height and sets no global flag). The bar's pane asks for no room,
/// but the split's gap is still laid out, so the split asks for it: the
/// short pane keeps its whole minimum (it lost the gap's 4 px).
#[test]
fn the_pane_beside_a_stepped_aside_bar_pane_keeps_its_minimum() {
    let _guard = BarGuard::take();
    let app = app(
        View::Queue,
        "row(40, main, col(98.8, browsing-art, col(99, track-info, player-bar)))",
        true,
    );
    let bar_pane = app.layout.pane_of(PanelKind::PlayerBar).expect("held");
    assert!(app.layout.collapsed.contains(&bar_pane));
    let info = app.layout.pane_of(PanelKind::TrackInfo).expect("held");
    let regions = app.layout.regions(app.layout_grid_size());
    let height = regions.get(&info).expect("drawn").height;
    assert_eq!(height, crate::update::layout::TRACK_INFO_MIN_HEIGHT);
}

/// The divider beside a stepped-aside bar pane moves nothing now, and a
/// drag on its 4 px gap would be saved: the pane would come back at the
/// dragged share once the setting is off. It is not the user's to drag,
/// like a square's.
#[test]
fn the_divider_beside_a_stepped_aside_bar_pane_does_not_drag() {
    use iced::widget::pane_grid::ResizeEvent;
    let _guard = BarGuard::take();
    let mut app = app(View::Queue, ART_OVER_BAR_PANE, true);
    let bar_pane = app.layout.pane_of(PanelKind::PlayerBar).expect("held");
    assert!(app.layout.collapsed.contains(&bar_pane));
    let (split, ..) = app.pane_parent_split(bar_pane).expect("in a split");
    let before = app.layout.intent.get(&split).copied();
    let _ = app.handle_layout(LayoutMessage::Resized(ResizeEvent { split, ratio: 0.5 }));
    assert_eq!(app.layout.intent.get(&split).copied(), before);

    // Docked, the divider is the user's again.
    app.settings.player_bar_over_cover = false;
    let _ = app.settle_pane_layout();
    let (split, ..) = app.pane_parent_split(bar_pane).expect("in a split");
    let _ = app.handle_layout(LayoutMessage::Resized(ResizeEvent { split, ratio: 0.5 }));
    assert_eq!(app.layout.intent.get(&split).copied(), Some(0.5));
}

/// A square cover asks whether its neighbour has room; a Player Bar pane
/// stepping aside in that neighbour asks for none (but its split's gap,
/// which is still laid out), or the square steps aside too early and the
/// bar floats where it could sit on the cover.
#[test]
fn a_square_cover_keeps_its_room_beside_a_stepped_aside_bar_pane() {
    let _guard = BarGuard::take();
    let mut app = app(
        View::Queue,
        "col(square, now-playing, col(10, player-bar, main))",
        true,
    );
    // Leave the list exactly its least height plus the gap under the square.
    let need = crate::update::layout::SQUARE_LIST_MIN_HEIGHT + 2.0 * crate::state::PANE_SPACING;
    let _ = app.handle_window_resized(1000.0, 1400.0);
    let _ = app.settle_pane_layout();
    let grid = app.layout_grid_size();
    let height = 1400.0 - (grid.height - grid.width - need);
    let _ = app.handle_window_resized(1000.0, height);
    let _ = app.settle_pane_layout();
    let grid = app.layout_grid_size();
    assert!((grid.height - grid.width - need).abs() < 0.5, "{grid:?}");

    let np = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
    assert!(
        !app.layout.collapsed.contains(&np),
        "the cover keeps its room"
    );
    assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));
}

/// Turning the setting on or off steps a Player Bar pane aside or back,
/// which the fit after the hosts' sync does: the lists' stored slot counts
/// are read after that fit, in the same message, never from the panes as
/// they were before it.
#[test]
fn a_flip_reads_the_slot_counts_after_the_fit() {
    let _guard = BarGuard::take();
    let mut app = app(
        View::Queue,
        "col(90, row(60, main, now-playing), player-bar)",
        false,
    );
    for over in [true, false, true] {
        app.settings.player_bar_over_cover = over;
        let _ = app.settle_pane_layout();
        let stored = app.queue_page.common.slot_list.slot_count;
        app.resync_slot_counts();
        assert_eq!(app.queue_page.common.slot_list.slot_count, stored, "{over}");
    }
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

/// Whether the bar is lifted never reads where it is drawn, so the room it
/// gives back cannot dock it again.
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

// ============================================================================
// When the lifted bar shows: its holds, its menus, its motion
// ============================================================================

mod motion {
    use std::time::{Duration, Instant};

    use iced::Point;
    use nokkvi_data::types::pane_layout::{Chrome, PanelKind};

    use super::{BarGuard, NOW_PLAYING_BESIDE, app, host_pane};
    use crate::{
        View,
        app_message::{ContextMenuId, Message, OpenMenu, PlaybackMessage},
        state::{HIDE_DELAY, SLIDE_DURATION, TransientChrome},
        update::bar_over_cover::{BarHost, BarPlace, LEAVE_DELAY, tick},
    };

    const EPS: Duration = Duration::from_millis(5);

    /// [`app`] with the window focused and every hold the lift left
    /// released, the bar at rest out of sight.
    fn quiet(view: View, spec: &str) -> crate::Nokkvi {
        let mut app = app(view, spec, true);
        app.window.focused = true;
        app.lifted_bar.release();
        let past = Instant::now() - SLIDE_DURATION * 4;
        app.lifted_bar.chrome = crate::state::ChromeMotion::Hidden {
            since: past,
            from: 1.0,
        };
        app
    }

    /// The centre of the box the bar is lifted into.
    fn host_centre(app: &crate::Nokkvi) -> Point {
        let (host, _) = app.lifted_bar_box().expect("lifted");
        host.center()
    }

    #[test]
    fn the_bar_comes_up_when_it_lifts_and_hides_after_the_delay() {
        let _guard = BarGuard::take();
        let mut app = app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.window.focused = true;
        let now = Instant::now();
        assert!(app.lifted_bar_target(now), "the lift shows where it went");
        assert!(!app.lifted_bar_target(now + HIDE_DELAY + EPS));
    }

    #[test]
    fn the_pointer_over_the_cover_shows_it_until_it_rests_or_leaves() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let now = Instant::now();
        assert!(!app.lifted_bar_target(now), "at rest it is hidden");

        app.lifted_bar_pointer(host_centre(&app));
        let moved = Instant::now();
        assert!(app.lifted_bar_target(moved));
        assert!(
            !app.lifted_bar_target(moved + HIDE_DELAY + EPS),
            "a pointer resting on the cover lets it go"
        );

        // Leaving the cover cuts the hold short.
        app.lifted_bar_pointer(Point::new(5.0, 300.0));
        let left = Instant::now();
        assert!(!app.lifted_bar_target(left + LEAVE_DELAY + EPS));

        // So does leaving the window.
        app.lifted_bar_pointer(host_centre(&app));
        app.lifted_bar_pointer_left();
        assert!(!app.lifted_bar_target(Instant::now() + LEAVE_DELAY + EPS));
    }

    #[test]
    fn the_pointer_on_the_bar_holds_it() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.lifted_bar_pointer(host_centre(&app));
        // Up and at rest.
        app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
            since: Instant::now() - SLIDE_DURATION * 4,
            from: 1.0,
        };
        let bar = app.lifted_bar_rect(Instant::now()).expect("lifted");
        assert!(bar.height > 0.0);
        app.lifted_bar_pointer(bar.center());
        assert!(app.lifted_bar.bar_hovered);
        assert!(app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4));
        // A pointer on the cover above the bar is not on it.
        let (host, _) = app.lifted_bar_box().expect("lifted");
        app.lifted_bar_pointer(Point::new(host.center_x(), host.y + 4.0));
        assert!(!app.lifted_bar.bar_hovered);
    }

    #[test]
    fn a_new_box_forgets_the_pointer_on_the_bar() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let _ = app.settle_pane_layout();
        app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
            since: Instant::now() - SLIDE_DURATION * 4,
            from: 1.0,
        };
        let bar = app.lifted_bar_rect(Instant::now()).expect("lifted");
        app.lifted_bar_pointer(bar.center());
        assert!(app.lifted_bar.bar_hovered);
        // Nothing moved: the hover holds through a settle.
        let _ = app.settle_pane_layout();
        assert!(app.lifted_bar.bar_hovered);
        // The editor's title bars move the box with no pointer move.
        let _ = app.update(Message::Layout(
            crate::app_message::LayoutMessage::ToggleEdit,
        ));
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar.bar_hovered);
    }

    /// The pointer moves onto the bar's place while it is still down and
    /// stops there: once the bar has slid in under it, the pointer is on the
    /// bar and holds it, though no move says so. A pointer parked there long
    /// before (a key brought the bar up) does not.
    #[test]
    fn a_bar_sliding_in_under_a_stopped_pointer_is_hovered() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let (host, _) = app.lifted_bar_box().expect("lifted");
        let spot = Point::new(host.center_x(), host.y + host.height - 20.0);
        app.lifted_bar_pointer(spot);
        assert!(!app.lifted_bar.bar_hovered, "down: not on it yet");
        let now = Instant::now();
        tick(&mut app, now);
        tick(&mut app, now + SLIDE_DURATION * 2);
        assert!(app.lifted_bar.bar_hovered);
        assert!(app.lifted_bar_target(now + HIDE_DELAY * 2), "held");

        // Parked there: a key brings the bar up, and it goes again.
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.lifted_bar_pointer(spot);
        app.lifted_bar.release();
        app.stamp_lifted_bar_activity();
        let now = Instant::now();
        tick(&mut app, now);
        tick(&mut app, now + SLIDE_DURATION * 2);
        assert!(!app.lifted_bar.bar_hovered);
        assert!(!app.lifted_bar_target(now + HIDE_DELAY + EPS));
    }

    /// A bar or card on its way down is not hovered though part of it is
    /// still drawn (floating, a move there would bring it straight back);
    /// at rest out of sight it has no height to be on.
    #[test]
    fn a_hidden_bar_is_never_hovered() {
        use nokkvi_data::types::player_settings::OverCoverStyle;
        let _guard = BarGuard::take();
        for style in [OverCoverStyle::Bar, OverCoverStyle::Card] {
            let mut app = super::auto_hide::quiet(style, View::Albums, NOW_PLAYING_BESIDE);
            let (host, _) = app.lifted_bar_box().expect("lifted");
            // Where the bar would be, while it is down.
            app.lifted_bar_pointer(Point::new(host.center_x(), host.y + host.height - 10.0));
            assert!(!app.lifted_bar.bar_hovered, "{style:?}: down");
            // It has just turned to go: all of it is still on screen.
            app.lifted_bar.chrome = crate::state::ChromeMotion::Hidden {
                since: Instant::now(),
                from: 0.0,
            };
            let bar = app.lifted_bar_rect(Instant::now()).expect("lifted");
            assert!(bar.height > 0.0, "{style:?}: still drawn");
            app.lifted_bar_pointer(bar.center());
            assert!(!app.lifted_bar.bar_hovered, "{style:?}: on its way down");
        }
    }

    #[test]
    fn only_a_menu_from_the_bar_holds_it() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let later = Instant::now() + HIDE_DELAY * 2;
        app.open_menu = Some(OpenMenu::PlayerModes);
        assert!(app.bar_menu_open());
        assert!(app.lifted_bar_target(later));
        app.open_menu = Some(OpenMenu::Context {
            id: ContextMenuId::PlayerBar,
            position: Point::ORIGIN,
        });
        assert!(app.bar_menu_open());
        // The cover's own menu and a list's are not the bar's.
        app.open_menu = Some(OpenMenu::Context {
            id: ContextMenuId::LayoutPanel(super::PanelKind::NowPlaying),
            position: Point::ORIGIN,
        });
        assert!(!app.bar_menu_open());
        assert!(!app.lifted_bar_target(later));
        // The app menu is the bar's only while the bar carries it.
        app.open_menu = Some(OpenMenu::Hamburger);
        assert_eq!(app.bar_menu_open(), app.bar_has_app_menu());
    }

    #[test]
    fn losing_focus_hides_it_and_closes_its_menu_only() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.lifted_bar_pointer(host_centre(&app));
        app.open_menu = Some(OpenMenu::PlayerModes);
        let _ = app.update(Message::WindowUnfocused);
        assert!(app.open_menu.is_none(), "the bar's menu closes");
        assert!(!app.lifted_bar_target(Instant::now()));

        // A menu that is not the bar's stays.
        let _ = app.update(Message::WindowFocused);
        let panel_menu = OpenMenu::Context {
            id: ContextMenuId::LayoutPanel(super::PanelKind::NowPlaying),
            position: Point::ORIGIN,
        };
        app.open_menu = Some(panel_menu.clone());
        app.lifted_bar_unfocused();
        assert_eq!(app.open_menu, Some(panel_menu));
        // Refocus alone does not bring the bar back.
        assert!(!app.lifted_bar_target(Instant::now()));
    }

    #[test]
    fn a_play_a_pause_or_a_mode_brings_it_up_from_any_route() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        // The settle after any message sees the change: a key, the bar,
        // MPRIS and the CLI all end in it.
        app.modes.random = true;
        let _ = app.settle_pane_layout();
        assert!(app.lifted_bar_target(Instant::now()), "a mode");
        assert!(!app.lifted_bar_target(Instant::now() + HIDE_DELAY + EPS));

        app.lifted_bar.release();
        app.playback.playing = true;
        let _ = app.settle_pane_layout();
        assert!(app.lifted_bar_target(Instant::now()), "a play");

        app.lifted_bar.release();
        app.settings.volume = 0.3;
        let _ = app.settle_pane_layout();
        assert!(app.lifted_bar_target(Instant::now()), "the volume");

        app.lifted_bar.release();
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar_target(Instant::now()), "nothing changed");

        // A seek, from any producer.
        let _ = app.update(Message::Playback(PlaybackMessage::Seek(12.0)));
        assert!(app.lifted_bar_target(Instant::now()), "a seek");
    }

    #[test]
    fn a_new_song_brings_it_up_but_not_the_first_song_or_a_new_title() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.scrobble.tracked_song_id = Some("first".into());
        app.note_bar_changes();
        assert!(
            !app.lifted_bar_target(Instant::now()),
            "the first song a session names"
        );
        app.queue_current.entry_id = Some(7);
        app.note_bar_changes();
        assert!(
            !app.lifted_bar_target(Instant::now()),
            "a tick naming the row of the same song"
        );
        app.scrobble.tracked_song_id = Some("second".into());
        app.note_bar_changes();
        assert!(app.lifted_bar_target(Instant::now()), "a new song");

        app.lifted_bar.release();
        app.active_playback =
            crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
                station: nokkvi_data::types::radio_station::RadioStation {
                    id: "station".into(),
                    name: "Station".into(),
                    stream_url: "http://example.invalid/stream".into(),
                    home_page_url: None,
                    cover_art: None,
                },
                icy_artist: None,
                icy_title: None,
                icy_url: None,
            });
        app.note_bar_changes();
        assert!(app.lifted_bar_target(Instant::now()), "a new station");
        app.lifted_bar.release();
        if let crate::state::ActivePlayback::Radio(radio) = &mut app.active_playback {
            radio.icy_title = Some("next title".into());
        }
        app.note_bar_changes();
        assert!(
            !app.lifted_bar_target(Instant::now()),
            "the station's next title"
        );
    }

    /// A song that changes by itself brings the bar up only while the bar
    /// names it (it carries the strip, or it is the mini player): a bar that
    /// names nothing has nothing to announce, and the strip drawn elsewhere
    /// already says it. A skip is a playback action and still shows it.
    #[test]
    fn a_new_song_brings_it_up_only_while_it_names_the_song() {
        use nokkvi_data::types::player_settings::{PlayerBarStyle, TrackInfoDisplay};
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.scrobble.tracked_song_id = Some("first".into());
        app.note_bar_changes();

        // The top chrome names the song: the Standard bar carries no strip.
        crate::theme::set_track_info_display(TrackInfoDisplay::TopBar);
        assert!(crate::theme::player_bar_strip_edge().is_none());
        app.scrobble.tracked_song_id = Some("second".into());
        app.note_bar_changes();
        assert!(
            !app.lifted_bar_target(Instant::now()),
            "a bar naming no song stays down"
        );
        // Next and Previous, from any route, are the bar's own transport.
        let _ = app.update(Message::Playback(PlaybackMessage::NextTrack));
        assert!(app.lifted_bar_target(Instant::now()), "a skip");
        app.lifted_bar.release();
        let _ = app.update(Message::Playback(PlaybackMessage::PrevTrack));
        assert!(app.lifted_bar_target(Instant::now()), "back");

        // The mini player names the song itself.
        app.lifted_bar.release();
        crate::theme::set_player_bar_style(PlayerBarStyle::MiniPlayer);
        app.scrobble.tracked_song_id = Some("third".into());
        app.note_bar_changes();
        assert!(app.lifted_bar_target(Instant::now()), "the mini player");

        // A new station shows it whatever the bar names.
        app.lifted_bar.release();
        crate::theme::set_player_bar_style(PlayerBarStyle::Standard);
        app.active_playback =
            crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
                station: nokkvi_data::types::radio_station::RadioStation {
                    id: "station".into(),
                    name: "Station".into(),
                    stream_url: "http://example.invalid/stream".into(),
                    home_page_url: None,
                    cover_art: None,
                },
                icy_artist: None,
                icy_title: None,
                icy_url: None,
            });
        app.note_bar_changes();
        assert!(app.lifted_bar_target(Instant::now()), "a new station");
    }

    #[test]
    fn a_floating_bar_comes_up_from_the_catch_strip_and_leaves_fast() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Queue, "row(60, main, tabs(*albums, now-playing))");
        assert_eq!(app.bar_place(), BarPlace::Floating);
        let (rect, _) = app.lifted_bar_box().expect("floating");
        // Over the list, nothing.
        app.lifted_bar_pointer(rect.center());
        assert!(!app.lifted_bar_target(Instant::now()));
        // At the bottom edge it comes up, and goes soon after.
        app.lifted_bar_pointer(Point::new(rect.center_x(), rect.y + rect.height - 2.0));
        let now = Instant::now();
        assert!(app.lifted_bar_target(now));
        assert!(!app.lifted_bar_target(now + LEAVE_DELAY + EPS));
    }

    #[test]
    fn the_editor_previews_it_shown() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.window.focused = false;
        app.layout.editing = true;
        assert!(app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4));
    }

    /// The preview is a bar ON a cover: a floating bar has no cover to
    /// preview, and forced up it would sit opaque over the bottom of the
    /// panes being arranged. It comes and goes as outside the editor.
    #[test]
    fn the_editor_previews_only_a_bar_over_a_cover() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Queue, "row(60, main, tabs(*albums, now-playing))");
        let _ = app.update(Message::Layout(
            crate::app_message::LayoutMessage::ToggleEdit,
        ));
        let _ = app.settle_pane_layout();
        assert!(app.layout.editing);
        assert_eq!(app.bar_place(), BarPlace::Floating);
        assert!(!app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4));
        // Its catch strip still brings it up.
        let (rect, _) = app.lifted_bar_box().expect("floating");
        app.lifted_bar_pointer(Point::new(rect.center_x(), rect.y + rect.height - 2.0));
        assert!(app.lifted_bar_target(Instant::now()));
    }

    /// While the editor holds a pane by its title bar, carries a bar, or a
    /// pane's body is a panel picker (choosing another panel, adding a
    /// tab), the bar is withheld: drawn neither on its cover (it would cover
    /// the drop and the choices) nor in its dock (it would sit over the
    /// grid, which keeps no room for it). The lift itself holds.
    #[test]
    fn the_editor_withholds_the_bar_while_a_pane_is_held_or_a_picker_is_open() {
        use crate::state::Carried;
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let _ = app.update(Message::Layout(
            crate::app_message::LayoutMessage::ToggleEdit,
        ));
        let _ = app.settle_pane_layout();
        assert!(app.lifted_bar_box().is_some(), "the preview");
        assert!(!app.bar_withheld());
        let pane = app
            .layout
            .pane_of(super::PanelKind::NowPlaying)
            .expect("held");
        let main = app.layout.pane_of(super::PanelKind::Main).expect("held");

        type Edit = fn(&mut crate::state::LayoutState, iced::widget::pane_grid::Pane);
        // (what, the edit, whether it withholds the bar when it is on
        // another pane than the cover): a held pane or a carried bar can drop
        // on the cover; a picker is covered only on the cover itself.
        let edits: [(&str, Edit, bool); 4] = [
            (
                "a pane held",
                |layout, pane| layout.dragging = Some(pane),
                true,
            ),
            (
                "another panel chosen",
                |layout, pane| layout.choosing_panel = Some(pane),
                false,
            ),
            (
                "a tab added",
                |layout, pane| layout.adding_tab = Some(pane),
                false,
            ),
            (
                "a bar carried",
                |layout, _| layout.carrying = Some(Carried::Bar(Chrome::NavBar)),
                true,
            ),
        ];
        for (what, edit, elsewhere) in edits {
            for (on, withheld) in [(pane, true), (main, elsewhere)] {
                edit(&mut app.layout, on);
                assert_eq!(app.bar_withheld(), withheld, "{what}");
                assert_eq!(app.lifted_bar_box().is_none(), withheld, "{what}");
                assert_ne!(app.bar_place(), BarPlace::Docked, "{what}: still lifted");
                app.layout.dragging = None;
                app.layout.choosing_panel = None;
                app.layout.adding_tab = None;
                app.layout.carrying = None;
                assert!(!app.bar_withheld());
            }
        }
        // Outside the editor nothing withholds it.
        app.layout.editing = false;
        app.layout.dragging = Some(pane);
        assert!(!app.bar_withheld());
        assert!(app.lifted_bar_box().is_some());
    }

    /// With the setting off (every user's default) the events the lifted bar
    /// listens to change nothing main did not: unfocus keeps the bar's menu
    /// open, a play, a seek, a skip or a pointer over the cover asks for no
    /// frame, and the theater corner sits in the cover's corner.
    #[test]
    fn with_the_setting_off_its_events_change_nothing() {
        use crate::app_message::CrossPaneDragMessage;
        let _guard = BarGuard::take();
        let mut app = app(View::Queue, NOW_PLAYING_BESIDE, false);
        app.window.focused = true;
        let cover = app
            .pane_body_rect(
                app.layout
                    .pane_of(super::PanelKind::NowPlaying)
                    .expect("held"),
            )
            .center();
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Moved(cover)));
        assert!(!app.lifted_bar.bar_hovered);
        app.playback.playing = true;
        let _ = app.settle_pane_layout();
        let _ = app.update(Message::Playback(PlaybackMessage::Seek(12.0)));
        let _ = app.update(Message::CursorMovedCaptured(cover));
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Released));
        assert!(!app.lifted_bar.bar_hovered);
        let _ = app.update(Message::CursorLeftWindow);
        let now = Instant::now();
        tick(&mut app, now);
        assert!(!app.lifted_bar.chrome.is_shown());
        assert!(!app.lifted_bar_in_motion(now), "no frames asked for");
        assert_eq!(
            app.theater_corner_rise_on(super::PanelKind::NowPlaying),
            Some(0.0)
        );

        app.open_menu = Some(OpenMenu::PlayerModes);
        let _ = app.update(Message::WindowUnfocused);
        assert_eq!(app.open_menu, Some(OpenMenu::PlayerModes), "as on main");
    }

    #[test]
    fn it_slides_once_and_asks_for_frames_only_while_moving() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let start = Instant::now();
        assert!(!app.lifted_bar_in_motion(start), "at rest, hidden");
        app.lifted_bar_pointer(host_centre(&app));
        let now = Instant::now();
        assert!(app.lifted_bar_in_motion(now), "due to flip");
        tick(&mut app, now);
        let first = app.lifted_bar.chrome;
        assert!(first.is_shown());
        tick(&mut app, now + Duration::from_millis(16));
        assert_eq!(app.lifted_bar.chrome, first, "one flip");
        assert!(app.lifted_bar_in_motion(now + Duration::from_millis(16)));
        assert!(app.lifted_bar.offset(now + Duration::from_millis(16)) < 1.0);
        assert!(!app.lifted_bar_in_motion(now + SLIDE_DURATION + EPS));
        assert_eq!(app.lifted_bar.offset(now + SLIDE_DURATION + EPS), 0.0);
    }

    #[test]
    fn the_theater_corner_rides_above_the_bar_and_goes_with_it() {
        let _guard = BarGuard::take();
        // The cover fills the pane, so its corner is the pane's.
        crate::theme::set_cover_pane_fit(
            nokkvi_data::types::player_settings::CoverPaneFit::Stretch,
        );
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        // Down, the bar would slide in over the corner the icon sits in on
        // the next move, and a click meant for the icon would land on the
        // bar's volume or kebab: the icon goes with the bar.
        assert_eq!(
            app.theater_corner_rise_on(super::PanelKind::NowPlaying),
            None,
            "hidden with the bar"
        );
        app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
            since: Instant::now() - SLIDE_DURATION * 4,
            from: 0.0,
        };
        assert_eq!(
            app.theater_corner_rise_on(super::PanelKind::NowPlaying),
            Some(crate::widgets::player_bar::player_bar_height())
        );
        // No other pane hosts it: its icon keeps its own corner.
        assert_eq!(
            app.theater_corner_rise_on(super::PanelKind::Artwork),
            Some(0.0)
        );
        // Docked, every cover keeps its corner.
        app.settings.player_bar_over_cover = false;
        let _ = app.settle_pane_layout();
        assert_eq!(
            app.theater_corner_rise_on(super::PanelKind::NowPlaying),
            Some(0.0)
        );
    }

    /// A Native cover is a centred square: in a pane taller than wide it
    /// ends above the pane's bottom, and the icon sits on ITS corner. A bar
    /// that never reaches that corner leaves the icon where it is; one that
    /// does pushes it up only by the part that overlaps.
    #[test]
    fn the_theater_corner_rises_only_where_the_bar_reaches_the_cover() {
        use nokkvi_data::types::player_settings::CoverPaneFit;
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let (host, _) = app.lifted_bar_box().expect("lifted");
        let bar = crate::widgets::player_bar::player_bar_height();
        let gap = (host.height - host.width.min(host.height)) / 2.0;
        assert!(gap > bar, "a tall pane: {host:?}");
        let np = super::PanelKind::NowPlaying;
        assert_eq!(app.theater_corner_rise_on(np), Some(0.0), "down");
        app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
            since: Instant::now() - SLIDE_DURATION * 4,
            from: 0.0,
        };
        assert_eq!(
            app.theater_corner_rise_on(np),
            Some(0.0),
            "up, below the cover"
        );

        // A pane just taller than wide: the square ends 20 px above the
        // bottom, so the bar covers its corner by its height less 20.
        let width = host.width;
        let _ = app.handle_window_resized(1920.0, width + 40.0 + (1080.0 - host.height));
        let _ = app.settle_pane_layout();
        let (host, _) = app.lifted_bar_box().expect("lifted");
        let gap = (host.height - host.width.min(host.height)) / 2.0;
        assert!(gap > 0.0 && gap < bar, "{gap}");
        let rise = app
            .theater_corner_rise_on(np)
            .expect("shown while the bar is up");
        assert!((rise - (bar - gap)).abs() < 0.5, "{rise} vs {}", bar - gap);
        app.lifted_bar.chrome = crate::state::ChromeMotion::Hidden {
            since: Instant::now() - SLIDE_DURATION * 4,
            from: 0.0,
        };
        assert_eq!(
            app.theater_corner_rise_on(np),
            None,
            "down, it would cover the icon"
        );
    }

    #[test]
    fn moving_between_the_cover_and_the_bottom_edge_shows_where_it_went() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Queue, "row(60, main, tabs(*now-playing, albums))");
        assert!(matches!(app.bar_place(), BarPlace::OverCover(_)));
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar_target(Instant::now()), "at rest");

        // The cover goes behind a tab: the bar now floats at the bottom
        // edge, out of sight, with nothing to say so but a reveal.
        let pane = app
            .layout
            .pane_of(super::PanelKind::NowPlaying)
            .expect("held");
        let _ = app.update(Message::Layout(super::LayoutMessage::ShowTab(
            pane,
            super::PanelKind::View(nokkvi_data::types::pane_layout::PaneView::Albums),
        )));
        assert_eq!(app.bar_place(), BarPlace::Floating);
        assert!(app.lifted_bar_target(Instant::now()), "shows where it went");

        // And back on the cover, once the first hold is over.
        app.lifted_bar.release();
        let _ = app.update(Message::Layout(super::LayoutMessage::ShowTab(
            pane,
            super::PanelKind::NowPlaying,
        )));
        assert!(matches!(app.bar_place(), BarPlace::OverCover(_)));
        assert!(app.lifted_bar_target(Instant::now()), "shows where it went");

        // Neither a settle that moves nothing nor a docked bar reveals it.
        app.lifted_bar.release();
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar_target(Instant::now()));
    }

    /// The Bar style's slide: on its edge at rest, its own height past that
    /// edge hidden, on either edge; what the pointer's tests read is the part
    /// inside the host, the same rect the layer draws.
    #[test]
    fn the_bar_slides_its_own_height_past_its_edge() {
        use crate::update::bar_over_cover::{LiftEdge, bar_slid_rect};
        let _guard = BarGuard::take();
        let host = iced::Rectangle {
            x: 10.0,
            y: 20.0,
            width: 600.0,
            height: 400.0,
        };
        let floor = host.y + host.height;
        let up = bar_slid_rect(host, LiftEdge::Bottom, 0.0);
        assert_eq!(up.y + up.height, floor);
        assert_eq!(bar_slid_rect(host, LiftEdge::Bottom, 1.0).y, floor);
        assert_eq!(bar_slid_rect(host, LiftEdge::Top, 0.0).y, host.y);
        let gone = bar_slid_rect(host, LiftEdge::Top, 1.0);
        assert_eq!(gone.y + gone.height, host.y);

        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let now = Instant::now();
        app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
            since: now - SLIDE_DURATION / 2,
            from: 1.0,
        };
        let (host, edge) = app.lifted_bar_box().expect("lifted");
        let drawn = bar_slid_rect(host, edge, app.lifted_bar.offset(now));
        let seen = app.lifted_bar_rect(now).expect("drawn");
        assert!(seen.height > 0.0 && seen.height < drawn.height, "{seen:?}");
        let bottom = (drawn.y + drawn.height).min(host.y + host.height);
        assert!(
            (seen.y - drawn.y.max(host.y)).abs() < 0.01,
            "{seen:?} {drawn:?}"
        );
        assert!(
            (seen.y + seen.height - bottom).abs() < 0.01,
            "{seen:?} {drawn:?}"
        );
    }

    #[test]
    fn a_toast_sits_on_the_lifted_bar_as_on_a_docked_one() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Queue, "row(60, main, tabs(*albums, now-playing))");
        assert_eq!(app.bar_place(), BarPlace::Floating);
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0, "down: the edge");
        app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
            since: Instant::now() - SLIDE_DURATION * 4,
            from: 0.0,
        };
        // Flush on its top, as above the docked bar: a gap there showed a
        // sliver of the list's row between the toast and the bar.
        assert_eq!(
            app.lifted_bar_on_window_bottom(),
            crate::widgets::player_bar::player_bar_height()
        );
    }

    /// Up and at rest.
    fn up(app: &mut crate::Nokkvi) {
        app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
            since: Instant::now() - SLIDE_DURATION * 4,
            from: 0.0,
        };
    }

    /// The toast rides flush on the bar's top wherever the bar at rest
    /// reaches the band the toast takes on the window's bottom, not only
    /// where its host ends exactly on the floor: a cover over a Player Bar
    /// pane that steps aside ends at the split's 4 px gap (the toast at the
    /// window's edge covered the bar's controls), and a nav docked under a
    /// pane in the other column lifts the floor above the cover's bottom (the
    /// toast hung a nav's height above the bar).
    #[test]
    fn a_toast_rides_on_the_bar_wherever_the_bar_reaches_its_band() {
        let _guard = BarGuard::take();
        for (spec, short) in [
            ("col(90, row(60, main, now-playing), player-bar)", true),
            ("row(60, under(main, nav), now-playing)", false),
        ] {
            let mut app = quiet(View::Albums, spec);
            assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));
            let (host, _) = app.lifted_bar_box().expect("lifted");
            let gap = app.window.height - (host.y + host.height);
            if short {
                assert!(gap > 0.5 && gap < 8.0, "{spec}: the split's gap {gap}");
            } else {
                let floor = app.floating_bar_rect();
                assert!(
                    floor.y + floor.height < host.y + host.height - 0.5,
                    "{spec}"
                );
            }
            up(&mut app);
            let bar = app.lifted_bar_rect(Instant::now()).expect("drawn");
            assert!(
                (app.lifted_bar_on_window_bottom() - (app.window.height - bar.y)).abs() < 0.5,
                "{spec}: {} vs {}",
                app.lifted_bar_on_window_bottom(),
                app.window.height - bar.y
            );
        }
        // A cover ending mid-window leaves the toast on the window's edge.
        let mut app = quiet(View::Albums, "col(50, now-playing, main)");
        assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));
        up(&mut app);
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0, "mid-window");
        // So does a bar hanging from its host's top edge (Browsing Art
        // following a view), however far down that host reaches.
        let mut app = quiet(View::Albums, "row(60, main, browsing-art)");
        let BarPlace::OverCover(host) = app.bar_place() else {
            panic!("lifted onto the art")
        };
        assert_eq!(app.lifted_bar_edge(host), super::LiftEdge::Top);
        up(&mut app);
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0, "from the top");
    }

    /// A toast rides on the lifted bar only where it sits over it: in the
    /// classic layout the toast spans the list, and the bar sits on the
    /// Queue's artwork column beside it, so the toast stays on the window's
    /// bottom edge instead of bobbing with every slide.
    #[test]
    fn a_toast_beside_the_lifted_bar_stays_on_the_window_bottom() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Queue, "main");
        assert_eq!(app.bar_place(), BarPlace::OverCover(BarHost::QueueArtwork));
        up(&mut app);
        let bar = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert!(bar.height > 0.0);
        let span = app.bottom_chrome_span();
        assert!(
            span.left + span.width <= bar.x + 0.5,
            "the toast spans the list: {span:?} {bar:?}"
        );
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0);
    }

    #[test]
    fn docking_and_lifting_again_forgets_the_pointer_on_the_bar() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.lifted_bar.bar_hovered = true;
        app.settings.player_bar_over_cover = false;
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar.bar_hovered);
        app.lifted_bar.bar_hovered = true;
        app.settings.player_bar_over_cover = true;
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar.bar_hovered);
    }

    #[test]
    fn a_session_end_forgets_it() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.lifted_bar_pointer(host_centre(&app));
        app.lifted_bar.item = Some(crate::state::LiftedBarItem::Song("a".into()));
        let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);
        assert!(app.lifted_bar.pointer_until.is_none());
        assert!(app.lifted_bar.item.is_none());
        assert!(!app.lifted_bar.chrome.is_shown());
        assert!(!app.lifted_bar_target(Instant::now()), "nothing holds it");
        // On the login screen the bar docks, its record and the theme's
        // flag with it, and no motion asks for frames.
        app.screen = crate::Screen::Login;
        let _ = app.settle_pane_layout();
        assert_eq!(app.bar_place(), BarPlace::Docked);
        assert!(!crate::theme::bar_lifted());
        assert!(!app.lifted_bar_in_motion(Instant::now()));
    }

    /// The pointer reaches the bar through the root's own routes: the
    /// window's cursor stream and the window's cursor-left event.
    #[test]
    fn the_cursor_stream_and_leaving_the_window_reach_it() {
        use crate::app_message::CrossPaneDragMessage;
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Moved(
            host_centre(&app),
        )));
        let now = Instant::now();
        assert!(app.lifted_bar_target(now), "a move over the cover");
        assert!(app.lifted_bar_target(now + LEAVE_DELAY + EPS), "held 2.5 s");
        let _ = app.update(Message::CursorLeftWindow);
        assert!(
            !app.lifted_bar_target(Instant::now() + LEAVE_DELAY + EPS),
            "gone soon after the pointer leaves the window"
        );
    }

    /// The app menu holds the bar only while the bar carries it (Navigation
    /// Layout None), and the strip's menu only while the bar carries the
    /// strip: both menus are shared with other bars.
    #[test]
    fn the_app_menu_and_the_strip_menu_hold_it_only_from_the_bar() {
        use nokkvi_data::types::player_settings::{NavLayout, TrackInfoDisplay};
        let _guard = BarGuard::take();
        let nav = crate::theme::nav_layout();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.open_menu = Some(OpenMenu::Hamburger);
        crate::theme::set_nav_layout(NavLayout::None);
        let none = (app.bar_has_app_menu(), app.bar_menu_open());
        crate::theme::set_nav_layout(NavLayout::Top);
        let top = (app.bar_has_app_menu(), app.bar_menu_open());
        crate::theme::set_nav_layout(nav);
        assert_eq!(none, (true, true), "the bar carries the app menu");
        assert_eq!(top, (false, false), "the top bar's app menu");

        app.open_menu = Some(OpenMenu::Context {
            id: ContextMenuId::Strip,
            position: Point::ORIGIN,
        });
        crate::theme::set_track_info_display(TrackInfoDisplay::PlayerBar);
        assert!(crate::theme::player_bar_strip_edge().is_some());
        assert!(app.bar_menu_open(), "the strip on the bar");
        crate::theme::set_track_info_display(TrackInfoDisplay::TopBar);
        assert!(!app.bar_menu_open(), "the strip in the top chrome");
    }
}

// ============================================================================
// The menus: Over the Cover on the cover the bar sits on
// ============================================================================

mod menus {
    use nokkvi_data::types::pane_layout::PanelKind;

    use super::{BarGuard, NOW_PLAYING_BESIDE, app};
    use crate::{
        View,
        update::{
            bar_over_cover::{BarHost, BarPlace},
            pane_settings::{PaneSetting, PaneSettingValue},
        },
        widgets::context_menu::join_panel_groups,
    };

    /// `panel`'s settings rows, as the menu lists them.
    fn rows(app: &crate::Nokkvi, panel: PanelKind) -> Vec<String> {
        super::super::pane_settings::lines(&join_panel_groups(app.pane_setting_menu(panel)))
    }

    /// The rows from `# Over the Cover` to the next divider.
    fn over_the_cover(rows: &[String]) -> Vec<String> {
        rows.iter()
            .skip_while(|row| row.as_str() != "# Over the Cover")
            .skip(1)
            .take_while(|row| row.as_str() != "---")
            .cloned()
            .collect()
    }

    #[test]
    fn the_cover_the_bar_sits_on_lists_it_under_over_the_cover() {
        let _guard = BarGuard::take();
        let app = app(View::Albums, NOW_PLAYING_BESIDE, true);
        assert_eq!(
            over_the_cover(&rows(&app, PanelKind::NowPlaying)),
            ["[x] Lyrics", "[x] Visualizer", "[x] Player Bar"]
        );
        // With the setting off it is listed on the cover it would sit on,
        // so it can be turned on from there too.
        let app = super::app(View::Albums, NOW_PLAYING_BESIDE, false);
        assert_eq!(app.bar_place(), BarPlace::Docked);
        assert_eq!(
            over_the_cover(&rows(&app, PanelKind::NowPlaying)),
            ["[x] Lyrics", "[x] Visualizer", "[ ] Player Bar"]
        );
    }

    #[test]
    fn only_the_cover_that_hosts_lists_it() {
        let _guard = BarGuard::take();
        // Now Playing comes first in the host order: Browsing Art and the
        // Visualizer pane list nothing for the bar.
        let app = app(
            View::Albums,
            "row(50, main, col(50, now-playing, row(50, browsing-art, visualizer)))",
            true,
        );
        assert_eq!(
            app.bar_place(),
            super::host_pane(&app, PanelKind::NowPlaying)
        );
        for panel in [PanelKind::Artwork, PanelKind::Visualizer] {
            assert!(
                !rows(&app, panel)
                    .iter()
                    .any(|row| row.ends_with("Player Bar")),
                "{panel:?}"
            );
        }
    }

    #[test]
    fn a_visualizer_or_lyrics_pane_that_hosts_lists_it_last() {
        let _guard = BarGuard::take();
        for (spec, panel) in [
            ("row(50, main, visualizer)", PanelKind::Visualizer),
            ("row(50, main, lyrics)", PanelKind::Lyrics),
        ] {
            let app = app(View::Albums, spec, true);
            assert_eq!(app.bar_place(), super::host_pane(&app, panel));
            let rows = rows(&app, panel);
            let at = rows
                .iter()
                .position(|row| row == "# Over the Cover")
                .expect("an Over the Cover group");
            assert_eq!(
                rows[at..],
                [
                    "# Over the Cover",
                    "[x] Player Bar",
                    "---",
                    "# Over the Cover Style",
                    "[ ] Card",
                    "[x] Bar",
                    "---",
                    "[x] Auto-Hide",
                    "---",
                    "Reset to Defaults"
                ],
                "{panel:?}"
            );
        }
    }

    #[test]
    fn browsing_art_following_a_view_lists_it_under_the_views_rows() {
        let _guard = BarGuard::take();
        let app = app(View::Albums, "row(60, main, browsing-art)", true);
        assert!(!app.artwork_pane_shows_playing());
        assert_eq!(app.bar_place(), super::host_pane(&app, PanelKind::Artwork));
        // Following a view the pane draws no layer: the bar's row alone.
        assert_eq!(
            over_the_cover(&rows(&app, PanelKind::Artwork)),
            ["[x] Player Bar"]
        );
    }

    #[test]
    fn its_row_writes_the_one_global_setting() {
        let _guard = BarGuard::take();
        let app = app(View::Albums, NOW_PLAYING_BESIDE, true);
        let menu = join_panel_groups(app.pane_setting_menu(PanelKind::NowPlaying));
        let row = menu
            .iter()
            .find(|entry| entry.label == "Player Bar")
            .expect("the row");
        // The Settings row's own write path, as the bar's menu row uses.
        assert!(matches!(
            row.message,
            crate::app_message::Message::Layout(crate::app_message::LayoutMessage::SetPaneSetting(
                PaneSetting::BarOverCover,
                PaneSettingValue::Toggle(false)
            ))
        ));
        assert_eq!(
            PaneSetting::BarOverCover.settings_key(),
            Some("general.player_bar_over_cover")
        );
    }

    /// The style (Card / Bar) follows the Over the Cover row on the bar's
    /// own menu and on the cover that hosts it, while the setting is on, in
    /// the Settings row's words.
    #[test]
    fn the_style_choice_follows_the_over_the_cover_row_while_it_is_on() {
        let _guard = BarGuard::take();
        let style_rows = |rows: &[String]| -> Vec<String> {
            rows.iter()
                .skip_while(|row| row.as_str() != "# Over the Cover Style")
                .take_while(|row| row.as_str() != "---")
                .cloned()
                .collect()
        };
        let app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        for panel in [PanelKind::PlayerBar, PanelKind::NowPlaying] {
            let rows = rows(&app, panel);
            assert_eq!(
                style_rows(&rows),
                ["# Over the Cover Style", "[x] Card", "[ ] Bar"],
                "{panel:?}"
            );
            // Right after the Over the Cover group.
            let over = rows
                .iter()
                .position(|row| row == "# Over the Cover")
                .expect("the group");
            let style = rows
                .iter()
                .position(|row| row == "# Over the Cover Style")
                .expect("the style");
            assert_eq!(
                rows[over..style].iter().filter(|row| *row == "---").count(),
                1,
                "{panel:?}: {rows:?}"
            );
        }
        // Off, the style changes nothing on screen: no rows.
        let app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, false);
        for panel in [PanelKind::PlayerBar, PanelKind::NowPlaying] {
            assert!(style_rows(&rows(&app, panel)).is_empty(), "{panel:?}");
        }
        // The Settings row's own words and write path.
        assert_eq!(
            crate::Nokkvi::pane_setting_choices(PaneSetting::BarOverCoverStyle),
            ["Card", "Bar"]
        );
        assert_eq!(
            PaneSetting::BarOverCoverStyle.settings_key(),
            Some("general.player_bar_over_cover_style")
        );
        let app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        let menu = join_panel_groups(app.pane_setting_menu(PanelKind::PlayerBar));
        let bar = menu
            .iter()
            .find(|entry| entry.label == "Bar")
            .expect("the Bar row");
        assert!(matches!(
            bar.message,
            crate::app_message::Message::Layout(crate::app_message::LayoutMessage::SetPaneSetting(
                PaneSetting::BarOverCoverStyle,
                PaneSettingValue::Choice("Bar")
            ))
        ));
    }

    #[test]
    fn the_classic_queue_cover_offers_it_where_its_column_is_drawn() {
        let _guard = BarGuard::take();
        for over in [true, false] {
            let app = app(View::Queue, "main", over);
            assert_eq!(app.bar_would_host(), Some(BarHost::QueueArtwork), "{over}");
        }
        // Column dropped by width, the split view, Never: no row.
        let mut narrow = app(View::Queue, "main", true);
        let _ = narrow.handle_window_resized(900.0, 800.0);
        let _ = narrow.settle_pane_layout();
        assert_eq!(narrow.bar_would_host(), None);
        let mut split = app(View::Queue, "main", true);
        split.browsing_panel = Some(crate::views::BrowsingPanel::new());
        let _ = split.settle_pane_layout();
        assert_eq!(split.bar_would_host(), None);
        crate::theme::set_artwork_column_mode(
            nokkvi_data::types::player_settings::ArtworkColumnMode::Never,
        );
        assert_eq!(app(View::Queue, "main", false).bar_would_host(), None);
        // A library view: no host.
        assert_eq!(app(View::Albums, "main", true).bar_would_host(), None);
    }

    /// The classic Queue column lists the style after its Over the Cover row
    /// while the setting is on, in the cover panes' words and ticks, and a
    /// pick writes it through the panes' path.
    #[test]
    fn the_classic_queue_cover_lists_the_style_and_a_pick_writes_it() {
        use nokkvi_data::types::player_settings::OverCoverStyle;

        use crate::views::QueueMessage;
        let _guard = BarGuard::take();
        let style_rows = |now| {
            let rows = crate::update::pane_settings::bar_over_cover_style_rows(now, |_| {
                crate::app_message::Message::NoOp
            });
            super::super::pane_settings::lines(&rows)
        };
        assert_eq!(
            style_rows("Bar"),
            ["---", "# Over the Cover Style", "[ ] Card", "[x] Bar"]
        );
        // The pane's group, in the same words.
        let card = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        let pane = rows(&card, PanelKind::NowPlaying);
        let at = pane
            .iter()
            .position(|row| row == "# Over the Cover Style")
            .expect("the pane's style group");
        assert_eq!(pane[at..at + 3], style_rows("Card")[1..]);

        // The column lists it while it is the host and the setting is on.
        let mut app = app(View::Queue, "main", true);
        assert!(app.queue_column_lists_bar_over_cover());
        assert_eq!(
            app.settings.player_bar_over_cover_style,
            OverCoverStyle::Bar
        );
        // A pick takes the panes' write path, which closes the menu first
        // (the write itself needs a backend:
        // `pane_settings::the_classic_queue_columns_picks_write_the_setting`).
        app.open_menu = Some(crate::app_message::OpenMenu::Context {
            id: crate::app_message::ContextMenuId::ArtworkPanel(View::Queue),
            position: iced::Point::ORIGIN,
        });
        let _ = app.update(crate::app_message::Message::Queue(
            QueueMessage::SetBarOverCoverStyle("Card"),
        ));
        assert_eq!(app.open_menu, None);
    }

    /// The classic Queue column lists Auto-Hide after its style group while
    /// the setting is on (none while off), ticked as it stands; a pick sends
    /// the flipped value and takes the panes' write path.
    #[test]
    fn the_classic_queue_cover_lists_auto_hide_and_a_pick_writes_it() {
        use crate::{views::QueueMessage, widgets::base_slot_list_layout::ArtworkBleed};
        let _guard = BarGuard::take();
        let mut app = app(View::Queue, "main", true);
        assert!(app.queue_column_lists_bar_over_cover());
        app.settings.player_bar_over_cover_auto_hide = false;
        let listed = |app: &crate::Nokkvi| {
            app.build_queue_view_data(ArtworkBleed::NONE)
                .bar_over_cover_auto_hide
        };
        assert_eq!(listed(&app), Some(false));
        // The row the column draws from it: unticked, and a pick turns it on.
        let rows = crate::update::pane_settings::bar_over_cover_auto_hide_rows(
            false,
            QueueMessage::SetBarOverCoverAutoHide,
        );
        assert!(matches!(
            rows.as_slice(),
            [row] if matches!(row.message, QueueMessage::SetBarOverCoverAutoHide(true))
        ));
        // Off, the column lists neither the style nor Auto-Hide.
        app.settings.player_bar_over_cover = false;
        assert_eq!(listed(&app), None);
        app.settings.player_bar_over_cover = true;

        app.open_menu = Some(crate::app_message::OpenMenu::Context {
            id: crate::app_message::ContextMenuId::ArtworkPanel(View::Queue),
            position: iced::Point::ORIGIN,
        });
        let _ = app.update(crate::app_message::Message::Queue(
            QueueMessage::SetBarOverCoverAutoHide(true),
        ));
        assert_eq!(app.open_menu, None);
    }
}

// ============================================================================
// The Now Playing card (Over the Cover's Card style)
// ============================================================================

mod card {
    use std::time::{Duration, Instant};

    use iced::Point;
    use nokkvi_data::types::player_settings::{
        CoverCardPosition, CoverCardSurface, CoverPaneFit, OverCoverStyle,
    };

    use super::*;
    use crate::{
        app_message::{CrossPaneDragMessage, Message, OpenMenu},
        state::{HIDE_DELAY, SLIDE_DURATION},
        update::{
            bar_over_cover::{CARD_MIN_COVER_WIDTH, CardPlace, LEAVE_DELAY, TOAST_BAND, tick},
            cover_card::GROUND_FADE,
        },
        widgets::cover_card::card_rect,
    };

    const EPS: Duration = Duration::from_millis(5);
    /// The shipped Card Surface.
    const TINTED: CoverCardSurface = CoverCardSurface::Tinted;

    /// [`super::app`] in the Card style, the shipped one.
    pub(super) fn card_app(view: View, spec: &str, over: bool) -> crate::Nokkvi {
        styled_app(view, spec, over, OverCoverStyle::Card)
    }

    /// [`card_app`] focused, every hold released, the card down at rest.
    fn quiet(view: View, spec: &str) -> crate::Nokkvi {
        super::auto_hide::quiet(OverCoverStyle::Card, view, spec)
    }

    /// The card up at rest.
    fn shown(app: &mut crate::Nokkvi) {
        app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
            since: Instant::now() - SLIDE_DURATION * 4,
            from: 1.0,
        };
    }

    fn place(app: &crate::Nokkvi) -> CardPlace {
        app.cover_card_place().expect("a card")
    }

    #[test]
    fn the_card_sits_on_the_cover_that_hosts_the_bar_and_the_bar_style_draws_none() {
        let _guard = BarGuard::take();
        assert_eq!(
            crate::test_helpers::test_app()
                .settings
                .player_bar_over_cover_style,
            OverCoverStyle::Card,
            "Card is the shipped style"
        );
        let mut app = card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        let place = place(&app);
        let host = place.host.expect("on a cover");
        assert_eq!(
            BarPlace::OverCover(host),
            host_pane(&app, PanelKind::NowPlaying)
        );
        assert_eq!(place.position, CoverCardPosition::Bottom);

        app.settings.player_bar_over_cover_style = OverCoverStyle::Bar;
        assert_eq!(app.cover_card_place(), None);
    }

    /// Every surface draws Theme over a cover that is not the playing one
    /// (`cover_card_ground` reads this): the playing cover's colour over
    /// the view's album would be another album's.
    #[test]
    fn a_card_over_the_views_album_knows_it_is_not_the_playing_cover() {
        let _guard = BarGuard::take();
        let app = card_app(View::Albums, "row(60, main, browsing-art)", true);
        let place = place(&app);
        assert_eq!(place.position, CoverCardPosition::Top);
        assert!(!app.host_shows_playing_cover(place.host.expect("a cover")));

        let app = card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        assert!(app.host_shows_playing_cover(super::card::place(&app).host.expect("a cover")));
    }

    #[test]
    fn with_the_setting_off_there_is_no_card() {
        let _guard = BarGuard::take();
        let app = card_app(View::Albums, NOW_PLAYING_BESIDE, false);
        assert_eq!(app.cover_card_place(), None);
        assert_eq!(app.cover_card_rect(Instant::now()), None);
    }

    #[test]
    fn a_native_cover_puts_the_card_on_its_centred_square_and_a_crop_on_the_whole_pane() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
        // A wide, short pane: its Native cover is a square as tall as it.
        let app = card_app(View::Albums, "col(60, main, now-playing)", true);
        let place = place(&app);
        let pane = app.lifted_bar_host_rect(place.host.expect("a cover"));
        assert!(pane.width > pane.height);
        assert_eq!(place.area.width, pane.height);
        assert_eq!(place.area.height, pane.height);
        assert!((place.area.center_x() - pane.center_x()).abs() < 0.5);

        crate::theme::set_cover_pane_fit(CoverPaneFit::Crop);
        let app = card_app(View::Albums, "col(60, main, now-playing)", true);
        let place = super::card::place(&app);
        assert_eq!(
            place.area,
            app.lifted_bar_host_rect(place.host.expect("a cover"))
        );
    }

    /// Browsing Art following a view draws the view's album at Cover Pane
    /// Fit, whatever Cover Art says of the playing cover, so the card takes
    /// that shape: under Hide Everywhere it took the playing cover's Fill and
    /// spanned the pane over the band beside a Native square.
    #[test]
    fn browsing_art_on_a_view_puts_the_card_on_the_views_cover() {
        let _guard = BarGuard::take();
        let cover_art = crate::theme::artwork_cover();
        crate::theme::set_artwork_cover(
            nokkvi_data::types::player_settings::ArtworkCover::HideEverywhere,
        );
        crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
        let app = card_app(View::Albums, "col(60, main, browsing-art)", true);
        let subject = app.artwork_pane_subject();
        let place = app.cover_card_place();
        crate::theme::set_artwork_cover(cover_art);
        assert_eq!(subject, Some(crate::state::ArtSubject::View(View::Albums)));
        let place = place.expect("a card");
        let pane = app.lifted_bar_host_rect(place.host.expect("a cover"));
        assert!(pane.width > pane.height);
        assert_eq!(place.area.width, pane.height, "the album's square");
        assert!((place.area.center_x() - pane.center_x()).abs() < 0.5);
    }

    // ── Where it goes ───────────────────────────────────────────────────

    /// The card is narrower than the bar and sits on the cover: a cover pane
    /// too narrow for the bar hosts the card, one under
    /// `CARD_MIN_COVER_WIDTH` floats it, and so does a cover too short for
    /// the card and its gutters.
    #[test]
    fn the_card_takes_covers_by_its_own_size_and_floats_off_the_rest() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
        // ~480 px: too narrow for the bar, room for the card.
        let spec = "row(75, main, now-playing)";
        assert_eq!(
            app(View::Albums, spec, true).bar_place(),
            BarPlace::Floating
        );
        let app = card_app(View::Albums, spec, true);
        assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));

        // ~250 px: under the card's floor.
        let app = card_app(View::Albums, "row(87, main, now-playing)", true);
        let pane = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
        assert!(app.pane_body_rect(pane).width < CARD_MIN_COVER_WIDTH);
        assert_eq!(app.bar_place(), BarPlace::Floating);
        let place = super::card::place(&app);
        assert_eq!(place.host, None);
        assert_eq!(place.area, app.floating_bar_rect());
        assert_eq!(place.position, CoverCardPosition::Bottom);

        // A wide pane 150 px tall: its square is shorter than the card and
        // its gutters (the bar would sit on its Crop cover).
        let mut app = card_app(View::Albums, "col(86, main, now-playing)", true);
        let _ = app.handle_window_resized(1920.0, 1080.0);
        let _ = app.settle_pane_layout();
        let pane = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
        let body = app.pane_body_rect(pane);
        assert!(body.height < 200.0, "{body:?}");
        assert_eq!(app.bar_place(), BarPlace::Floating);
    }

    /// With the setting off, the menus' door in names the cover the style in
    /// force would take once it is on: the card's rule for the Card style
    /// (a ~480 px cover the bar passes over).
    #[test]
    fn with_the_setting_off_the_door_in_follows_the_style() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
        let spec = "row(75, main, now-playing)";
        let app = card_app(View::Albums, spec, false);
        assert_eq!(app.bar_place(), BarPlace::Docked);
        assert!(app.panel_could_host_bar(PanelKind::NowPlaying));
        assert_eq!(
            card_app(View::Albums, spec, true).bar_place(),
            host_pane(&app, PanelKind::NowPlaying)
        );
        // The Bar style keeps the bar's rule.
        assert!(!super::app(View::Albums, spec, false).panel_could_host_bar(PanelKind::NowPlaying));
    }

    /// A short wide cover (a strip along the window's bottom) hosts the
    /// compact card with tighter gutters, inside the cover, where the full
    /// card with its usual gutters would have floated over the strip and
    /// the list above it.
    #[test]
    fn a_short_wide_cover_hosts_the_compact_card_inside_it() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let mut app = quiet(View::Albums, "col(84, main, now-playing)");
        let cover = place(&app).area;
        assert!(cover.height < 200.0 && cover.width > 1000.0, "{cover:?}");
        assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert!(
            (card.height - 132.0).abs() < 0.01,
            "the compact rows: {card:?}"
        );
        assert!(card.y > cover.y && card.y + card.height < cover.y + cover.height);
    }

    /// The card always names the song: one that changes by itself brings it
    /// up wherever the strip is drawn (the bar's rule reads the strip).
    #[test]
    fn a_new_song_brings_the_card_up_wherever_the_strip_is() {
        use nokkvi_data::types::player_settings::TrackInfoDisplay;
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        crate::theme::set_track_info_display(TrackInfoDisplay::TopBar);
        assert!(!crate::theme::lifted_bar_names_song());
        app.scrobble.tracked_song_id = Some("first".into());
        app.note_bar_changes();
        assert!(!app.lifted_bar_target(Instant::now()), "the first song");
        app.scrobble.tracked_song_id = Some("second".into());
        app.note_bar_changes();
        assert!(app.lifted_bar_target(Instant::now()), "a new song");
    }

    // ── The Tinted ground's read ────────────────────────────────────────

    /// `app` playing station `id`, its logo's mini (and large) cached.
    fn playing_station(app: &mut crate::Nokkvi, id: &str, large: bool) -> String {
        use iced::widget::image::Handle;
        app.active_playback =
            crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
                station: nokkvi_data::types::radio_station::RadioStation {
                    id: id.into(),
                    name: id.into(),
                    stream_url: "http://example.invalid/stream".into(),
                    home_page_url: None,
                    cover_art: None,
                },
                icy_artist: None,
                icy_title: None,
                icy_url: None,
            });
        let pixel = || Handle::from_rgba(1, 1, vec![200, 40, 40, 255]);
        if !app.artwork.radio_art.contains(&id.to_string()) {
            app.artwork.radio_art.put(id.into(), pixel());
        }
        if large {
            app.artwork.radio_large_art.put(id.into(), pixel());
        }
        format!("radio:{id}")
    }

    fn mini_id(app: &crate::Nokkvi, id: &str) -> iced::advanced::image::Id {
        app.artwork
            .radio_art
            .peek(&id.to_string())
            .expect("cached")
            .id()
    }

    fn read(owner: &str, source_id: iced::advanced::image::Id) -> crate::state::CoverCardTint {
        crate::state::CoverCardTint {
            owner: owner.into(),
            source_id,
            tint: Some((iced::Color::BLACK, iced::Color::WHITE)),
            arrived: Instant::now(),
        }
    }

    /// One read per cover: the mini is read, and the large landing after it
    /// starts no second read (a second reading could move the colour
    /// mid-song, with no fade).
    #[test]
    fn the_large_cover_landing_after_the_mini_starts_no_second_read() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let owner = playing_station(&mut app, "s", false);
        assert!(app.cover_card_tint_task().is_some(), "the mini is read");
        let mini = mini_id(&app, "s");
        assert_eq!(
            app.artwork.cover_card_tint_pending,
            Some((owner.clone(), mini))
        );
        assert!(app.cover_card_tint_task().is_none(), "one read at a time");
        app.handle_cover_card_tint_ready(read(&owner, mini));
        assert!(app.cover_card_tint().is_some_and(|t| t.tint.is_some()));
        assert_eq!(app.artwork.cover_card_tint_pending, None);
        playing_station(&mut app, "s", true);
        assert!(
            app.cover_card_tint_task().is_none(),
            "the large is not read again"
        );
    }

    /// A read for a song skipped past (here, skipped to and back from) clears
    /// the guard but never takes the slot from the playing cover's colour.
    #[test]
    fn a_late_read_for_a_cover_no_longer_playing_leaves_the_slot_alone() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let a = playing_station(&mut app, "a", false);
        let a_mini = mini_id(&app, "a");
        let b = playing_station(&mut app, "b", false);
        let b_mini = mini_id(&app, "b");
        app.handle_cover_card_tint_ready(read(&b, b_mini));
        app.artwork.cover_card_tint_pending = Some((a.clone(), a_mini));
        app.handle_cover_card_tint_ready(read(&a, a_mini));
        assert_eq!(app.artwork.cover_card_tint_pending, None);
        assert_eq!(app.cover_card_tint().map(|t| t.owner.clone()), Some(b));
    }

    /// Where the dynamic accent has read the cover, the card takes its
    /// palette: no second read.
    #[test]
    fn the_accents_reading_of_the_cover_is_the_cards() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let owner = playing_station(&mut app, "s", false);
        let mini = mini_id(&app, "s");
        let palette = crate::theme::CoverPalette::from_colors(
            vec![crate::theme::AccentSeed::from_color(
                iced::Color::from_rgb8(30, 60, 220),
            )],
            0.5,
        );
        app.dynamic_accent.seeds.put(owner, (mini, palette));
        assert!(app.cover_card_tint_task().is_none());
        assert!(
            app.cover_card_tint()
                .is_some_and(|t| t.tint.is_some() && t.source_id == mini)
        );
    }

    // ── The Frosted surface ─────────────────────────────────────────────

    /// [`quiet`] on the Frosted surface.
    fn frosted(spec: &str) -> crate::Nokkvi {
        let mut app = quiet(View::Albums, spec);
        app.settings.player_bar_card_surface = CoverCardSurface::Frosted;
        app
    }

    /// The Frosted job on its way, finished: pictures marked as made from the
    /// thumbnail or from the full-size cover ([`frost_marks`]), no ground
    /// where it makes the small cover alone.
    fn finish_frost(app: &crate::Nokkvi) -> crate::state::CoverCardFrostRead {
        use iced::widget::image::Handle;
        let (source, work) = app
            .artwork
            .cover_card_frost_pending
            .clone()
            .expect("a job on its way");
        let mark = u8::from(source.large);
        let picture = || Some(Handle::from_rgba(1, 1, vec![mark, mark, mark, 255]));
        crate::state::CoverCardFrostRead {
            source,
            ground: picture().filter(|_| work != crate::state::FrostWork::Tile),
            tile: picture(),
            work,
        }
    }

    /// What the slot draws: whether its ground and its small cover come from
    /// the full-size cover.
    fn frost_marks(app: &crate::Nokkvi) -> (bool, bool) {
        use iced::widget::image::Handle;
        let mark = |handle: &Handle| match handle {
            Handle::Rgba { pixels, .. } => pixels[0] == 1,
            Handle::Path(..) | Handle::Bytes(..) => panic!("an RGBA picture"),
        };
        let pictures = app
            .artwork
            .cover_card_frost
            .as_ref()
            .and_then(|frost| frost.pictures.as_ref())
            .expect("pictures");
        (mark(&pictures.ground), mark(&pictures.tile))
    }

    fn frost_owner(app: &crate::Nokkvi) -> Option<String> {
        app.artwork
            .cover_card_frost
            .as_ref()
            .and_then(|frost| frost.source.as_ref())
            .map(|source| source.owner.clone())
    }

    /// The thumbnail's pictures go up first; the full-size cover landing
    /// after it sharpens the small cover, keeps the ground and starts no
    /// second fade, and then nothing is left to do.
    #[test]
    fn the_full_size_cover_sharpens_the_small_cover_alone() {
        let _guard = BarGuard::take();
        let mut app = frosted(NOW_PLAYING_BESIDE);
        playing_station(&mut app, "s", false);
        assert!(app.cover_card_frost_task().is_some(), "the thumbnail");
        assert!(app.cover_card_frost_task().is_none(), "one job at a time");
        let read = finish_frost(&app);
        app.handle_cover_card_frost_ready(read);
        assert_eq!(app.artwork.cover_card_frost_pending, None);
        assert_eq!(frost_marks(&app), (false, false));
        let arrived = app.artwork.cover_card_frost.as_ref().map(|f| f.arrived);
        assert!(app.cover_card_frost_task().is_none(), "made once");

        playing_station(&mut app, "s", true);
        assert!(app.cover_card_frost_task().is_some(), "the full size");
        let read = finish_frost(&app);
        app.handle_cover_card_frost_ready(read);
        assert_eq!(frost_marks(&app), (false, true));
        assert_eq!(
            app.artwork.cover_card_frost.as_ref().map(|f| f.arrived),
            arrived
        );
        assert!(app.cover_card_frost_task().is_none(), "nothing is sharper");
    }

    /// The thumbnail's job finishing after the full-size cover's never puts
    /// the blurry picture back (the bug class v0.36.1 fixed twice).
    #[test]
    fn a_late_thumbnail_never_replaces_the_full_size_cover() {
        let _guard = BarGuard::take();
        let mut app = frosted(NOW_PLAYING_BESIDE);
        playing_station(&mut app, "s", false);
        assert!(app.cover_card_frost_task().is_some());
        let mini = finish_frost(&app);
        playing_station(&mut app, "s", true);
        assert!(app.cover_card_frost_task().is_some(), "a sharper source");
        let large = finish_frost(&app);
        app.handle_cover_card_frost_ready(large);
        assert_eq!(frost_marks(&app), (true, true));
        app.handle_cover_card_frost_ready(mini);
        assert_eq!(frost_marks(&app), (true, true));
        assert!(app.cover_card_frost_task().is_none());
    }

    /// A job that made the small cover alone (the full-size cover landing
    /// after the thumbnail) and lands after a skip to another song and back
    /// takes nothing: it has no ground, so stored over the other song's
    /// pictures it left the card with none for the rest of the song. It does
    /// not clear the guard of the full job for that cover either.
    #[test]
    fn a_late_small_cover_alone_never_takes_the_slot_from_another_cover() {
        let _guard = BarGuard::take();
        let mut app = frosted(NOW_PLAYING_BESIDE);
        let a = playing_station(&mut app, "a", false);
        let _ = app.cover_card_frost_task();
        let read = finish_frost(&app);
        app.handle_cover_card_frost_ready(read);
        playing_station(&mut app, "a", true);
        assert!(
            app.cover_card_frost_task().is_some(),
            "the small cover alone"
        );
        let late = finish_frost(&app);
        assert!(late.work == crate::state::FrostWork::Tile && late.ground.is_none());

        let b = playing_station(&mut app, "b", true);
        assert!(app.cover_card_frost_task().is_some());
        let read = finish_frost(&app);
        app.handle_cover_card_frost_ready(read);
        assert_eq!(frost_owner(&app), Some(b.clone()));

        playing_station(&mut app, "a", false);
        assert!(app.cover_card_frost_task().is_some(), "both pictures of a");
        app.handle_cover_card_frost_ready(late);
        assert_eq!(frost_owner(&app), Some(b), "the late job took nothing");
        assert!(
            app.artwork.cover_card_frost_pending.is_some(),
            "the full job's guard stays"
        );
        assert!(app.cover_card_frost_task().is_none(), "one job at a time");
        let read = finish_frost(&app);
        app.handle_cover_card_frost_ready(read);
        assert_eq!(frost_owner(&app), Some(a));
        assert_eq!(frost_marks(&app), (true, true));
    }

    /// A job for a song skipped past clears the guard and takes nothing; the
    /// cover drawn before stays under the new one while that fades in.
    #[test]
    fn the_last_covers_frost_stays_until_the_playing_ones_lands() {
        let _guard = BarGuard::take();
        let mut app = frosted(NOW_PLAYING_BESIDE);
        let a = playing_station(&mut app, "a", true);
        let _ = app.cover_card_frost_task();
        let read_a = finish_frost(&app);
        app.handle_cover_card_frost_ready(read_a.clone());
        let b = playing_station(&mut app, "b", true);
        assert!(app.cover_card_frost_task().is_some());
        assert_eq!(frost_owner(&app), Some(a), "still the last cover's");
        let read_b = finish_frost(&app);
        app.handle_cover_card_frost_ready(read_a);
        assert!(app.artwork.cover_card_frost_pending.is_some());
        app.handle_cover_card_frost_ready(read_b);
        assert_eq!(frost_owner(&app), Some(b));
        assert!(
            app.artwork
                .cover_card_frost
                .as_ref()
                .is_some_and(|frost| frost.under.is_some())
        );
        assert!(app.cover_card_fading(Instant::now()), "it fades in");
    }

    /// A song with no cover does not keep the last song's: it goes once the
    /// accent's hold has run out, and not before.
    #[test]
    fn the_last_covers_frost_goes_when_no_new_one_comes() {
        let _guard = BarGuard::take();
        let mut app = frosted(NOW_PLAYING_BESIDE);
        let a = playing_station(&mut app, "a", true);
        let _ = app.cover_card_frost_task();
        let read = finish_frost(&app);
        app.handle_cover_card_frost_ready(read);
        playing_station(&mut app, "b", false);
        app.artwork.radio_art.pop(&"b".to_string());
        for _ in 0..crate::state::ACCENT_HOLD_TICKS {
            assert!(app.cover_card_frost_task().is_none(), "nothing cached");
        }
        assert_eq!(frost_owner(&app), Some(a));
        assert!(!app.cover_card_fading(Instant::now() + GROUND_FADE));
        let _ = app.cover_card_frost_task();
        assert_eq!(frost_owner(&app), None);
        // It fades out to the glyph as it faded in, and is then gone.
        let now = Instant::now();
        assert!(app.cover_card_fading(now));
        let leaving = app.cover_card_frosted_cover(now);
        assert!(leaving.under.is_some() && leaving.over.is_none());
        let gone = app.cover_card_frosted_cover(now + GROUND_FADE);
        assert!(gone.under.is_none() && gone.over.is_none());
        assert!(!app.cover_card_fading(now + GROUND_FADE));

        // Back to the song it was made for: made again, not taken for a cover
        // with no picture in it.
        playing_station(&mut app, "a", true);
        assert!(app.cover_card_frost_task().is_some());
    }

    /// A song that changed while the card drew no frost (another surface, the
    /// bar docked) leaves none of the last song's behind: coming back to
    /// Frosted never shows that cover beside the new title.
    #[test]
    fn coming_back_to_frosted_never_shows_the_last_songs_cover() {
        let _guard = BarGuard::take();
        type Leave = fn(&mut crate::Nokkvi, bool);
        let ways: [Leave; 2] = [
            |app, away| {
                app.settings.player_bar_card_surface = if away {
                    CoverCardSurface::Theme
                } else {
                    CoverCardSurface::Frosted
                };
            },
            |app, away| app.settings.player_bar_over_cover = !away,
        ];
        for leave in ways {
            let mut app = frosted(NOW_PLAYING_BESIDE);
            let a = playing_station(&mut app, "a", true);
            let _ = app.cover_card_frost_task();
            let read = finish_frost(&app);
            app.handle_cover_card_frost_ready(read);
            leave(&mut app, true);
            let _ = app.cover_card_ground_task();
            assert_eq!(frost_owner(&app), Some(a), "the same song: kept");
            playing_station(&mut app, "b", true);
            let _ = app.cover_card_ground_task();
            leave(&mut app, false);
            let drawn = app.cover_card_frosted_cover(Instant::now());
            assert!(drawn.under.is_none() && drawn.over.is_none());
        }
    }

    /// The ground is dimmed for one text colour: a theme with another makes
    /// it again. A cover that does not decode is not read again.
    #[test]
    fn the_frost_is_made_once_per_cover_and_text_colour() {
        let _guard = BarGuard::take();
        let mut app = frosted(NOW_PLAYING_BESIDE);
        playing_station(&mut app, "s", true);
        let _ = app.cover_card_frost_task();
        let mut read = finish_frost(&app);
        app.handle_cover_card_frost_ready(read.clone());
        assert!(app.cover_card_frost_task().is_none());
        let source = app.artwork.cover_card_frost.as_mut();
        if let Some(source) = source.and_then(|frost| frost.source.as_mut()) {
            source.ink = iced::Color::from_rgb(0.5, 0.1, 0.9);
        }
        assert!(app.cover_card_frost_task().is_some(), "another text colour");

        app.artwork.cover_card_frost = None;
        (read.ground, read.tile) = (None, None);
        app.handle_cover_card_frost_ready(read);
        assert!(app.cover_card_frost_task().is_none(), "no picture in it");
    }

    /// A pane dragged tall stacks the card, whose cover is then drawn several
    /// times larger on a tall ground: both are made again for that shape, in
    /// place, and a job for the shape before it takes nothing.
    #[test]
    fn a_pane_dragged_tall_takes_pictures_of_that_shape() {
        use crate::widgets::cover_frost::CardShape;
        let _guard = BarGuard::take();
        let mut app = card_app(View::Albums, "row(70, main, now-playing-card)", false);
        app.settings.player_bar_card_surface = CoverCardSurface::Frosted;
        playing_station(&mut app, "s", true);
        let pending = |app: &crate::Nokkvi| {
            let source = app.artwork.cover_card_frost_pending.as_ref();
            source.map(|(source, _)| source.shape)
        };
        assert!(app.cover_card_frost_task().is_some());
        assert_eq!(pending(&app), Some(CardShape::Tall));
        let tall = finish_frost(&app);
        app.handle_cover_card_frost_ready(tall.clone());
        let arrived = app.artwork.cover_card_frost.as_ref().map(|f| f.arrived);
        assert!(app.cover_card_frost_task().is_none(), "made once");

        app.window.height = 300.0;
        assert!(app.cover_card_frost_task().is_some(), "another shape");
        assert_eq!(pending(&app), Some(CardShape::Wide));
        let wide = finish_frost(&app);
        app.handle_cover_card_frost_ready(wide);
        let frost = app.artwork.cover_card_frost.as_ref().expect("drawn");
        assert_eq!(Some(frost.arrived), arrived, "no second fade");
        assert!(app.cover_card_frost_task().is_none());
        app.handle_cover_card_frost_ready(tall);
        let frost = app.artwork.cover_card_frost.as_ref().expect("drawn");
        assert_eq!(
            frost.source.as_ref().map(|s| s.shape),
            Some(CardShape::Wide),
            "a late job for the tall pane"
        );
    }

    /// A pane card with its cover beside the rows takes the ground nearest
    /// its proportions: a strip the wide one, a pane about as tall as it is
    /// wide a square one (the wide ground stretched that tall came out in
    /// vertical streaks), and a pane taller than wide stacks.
    #[test]
    fn a_pane_card_takes_the_ground_nearest_its_proportions() {
        use crate::widgets::cover_frost::CardShape;
        let _guard = BarGuard::take();
        for (spec, shape) in [
            ("col(78, main, now-playing-card)", CardShape::Wide),
            ("row(55, main, now-playing-card)", CardShape::Square),
            ("row(70, main, now-playing-card)", CardShape::Tall),
        ] {
            let mut app = card_app(View::Albums, spec, false);
            app.settings.player_bar_card_surface = CoverCardSurface::Frosted;
            (app.window.width, app.window.height) = (1587.0, 712.0);
            playing_station(&mut app, "s", true);
            assert!(app.cover_card_frost_task().is_some(), "{spec}");
            let pending = app.artwork.cover_card_frost_pending.as_ref();
            assert_eq!(
                pending.map(|(source, _)| source.shape),
                Some(shape),
                "{spec}"
            );
        }
    }

    /// The full-size cover is asked for once per cover wherever a Frosted
    /// card is drawn, and nothing runs for the other surfaces, the Bar
    /// style or a docked bar.
    #[test]
    fn the_frosted_card_asks_for_the_full_size_cover_once() {
        let _guard = BarGuard::take();
        // Browsing Art follows Albums: nothing else there loads the cover.
        let mut app = frosted("row(60, main, browsing-art)");
        let owner = playing_station(&mut app, "s", false);
        assert!(app.playing_cover_drawn_full_size());
        let _ = app.cover_card_ground_task();
        let asked = app.artwork.cover_card_large_asked.clone();
        assert_eq!(asked.as_ref().map(|(o, _)| o), Some(&owner));
        // Asked once: the next tick asks nothing for the same cover.
        assert!(app.cover_card_large_task().is_none(), "asked again");
        assert_eq!(app.artwork.cover_card_large_asked, asked);

        for surface in [CoverCardSurface::Tinted, CoverCardSurface::Theme] {
            let mut app = frosted("row(60, main, browsing-art)");
            playing_station(&mut app, "s", true);
            app.settings.player_bar_card_surface = surface;
            assert!(!app.playing_cover_drawn_full_size(), "{surface}");
            let _ = app.cover_card_ground_task();
            assert_eq!(app.artwork.cover_card_frost_pending, None, "{surface}");
            assert_eq!(app.artwork.cover_card_large_asked, None, "{surface}");
        }
        let mut app = frosted(NOW_PLAYING_BESIDE);
        playing_station(&mut app, "s", true);
        app.settings.player_bar_over_cover_style = OverCoverStyle::Bar;
        let _ = app.cover_card_ground_task();
        assert_eq!(app.artwork.cover_card_frost_pending, None, "the Bar style");
    }

    /// A Frosted card too narrow for its small cover (under a 498 px cover)
    /// asks for no full-size cover: its ground is the thumbnail's to a few
    /// levels, so it would fetch and decode one per song for nothing. Wider,
    /// the small cover is drawn and asks for it.
    #[test]
    fn a_frosted_card_with_no_small_cover_asks_for_no_full_size_cover() {
        let _guard = BarGuard::take();
        // Browsing Art follows Albums: nothing else there loads the cover.
        let mut app = frosted("row(60, main, browsing-art)");
        playing_station(&mut app, "s", false);
        let _ = app.handle_window_resized(1100.0, 900.0);
        let _ = app.settle_pane_layout();
        let cover = place(&app).area.width;
        assert!(cover < 498.0, "a {cover} px cover");
        assert!(!app.playing_cover_drawn_full_size());
        let _ = app.cover_card_ground_task();
        assert_eq!(app.artwork.cover_card_large_asked, None);
        assert!(app.artwork.cover_card_frost_pending.is_some(), "its ground");

        let _ = app.handle_window_resized(1920.0, 1080.0);
        let _ = app.settle_pane_layout();
        assert!(app.playing_cover_drawn_full_size());
        let _ = app.cover_card_ground_task();
        assert!(app.artwork.cover_card_large_asked.is_some());
    }

    /// The card's size follows its surface everywhere at once: the hover, the
    /// theater icon and the toasts read the rect that is drawn. A surface
    /// picked from the card's own menu, with the pointer on the card, leaves
    /// it held; a pointer the smaller card shrank away from lets it go.
    #[test]
    fn a_new_card_surface_keeps_the_pointer_that_is_still_on_the_card() {
        let _guard = BarGuard::take();
        let mut app = frosted(NOW_PLAYING_BESIDE);
        shown(&mut app);
        let _ = app.settle_pane_layout();
        let frosted_card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert_eq!(frosted_card, place(&app).rest());
        let on_both = frosted_card.center();
        let on_frosted = Point::new(frosted_card.x + 4.0, on_both.y);
        for (pointer, stays) in [(on_both, true), (on_frosted, false)] {
            app.settings.player_bar_card_surface = CoverCardSurface::Frosted;
            let _ = app.settle_pane_layout();
            app.lifted_bar_pointer(pointer);
            assert!(app.lifted_bar.bar_hovered);
            app.settings.player_bar_card_surface = CoverCardSurface::Tinted;
            let _ = app.settle_pane_layout();
            let tinted = app.lifted_bar_rect(Instant::now()).expect("drawn");
            assert!(tinted.width < frosted_card.width);
            assert_eq!(app.lifted_bar.bar_hovered, stays, "{pointer:?}");
        }
    }

    // ── The card in a pane of its own ───────────────────────────────────

    /// The card as a pane's panel is the player bar: no bar is docked, the
    /// card fills its pane, and its ground is read there with Over the Cover
    /// off. Where the panes are not drawn the bar is docked again.
    #[test]
    fn a_card_pane_takes_the_docked_bars_place() {
        use nokkvi_data::types::pane_layout::Chrome;

        use crate::update::layout::ChromePlace;
        let _guard = BarGuard::take();
        let mut app = card_app(View::Albums, "col(70, main, now-playing-card)", false);
        app.settings.player_bar_card_surface = CoverCardSurface::Frosted;
        let pane = app
            .layout
            .pane_of(PanelKind::NowPlayingCard)
            .expect("a pane");
        assert_eq!(app.bar_place(), BarPlace::Docked);
        assert_eq!(
            app.chrome_place(Chrome::PlayerBar),
            ChromePlace::Panel(pane)
        );
        assert_eq!(app.card_pane_body(), Some(app.pane_body_rect(pane)));
        let (bar, body) = (app.chrome_rect(Chrome::PlayerBar), app.pane_body_rect(pane));
        assert_eq!((bar.x, bar.width), (body.x, body.width), "across the pane");
        assert!(
            bar.y > body.y && bar.y + bar.height < body.y + body.height,
            "what rides on it rides on its rows"
        );
        playing_station(&mut app, "s", false);
        assert!(app.playing_cover_drawn_full_size(), "for its small cover");
        assert!(app.cover_card_frost_task().is_some());
        app.settings.player_bar_card_surface = CoverCardSurface::Tinted;
        assert!(app.cover_card_tint_task().is_some());

        app.theater.active = true;
        assert_eq!(app.card_pane_body(), None, "Theater Mode has its own bar");
    }

    /// The toasts and the bottom band ride on the card's rows in its pane,
    /// as on the player bar in its own: the card's ground fills the pane, and
    /// riding on its top edge put a toast over the top navigation (a pane
    /// the window's height tall) or, with the sidebar, out of the window.
    #[test]
    fn the_toasts_ride_on_a_card_panes_rows() {
        let _guard = BarGuard::take();
        for surface in [CoverCardSurface::Frosted, TINTED] {
            let mut app = card_app(View::Albums, "row(70, main, now-playing-card)", false);
            app.settings.player_bar_card_surface = surface;
            let pane = app
                .layout
                .pane_of(PanelKind::NowPlayingCard)
                .expect("a pane");
            let body = app.pane_body_rect(pane);
            let reserve = app.bottom_chrome_reserve();
            assert!(
                reserve < app.window.height - body.y - body.height / 4.0,
                "{surface:?}: {reserve} of a {} px window",
                app.window.height
            );
            assert!(reserve > 0.0, "{surface:?}");
        }
    }

    /// A card behind a tab keeps its pane as wide as it needs, as the
    /// heights take the tallest tab: bringing the card's tab up (a click,
    /// Ctrl+Tab) never pushes the panes past the window, where they stop
    /// being drawn and the tab strip with them.
    #[test]
    fn a_card_behind_a_tab_keeps_its_panes_width() {
        let _guard = BarGuard::take();
        let mut app = card_app(
            View::Albums,
            "row(50, main, tabs(*lyrics, now-playing-card))",
            false,
        );
        let pane = app
            .layout
            .pane_of(PanelKind::NowPlayingCard)
            .expect("a pane");
        let mut fitted = 0;
        for width in (300..=640).step_by(4) {
            let _ = app.handle_window_resized(width as f32, 800.0);
            let _ = app.layout.show_tab(pane, PanelKind::Lyrics);
            if !app.layout_fits() {
                continue;
            }
            fitted += 1;
            assert!(app.layout.show_tab(pane, PanelKind::NowPlayingCard));
            assert!(app.layout_fits(), "the card's tab up at {width} px");
        }
        assert!(fitted > 0, "some width fits");
    }

    /// The song's menu opened on a card in a pane stays open: the settle
    /// closes it only where no card is drawn.
    #[test]
    fn a_card_panes_song_menu_stays_open() {
        let _guard = BarGuard::take();
        for (spec, stays) in [
            ("col(70, main, now-playing-card)", true),
            ("col(70, main, queue)", false),
        ] {
            let mut app = card_app(View::Albums, spec, false);
            app.open_menu = Some(OpenMenu::Context {
                id: crate::app_message::ContextMenuId::CoverCardSong,
                position: Point::ORIGIN,
            });
            let _ = app.settle_pane_layout();
            assert_eq!(app.open_menu.is_some(), stays, "{spec}");
        }
    }

    /// A Now Playing Card pane keeps the card beside any cover in the layout,
    /// with Over the Cover on, in either style: the user put the card there,
    /// and it left for the cover and the pane gave its room to the cover's
    /// (the owner, 2026-12-17: a Browsing Art or a Visualizer pane beside it
    /// "merged" with the card). A Player Bar pane still steps aside.
    #[test]
    fn a_card_pane_keeps_the_card_beside_a_cover() {
        let _guard = BarGuard::take();
        for cover in ["now-playing", "browsing-art", "visualizer", "lyrics"] {
            for style in [OverCoverStyle::Card, OverCoverStyle::Bar] {
                let spec = format!("col(50, now-playing-card, row(50, main, {cover}))");
                let app = styled_app(View::Queue, &spec, true, style);
                let pane = app
                    .layout
                    .pane_of(PanelKind::NowPlayingCard)
                    .expect("a pane");
                assert!(!app.grid_bar_lifted(), "{spec} {style:?}");
                assert_eq!(app.bar_place(), BarPlace::Docked, "{spec} {style:?}");
                assert!(app.cover_card_place().is_none(), "{spec} {style:?}");
                assert!(!app.bar_pane_steps_aside(pane), "{spec} {style:?}");
                assert!(app.card_pane_body().is_some(), "{spec} {style:?}");
            }
        }
        let app = card_app(View::Albums, "col(70, main, now-playing-card)", true);
        assert!(app.card_pane_body().is_some(), "no cover at all");
        // The Player Bar pane is where the bar docks: it still lifts.
        let app = card_app(
            View::Albums,
            "col(70, row(60, main, now-playing), player-bar)",
            true,
        );
        let pane = app.layout.pane_of(PanelKind::PlayerBar).expect("a pane");
        assert!(app.cover_card_place().is_some(), "on the cover");
        assert!(app.bar_pane_steps_aside(pane));
    }

    /// Its menu lists what shapes it there, and its reset puts back that.
    #[test]
    fn a_card_panes_menu_lists_its_surface_and_seek_style() {
        use crate::update::pane_settings::PaneSetting as S;
        let _guard = BarGuard::take();
        let app = card_app(View::Albums, "col(70, main, now-playing-card)", false);
        let listed = app.pane_menu_settings(PanelKind::NowPlayingCard);
        assert_eq!(listed.first(), Some(&S::CardSurface));
        assert!(matches!(
            listed[1..],
            [S::SeekbarStyle | S::MiniSeekbarStyle]
        ));
        assert_eq!(app.pane_reset_settings(PanelKind::NowPlayingCard), listed);
    }

    /// Settings lists Card Surface while the layout holds a card pane with
    /// Over the Cover off, also when the layout changes with Settings open.
    #[test]
    fn settings_lists_the_card_surface_for_a_card_pane() {
        use crate::views::settings::items::SettingsEntry;
        let listed = |app: &crate::Nokkvi| {
            app.settings_page.cached_entries.iter().any(|entry| {
                matches!(entry, SettingsEntry::Item(row)
                    if row.key.as_ref() == "general.player_bar_card_surface")
            })
        };
        let _guard = BarGuard::take();
        let mut app = card_app(View::Settings, "col(70, main, queue)", false);
        app.screen = crate::Screen::Home;
        app.settings_page.active_category = crate::views::settings::SettingsTab::Interface;
        app.settings_page.config_dirty = true;
        app.refresh_settings_entries_if_dirty();
        let _ = app.settle_pane_layout();
        assert!(!listed(&app), "no card in the layout");
        for (spec, shown) in [
            ("col(70, main, now-playing-card)", true),
            ("col(70, main, queue)", false),
            ("col(70, main, tabs(*queue, now-playing-card))", true),
        ] {
            let layout = nokkvi_data::types::pane_layout::PaneLayout::parse(spec).expect(spec);
            app.layout.set_layout(&layout);
            let _ = app.settle_pane_layout();
            assert_eq!(listed(&app), shown, "{spec}");
        }
    }

    /// Floating, the card sits at the bottom centre of the content column,
    /// out of sight until the catch strip brings it up.
    #[test]
    fn a_floating_card_sits_bottom_centre_and_comes_up_from_the_catch_strip() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Queue, "row(60, main, tabs(*albums, now-playing))");
        assert_eq!(app.bar_place(), BarPlace::Floating);
        let area = app.floating_bar_rect();
        let rest = card_rect(area, CoverCardPosition::Bottom, TINTED);
        assert!((rest.center_x() - area.center_x()).abs() < 0.5);
        assert!(rest.y + rest.height < area.y + area.height);
        // Down: nothing of it shows.
        let card = app.cover_card_rect(Instant::now()).expect("drawn");
        assert_eq!(card.height, 0.0);
        // Over the list, nothing; at the bottom edge it comes up.
        app.lifted_bar_pointer(area.center());
        assert!(!app.lifted_bar_target(Instant::now()));
        app.lifted_bar_pointer(Point::new(area.center_x(), area.y + area.height - 2.0));
        let now = Instant::now();
        assert!(app.lifted_bar_target(now));
        assert!(!app.lifted_bar_target(now + LEAVE_DELAY + EPS));
        // Up, it is where it rests, and the pointer on it holds it.
        shown(&mut app);
        assert_eq!(app.cover_card_rect(Instant::now()), Some(rest));
        app.lifted_bar_pointer(rest.center());
        assert!(app.lifted_bar.bar_hovered);
        assert!(app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4));
    }

    // ── The card's rect is the bar's ────────────────────────────────────

    /// The card, not a strip as wide as its cover, is what the pointer
    /// holds: beside the card, where the bar would have been, is the cover.
    #[test]
    fn the_pointer_on_the_card_holds_it_and_beside_it_does_not() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let place = place(&app);
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert_eq!(
            card,
            card_rect(place.area, CoverCardPosition::Bottom, TINTED)
        );
        assert!(card.width < place.area.width);
        app.lifted_bar_pointer(card.center());
        assert!(app.lifted_bar.bar_hovered);
        assert!(app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4));
        // Level with the card, in the margin beside it.
        app.lifted_bar_pointer(Point::new(place.area.x + 4.0, card.center_y()));
        assert!(!app.lifted_bar.bar_hovered);
        // Under it, in its gutter.
        app.lifted_bar_pointer(Point::new(card.center_x(), card.y + card.height + 4.0));
        assert!(!app.lifted_bar.bar_hovered);
    }

    #[test]
    fn a_card_rising_under_a_stopped_pointer_is_hovered() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let rest = card_rect(place(&app).area, CoverCardPosition::Bottom, TINTED);
        app.lifted_bar_pointer(rest.center());
        assert!(!app.lifted_bar.bar_hovered, "down: not on it yet");
        let now = Instant::now();
        tick(&mut app, now);
        tick(&mut app, now + SLIDE_DURATION * 2);
        assert!(app.lifted_bar.bar_hovered);
    }

    /// A Native cover is a square in its pane: the band of pane around it
    /// is not the cover, and does not bring the card up.
    #[test]
    fn the_cover_not_the_pane_around_it_brings_the_card_up() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let place = place(&app);
        let pane = app.lifted_bar_host_rect(place.host.expect("a cover"));
        assert!(pane.height > place.area.height + 40.0, "a tall pane");
        app.lifted_bar_pointer(Point::new(pane.center_x(), pane.y + 10.0));
        assert!(!app.lifted_bar_target(Instant::now()));
        app.lifted_bar_pointer(place.area.center());
        assert!(app.lifted_bar_target(Instant::now()));
    }

    /// A seek or volume drag never loses the card: the slider captures the
    /// moves, so no hover hold sees them, and the pointer may leave the
    /// card, the cover or the window before the release.
    #[test]
    fn a_press_on_the_card_holds_it_until_the_release() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        app.lifted_bar_pointer(card.center());
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
        assert!(app.lifted_bar.card_pressed);
        // The drag leaves the window: the hover goes, the press holds.
        app.lifted_bar_pointer_left();
        let later = Instant::now() + HIDE_DELAY * 4;
        assert!(app.lifted_bar_target(later));
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Released));
        assert!(!app.lifted_bar.card_pressed);
        assert!(!app.lifted_bar_target(later));

        // A press on the cover beside the card holds nothing.
        app.lifted_bar_pointer(Point::new(card.x - 8.0, card.center_y()));
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
        assert!(!app.lifted_bar.card_pressed);
        // Nor does one on a card still down, and it lets go of a press the
        // card missed the release of.
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.lifted_bar.card_pressed = true;
        app.lifted_bar_pointer(card.center());
        app.lifted_bar_pressed();
        assert!(!app.lifted_bar.card_pressed);
        // Docking forgets a press held on the card.
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.lifted_bar.card_pressed = true;
        app.settings.player_bar_over_cover = false;
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar.card_pressed);
    }

    /// The Bar style keeps its behaviour: a press is no hold there.
    #[test]
    fn a_press_on_the_bar_style_holds_nothing() {
        let _guard = BarGuard::take();
        let mut app = super::app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.window.focused = true;
        shown(&mut app);
        let bar = app.lifted_bar_rect(Instant::now()).expect("drawn");
        app.lifted_bar_pointer(bar.center());
        app.lifted_bar_pressed();
        assert!(!app.lifted_bar.card_pressed);
    }

    /// A slider or the Classic seek handle captures the moves while it
    /// drags, so the cursor stream never says the pointer left the card or
    /// the bar: the release tests the hover where the drag ended. It stayed
    /// up on the hover from before the press until the hand next moved.
    #[test]
    fn a_captured_drag_tests_the_hover_at_its_release() {
        let _guard = BarGuard::take();
        for style in [OverCoverStyle::Card, OverCoverStyle::Bar] {
            let fresh = || {
                let mut app = super::auto_hide::quiet(style, View::Albums, NOW_PLAYING_BESIDE);
                shown(&mut app);
                let bar = app.lifted_bar_rect(Instant::now()).expect("drawn");
                let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Moved(
                    bar.center(),
                )));
                assert!(app.lifted_bar.bar_hovered, "{style:?}: on it");
                let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
                (app, bar)
            };
            let release = |app: &mut crate::Nokkvi, at: Point| {
                let _ = app.update(Message::CursorMovedCaptured(at));
                let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Released));
            };

            // Dragged below the window: up through the drag, resting after.
            let (mut app, bar) = fresh();
            let _ = app.update(Message::CursorMovedCaptured(Point::new(
                bar.center_x(),
                bar.y - 40.0,
            )));
            assert!(
                app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4),
                "{style:?}: the drag keeps it up"
            );
            release(&mut app, Point::new(bar.center_x(), 1080.0 + 100.0));
            assert!(!app.lifted_bar.bar_hovered, "{style:?}");
            assert!(
                !app.lifted_bar_target(Instant::now() + LEAVE_DELAY + EPS),
                "{style:?}: off the cover, it goes as the pointer leaving it"
            );

            // Released on the cover off the bar: it rests after the delay.
            let (mut app, bar) = fresh();
            let (host, _) = app.lifted_bar_box().expect("lifted");
            let cover = app.cover_card_place().map_or(host, |place| place.area);
            release(&mut app, Point::new(cover.x + 4.0, cover.y + 4.0));
            assert!(!bar.contains(Point::new(cover.x + 4.0, cover.y + 4.0)));
            assert!(!app.lifted_bar.bar_hovered, "{style:?}");
            let released = Instant::now();
            assert!(app.lifted_bar_target(released + LEAVE_DELAY + EPS));
            assert!(
                !app.lifted_bar_target(released + HIDE_DELAY + EPS),
                "{style:?}: a pointer resting on the cover lets it go"
            );

            // Released back on it: the pointer holds it.
            let (mut app, bar) = fresh();
            release(&mut app, bar.center());
            assert!(app.lifted_bar.bar_hovered, "{style:?}");
            assert!(app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4));
        }

        // A click with no captured move tests nothing: a press on the cover
        // under a pointer long at rest brings no card up.
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.lifted_bar.pointer = Some(place(&app).area.center());
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Released));
        assert!(!app.lifted_bar_target(Instant::now()));
    }

    /// The heart is the playing song's: none with nothing queued or on a
    /// station, where a click stars nothing (it toasted "No track is
    /// currently playing").
    #[test]
    fn the_cards_heart_is_there_only_for_a_song() {
        let _guard = BarGuard::take();
        let mut app = card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        assert_eq!(app.cover_card_starred(), None, "nothing queued");
        app.scrobble.tracked_song_id = Some("song-1".into());
        assert_eq!(app.cover_card_starred(), Some(false), "a song");
        app.active_playback =
            crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
                station: nokkvi_data::types::radio_station::RadioStation {
                    id: "r1".into(),
                    name: "KEXP".into(),
                    stream_url: "http://example.invalid/kexp".into(),
                    home_page_url: None,
                    cover_art: None,
                },
                icy_artist: None,
                icy_title: None,
                icy_url: None,
            });
        assert_eq!(
            app.cover_card_starred(),
            None,
            "a station, a queue song behind it"
        );
    }

    #[test]
    fn losing_focus_lets_a_pressed_card_go() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        app.lifted_bar_pointer(card.center());
        app.lifted_bar_pressed();
        app.lifted_bar_unfocused();
        assert!(!app.lifted_bar.card_pressed);
    }

    // ── The theater corner and the toasts ───────────────────────────────

    /// The icon moves only where the card at rest would cover it: a cover
    /// wider than the card's cap leaves the corner free.
    #[test]
    fn the_theater_corner_moves_only_where_the_card_covers_it() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let np = PanelKind::NowPlaying;
        // A 768 px cover: the 520 px card leaves 124 px each side.
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        assert!(place(&app).area.width > 700.0);
        assert_eq!(app.theater_corner_rise_on(np), Some(0.0), "down");
        shown(&mut app);
        assert_eq!(app.theater_corner_rise_on(np), Some(0.0), "up");

        // A 480 px cover: the card reaches the corner.
        let mut app = quiet(View::Albums, "row(75, main, now-playing)");
        let cover = place(&app).area;
        assert!(cover.width < 500.0);
        assert_eq!(app.theater_corner_rise_on(np), None, "down: goes with it");
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        let rise = app.theater_corner_rise_on(np).expect("up: above it");
        assert!((rise - (cover.y + cover.height - card.y)).abs() < 0.5);
    }

    /// A short cover whose card covers the corner leaves no room above the
    /// card for the icon: it goes while the card shows, rather than being
    /// squeezed to nothing.
    #[test]
    fn the_theater_corner_goes_where_no_room_is_left_above_the_card() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let np = PanelKind::NowPlaying;
        let mut app = quiet(View::Albums, "row(84, main, col(84, empty, now-playing))");
        let cover = place(&app).area;
        assert!(cover.width < 400.0 && cover.height < 200.0, "{cover:?}");
        assert_eq!(app.bar_place(), host_pane(&app, np));
        shown(&mut app);
        assert_eq!(app.theater_corner_rise_on(np), None);
    }

    /// Mid-slide, the toast follows the card only where the card at rest
    /// reaches the band: on a big cover the sliding card passes through the
    /// band without carrying the toast up and dropping it.
    #[test]
    fn a_sliding_card_carries_the_toast_only_where_it_rests_in_the_band() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let mid = |app: &mut crate::Nokkvi| {
            app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
                since: Instant::now() - SLIDE_DURATION / 8,
                from: 1.0,
            };
        };
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        mid(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert!(card.height > 0.0, "{card:?}");
        assert!(
            card.y + card.height > app.window.height - TOAST_BAND,
            "in the band: {card:?}"
        );
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0);

        let mut app = quiet(View::Albums, "row(75, main, now-playing)");
        mid(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert!((app.lifted_bar_on_window_bottom() - (app.window.height - card.y)).abs() < 0.5);
    }

    /// A toast rides on the card only where the card reaches the band the
    /// toast takes along the window's bottom; on a big cover the card's
    /// gutter leaves the toast its place under it.
    #[test]
    fn a_toast_sits_on_the_card_only_where_it_reaches_the_bottom_band() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        // The 768 px cover's 38 px gutter clears the band.
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert!(card.y + card.height < app.window.height - TOAST_BAND);
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0);

        // A 480 px cover's 24 px gutter does not: the toast sits on the card.
        let mut app = quiet(View::Albums, "row(75, main, now-playing)");
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0, "down");
        shown(&mut app);
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert!(card.y + card.height > app.window.height - TOAST_BAND);
        assert!((app.lifted_bar_on_window_bottom() - (app.window.height - card.y)).abs() < 0.5);

        // Nor does a card hanging from the top of a tall cover (a Top card
        // on a short cover along the floor does: `mod card`'s Card
        // Position tests).
        let mut app = quiet(View::Albums, "row(75, main, browsing-art)");
        shown(&mut app);
        assert_eq!(place(&app).position, CoverCardPosition::Top);
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0);
    }

    /// Nor does a card beside the toast: on a short window the card on the
    /// classic Queue column reaches the band, but the toast spans the list
    /// beside the column, with nothing under it to ride on.
    #[test]
    fn a_toast_beside_the_card_stays_on_the_window_bottom() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Queue, "main");
        let _ = app.handle_window_resized(1920.0, 540.0);
        let _ = app.settle_pane_layout();
        assert_eq!(app.bar_place(), BarPlace::OverCover(BarHost::QueueArtwork));
        shown(&mut app);
        let rest = card_rect(place(&app).area, CoverCardPosition::Bottom, TINTED);
        assert!(
            rest.y + rest.height > app.window.height - TOAST_BAND,
            "in the band: {rest:?}"
        );
        let span = app.bottom_chrome_span();
        assert!(span.left + span.width <= rest.x, "{span:?} {rest:?}");
        assert_eq!(app.lifted_bar_on_window_bottom(), 0.0);
    }

    // ── The editor ──────────────────────────────────────────────────────

    #[test]
    fn the_editor_previews_the_card_and_withholds_it_with_the_bar() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
        let _ = app.settle_pane_layout();
        assert!(app.layout.editing);
        assert!(app.cover_card_place().is_some(), "the preview");
        assert!(app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4));
        // A pane held by its title bar: withheld, as the bar is.
        let pane = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
        app.layout.choosing_panel = Some(pane);
        assert!(app.bar_withheld());
        assert_eq!(app.cover_card_place(), None);
        assert_eq!(app.cover_card_rect(Instant::now()), None);
    }

    // ── Card Position ───────────────────────────────────────────────────

    /// [`quiet`] with the card at `position`.
    fn at(position: CoverCardPosition, view: View, spec: &str) -> crate::Nokkvi {
        let mut app = quiet(view, spec);
        app.settings.player_bar_card_position = position;
        let _ = app.settle_pane_layout();
        // The new position's reveal, which these tests do not ask about.
        app.lifted_bar.release();
        app
    }

    /// A new Card Position, from any route (Settings, the card's menu, whose
    /// pick closes it, a hand edit of config.toml), moves the card at once
    /// and shows it where it went: detected in the settle.
    #[test]
    fn a_new_card_position_shows_the_card_where_it_went() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar_target(Instant::now()), "at rest, down");
        // The pointer was on the card where it sat: nothing says it is on
        // the card in its new place.
        app.lifted_bar.bar_hovered = true;
        app.settings.player_bar_card_position = CoverCardPosition::Middle;
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar.bar_hovered, "a new place forgets the hover");
        let now = Instant::now();
        assert!(app.lifted_bar_target(now), "shown where it went");
        assert!(!app.lifted_bar_target(now + HIDE_DELAY + EPS));
        // The same position again shows nothing: with the reveal let go, a
        // settle that showed it again would hold it up now.
        app.lifted_bar.release();
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar_target(Instant::now()), "the same position");
    }

    /// Only a change between two positions a card sat at on a cover shows
    /// it: under the Bar style (no card) or floating (no position) a change
    /// shows nothing, and nothing is recorded floating.
    #[test]
    fn a_position_changed_where_no_card_sits_on_a_cover_shows_nothing() {
        let _guard = BarGuard::take();
        let mut app =
            super::auto_hide::quiet(OverCoverStyle::Bar, View::Albums, NOW_PLAYING_BESIDE);
        let _ = app.settle_pane_layout();
        app.settings.player_bar_card_position = CoverCardPosition::Top;
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar_target(Instant::now()), "the Bar style");

        let mut app = quiet(View::Queue, "row(60, main, tabs(*albums, now-playing))");
        assert_eq!(app.bar_place(), BarPlace::Floating);
        let _ = app.settle_pane_layout();
        app.settings.player_bar_card_position = CoverCardPosition::Top;
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar_target(Instant::now()), "floating");
        assert_eq!(app.lifted_bar.last_card_position, None);
    }

    /// The setting moves the card on its cover: along the top edge, across
    /// the middle (clipped to its own slot), along the bottom edge.
    #[test]
    fn the_card_position_places_the_card_on_its_cover() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        for position in [
            CoverCardPosition::Top,
            CoverCardPosition::Middle,
            CoverCardPosition::Bottom,
        ] {
            let mut app = at(position, View::Albums, NOW_PLAYING_BESIDE);
            let place = place(&app);
            assert_eq!(place.position, position);
            let rest = card_rect(place.area, position, TINTED);
            shown(&mut app);
            assert_eq!(
                app.cover_card_rect(Instant::now()),
                Some(rest),
                "{position:?}"
            );
            match position {
                CoverCardPosition::Top => assert!(rest.y < place.area.center_y()),
                CoverCardPosition::Middle => {
                    assert!((rest.center_y() - place.area.center_y()).abs() < 0.5);
                    assert!(place.clip.height < place.area.height, "its own slot");
                    assert!(place.clip.contains(rest.center()));
                }
                CoverCardPosition::Bottom => assert!(rest.y > place.area.center_y()),
            }
            if position != CoverCardPosition::Middle {
                assert_eq!(place.clip, place.area);
            }
        }
    }

    /// Browsing Art following a view keeps its pill and links at the bottom:
    /// Bottom hangs from the top edge there, Top and Middle stay put.
    #[test]
    fn browsing_art_on_a_view_hangs_only_a_bottom_card_from_the_top() {
        let _guard = BarGuard::take();
        let spec = "row(60, main, browsing-art)";
        for (setting, in_force) in [
            (CoverCardPosition::Top, CoverCardPosition::Top),
            (CoverCardPosition::Middle, CoverCardPosition::Middle),
            (CoverCardPosition::Bottom, CoverCardPosition::Top),
        ] {
            let app = at(setting, View::Albums, spec);
            assert_eq!(place(&app).position, in_force, "{setting:?}");
            // The ⋯ of a card along the top opens below it, hung there by
            // the setting or by the flip, or it opens up over the tabs.
            assert_eq!(
                place(&app).at_top(),
                in_force == CoverCardPosition::Top,
                "{setting:?}"
            );
        }
    }

    /// A floating card keeps to the bottom of the content column: at the
    /// top it would sit on the view's header and search field.
    #[test]
    fn a_floating_card_keeps_to_the_bottom_whatever_the_position() {
        let _guard = BarGuard::take();
        for position in [CoverCardPosition::Top, CoverCardPosition::Middle] {
            let app = at(
                position,
                View::Queue,
                "row(60, main, tabs(*albums, now-playing))",
            );
            assert_eq!(app.bar_place(), BarPlace::Floating);
            let place = place(&app);
            assert_eq!(place.position, CoverCardPosition::Bottom);
            assert_eq!(place.clip, place.area);
        }
    }

    /// Mid-slide the middle card shows only inside its slot, and the parts
    /// of the slide past its resting place claim no parked pointer: the
    /// stopped-pointer re-test reads where it rests.
    #[test]
    fn a_middle_card_rising_past_a_parked_pointer_does_not_claim_it() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let mut app = at(CoverCardPosition::Middle, View::Albums, NOW_PLAYING_BESIDE);
        let place = place(&app);
        let rest = card_rect(place.area, CoverCardPosition::Middle, TINTED);
        // Under the card's resting place, inside its slot.
        let below = Point::new(rest.center_x(), rest.y + rest.height + 8.0);
        assert!(place.clip.contains(below));
        app.lifted_bar_pointer(below);
        let now = Instant::now();
        tick(&mut app, now);
        let mid = (1..8)
            .map(|step| now + SLIDE_DURATION * step / 8)
            .find(|at| {
                app.cover_card_rect(*at)
                    .is_some_and(|card| card.contains(below))
            })
            .expect("the rising card passes over the pointer");
        let card = app.cover_card_rect(mid).expect("drawn");
        assert!(card.y >= place.clip.y && card.y + card.height <= place.clip.y + place.clip.height);
        tick(&mut app, mid);
        assert!(!app.lifted_bar.bar_hovered, "it only passed over it");
        tick(&mut app, now + SLIDE_DURATION * 2);
        assert!(!app.lifted_bar.bar_hovered, "at rest it is not under it");
        // On the resting card, the rise claims it.
        let mut app = at(CoverCardPosition::Middle, View::Albums, NOW_PLAYING_BESIDE);
        app.lifted_bar_pointer(rest.center());
        let now = Instant::now();
        tick(&mut app, now);
        tick(&mut app, now + SLIDE_DURATION * 2);
        assert!(app.lifted_bar.bar_hovered);
    }

    /// The icon in the cover's bottom-right corner stays there under a Top
    /// or Middle card that does not cover it, down or up.
    #[test]
    fn a_top_or_middle_card_leaves_the_theater_corner_alone() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let np = PanelKind::NowPlaying;
        for position in [CoverCardPosition::Top, CoverCardPosition::Middle] {
            // A 480 px cover: a Bottom card there reaches the corner.
            let mut app = at(position, View::Albums, "row(75, main, now-playing)");
            assert_eq!(
                app.theater_corner_rise_on(np),
                Some(0.0),
                "{position:?} down"
            );
            shown(&mut app);
            assert_eq!(app.theater_corner_rise_on(np), Some(0.0), "{position:?} up");
        }
    }

    /// Toasts ride on a card only where it rests in the band: a Top or
    /// Middle card on a tall cover never carries them.
    #[test]
    fn a_top_or_middle_card_on_a_tall_cover_leaves_the_toast_on_the_floor() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        for position in [CoverCardPosition::Top, CoverCardPosition::Middle] {
            let mut app = at(position, View::Albums, "row(75, main, now-playing)");
            shown(&mut app);
            assert_eq!(app.lifted_bar_on_window_bottom(), 0.0, "{position:?}");
        }
    }

    /// A short, narrow cover along the window's bottom, in its corner.
    const SHORT_CORNER: &str = "row(84, main, col(84, empty, now-playing))";

    /// On a short, narrow cover a Top or Middle card covers the icon too,
    /// and leaves no room above itself: the icon goes, down and up.
    #[test]
    fn a_top_or_middle_card_covering_the_theater_corner_takes_it_away() {
        use crate::widgets::theater_corner::{CORNER_BUTTON_SIZE, CORNER_INSET};
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let np = PanelKind::NowPlaying;
        for position in [CoverCardPosition::Top, CoverCardPosition::Middle] {
            let mut app = at(position, View::Albums, SHORT_CORNER);
            let cover = place(&app).area;
            let rest = card_rect(cover, position, TINTED);
            let corner = CORNER_INSET + CORNER_BUTTON_SIZE;
            assert!(
                rest.y + rest.height > cover.y + cover.height - corner
                    && rest.x + rest.width > cover.x + cover.width - corner,
                "{position:?} covers the icon: {rest:?} on {cover:?}"
            );
            assert_eq!(app.theater_corner_rise_on(np), None, "{position:?} down");
            shown(&mut app);
            assert_eq!(app.theater_corner_rise_on(np), None, "{position:?} up");
        }
    }

    /// A Top card on a short cover along the floor rests in the band, so
    /// the toast sits on its top. It leaves through the cover's top, where
    /// its shown part sticks: the toast keeps to its resting top meanwhile,
    /// rather than climbing to the cover's top and dropping.
    #[test]
    fn a_top_card_in_the_band_keeps_the_toast_at_its_resting_top() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let mut app = at(CoverCardPosition::Top, View::Albums, SHORT_CORNER);
        let cover = place(&app).area;
        let rest = card_rect(cover, CoverCardPosition::Top, TINTED);
        assert!(
            rest.y + rest.height > app.window.height - TOAST_BAND,
            "in the band: {rest:?}"
        );
        shown(&mut app);
        let on_rest = app.window.height - rest.y;
        assert!((app.lifted_bar_on_window_bottom() - on_rest).abs() < 0.5);
        // Mid-slide: the shown part starts at the cover's top.
        app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
            since: Instant::now() - SLIDE_DURATION / 8,
            from: 1.0,
        };
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        assert!(
            card.height > 0.0 && (card.y - cover.y).abs() < 0.5,
            "{card:?} on {cover:?}"
        );
        assert!((app.lifted_bar_on_window_bottom() - on_rest).abs() < 0.5);
    }

    // ── Its menus ───────────────────────────────────────────────────────

    #[test]
    fn its_menus_hold_it() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        let later = Instant::now() + HIDE_DELAY * 2;
        app.open_menu = Some(OpenMenu::PlayerModes);
        assert!(app.lifted_bar_target(later), "the ellipsis");
        // The app menu is the card's where no navigation draws it.
        let nav = crate::theme::nav_layout();
        crate::theme::set_nav_layout(nokkvi_data::types::player_settings::NavLayout::None);
        app.open_menu = Some(OpenMenu::Hamburger);
        let held = app.lifted_bar_target(later);
        crate::theme::set_nav_layout(nav);
        assert!(held, "the app menu");
    }
}

// ============================================================================
// Auto-Hide: off, the card or bar stays up while it sits on a cover
// ============================================================================

mod auto_hide {
    use std::time::{Duration, Instant};

    use iced::Point;
    use nokkvi_data::types::player_settings::{CoverPaneFit, OverCoverStyle};

    use super::*;
    use crate::{
        app_message::{Message, OpenMenu},
        state::{HIDE_DELAY, SLIDE_DURATION},
        update::bar_over_cover::{LEAVE_DELAY, tick},
    };

    const EPS: Duration = Duration::from_millis(5);
    const BOTH: [OverCoverStyle; 2] = [OverCoverStyle::Card, OverCoverStyle::Bar];
    const FLOATING: &str = "row(60, main, tabs(*albums, now-playing))";

    /// `spec` in `style`, focused, every hold released, the card or bar down
    /// at rest.
    pub(super) fn quiet(style: OverCoverStyle, view: View, spec: &str) -> crate::Nokkvi {
        let mut app = styled_app(view, spec, true, style);
        app.window.focused = true;
        app.lifted_bar.release();
        app.lifted_bar.chrome = crate::state::ChromeMotion::Hidden {
            since: Instant::now() - SLIDE_DURATION * 4,
            from: 1.0,
        };
        app
    }

    /// Off, over a cover it is up whatever the focus, the pointer or the
    /// holds (a nokkvi on a second monitor keeps showing it); on, today's
    /// rules hide it.
    #[test]
    fn off_it_stays_up_over_a_cover_unfocused_and_untouched() {
        let _guard = BarGuard::take();
        for style in BOTH {
            let mut app = quiet(style, View::Albums, NOW_PLAYING_BESIDE);
            assert!(
                matches!(app.bar_place(), BarPlace::OverCover(_)),
                "{style:?}"
            );
            app.lifted_bar_pointer_left();
            let _ = app.update(Message::WindowUnfocused);
            let later = Instant::now() + HIDE_DELAY * 4;
            assert!(!app.lifted_bar_target(later), "{style:?}: on, hidden");
            app.settings.player_bar_over_cover_auto_hide = false;
            assert!(app.lifted_bar_target(later), "{style:?}: off, up");
        }
    }

    /// Closed to the tray, by the X or the menu, it rests hidden and asks for
    /// no frames, Auto-Hide on or off: no frame comes to steer it there, so
    /// left up with its target down it counted as in motion and kept the
    /// tick at 10 Hz in the tray, and the next window opened with it up. A
    /// press that lands after the close holds nothing.
    #[test]
    fn closed_to_the_tray_it_rests_and_asks_for_no_frames() {
        let _guard = BarGuard::take();
        for style in BOTH {
            for auto_hide in [true, false] {
                for by_the_x in [false, true] {
                    let case = format!("{style:?}, auto-hide {auto_hide}, by the X {by_the_x}");
                    let mut app = quiet(style, View::Albums, NOW_PLAYING_BESIDE);
                    app.settings.player_bar_over_cover_auto_hide = auto_hide;
                    app.settings.show_tray_icon = true;
                    app.settings.close_to_tray = true;
                    let id = iced::window::Id::unique();
                    app.main_window_id = Some(id);
                    // Up, under the pointer.
                    let now = Instant::now();
                    app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
                        since: now - SLIDE_DURATION * 4,
                        from: 0.0,
                    };
                    let bar = app.lifted_bar_rect(now).expect("drawn");
                    app.lifted_bar_pointer(Point::new(
                        bar.x + bar.width / 2.0,
                        bar.y + bar.height / 2.0,
                    ));
                    assert!(app.lifted_bar_target(now), "{case}: up before");
                    app.open_menu = Some(OpenMenu::PlayerModes);

                    let _ = if by_the_x {
                        app.handle_window_close_requested(id)
                    } else {
                        app.handle_close_to_tray()
                    };
                    assert!(app.tray_window_hidden, "{case}: closed");
                    assert!(!app.lifted_bar.chrome.is_shown(), "{case}: rests hidden");
                    // Let go as an unfocus lets go, or the next window opens
                    // with the bar under a pointer long gone and its menu.
                    assert!(!app.lifted_bar.bar_hovered, "{case}: the hover");
                    assert_eq!(app.open_menu, None, "{case}: the bar's menu");
                    let later = Instant::now() + SLIDE_DURATION + EPS;
                    assert!(!app.lifted_bar_in_motion(later), "{case}: no frames");
                    app.lifted_bar_pressed();
                    assert!(!app.lifted_bar.card_pressed, "{case}: a late press");
                }
            }
        }
    }

    /// Off but floating (no cover fits it), it still slides away: always up
    /// it would sit over the bottom rows of a list that does not know it is
    /// there.
    #[test]
    fn off_a_floating_card_or_bar_still_hides() {
        let _guard = BarGuard::take();
        for style in BOTH {
            let mut app = quiet(style, View::Queue, FLOATING);
            app.settings.player_bar_over_cover_auto_hide = false;
            assert_eq!(app.bar_place(), BarPlace::Floating, "{style:?}");
            assert!(!app.lifted_bar_target(Instant::now()), "{style:?}");
            let area = app.floating_bar_rect();
            app.lifted_bar_pointer(Point::new(area.center_x(), area.y + area.height - 2.0));
            let now = Instant::now();
            assert!(app.lifted_bar_target(now), "{style:?}: the catch strip");
            assert!(!app.lifted_bar_target(now + LEAVE_DELAY + EPS), "{style:?}");
        }
    }

    /// Turning it off slides the card in once, and up at rest it asks for
    /// no frames; turning it back on hands it to the usual holds.
    #[test]
    fn flipping_it_slides_once_then_rests_without_frames() {
        let _guard = BarGuard::take();
        for style in BOTH {
            let mut app = quiet(style, View::Albums, NOW_PLAYING_BESIDE);
            let now = Instant::now();
            app.settings.player_bar_over_cover_auto_hide = false;
            assert!(app.lifted_bar_in_motion(now), "{style:?}: due to flip");
            tick(&mut app, now);
            assert!(app.lifted_bar.chrome.is_shown(), "{style:?}");
            let rest = now + SLIDE_DURATION + EPS;
            assert!(!app.lifted_bar_in_motion(rest), "{style:?}: at rest");
            tick(&mut app, rest + HIDE_DELAY * 4);
            assert!(app.lifted_bar.chrome.is_shown(), "{style:?}: still up");
            assert!(
                !app.lifted_bar_in_motion(rest + HIDE_DELAY * 4),
                "{style:?}"
            );

            // On again, a move over the cover (the card's: a Native square in
            // its pane) holds it as it always did.
            app.settings.player_bar_over_cover_auto_hide = true;
            let (host, _) = app.lifted_bar_box().expect("lifted");
            let cover = app.cover_card_place().map_or(host, |place| place.area);
            app.lifted_bar_pointer(Point::new(cover.center_x(), cover.y + 4.0));
            let moved = Instant::now();
            assert!(app.lifted_bar_target(moved), "{style:?}");
            assert!(
                !app.lifted_bar_target(moved + HIDE_DELAY + EPS),
                "{style:?}"
            );
        }
    }

    /// Off, a card or bar that docks (the view leaves the cover, Settings,
    /// Over the Cover off) and lifts again slides in as every lift does: it
    /// rests hidden while docked, where nothing else would move it.
    #[test]
    fn off_it_slides_in_again_when_it_lifts_after_a_dock() {
        let _guard = BarGuard::take();
        for style in BOTH {
            let mut app = quiet(style, View::Albums, NOW_PLAYING_BESIDE);
            app.settings.player_bar_over_cover_auto_hide = false;
            app.lifted_bar.chrome = crate::state::ChromeMotion::Shown {
                since: Instant::now() - SLIDE_DURATION * 4,
                from: 1.0,
            };
            assert!(
                !app.lifted_bar_in_motion(Instant::now()),
                "{style:?}: up at rest"
            );

            app.settings.player_bar_over_cover = false;
            let _ = app.settle_pane_layout();
            assert!(!app.layout.bar_lifted, "{style:?}: docked");
            app.settings.player_bar_over_cover = true;
            let _ = app.settle_pane_layout();
            assert!(app.layout.bar_lifted, "{style:?}: lifted again");

            let lifted = Instant::now();
            assert!(
                app.lifted_bar_in_motion(lifted),
                "{style:?}: the lift slides it in"
            );
            tick(&mut app, lifted);
            assert!(app.lifted_bar.chrome.is_shown(), "{style:?}");
            assert!(
                !app.lifted_bar_in_motion(lifted + SLIDE_DURATION + EPS),
                "{style:?}: then rests"
            );
        }
    }

    /// Pinned up on a cover it reaches the corner of, the card carries the
    /// theater icon on its top and the toast lands on it, as while shown.
    #[test]
    fn a_pinned_card_carries_the_theater_corner_and_the_toast() {
        let _guard = BarGuard::take();
        crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
        let mut app = quiet(
            OverCoverStyle::Card,
            View::Albums,
            "row(75, main, now-playing)",
        );
        app.settings.player_bar_over_cover_auto_hide = false;
        let _ = app.update(Message::WindowUnfocused);
        tick(&mut app, Instant::now() - SLIDE_DURATION * 4);
        assert!(app.lifted_bar.chrome.is_shown());
        let cover = app.cover_card_place().expect("a card").area;
        let card = app.lifted_bar_rect(Instant::now()).expect("drawn");
        let rise = app
            .theater_corner_rise_on(PanelKind::NowPlaying)
            .expect("above the card");
        assert!((rise - (cover.y + cover.height - card.y)).abs() < 0.5);
        assert!((app.lifted_bar_on_window_bottom() - (app.window.height - card.y)).abs() < 0.5);
    }
}

// ============================================================================
// The card's own menu
// ============================================================================

mod card_menu {
    use std::time::Instant;

    use iced::Point;
    use nokkvi_data::types::player_settings::{
        CoverCardSurface, OverCoverStyle, SeekbarStyle, TrackInfoDisplay,
    };

    use super::*;
    use crate::{
        app_message::{ContextMenuId, Message, OpenMenu},
        state::{HIDE_DELAY, SLIDE_DURATION},
        update::pane_settings::{PaneSetting, PaneSettingValue},
        widgets::context_menu::join_panel_groups,
    };

    fn lines(menu: Vec<Vec<crate::widgets::context_menu::PanelMenuEntry<Message>>>) -> Vec<String> {
        super::super::pane_settings::lines(&join_panel_groups(menu))
    }

    fn text(rows: &[&str]) -> Vec<String> {
        rows.iter().map(|row| (*row).to_string()).collect()
    }

    /// `labels` as check rows, `on` ticked.
    fn choices(labels: &[&str], on: &str) -> Vec<String> {
        labels
            .iter()
            .map(|label| {
                let mark = if *label == on { "[x]" } else { "[ ]" };
                format!("{mark} {label}")
            })
            .collect()
    }

    /// The settings that shape the card, the seek style the card draws (the
    /// mini player's own in its style), and a reset: none of the docked
    /// bar's own (its style, its mode buttons, Show Active Mode Buttons).
    #[test]
    fn it_lists_the_settings_that_shape_the_card_and_nothing_else() {
        let _guard = BarGuard::take();
        let seek = (
            crate::theme::seekbar_style(),
            crate::theme::mini_player_seekbar_style(),
        );
        crate::theme::set_strip_or_mini(TrackInfoDisplay::Off);
        crate::theme::set_seekbar_style(SeekbarStyle::Waveform);
        crate::theme::set_mini_player_seekbar_style(SeekbarStyle::Cells);
        let app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        let standard = (
            lines(app.cover_card_menu()),
            crate::Nokkvi::cover_card_menu_settings(),
        );
        crate::theme::set_strip_or_mini(TrackInfoDisplay::MiniPlayer);
        let mini = (
            lines(app.cover_card_menu()),
            crate::Nokkvi::cover_card_menu_settings(),
        );
        crate::theme::set_seekbar_style(seek.0);
        crate::theme::set_mini_player_seekbar_style(seek.1);

        let head = text(&[
            "# Over the Cover",
            "[x] Player Bar",
            "---",
            "# Over the Cover Style",
            "[x] Card",
            "[ ] Bar",
            "---",
            "# Card Surface",
            "[x] Tinted",
            "[ ] Frosted",
            "[ ] Theme",
            "---",
            "# Card Position",
            "[ ] Top",
            "[ ] Middle",
            "[x] Bottom",
            "---",
            "[x] Auto-Hide",
            "---",
            "# Seekbar Style",
        ]);
        let want = |on: &str| -> Vec<String> {
            [
                head.clone(),
                choices(SeekbarStyle::LABELS, on),
                text(&["---", "Reset to Defaults"]),
            ]
            .concat()
        };
        assert_eq!(standard.0, want("Waveform"));
        assert_eq!(mini.0, want("Cells"), "the mini player's own style");
        use PaneSetting as S;
        let listed = |seek| {
            vec![
                S::BarOverCover,
                S::BarOverCoverStyle,
                S::CardSurface,
                S::CardPosition,
                S::BarOverCoverAutoHide,
                seek,
            ]
        };
        assert_eq!(standard.1, listed(S::SeekbarStyle));
        assert_eq!(mini.1, listed(S::MiniSeekbarStyle));
    }

    /// Its Reset to Defaults is its own and writes exactly what the menu
    /// lists, nothing of the bar's (the one list owns both).
    #[test]
    fn its_reset_puts_back_exactly_what_it_lists() {
        use PaneSettingValue::{Choice, Toggle};
        let _guard = BarGuard::take();
        let seek = crate::theme::seekbar_style();
        crate::theme::set_strip_or_mini(TrackInfoDisplay::Off);
        crate::theme::set_seekbar_style(SeekbarStyle::Waveform);
        let mut app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.settings.player_bar_card_surface = CoverCardSurface::Theme;
        app.settings.player_bar_card_position =
            nokkvi_data::types::player_settings::CoverCardPosition::Middle;
        app.settings.player_bar_over_cover_auto_hide = false;
        // The bar's own, which the card menu does not list.
        app.settings.player_bar_show_active_modes = true;
        app.settings.player_bar_menu_modes = vec!["repeat".to_string()];
        let writes = app.cover_card_reset_writes();
        let menu = app.cover_card_menu();
        crate::theme::set_seekbar_style(seek);

        assert_eq!(
            writes,
            [
                (PaneSetting::BarOverCover, Toggle(false)),
                (PaneSetting::CardSurface, Choice("Tinted")),
                (PaneSetting::CardPosition, Choice("Bottom")),
                (PaneSetting::BarOverCoverAutoHide, Toggle(true)),
                (PaneSetting::SeekbarStyle, Choice("Classic")),
            ]
        );
        let reset = menu
            .last()
            .and_then(|group| group.first())
            .expect("a reset");
        assert!(matches!(
            reset.message,
            Message::Layout(crate::app_message::LayoutMessage::ResetCoverCardSettings)
        ));
        // The bar's own menu still resets the bar's.
        assert!(
            app.pane_menu_settings(PanelKind::PlayerBar)
                .contains(&PaneSetting::BarShowActiveModes)
        );
    }

    /// The card's menu and its song row's menu hold it up, as the bar's
    /// menus hold the bar; the top strip's song menu beside it does not, and
    /// unfocus closes them.
    #[test]
    fn its_menus_hold_it_and_unfocus_closes_them() {
        let _guard = BarGuard::take();
        crate::theme::set_track_info_display(TrackInfoDisplay::TopBar);
        let mut app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.window.focused = true;
        app.lifted_bar.release();
        let later = Instant::now() + HIDE_DELAY * 2 + SLIDE_DURATION;
        let at = |id| OpenMenu::Context {
            id,
            position: Point::ORIGIN,
        };
        for id in [ContextMenuId::CoverCard, ContextMenuId::CoverCardSong] {
            app.open_menu = Some(at(id.clone()));
            assert!(app.bar_menu_open(), "{id:?}");
            assert!(app.lifted_bar_target(later), "{id:?}");
        }
        app.open_menu = Some(at(ContextMenuId::Strip));
        assert!(!app.bar_menu_open(), "the top strip's");
        app.open_menu = Some(at(ContextMenuId::CoverCard));
        let _ = app.update(Message::WindowUnfocused);
        assert_eq!(app.open_menu, None);
    }

    /// A menu from the card or the bar closes when the bar docks or lifts:
    /// nothing draws it where the bar went, so nothing could dismiss it, and
    /// it came back with the card and held it up (Ctrl+E on the classic
    /// Queue docks the bar; Ctrl+E again lifts it).
    #[test]
    fn a_dock_or_a_lift_closes_the_menus_from_the_bar() {
        use crate::app_message::SplitViewMessage;
        let _guard = BarGuard::take();
        let toggle = || Message::SplitView(SplitViewMessage::ToggleBrowsingPanel);
        let at = |id| OpenMenu::Context {
            id,
            position: Point::ORIGIN,
        };
        for menu in [
            at(ContextMenuId::CoverCard),
            at(ContextMenuId::CoverCardSong),
            OpenMenu::PlayerModes,
        ] {
            let mut app = super::card::card_app(View::Queue, "main", true);
            assert_eq!(app.bar_place(), BarPlace::OverCover(BarHost::QueueArtwork));
            app.open_menu = Some(menu.clone());
            let _ = app.update(toggle());
            assert_eq!(app.bar_place(), BarPlace::Docked, "{menu:?}");
            assert_eq!(app.open_menu, None, "{menu:?}: docked");
        }
        // The docked bar's menu, then the split closes: the bar lifts.
        let mut app = super::card::card_app(View::Queue, "main", true);
        let _ = app.update(toggle());
        app.open_menu = Some(OpenMenu::PlayerModes);
        let _ = app.update(toggle());
        assert_eq!(app.bar_place(), BarPlace::OverCover(BarHost::QueueArtwork));
        assert_eq!(app.open_menu, None, "lifted");
        // The strip's menu from a lifted Standard bar, which carries the strip
        // only while lifted (Track Info off): asked once the bar had docked,
        // the menu read as no bar's and stayed, with nothing to dismiss it.
        crate::theme::set_strip_or_mini(TrackInfoDisplay::Off);
        let mut app = super::app(View::Queue, "main", true);
        assert_eq!(app.bar_place(), BarPlace::OverCover(BarHost::QueueArtwork));
        assert!(
            crate::theme::player_bar_strip_edge().is_some(),
            "lifted, it names the song"
        );
        app.open_menu = Some(at(ContextMenuId::Strip));
        let _ = app.update(toggle());
        assert_eq!(app.bar_place(), BarPlace::Docked);
        assert!(
            crate::theme::player_bar_strip_edge().is_none(),
            "docked, no strip"
        );
        assert_eq!(app.open_menu, None, "the strip's menu");
    }

    /// The card's menus close once no card is placed while the bar stays
    /// lifted (a config.toml reload turning the style to Bar): nothing draws
    /// them, and `bar_menu_open` held the bar up. The bar's own menus stay:
    /// the bar draws them.
    #[test]
    fn the_cards_menus_close_once_no_card_is_placed() {
        let _guard = BarGuard::take();
        let at = |id| OpenMenu::Context {
            id,
            position: Point::ORIGIN,
        };
        for id in [ContextMenuId::CoverCard, ContextMenuId::CoverCardSong] {
            let mut app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
            app.open_menu = Some(at(id.clone()));
            app.settings.player_bar_over_cover_style = OverCoverStyle::Bar;
            let _ = app.settle_pane_layout();
            assert!(
                matches!(app.bar_place(), BarPlace::OverCover(_)),
                "{id:?}: still lifted"
            );
            assert_eq!(app.open_menu, None, "{id:?}");
        }
        let mut app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.open_menu = Some(OpenMenu::PlayerModes);
        app.settings.player_bar_over_cover_style = OverCoverStyle::Bar;
        let _ = app.settle_pane_layout();
        assert_eq!(app.open_menu, Some(OpenMenu::PlayerModes), "the bar's ⋯");
    }

    /// The song's menu closes once a station plays: the card's song row, and
    /// the strip the lifted bar carries, have no menu for a station, so
    /// nothing drew it or could dismiss it, and it held the card or bar up.
    /// The card's own menu stays: the card draws it for a station too.
    #[test]
    fn the_songs_menu_closes_once_a_station_plays() {
        let _guard = BarGuard::take();
        let station = || {
            crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
                station: nokkvi_data::types::radio_station::RadioStation {
                    id: "r1".into(),
                    name: "KEXP".into(),
                    stream_url: "http://example.invalid/kexp".into(),
                    home_page_url: None,
                    cover_art: None,
                },
                icy_artist: None,
                icy_title: None,
                icy_url: None,
            })
        };
        let at = |id| OpenMenu::Context {
            id,
            position: Point::ORIGIN,
        };
        let mut app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.open_menu = Some(at(ContextMenuId::CoverCardSong));
        app.active_playback = station();
        let _ = app.settle_pane_layout();
        assert_eq!(app.open_menu, None, "the song's menu");
        let mut app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.open_menu = Some(at(ContextMenuId::CoverCard));
        app.active_playback = station();
        let _ = app.settle_pane_layout();
        assert_eq!(
            app.open_menu,
            Some(at(ContextMenuId::CoverCard)),
            "the card's own"
        );
        // The strip's song menu from the lifted Bar style (Track Info off: the
        // lifted bar carries the strip): no strip draws a menu for a station.
        crate::theme::set_strip_or_mini(TrackInfoDisplay::Off);
        let mut app = super::app(View::Albums, NOW_PLAYING_BESIDE, true);
        assert!(app.layout.bar_lifted);
        app.open_menu = Some(at(ContextMenuId::Strip));
        assert!(app.bar_menu_open(), "it holds the bar");
        app.active_playback = station();
        let _ = app.settle_pane_layout();
        assert_eq!(app.open_menu, None, "the strip's song menu");
        // With the setting off, as before it existed.
        let mut app = super::app(View::Albums, NOW_PLAYING_BESIDE, false);
        app.open_menu = Some(at(ContextMenuId::Strip));
        app.active_playback = station();
        let _ = app.settle_pane_layout();
        assert_eq!(
            app.open_menu,
            Some(at(ContextMenuId::Strip)),
            "the setting off"
        );
    }

    /// Auto-Hide sits right after the style wherever the style is listed
    /// (the bar's menu, the cover it sits on, the classic Queue column), for
    /// both styles; Card Surface stays on the card's own menu.
    #[test]
    fn auto_hide_follows_the_style_wherever_it_is_listed() {
        let _guard = BarGuard::take();
        let rows = |app: &crate::Nokkvi, panel| lines(app.pane_setting_menu(panel));
        let after_style = |rows: &[String]| -> Vec<String> {
            rows.iter()
                .skip_while(|row| row.as_str() != "# Over the Cover Style")
                .skip_while(|row| row.as_str() != "---")
                .take(2)
                .cloned()
                .collect()
        };
        for style in [OverCoverStyle::Card, OverCoverStyle::Bar] {
            let mut app = styled_app(View::Albums, NOW_PLAYING_BESIDE, true, style);
            for panel in [PanelKind::PlayerBar, PanelKind::NowPlaying] {
                let rows = rows(&app, panel);
                assert_eq!(
                    after_style(&rows),
                    ["---", "[x] Auto-Hide"],
                    "{style:?} {panel:?}"
                );
                for card_only in ["# Card Surface", "# Card Position"] {
                    assert!(
                        !rows.contains(&card_only.to_string()),
                        "{card_only} {panel:?}"
                    );
                }
            }
            app.settings.player_bar_over_cover_auto_hide = false;
            assert!(rows(&app, PanelKind::PlayerBar).contains(&"[ ] Auto-Hide".to_string()));
        }
        // Off, the style changes nothing on screen, nor does Auto-Hide.
        let app = styled_app(
            View::Albums,
            NOW_PLAYING_BESIDE,
            false,
            OverCoverStyle::Card,
        );
        for panel in [PanelKind::PlayerBar, PanelKind::NowPlaying] {
            let rows = rows(&app, panel);
            assert!(
                !rows.iter().any(|row| row.contains("Auto-Hide")),
                "{panel:?}"
            );
        }
        // The classic Queue column, in the same words.
        let column =
            crate::update::pane_settings::bar_over_cover_auto_hide_rows(false, |_| Message::NoOp);
        assert_eq!(
            super::super::pane_settings::lines(&column),
            ["[ ] Auto-Hide"]
        );
    }
}
