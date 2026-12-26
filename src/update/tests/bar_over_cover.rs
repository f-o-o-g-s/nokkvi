//! Over the Cover: where the player bar goes (`Nokkvi::bar_place`), one test
//! per screen state, the Player Bar pane stepping aside, and the room the
//! lifted bar gives back; then when it shows (`mod motion`), the menus that
//! list it and Auto-Hide (ui-bar-over-cover.md "Tests"). The Now Playing
//! card's tests are in `cover_card.rs`, on the helpers here.

use nokkvi_data::types::{
    pane_layout::{Chrome, ChromeDock, ChromeEdge, PaneLayout, PanelKind},
    player_settings::ArtworkColumnMode,
};

use super::cover_card::card;
use crate::{
    View,
    app_message::LayoutMessage,
    test_helpers::*,
    theme::PlayerDock,
    update::{
        bar_over_cover::{BarHost, BarPlace, LIFTED_BAR_MIN_WIDTH, LiftEdge},
        layout::ChromePlace,
    },
};

/// Whether the bars were told that the player is lifted off its dock.
fn bar_lifted() -> bool {
    crate::theme::player_dock() == PlayerDock::Lifted
}

/// The theme lock, with the artwork column on Auto at its shipped share.
/// The lifted-bar flag every settle writes is per thread in the test build
/// (`theme::player_dock`), cleared here all the same.
/// The strip mode and the bar style a test may change are put back on drop.
pub(super) struct BarGuard {
    #[expect(dead_code, reason = "held for the lock")]
    lock: parking_lot::MutexGuard<'static, ()>,
    strip_mode: nokkvi_data::types::player_settings::TrackInfoDisplay,
    bar_style: nokkvi_data::types::player_settings::PlayerBarStyle,
    cover_fit: nokkvi_data::types::player_settings::CoverPaneFit,
}

impl BarGuard {
    pub(super) fn take() -> Self {
        let lock = crate::theme::THEME_MODE_LOCK.lock();
        crate::theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
        crate::theme::set_artwork_auto_max_pct(0.40);
        crate::theme::set_player_dock(PlayerDock::Bar);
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
        crate::theme::set_player_dock(PlayerDock::Bar);
        crate::theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
        // The flags of a pane that took a bar's part must not outlive the
        // test that put it on screen.
        crate::theme::set_strip_in_pane(false);
        crate::theme::set_seek_in_pane(false);
        crate::theme::set_nav_in_pane(false);
    }
}

/// An app showing `spec` in a 1920 x 1080 window, focused on `view`, with
/// Over the Cover on (`over`) in its Bar style: these tests are the bar's
/// (the card's, the shipped style, are [`card::card_app`]'s).
pub(super) fn app(view: View, spec: &str, over: bool) -> crate::Nokkvi {
    styled_app(
        view,
        spec,
        over,
        nokkvi_data::types::player_settings::OverCoverStyle::Bar,
    )
}

/// [`app`] in the Over the Cover style `style`.
pub(super) fn styled_app(
    view: View,
    spec: &str,
    over: bool,
    style: nokkvi_data::types::player_settings::OverCoverStyle,
) -> crate::Nokkvi {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.settings.player_bar_over_cover = over;
    app.settings.player_bar_over_cover_style = style;
    // The card that reads its cover; the shipped one takes the theme's.
    app.settings.player_bar_card_surface =
        nokkvi_data::types::player_settings::CoverCardSurface::Tinted;
    app.settings.player_bar_card_corners =
        nokkvi_data::types::player_settings::CoverCardCorners::MatchApp;
    app.current_view = view;
    app.sync_main_view();
    let _ = app.handle_window_resized(1920.0, 1080.0);
    let _ = app.apply_pane_layout(&PaneLayout::parse(spec).expect("a spec"));
    let _ = app.settle_pane_layout();
    app
}

pub(super) fn host_pane(app: &crate::Nokkvi, kind: PanelKind) -> BarPlace {
    BarPlace::OverCover(BarHost::Pane(
        app.layout.pane_of(kind).expect("the layout holds it"),
        kind,
    ))
}

pub(super) const NOW_PLAYING_BESIDE: &str = "row(60, main, now-playing)";

/// The owner's layout with the player's pane as `player`: a square Browsing
/// Art pane that steps aside where the window is too narrow for it.
fn owners(player: &str) -> String {
    format!("row(-square, col(-24px, over(main, nav), {player}, line), browsing-art, line)")
}

/// With Over the Cover on, the player is always in reach: on a cover that is on
/// screen with room for it, else docked at its full height, in every layout, at
/// every window size and in both of its styles. One settle says so, and another
/// changes nothing.
#[test]
fn a_lifted_player_always_has_a_cover_to_sit_on() {
    use nokkvi_data::types::player_settings::OverCoverStyle;
    let _guard = BarGuard::take();
    let layouts = [
        owners("player-bar"),
        owners("now-playing-card"),
        "row(60, main, tabs(*albums, now-playing))".to_string(),
        "row(square, now-playing, main)".to_string(),
        "row(75, main, now-playing)".to_string(),
        "row(60, main, now-playing)".to_string(),
        "col(square, browsing-art, col(7.4, player-bar, under(main, nav), line), line)".to_string(),
        "row(37.1, col(-square, navigation, under(now-playing, player-bar), line), main, line)"
            .to_string(),
        "col(70, main, tabs(*lyrics, player-bar))".to_string(),
        "main".to_string(),
    ];
    let mut lifted = 0;
    for style in [OverCoverStyle::Bar, OverCoverStyle::Card] {
        for spec in &layouts {
            let mut app = styled_app(View::Queue, spec, true, style);
            for (width, height) in [
                (1920.0, 1080.0),
                (1848.0, 1000.0),
                (1280.0, 900.0),
                (1100.0, 700.0),
                (900.0, 1200.0),
                (700.0, 500.0),
                (564.0, 1000.0),
                (420.0, 420.0),
                (1600.0, 900.0),
            ] {
                let _ = app.handle_window_resized(width, height);
                let _ = app.settle_pane_layout();
                let at = format!("{style:?} {spec} at {width} x {height}");
                let place = app.bar_place();
                assert_eq!(bar_lifted(), place != BarPlace::Docked, "{at}");
                if place == BarPlace::Docked {
                    let player = app.chrome_rect(Chrome::PlayerBar);
                    assert!(player.height >= 60.0, "{at}: {player:?}");
                    // Docked is docked: the panes are what they are with Over
                    // the Cover off.
                    let mut off = styled_app(View::Queue, spec, false, style);
                    let _ = off.handle_window_resized(width, height);
                    let _ = off.settle_pane_layout();
                    let panes = |app: &crate::Nokkvi| {
                        let regions = app.layout.regions(app.layout_grid_size());
                        (format!("{regions:?}"), app.layout.collapsed.clone())
                    };
                    assert_eq!(panes(&app), panes(&off), "{at}");
                } else {
                    lifted += 1;
                }
                let ratios = format!("{:?}", app.layout.grid.layout());
                let _ = app.settle_pane_layout();
                assert_eq!(app.bar_place(), place, "{at}, settled again");
                assert_eq!(format!("{:?}", app.layout.grid.layout()), ratios, "{at}");
            }
        }
    }
    assert!(lifted > 30, "covers with room still take it: {lifted}");
}

/// In a window about as low as the bar, whether the Queue's cover takes it is
/// one answer: the lifted bar carries the strip and is taller, and measured as
/// it was drawn it docked and lifted at every message.
#[test]
fn a_very_low_window_settles_on_one_place() {
    let _guard = BarGuard::take();
    crate::theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysNative);
    for height in 60..130 {
        let mut app = app(View::Queue, "main", true);
        let _ = app.handle_window_resized(1600.0, height as f32);
        let _ = app.settle_pane_layout();
        let place = app.bar_place();
        for _ in 0..3 {
            let _ = app.settle_pane_layout();
            assert_eq!(app.bar_place(), place, "at {height}");
        }
    }
}

/// A tab brought up over the only cover docks the player, and the cover's own
/// tab lifts it again.
#[test]
fn a_cover_put_behind_a_tab_docks_the_player() {
    let _guard = BarGuard::take();
    let mut app = app(
        View::Queue,
        "row(60, main, tabs(*now-playing, albums))",
        true,
    );
    assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));
    let pane = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
    for (tab, docked) in [
        (
            PanelKind::View(nokkvi_data::types::pane_layout::PaneView::Albums),
            true,
        ),
        (PanelKind::NowPlaying, false),
    ] {
        let _ = app.handle_layout(LayoutMessage::ShowTab(pane, tab));
        let _ = app.settle_pane_layout();
        assert_eq!(app.bar_place() == BarPlace::Docked, docked);
        assert_eq!(bar_lifted(), !docked);
    }
}

// ============================================================================
// Where the bar goes, one test per screen state
// ============================================================================

#[test]
fn a_shown_cover_pane_hosts_the_bar_which_takes_no_room_and_has_no_handle() {
    let _guard = BarGuard::take();
    let app = app(View::Albums, NOW_PLAYING_BESIDE, true);

    assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));
    assert!(bar_lifted());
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

/// Docked, the bar makes the grid shorter and a square cover narrower: one that
/// stepped aside beside the lifted bar can have its room back beside the
/// docked one, and even be roomy enough for the bar. The bar stays docked: it
/// would push the cover off the screen again.
#[test]
fn a_square_cover_the_docked_bar_brings_back_never_lifts_it_again() {
    let _guard = BarGuard::take();
    let mut app = app(View::Queue, "row(square, now-playing, main)", true);
    let mut brought_back = 0;
    for width in (1000..1700).step_by(10) {
        let _ = app.handle_window_resized(width as f32, 1000.0);
        let _ = app.settle_pane_layout();
        assert!(app.layout_active());
        let shown = app.layout.has(PanelKind::NowPlaying);
        let place = app.bar_place();
        assert!(shown || place == BarPlace::Docked, "{width}");
        if shown && place == BarPlace::Docked {
            brought_back += 1;
        }
        let _ = app.settle_pane_layout();
        assert_eq!(app.bar_place(), place, "{width}, settled again");
    }
    assert!(brought_back > 0, "the case is there");
}

#[test]
fn a_cover_pane_narrower_than_the_bar_keeps_it_docked_with_its_handle() {
    let _guard = BarGuard::take();
    let app = app(View::Albums, "row(75, main, now-playing)", true);

    let pane = app.layout.pane_of(PanelKind::NowPlaying).expect("held");
    assert!(app.pane_body_rect(pane).width < LIFTED_BAR_MIN_WIDTH);
    assert_eq!(app.bar_place(), BarPlace::Docked);
    assert!(app.chrome_movable(Chrome::PlayerBar));
}

/// A layout is tried with the player where it would be: on that layout's cover
/// only where the cover has room for it. A layout without a cover on screen
/// counted as a lift, so one whose only cover is too small was said to fit, and
/// the window dropped to one view.
#[test]
fn a_layout_is_tried_with_its_own_covers_room() {
    use nokkvi_data::types::player_settings::{OverCoverStyle, PlayerStyle};

    let _guard = BarGuard::take();
    let wanted = "row(60, main, col(33, now-playing, col(50, track-info, queue)))";
    let wanted_panes = PaneLayout::parse(wanted).expect("a spec");
    let sized = |app: &mut crate::Nokkvi, high: f32| {
        let _ = app.handle_window_resized(1280.0, high);
        settle(app);
    };
    for player in [PlayerStyle::Card, PlayerStyle::Bar] {
        let shows = |spec: &str| {
            let mut app = styled_app(View::Albums, spec, true, OverCoverStyle::Card);
            app.settings.pick_player_style(player);
            app
        };
        let mut told = shows(wanted);
        let mut shown = ["main", "row(50, main, queue)", NOW_PLAYING_BESIDE].map(shows);
        let mut answers = std::collections::BTreeSet::new();
        for high in (408..540).step_by(6) {
            let high = high as f32;
            sized(&mut told, high);
            let fits = told.layout_fits();
            for app in &mut shown {
                sized(app, high);
                let on = app.layout.layout().to_spec();
                let tried = app.layout_would_fit(&wanted_panes);
                assert_eq!(tried, fits, "{player:?} on {on} at {high} px");
            }
            answers.insert(fits);
        }
        assert_eq!(answers.len(), 2, "{player:?}: the sweep crosses the limit");
    }
}

/// Trying a layout that has no room is nothing a person sees: the player on the
/// cover stays as it is, shown or hidden, with its menu. A size rule whose
/// layout has no room tries it at every resize that comes to rest, and the
/// player fell out of sight and slid in again.
#[test]
fn a_layout_only_tried_leaves_the_lifted_player_alone() {
    use nokkvi_data::types::player_settings::OverCoverStyle;

    use crate::{
        app_message::{ContextMenuId, OpenMenu},
        state::ChromeMotion,
    };
    let _guard = BarGuard::take();
    let since = std::time::Instant::now();
    let menu = Some(OpenMenu::Context {
        id: ContextMenuId::CoverCard,
        position: iced::Point::ORIGIN,
    });
    let small = "col(50, main, col(50, queue, col(50, lyrics, col(50, visualizer, songs))))";
    for (tried, room) in [(small, false), ("row(50, main, queue)", true)] {
        for (chrome, open) in [
            (ChromeMotion::Shown { since, from: 0.0 }, menu.clone()),
            (ChromeMotion::Hidden { since, from: 1.0 }, None),
        ] {
            let mut app = styled_app(View::Radios, NOW_PLAYING_BESIDE, true, OverCoverStyle::Card);
            let _ = app.handle_window_resized(1280.0, 700.0);
            settle(&mut app);
            assert!(app.bar_is_lifted());
            app.lifted_bar.chrome = chrome;
            app.lifted_bar.activity_until = None;
            app.lifted_bar.bar_hovered = true;
            app.open_menu.clone_from(&open);
            let layout = PaneLayout::parse(tried).expect("a spec");
            assert_eq!(app.layout_would_fit(&layout), room, "{tried}");
            assert!(app.bar_is_lifted());
            assert_eq!(app.lifted_bar.chrome, chrome, "{tried}");
            assert_eq!(app.lifted_bar.activity_until, None, "{tried}: held up");
            assert!(app.lifted_bar.bar_hovered, "{tried}");
            assert_eq!(app.open_menu, open, "{tried}");
        }
    }
}

/// The room the bar asks of a cover is one number, 560 px of its own to lay
/// out in, in every layout: Gallery's square, a square under a Navigation pane
/// with the bar docked on it, and a plain pane take it from the same width on.
#[test]
fn every_layout_lifts_the_bar_from_the_same_cover_width() {
    use nokkvi_data::types::player_settings::OverCoverStyle;

    let _guard = BarGuard::take();
    crate::theme::set_nav_layout(nokkvi_data::types::player_settings::NavLayout::Top);
    for (spec, cover, windows, high) in [
        (
            "row(-square, over(main, nav), browsing-art, line)",
            PanelKind::Artwork,
            // The square is as wide as the window is high.
            (520..640).map(|high| (1700, high)).collect::<Vec<_>>(),
            true,
        ),
        (
            "row(37.1, col(-square, navigation, under(now-playing, player-bar), line), main, line)",
            PanelKind::NowPlaying,
            (1300..1700).step_by(2).map(|wide| (wide, 1000)).collect(),
            false,
        ),
        (
            NOW_PLAYING_BESIDE,
            PanelKind::NowPlaying,
            (1200..1600).step_by(2).map(|wide| (wide, 1000)).collect(),
            false,
        ),
    ] {
        let mut app = styled_app(View::Queue, spec, true, OverCoverStyle::Bar);
        let mut lifted_at = Vec::new();
        for (wide, tall) in windows {
            let _ = app.handle_window_resized(wide as f32, tall as f32);
            settle(&mut app);
            if app.bar_is_lifted() {
                let pane = app.layout.pane_of(cover).expect("a cover");
                lifted_at.push(app.pane_body_rect(pane).width);
            } else {
                assert!(
                    lifted_at.is_empty(),
                    "{spec}: docked again at {wide} x {tall}"
                );
            }
        }
        let first = lifted_at.first().copied().expect("lifted at last");
        assert!(
            (LIFTED_BAR_MIN_WIDTH..LIFTED_BAR_MIN_WIDTH + 2.0).contains(&first),
            "{spec} (by its height: {high}) lifts from {first} px"
        );
    }
}

#[test]
fn a_layout_without_a_cover_pane_keeps_the_bar_docked_with_its_handle() {
    let _guard = BarGuard::take();
    let mut app = app(View::Albums, "row(60, main, queue)", true);

    assert_eq!(app.bar_place(), BarPlace::Docked);
    assert!(!bar_lifted());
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
    assert!(bar_lifted());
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
    assert!(!bar_lifted());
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
    assert!(!bar_lifted());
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
    // The Queue fills the window, and its column has no room: docked, as in
    // every other view.
    assert_eq!(app.bar_place(), BarPlace::Docked);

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

/// Where the Queue fills the window with no artwork column beside it, or one
/// with no room for the player, the player stays docked: lifted it would be out
/// of sight, with no cover to point at. Every width and both styles, and it
/// never goes back and forth.
#[test]
fn the_classic_queue_without_a_cover_for_the_player_keeps_it_docked() {
    use nokkvi_data::types::player_settings::{ArtworkColumnMode, OverCoverStyle};
    let _guard = BarGuard::take();
    let mode = crate::theme::artwork_column_mode();
    for (style, card) in [
        (OverCoverStyle::Bar, false),
        (OverCoverStyle::Card, false),
        (OverCoverStyle::Card, true),
    ] {
        for column in [
            ArtworkColumnMode::Auto,
            ArtworkColumnMode::AlwaysNative,
            ArtworkColumnMode::AlwaysVerticalNative,
        ] {
            crate::theme::set_artwork_column_mode(column);
            // Each app keeps its own record of what it told the theme.
            crate::theme::set_player_dock(crate::theme::PlayerDock::Bar);
            let mut app = app(View::Queue, "main", true);
            app.settings.player_bar_over_cover_style = style;
            app.settings.player_bar_card = card;
            let mut seen = [0; 2];
            for (width, height) in (300..2000)
                .step_by(50)
                .flat_map(|width| [(width, 500), (width, 900)])
            {
                let _ = app.handle_window_resized(width as f32, height as f32);
                let _ = app.settle_pane_layout();
                let place = app.bar_place();
                let _ = app.settle_pane_layout();
                let at = format!("{style:?} {column:?} {width}x{height}");
                assert_eq!(app.bar_place(), place, "{at}: at rest");
                let lifted = place != BarPlace::Docked;
                assert_eq!(bar_lifted(), lifted, "{at}");
                seen[usize::from(lifted)] += 1;
            }
            assert!(seen[0] > 0, "{style:?} {column:?}: docked somewhere");
            assert_eq!(
                seen[1] > 0,
                column != ArtworkColumnMode::AlwaysVerticalNative,
                "{style:?} {column:?}: lifted somewhere"
            );
        }
    }
    crate::theme::set_artwork_column_mode(mode);
}

#[test]
fn the_classic_queue_with_its_column_never_shown_keeps_the_bar_docked() {
    let _guard = BarGuard::take();
    crate::theme::set_artwork_column_mode(ArtworkColumnMode::Never);
    let app = app(View::Queue, "main", true);

    assert_eq!(app.bar_place(), BarPlace::Docked);
    assert!(!bar_lifted());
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
    assert!(!bar_lifted());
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
        assert!(!bar_lifted());
        // A pane that is the player has its title bar to drag.
        assert_eq!(
            app.chrome_movable(Chrome::PlayerBar),
            app.layout.bar_panel().is_none()
        );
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
        assert_eq!(
            app.chrome_movable(Chrome::PlayerBar),
            app.layout.bar_panel().is_none(),
            "{spec}"
        );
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
/// bar stays docked where it could sit on the cover.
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

/// One message settles where the player is and the panes with it: another one
/// moves nothing. With Over the Cover switched, the first fit went by where the
/// player had been: for one message its dock stood empty, or a divider stood off
/// its place. A split view over the panes, opened and closed, is the same.
#[test]
fn where_the_player_goes_settles_in_one_message() {
    use nokkvi_data::types::player_settings::{OverCoverStyle, PlayerStyle};

    use crate::app_message::{Message, SplitViewMessage};
    let _guard = BarGuard::take();
    let as_drawn = |app: &crate::Nokkvi| {
        (
            app.bar_place(),
            crate::theme::player_dock(),
            app.layout.collapsed.clone(),
            format!("{:?}", app.layout.grid.layout()),
        )
    };
    let mut wrong = Vec::new();
    let mut lifts = 0;
    for spec in [
        owners("player-bar"),
        "row(square, now-playing, main)".to_string(),
        "row(square, visualizer, main)".to_string(),
        "col(28, queue, col(65, now-playing, navigation))".to_string(),
        "col(90, row(60, main, now-playing), player-bar)".to_string(),
        NOW_PLAYING_BESIDE.to_string(),
    ] {
        for (width, height) in [
            (1920.0, 1080.0),
            (1906.0, 1074.0),
            (1280.0, 625.0),
            (1078.0, 592.0),
            (1000.0, 700.0),
        ] {
            for player in [PlayerStyle::Bar, PlayerStyle::Card] {
                // Each app keeps its own record of what it told the bars.
                crate::theme::set_player_dock(PlayerDock::Bar);
                let mut app = styled_app(View::Queue, &spec, false, OverCoverStyle::Bar);
                app.settings.pick_player_style(player);
                let _ = app.handle_window_resized(width, height);
                let _ = app.settle_pane_layout();
                for step in ["on", "split", "no split", "off", "on", "off"] {
                    match step {
                        "on" | "off" => {
                            app.settings.player_bar_over_cover = step == "on";
                            let _ = app.settle_pane_layout();
                        }
                        _ => {
                            let toggle = SplitViewMessage::ToggleBrowsingPanel;
                            let _ = app.update(Message::SplitView(toggle));
                        }
                    }
                    let settled = as_drawn(&app);
                    let lifted = settled.0 != BarPlace::Docked;
                    lifts += usize::from(lifted);
                    let _ = app.settle_pane_layout();
                    if as_drawn(&app) != settled || bar_lifted() != lifted {
                        wrong.push(format!("{player:?} {step}: {spec} at {width} x {height}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
    assert!(lifts > 60, "covers with room still take it: {lifts}");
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
fn whether_it_is_lifted_ignores_the_bar() {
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
            let settled = app.bar_is_lifted();
            let fits = app.layout_fits();
            // Flip what the bar reserves and ask again.
            let dock = crate::theme::player_dock();
            crate::theme::set_player_dock(if settled {
                PlayerDock::Bar
            } else {
                PlayerDock::Lifted
            });
            assert_eq!(app.bar_is_lifted(), settled, "{spec} at {width}x{height}");
            assert_eq!(app.layout_fits(), fits, "{spec} at {width}x{height}");
            crate::theme::set_player_dock(dock);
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
        widgets::PlayerBarMessage,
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
    /// still drawn; at rest out of sight it has no height to be on.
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
        let _ = app.update(Message::PlayerBar(PlayerBarMessage::Seek(12.0)));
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
    fn the_editor_previews_it_shown() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        app.window.focused = false;
        app.layout.editing = true;
        assert!(app.lifted_bar_target(Instant::now() + HIDE_DELAY * 4));
    }

    /// The preview is a bar ON a cover. Where no cover on screen takes it the
    /// bar is at its dock, with its handle to move it.
    #[test]
    fn the_editor_keeps_a_bar_without_a_cover_at_its_dock() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Queue, "row(60, main, tabs(*albums, now-playing))");
        let _ = app.update(Message::Layout(
            crate::app_message::LayoutMessage::ToggleEdit,
        ));
        let _ = app.settle_pane_layout();
        assert!(app.layout.editing);
        assert_eq!(app.bar_place(), BarPlace::Docked);
        assert!(!app.bar_withheld());
        assert!(app.lifted_bar_box().is_none());
        assert!(app.chrome_handle_height(super::Chrome::PlayerBar) > 0.0);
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
        let _ = app.update(Message::PlayerBar(PlayerBarMessage::Seek(12.0)));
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

    /// A cover put behind a tab docks the bar, and its tab brought up again
    /// lifts it, shown for a moment where it went.
    #[test]
    fn a_cover_that_comes_back_shows_the_bar_on_it() {
        let _guard = BarGuard::take();
        let mut app = quiet(View::Queue, "row(60, main, tabs(*now-playing, albums))");
        assert!(matches!(app.bar_place(), BarPlace::OverCover(_)));
        let _ = app.settle_pane_layout();
        assert!(!app.lifted_bar_target(Instant::now()), "at rest");

        let pane = app
            .layout
            .pane_of(super::PanelKind::NowPlaying)
            .expect("held");
        let _ = app.update(Message::Layout(super::LayoutMessage::ShowTab(
            pane,
            super::PanelKind::View(nokkvi_data::types::pane_layout::PaneView::Albums),
        )));
        assert_eq!(app.bar_place(), BarPlace::Docked);
        assert!(!super::bar_lifted());

        app.lifted_bar.release();
        let _ = app.update(Message::Layout(super::LayoutMessage::ShowTab(
            pane,
            super::PanelKind::NowPlaying,
        )));
        assert!(matches!(app.bar_place(), BarPlace::OverCover(_)));
        assert!(app.lifted_bar_target(Instant::now()), "shows where it went");

        // A settle that moves nothing does not.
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
        let mut app = quiet(View::Albums, NOW_PLAYING_BESIDE);
        assert_eq!(app.bar_place(), host_pane(&app, PanelKind::NowPlaying));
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
                assert!(app.content_floor() < host.y + host.height - 0.5, "{spec}");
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
        assert!(!super::bar_lifted());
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
            ["[x] Lyrics", "[x] Visualizer", "[x] Player"]
        );
        // With the setting off it is listed on the cover it would sit on,
        // so it can be turned on from there too.
        let app = super::app(View::Albums, NOW_PLAYING_BESIDE, false);
        assert_eq!(app.bar_place(), BarPlace::Docked);
        assert_eq!(
            over_the_cover(&rows(&app, PanelKind::NowPlaying)),
            ["[x] Lyrics", "[x] Visualizer", "[ ] Player"]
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
                    .any(|row| row.ends_with("] Player")),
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
                    "[x] Player",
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
            ["[x] Player"]
        );
    }

    #[test]
    fn its_row_writes_the_one_global_setting() {
        let _guard = BarGuard::take();
        let app = app(View::Albums, NOW_PLAYING_BESIDE, true);
        let menu = join_panel_groups(app.pane_setting_menu(PanelKind::NowPlaying));
        let row = menu
            .iter()
            .find(|entry| entry.label == "Player")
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
        // A player that is the card comes up as one: no style to pick, and
        // Auto-Hide still is.
        let mut app = super::card::card_app(View::Albums, NOW_PLAYING_BESIDE, true);
        app.settings
            .pick_player_style(nokkvi_data::types::player_settings::PlayerStyle::Card);
        for panel in [PanelKind::NowPlayingCard, PanelKind::NowPlaying] {
            let rows = rows(&app, panel);
            assert!(style_rows(&rows).is_empty(), "{panel:?}: {rows:?}");
            let auto_hide = rows.iter().any(|row| row.ends_with("Auto-Hide"));
            assert!(auto_hide, "{panel:?}");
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
            // Past the Player Style's own Bar row, which comes first.
            .rfind(|entry| entry.label == "Bar")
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
// Auto-Hide: off, the card or bar stays up while it sits on a cover
// ============================================================================

pub(super) mod auto_hide {
    use std::time::{Duration, Instant};

    use iced::Point;
    use nokkvi_data::types::player_settings::{CoverPaneFit, OverCoverStyle};

    use super::*;
    use crate::{
        app_message::{Message, OpenMenu},
        state::{HIDE_DELAY, SLIDE_DURATION},
        update::bar_over_cover::tick,
    };

    const EPS: Duration = Duration::from_millis(5);
    const BOTH: [OverCoverStyle; 2] = [OverCoverStyle::Card, OverCoverStyle::Bar];

    /// `spec` in `style`, focused, every hold released, the card or bar down
    /// at rest.
    pub(in crate::update::tests) fn quiet(
        style: OverCoverStyle,
        view: View,
        spec: &str,
    ) -> crate::Nokkvi {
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

    /// A window resized until a cover has room for the player has it there in
    /// the same frame: it was on its dock a moment ago, and slid in from under
    /// the cover's edge it was missing for two or three frames (tester T4).
    #[test]
    fn a_resize_that_makes_room_shows_the_player_at_once() {
        use crate::state::TransientChrome;

        let _guard = BarGuard::take();
        for style in [OverCoverStyle::Card, OverCoverStyle::Bar] {
            for auto_hide in [true, false] {
                let mut app = styled_app(View::Albums, NOW_PLAYING_BESIDE, true, style);
                app.settings.player_bar_over_cover_auto_hide = auto_hide;
                app.window.focused = true;
                for _ in 0..2 {
                    let _ = app.handle_window_resized(500.0, 700.0);
                    settle(&mut app);
                    assert!(!app.bar_is_lifted(), "{style:?}: no room");
                    let _ = app.handle_window_resized(1600.0, 900.0);
                    assert!(app.bar_is_lifted(), "{style:?}");
                    let now = Instant::now();
                    assert!(app.lifted_bar.offset(now).abs() < 1e-6, "{style:?}");
                    settle(&mut app);
                    assert!(app.lifted_bar.chrome.is_shown());
                    assert!(app.lifted_bar_target(now), "{style:?}: it is held a while");
                }
            }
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
            assert!(
                app.layout.player_dock != PlayerDock::Lifted,
                "{style:?}: docked"
            );
            app.settings.player_bar_over_cover = true;
            let _ = app.settle_pane_layout();
            assert!(
                app.layout.player_dock == PlayerDock::Lifted,
                "{style:?}: lifted again"
            );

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
