//! The Now Playing card docked in the player bar's place: where a layout has
//! a Now Playing Card pane and that pane is not drawn (Settings, the playlist
//! editor, a view zoomed over the panes, a window too small for them, the card
//! behind a tab). `Nokkvi::docked_face` is the one answer (ui-cover-card.md
//! "The card at a dock").

use nokkvi_data::types::{
    pane_layout::{Chrome, ChromeDock, ChromeEdge, PaneLayout, PanelKind, SHIPPED_LAYOUT},
    player_settings::{
        CoverCardSurface, NavLayout, OverCoverStyle, PlayerBarStyle, QueueLayout, RoundedMode,
        TrackInfoDisplay,
    },
    playlist_edit::PlaylistEditState,
};

use super::{
    bar_over_cover::{BarGuard, styled_app},
    cover_card::card::card_app,
};
use crate::{
    Nokkvi, View,
    app_message::{ContextMenuId, LayoutMessage, Message, NavigationMessage, OpenMenu},
    state::PlaylistEditorState,
    test_helpers::*,
    theme::{self, PlayerDock, PlayerFace},
    update::{
        bar_over_cover::{BarPlace, CardSite},
        layout::ChromePlace,
    },
    widgets::{
        cover_card::{DOCK_BAND, PANE_MARGIN, PANE_MIN_CARD, SHORT_CARD, SHORT_DOCK_BAND},
        player_bar::{player_bar_height, player_bar_reserve},
    },
};

/// The look the heights here are measured in, whatever another test left:
/// a flat top bar and no strip. Put back on drop, with what [`BarGuard`]
/// keeps.
struct Look {
    nav: NavLayout,
    rounded: RoundedMode,
    _bar: BarGuard,
}

impl Look {
    fn shipped() -> Self {
        let bar = BarGuard::take();
        let look = Self {
            nav: theme::nav_layout(),
            rounded: theme::rounded_mode(),
            _bar: bar,
        };
        theme::set_nav_layout(NavLayout::Top);
        theme::set_rounded_mode(RoundedMode::Off);
        theme::set_track_info_display(TrackInfoDisplay::Off);
        theme::set_player_bar_style(PlayerBarStyle::Standard);
        look
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        theme::set_nav_layout(self.nav);
        theme::set_rounded_mode(self.rounded);
    }
}

/// The card behind a tab while the panes are drawn.
const COVERED: &str = "row(60, main, tabs(*lyrics, now-playing-card))";

fn sized(app: &mut Nokkvi, width: f32, height: f32) {
    let _ = app.handle_window_resized(width, height);
    let _ = app.settle_pane_layout();
}

fn go(app: &mut Nokkvi, view: View) {
    app.current_view = view;
    let _ = app.settle_pane_layout();
}

/// `spec` at the default window size, `view` in the keyboard's pane.
fn at_home(view: View, spec: &str) -> Nokkvi {
    // Each app records what it told the bars: one test runs several.
    theme::set_player_dock(PlayerDock::Bar);
    let mut app = card_app(view, spec, false);
    sized(&mut app, 1280.0, 760.0);
    app
}

/// The Queue filling the window over the panes of `spec`, which has no main
/// pane.
fn queue_zoomed_over(spec: &str) -> Nokkvi {
    let mut app = at_home(View::Songs, spec);
    app.layout.main_zoomed = true;
    go(&mut app, View::Queue);
    app
}

/// The card is docked along the whole of the window's bottom edge, and
/// everything that keeps room for the player keeps its band.
fn assert_docked(app: &Nokkvi, on: &str) {
    let window = app.window.height;
    let bar = app.chrome_rect(Chrome::PlayerBar);
    assert_eq!(app.layout.player_dock, PlayerDock::Card, "{on}");
    assert_eq!(theme::player_dock(), PlayerDock::Card, "{on}");
    assert_eq!(player_bar_reserve(), 139.0, "{on}");
    assert_eq!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Window(ChromeEdge::Bottom),
        "{on}"
    );
    assert_eq!(app.window_chrome_height(ChromeEdge::Bottom), 139.0, "{on}");
    assert_eq!(
        (bar.x, bar.width, bar.y, bar.height),
        (0.0, app.window.width, window - 139.0, 139.0),
        "{on}"
    );
    let Some(CardSite::Dock(card)) = app.card_site() else {
        panic!("{on}: {:?}", app.card_site());
    };
    assert_eq!((card.y, card.height), (window - 135.0, 132.0), "{on}");
    assert_eq!(
        (card.x, card.width),
        (PANE_MARGIN, app.window.width - 2.0 * PANE_MARGIN),
        "{on}"
    );
    // What rides on the player stands on the band, clear of the card.
    assert_eq!(app.bottom_chrome_reserve(), 139.0, "{on}");
}

/// The short card is docked along the whole of the window's bottom edge, in
/// its own band.
fn assert_short(app: &Nokkvi, on: &str) {
    let window = app.window.height;
    let bar = app.chrome_rect(Chrome::PlayerBar);
    assert_eq!(app.layout.player_dock, PlayerDock::ShortCard, "{on}");
    assert_eq!(theme::player_dock(), PlayerDock::ShortCard, "{on}");
    assert_eq!(player_bar_reserve(), 79.0, "{on}");
    assert_eq!(app.window_chrome_height(ChromeEdge::Bottom), 79.0, "{on}");
    assert_eq!((bar.y, bar.height), (window - 79.0, 79.0), "{on}");
    // Beside a sidebar it starts where that ends.
    assert_eq!(bar.x + bar.width, app.window.width, "{on}");
    let Some(CardSite::Dock(card)) = app.card_site() else {
        panic!("{on}: {:?}", app.card_site());
    };
    assert_eq!((card.y, card.height), (window - 75.0, 72.0), "{on}");
    assert_eq!(app.bottom_chrome_reserve(), 79.0, "{on}");
}

/// The bar is docked, in its own height.
fn assert_bar(app: &Nokkvi, on: &str) {
    assert_eq!(app.layout.player_dock, PlayerDock::Bar, "{on}");
    assert_eq!(app.card_site(), None, "{on}");
    assert_eq!(player_bar_reserve(), player_bar_height(), "{on}");
}

/// Wherever the layout's card pane is not drawn, the card is docked where the
/// bar would be, and it is back in its pane with the panes.
#[test]
fn the_card_is_docked_wherever_its_pane_is_not_drawn() {
    let _guard = Look::shipped();
    let mut app = at_home(View::Albums, SHIPPED_LAYOUT);
    assert!(matches!(app.card_site(), Some(CardSite::Pane(_))));

    go(&mut app, View::Settings);
    assert_docked(&app, "Settings");

    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "p".into(),
        "P".into(),
        String::new(),
        false,
        Vec::new(),
    )));
    go(&mut app, View::PlaylistEditor);
    assert_docked(&app, "the playlist editor");
    app.playlist_editor = None;
    go(&mut app, View::Albums);
    assert!(matches!(app.card_site(), Some(CardSite::Pane(_))));

    // A view zoomed over panes that have no main one.
    let mut zoomed = at_home(View::Songs, "col(-24px, queue, now-playing-card)");
    zoomed.layout.main_zoomed = true;
    go(&mut zoomed, View::Songs);
    assert!(zoomed.main_view_zoomed());
    assert_docked(&zoomed, "a zoomed view");

    // Three columns in a narrow window.
    let mut narrow = at_home(
        View::Songs,
        "row(33, col(-24px, main, now-playing-card), row(50, queue, albums))",
    );
    sized(&mut narrow, 500.0, 900.0);
    assert!(!narrow.layout_active(), "no room for the panes");
    assert_docked(&narrow, "a window too small");

    let covered = at_home(View::Songs, COVERED);
    assert!(covered.layout_active());
    assert_docked(&covered, "behind a tab");
}

/// Settings opens over the owner's tall tile: the card, its size and what
/// rides on it stay to the pixel, as its pane there is the dock.
#[test]
fn settings_moves_nothing_where_the_pane_is_the_windows_bottom() {
    let _guard = Look::shipped();
    for spec in [
        "col(48.2, queue, col(-24px, browsing-art, now-playing-card, line), line)",
        "col(-24px, main, now-playing-card, line)",
    ] {
        let mut app = card_app(View::Queue, spec, false);
        sized(&mut app, 564.0, 1406.0);
        let Some(CardSite::Pane(pane)) = app.card_site() else {
            panic!("{spec}: {:?}", app.card_site());
        };
        let bar = app.chrome_rect(Chrome::PlayerBar);
        let toast = app.bottom_chrome_reserve();
        assert_eq!(bar.height, DOCK_BAND, "{spec}");

        go(&mut app, View::Settings);
        let Some(CardSite::Dock(dock)) = app.card_site() else {
            panic!("{spec}: {:?}", app.card_site());
        };
        assert_eq!(dock, pane, "{spec}");
        assert_eq!(app.chrome_rect(Chrome::PlayerBar), bar, "{spec}");
        assert_eq!(app.bottom_chrome_reserve(), toast, "{spec}");
    }
}

/// The pane decides, also over a Mini Player pick. A layout with a Player Bar
/// pane, or with none for the player, keeps the bar everywhere.
#[test]
fn only_a_layout_with_a_card_pane_docks_the_card() {
    let _guard = Look::shipped();
    for style in [PlayerBarStyle::Standard, PlayerBarStyle::MiniPlayer] {
        theme::set_player_bar_style(style);
        let mut app = at_home(View::Albums, SHIPPED_LAYOUT);
        go(&mut app, View::Settings);
        assert_docked(&app, &format!("{style:?}"));
        for spec in ["main", "row(60, main, queue)", "col(80, main, player-bar)"] {
            let mut app = at_home(View::Albums, spec);
            assert_bar(&app, &format!("{style:?} {spec}"));
            go(&mut app, View::Settings);
            assert_bar(&app, &format!("{style:?} {spec} in Settings"));
        }
    }
}

/// Theater Mode and the login screen draw a bar of their own, or none.
#[test]
fn theater_and_the_login_screen_never_dock_the_card() {
    let _guard = Look::shipped();
    let mut app = at_home(View::Settings, SHIPPED_LAYOUT);
    assert_docked(&app, "before");
    app.theater.active = true;
    let _ = app.settle_pane_layout();
    assert_bar(&app, "Theater Mode");
    app.theater.active = false;
    let _ = app.settle_pane_layout();
    assert_docked(&app, "after it");
    app.screen = crate::Screen::Login;
    let _ = app.settle_pane_layout();
    assert_bar(&app, "the login screen");
}

/// Over the Cover with one view filling the window: the Queue lifts the card
/// onto its cover, as the setting says, though the layout has a card pane.
/// Every other view, and Settings, docks it.
#[test]
fn over_the_cover_lifts_the_card_off_a_queue_that_fills_the_window() {
    let _guard = Look::shipped();
    let spec = "row(33, col(-24px, main, now-playing-card), row(50, songs, albums))";
    for style in [OverCoverStyle::Card, OverCoverStyle::Bar] {
        let mut app = styled_app(View::Queue, spec, true, style);
        assert!(matches!(app.card_site(), Some(CardSite::Pane(_))));
        sized(&mut app, 500.0, 900.0);
        assert!(!app.layout_active(), "one view fills the window");
        assert_eq!(app.layout.player_dock, PlayerDock::Lifted, "{style:?}");
        assert_ne!(app.bar_place(), BarPlace::Docked, "{style:?}");
        go(&mut app, View::Settings);
        assert_docked(&app, &format!("{style:?} in Settings"));
        go(&mut app, View::Genres);
        assert_docked(&app, &format!("{style:?} on Genres"));
    }
}

/// Whether the panes fit is one answer, in Settings and over the panes, with
/// the player on any dock, and asking for the player's face never comes back
/// to itself. The gap to the page is on the page's side of the card.
#[test]
fn a_card_on_any_dock_is_measured_the_same_from_everywhere() {
    let _guard = Look::shipped();
    for (dock, gap_above) in [
        (ChromeDock::Default, true),
        (ChromeDock::Window(ChromeEdge::Top), false),
        (ChromeDock::Pane(PanelKind::Main, ChromeEdge::Top), false),
        (ChromeDock::Pane(PanelKind::Main, ChromeEdge::Bottom), true),
        (ChromeDock::Pane(PanelKind::Lyrics, ChromeEdge::Top), false),
    ] {
        let mut app = at_home(View::Albums, COVERED);
        app.layout.chrome.player_bar = dock;
        for height in [420.0, 560.0, 700.0, 1000.0] {
            go(&mut app, View::Albums);
            sized(&mut app, 1280.0, height);
            let fits = app.layout_fits();
            let face = app.docked_face();
            let (band, height_of) = match face {
                PlayerFace::Card => (DOCK_BAND, PANE_MIN_CARD.height),
                PlayerFace::ShortCard => (SHORT_DOCK_BAND, SHORT_CARD),
                PlayerFace::Bar => panic!("{dock:?} at {height}: the bar"),
            };
            {
                let bar = app.chrome_rect(Chrome::PlayerBar);
                let Some(CardSite::Dock(card)) = app.card_site() else {
                    panic!("{dock:?} at {height}: {:?}", app.card_site());
                };
                assert_eq!(bar.height, band, "{dock:?}");
                let above = card.y - bar.y;
                assert_eq!(above, if gap_above { 4.0 } else { 3.0 }, "{dock:?}");
                assert_eq!(card.height, height_of, "{dock:?}");
            }
            go(&mut app, View::Settings);
            assert_eq!(app.layout_fits(), fits, "{dock:?} at {height}");
            assert_eq!(app.docked_face(), face, "{dock:?} at {height}");
        }
    }
}

/// The height the tall card is first docked at in a window `width` wide.
fn limit(app: &mut Nokkvi, width: f32) -> f32 {
    let mut limit = None;
    let mut was = PlayerFace::ShortCard;
    let heights = (300..500).step_by(20).chain(500..800);
    for height in heights.chain((800..2000).step_by(10)) {
        app.window.width = width;
        app.window.height = height as f32;
        let face = app.docked_face();
        if face != was {
            assert_eq!(limit, None, "{width} wide: it changes once");
            assert_eq!(face, PlayerFace::Card, "{width} wide");
            limit = Some(height as f32);
            was = face;
        }
    }
    limit.expect("tall enough at last")
}

/// A window too low for the tall card has the short one. The limit leaves
/// Settings three rows, it is one height whatever the view and the width, and
/// a wider window never crosses it.
#[test]
fn a_low_window_docks_the_short_card() {
    let _guard = Look::shipped();
    for nav in [NavLayout::Top, NavLayout::Side, NavLayout::None] {
        theme::set_nav_layout(nav);
        for strip in [TrackInfoDisplay::Off, TrackInfoDisplay::TopBarUnder] {
            theme::set_track_info_display(strip);
            let mut app = at_home(View::Albums, SHIPPED_LAYOUT);
            let height = limit(&mut app, 1280.0);
            for width in [420.0, 564.0, 1920.0, 3840.0] {
                assert_eq!(limit(&mut app, width), height, "{nav:?} {strip:?} {width}");
            }
            // The page Settings has there: search, chips, the section
            // index, and the rows under them.
            sized(&mut app, 1280.0, height);
            go(&mut app, View::Settings);
            assert_docked_height(&app, nav);
            let page = height
                - app.window_chrome_height(ChromeEdge::Top)
                - app.window_chrome_height(ChromeEdge::Bottom);
            let rows = page - 149.0;
            assert!(rows >= 264.0, "{nav:?} {strip:?}: {rows} px of rows");
            // A top bar that shares a list's line stands taller there.
            assert!(rows < 264.0 + 7.0, "{nav:?} {strip:?}: {rows} px of rows");
            sized(&mut app, 1280.0, height - 1.0);
            assert_short(&app, "a pixel under it");
            // The bar comes back for no height: the card is as low as it.
            sized(&mut app, 1280.0, 240.0);
            assert_short(&app, "as low as a window gets");
        }
    }
}

/// The height of the card in its pane.
fn pane_card(app: &Nokkvi) -> f32 {
    let Some(CardSite::Pane(card)) = app.card_site() else {
        panic!("{:?}", app.card_site());
    };
    card.height
}

/// A card pane as low as it goes takes the dock's form, so the player is one
/// size in the list and in Settings on both sides of the limit. Nothing is
/// written: a taller window has the tall card back.
#[test]
fn a_card_pane_at_its_least_follows_the_docks_form() {
    let _guard = Look::shipped();
    for (spec, width) in [
        (SHIPPED_LAYOUT, 1280.0),
        ("col(-24px, main, now-playing-card, line)", 564.0),
        // Dragged down to the least of the tall card, by pixels and by share.
        ("col(-135px, main, now-playing-card, line)", 564.0),
        ("col(90, main, now-playing-card, line)", 564.0),
        (
            "col(-24px, main, tabs(*now-playing-card, track-info), line)",
            564.0,
        ),
    ] {
        let mut app = at_home(View::Albums, spec);
        let limit = limit(&mut app, width);
        let saved = app.layout.layout().to_spec();
        for (height, card) in [(limit, 132.0), (limit - 1.0, 72.0), (limit, 132.0)] {
            go(&mut app, View::Albums);
            sized(&mut app, width, height);
            assert!(app.layout_active(), "{spec} at {height}");
            assert_eq!(pane_card(&app), card, "{spec} at {height}");
            let rides = app.bottom_chrome_reserve();
            go(&mut app, View::Settings);
            let Some(CardSite::Dock(docked)) = app.card_site() else {
                panic!("{spec} at {height}: {:?}", app.card_site());
            };
            assert_eq!(docked.height, card, "{spec} at {height}, in Settings");
            // Under the pane's own tabs the card keeps its margin, a pixel
            // less than the gap.
            let moved = app.bottom_chrome_reserve() - rides;
            let least = if spec.contains("tabs") { -1.0 } else { 0.0 };
            assert!(
                (least..=0.0).contains(&moved.min(-moved)),
                "{spec}: {moved}"
            );
        }
        assert_eq!(app.layout.layout().to_spec(), saved, "{spec}");
    }
}

/// A card pane the user made taller keeps its height in a low window, and the
/// tall card with it.
#[test]
fn a_card_pane_made_taller_keeps_its_height() {
    let _guard = Look::shipped();
    for (spec, card) in [
        ("col(-136px, main, now-playing-card, line)", 133.0),
        ("col(-200px, main, now-playing-card, line)", 197.0),
        ("col(200px, now-playing-card, main, line)", 197.0),
    ] {
        let mut app = at_home(View::Albums, spec);
        for height in [900.0, 560.0, 420.0] {
            sized(&mut app, 564.0, height);
            assert_eq!(pane_card(&app), card, "{spec} at {height}");
        }
    }
    let mut app = at_home(View::Albums, "col(70, main, now-playing-card, line)");
    sized(&mut app, 564.0, 560.0);
    assert!(pane_card(&app) > 132.0, "a share of the window");
}

/// The divider over the card's pane in a low window: the card is short until
/// it is pulled up past the tall card's least, and tall from there.
#[test]
fn a_divider_pulled_up_in_a_low_window_goes_from_short_to_tall() {
    let _guard = Look::shipped();
    let mut app = at_home(View::Albums, "col(-24px, main, now-playing-card, line)");
    sized(&mut app, 564.0, 500.0);
    assert_eq!(pane_card(&app), 72.0);
    let split = *app
        .layout
        .grid
        .layout()
        .split_regions(4.0, 0.0, app.layout_grid_size())
        .keys()
        .next()
        .expect("one divider");
    let grid = app.layout_grid_size().height;
    let mut was = 72.0;
    for pane in 60..260_u16 {
        let ratio = (grid - f32::from(pane) - 2.0) / grid;
        let event = iced::widget::pane_grid::ResizeEvent { split, ratio };
        let _ = app.handle_layout(LayoutMessage::Resized(event));
        let card = pane_card(&app);
        assert!(card == 72.0 || card > 132.0, "{pane}: {card}");
        assert!(card >= was, "{pane}: {was} to {card}");
        was = card;
    }
    assert!(was > 200.0, "{was}");
}

/// The panes never go as the window grows: the tall card comes only where
/// they still fit beside it.
#[test]
fn a_taller_window_never_loses_the_panes_to_the_tall_card() {
    let _guard = Look::shipped();
    for spec in [
        SHIPPED_LAYOUT,
        COVERED,
        "col(20, main, col(25, queue, col(33, songs, col(-24px, genres, now-playing-card))))",
        "col(20, main, col(25, queue, col(33, songs, col(50, genres, tabs(*lyrics, now-playing-card)))))",
        "row(50, col(-24px, main, now-playing-card), col(50, queue, col(50, lyrics, songs)))",
    ] {
        let mut app = at_home(View::Albums, spec);
        let mut fitted = false;
        for height in 240..1100 {
            app.window.width = 1920.0;
            app.window.height = height as f32;
            let fits = app.layout_fits();
            assert!(fits || !fitted, "{spec}: the panes went at {height}");
            fitted = fits;
        }
        assert!(fitted, "{spec}");
    }
}

fn assert_docked_height(app: &Nokkvi, nav: NavLayout) {
    assert_eq!(app.layout.player_dock, PlayerDock::Card, "{nav:?}");
    assert_eq!(app.window_chrome_height(ChromeEdge::Bottom), DOCK_BAND);
}

/// The panes' least height beside the card counts too; their least width
/// never does: three columns in a tall, narrow window dock the card.
#[test]
fn the_panes_least_height_counts_and_their_width_does_not() {
    let _guard = Look::shipped();
    let mut plain = at_home(View::Albums, SHIPPED_LAYOUT);
    let mut stacked = at_home(
        View::Albums,
        "col(20, main, col(25, queue, col(33, songs, col(50, genres, tabs(*lyrics, now-playing-card)))))",
    );
    assert!(limit(&mut stacked, 1280.0) > limit(&mut plain, 1280.0));
    let mut columns = at_home(
        View::Albums,
        "row(33, main, row(50, queue, tabs(*lyrics, now-playing-card)))",
    );
    assert_eq!(limit(&mut columns, 420.0), limit(&mut plain, 1280.0));
}

/// Under the least width of the card, with its margins, the bar.
#[test]
fn a_window_too_narrow_for_the_card_keeps_the_bar() {
    let _guard = Look::shipped();
    let mut app = at_home(View::Settings, SHIPPED_LAYOUT);
    let least = PANE_MIN_CARD.width + 2.0 * PANE_MARGIN;
    for (width, face) in [
        (least - 1.0, PlayerFace::Bar),
        (least, PlayerFace::Card),
        (1920.0, PlayerFace::Card),
    ] {
        sized(&mut app, width, 900.0);
        assert_eq!(app.docked_face(), face, "{width}");
    }
    theme::set_nav_layout(NavLayout::Side);
    let sidebar = crate::widgets::side_nav_bar::side_nav_total_width();
    sized(&mut app, least + sidebar - 1.0, 900.0);
    assert_eq!(app.docked_face(), PlayerFace::Bar, "beside a sidebar");
    sized(&mut app, least + sidebar, 900.0);
    assert_eq!(app.docked_face(), PlayerFace::Card, "beside a sidebar");
}

/// Docked on a pane, the card has at least its own width: the pane counts it,
/// as a pane counts a card behind its tab.
#[test]
fn a_pane_the_card_is_docked_on_is_as_wide_as_the_card() {
    let _guard = Look::shipped();
    let mut app = at_home(
        View::Albums,
        "row(90, col(50, main, tabs(*queue, now-playing-card)), lyrics)",
    );
    app.layout.chrome.player_bar = ChromeDock::Pane(PanelKind::Lyrics, ChromeEdge::Bottom);
    for width in [1280.0, 900.0, 700.0] {
        sized(&mut app, width, 900.0);
        assert!(app.layout_active(), "{width}");
        let Some(CardSite::Dock(card)) = app.card_site() else {
            panic!("{width}: {:?}", app.card_site());
        };
        assert!(card.width >= PANE_MIN_CARD.width, "{width}: {card:?}");
    }
}

/// The docked card names the song itself: the bar's metadata strip is the
/// bar's, and neither form carries it.
#[test]
fn the_docked_card_carries_no_strip() {
    let _guard = Look::shipped();
    theme::set_track_info_display(TrackInfoDisplay::PlayerBar);
    let mut app = at_home(View::Settings, SHIPPED_LAYOUT);
    assert_docked(&app, "tall");
    assert_eq!(theme::player_bar_strip_edge(), None);
    sized(&mut app, 1280.0, 500.0);
    assert_short(&app, "short");
    assert_eq!(theme::player_bar_strip_edge(), None);
}

/// Beside the Queue's artwork column the card is docked over the list alone,
/// as the bar is, and what rides on it keeps to the same span.
#[test]
fn a_docked_card_beside_the_artwork_column_is_as_wide_as_the_list() {
    let _guard = Look::shipped();
    let spec = "col(-24px, songs, now-playing-card)";
    let mut app = queue_zoomed_over(spec);
    sized(&mut app, 1920.0, 1000.0);
    assert!(app.main_view_zoomed(), "the Queue alone");
    let list = app.lowered_player_bar_width().expect("lowered");
    assert!(list < 1920.0);
    let bar = app.chrome_rect(Chrome::PlayerBar);
    assert_eq!((bar.x, bar.width), (0.0, list));
    let span = app.bottom_chrome_span();
    assert_eq!((span.left, span.width), (0.0, list));
    let Some(CardSite::Dock(card)) = app.card_site() else {
        panic!("{:?}", app.card_site());
    };
    assert_eq!(card.width, list - 2.0 * PANE_MARGIN);
}

/// A list too narrow for the card docks the player across the window instead
/// of beside the artwork column.
#[test]
fn a_list_too_narrow_for_the_card_leaves_it_the_window() {
    use nokkvi_data::types::player_settings::ArtworkColumnMode;
    let _guard = Look::shipped();
    let mut app = queue_zoomed_over("col(-24px, songs, now-playing-card)");
    theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysNative);
    let mut narrow = 0;
    for width in (240..1000).step_by(10) {
        sized(&mut app, width as f32, 900.0);
        let bar = app.chrome_rect(Chrome::PlayerBar);
        assert!(
            bar.width >= PANE_MIN_CARD.width + 2.0 * PANE_MARGIN,
            "{width}"
        );
        narrow += usize::from(app.lowered_player_bar_width().is_none());
    }
    assert!(narrow > 0, "some list is too narrow");
}

/// What rides on a card pane moves with its divider, from the band of the
/// least pane, whose rows fill it. One step is left: where the pane has room
/// for the card's full rows they fill it again (here the wide card's columns
/// give way to them).
#[test]
fn nothing_jumps_while_a_card_panes_divider_is_dragged() {
    let _guard = Look::shipped();
    let mut was: Option<f32> = None;
    let mut spread = Vec::new();
    let mut app = at_home(View::Albums, "col(-24px, main, now-playing-card)");
    sized(&mut app, 1280.0, 900.0);
    for pane in 135..=300 {
        let spec = format!("col(-{pane}px, main, now-playing-card)");
        let _ = app.apply_pane_layout(&PaneLayout::parse(&spec).expect("a spec"));
        let bar = app.chrome_rect(Chrome::PlayerBar);
        let card = app.card_pane_rect().expect("the card");
        if was.is_none() {
            assert_eq!((bar.y, bar.height), (900.0 - DOCK_BAND, DOCK_BAND));
        }
        assert!(bar.y >= card.y - 4.0, "{pane}: {bar:?}");
        assert!(bar.y + bar.height <= 900.5, "{pane}: {bar:?}");
        let step = was.map_or(0.0, |was: f32| (bar.y - was).abs());
        assert!(step <= 24.0, "{pane}: {step} px");
        if step > 1.0 {
            spread.push(pane);
        }
        was = Some(bar.y);
    }
    assert!(spread.len() <= 1, "steps at {spread:?}");
    assert!(spread.iter().all(|pane| *pane > 160), "steps at {spread:?}");
}

/// The card in its pane and the docked one are two widgets, at one size too:
/// the pointer resting on the first says nothing about the second.
#[test]
fn the_hold_starts_over_as_the_card_goes_to_the_dock() {
    let _guard = Look::shipped();
    let mut app = card_app(View::Queue, "col(-24px, main, now-playing-card)", false);
    sized(&mut app, 564.0, 1406.0);
    let room = app.card_site().map(CardSite::room);
    app.card_hold.over = true;
    app.card_hold.pressed = true;
    let _ = app.settle_pane_layout();
    assert!(app.card_hold.over);
    go(&mut app, View::Settings);
    assert_eq!(app.card_site().map(CardSite::room), room, "one size");
    assert!(!app.card_hold.over && !app.card_hold.pressed);
}

/// The docked card's ground is made as a pane's is, on every surface.
#[test]
fn a_docked_card_makes_its_pictures() {
    let _guard = Look::shipped();
    for surface in [
        CoverCardSurface::Tinted,
        CoverCardSurface::Theme,
        CoverCardSurface::Frosted,
    ] {
        let mut app = at_home(View::Settings, SHIPPED_LAYOUT);
        app.settings.player_bar_card_surface = surface;
        super::cover_card::card::playing_station(&mut app, "s", true);
        let _ = app.settle_pane_layout();
        assert_docked(&app, &format!("{surface}"));
        assert!(app.card_small_cover_on_screen(), "{surface}");
        assert!(app.cover_card_frost_task().is_some(), "{surface}");
    }
}

/// Opening Settings closes the menus of the card in its pane, the card's own
/// and the song's: they hang where that card was.
#[test]
fn opening_settings_closes_the_cards_menus() {
    let _guard = Look::shipped();
    for id in [ContextMenuId::PlayerBar, ContextMenuId::CoverCardSong] {
        let mut app = at_home(View::Albums, SHIPPED_LAYOUT);
        app.open_menu = Some(OpenMenu::Context {
            id: id.clone(),
            position: iced::Point::new(200.0, 650.0),
        });
        let _ = app.settle_pane_layout();
        assert!(app.open_menu.is_some(), "{id:?} is open on the pane's card");
        let _ = app.update(Message::Navigation(NavigationMessage::SwitchView(
            View::Settings,
        )));
        assert_docked(&app, "Settings");
        assert!(app.open_menu.is_none(), "{id:?}");
        // However the panes went (a hotkey that switches no view).
        app.current_view = View::Albums;
        let _ = app.settle_pane_layout();
        app.open_menu = Some(OpenMenu::Context {
            id: id.clone(),
            position: iced::Point::new(200.0, 650.0),
        });
        let _ = app.settle_pane_layout();
        go(&mut app, View::Settings);
        assert!(app.open_menu.is_none(), "{id:?}, with the panes");
        // ... and opens on the docked card.
        app.open_menu = Some(OpenMenu::Context {
            id: id.clone(),
            position: iced::Point::new(200.0, 650.0),
        });
        let _ = app.settle_pane_layout();
        assert!(app.open_menu.is_some(), "{id:?} on the docked card");
    }
}

/// The cursor's row keeps in view as the window grows past the limit and the
/// card takes more of it than the window gained, and the counts are the ones
/// the pages draw.
#[test]
fn the_cursors_row_stays_in_view_as_the_card_docks() {
    let _guard = Look::shipped();
    let songs: Vec<_> = (0..200)
        .map(|n| make_queue_song(&format!("s{n}"), "Song", "Artist", "Album"))
        .collect();
    let mut app = card_app(View::Queue, COVERED, false);
    app.settings.queue_layout = QueueLayout::List;
    app.library.queue_songs = songs.into();
    let height = limit(&mut app, 1000.0);
    sized(&mut app, 1000.0, height - 1.0);
    assert_short(&app, "under the limit");

    let row = lowest_row_on_show(&mut app);
    sized(&mut app, 1000.0, height);
    assert_docked(&app, "at the limit");
    let list = &app.queue_page.common.slot_list;
    assert_eq!(list.cursor_on_show(), Some(row), "the window grew");

    // The card takes the bar's place with the window as it was.
    app.theater.active = true;
    let _ = app.settle_pane_layout();
    assert_bar(&app, "Theater Mode");
    let row = lowest_row_on_show(&mut app);
    app.theater.active = false;
    let _ = app.settle_pane_layout();
    assert_docked(&app, "back from it");
    let list = &app.queue_page.common.slot_list;
    assert_eq!(list.cursor_on_show(), Some(row), "the player grew");
}

/// Another tab brought up over the card docks it, and every pane gives up its
/// band: the cursor's row stays in view there too.
#[test]
fn the_cursors_row_stays_in_view_as_a_tab_covers_the_card() {
    let _guard = Look::shipped();
    let mut app = at_home(
        View::Queue,
        "row(60, main, tabs(*now-playing-card, lyrics))",
    );
    app.settings.queue_layout = QueueLayout::List;
    app.library.queue_songs = (0..200)
        .map(|n| make_queue_song(&format!("s{n}"), "Song", "Artist", "Album"))
        .collect::<Vec<_>>()
        .into();
    sized(&mut app, 1000.0, 900.0);
    assert!(matches!(app.card_site(), Some(CardSite::Pane(_))));
    let row = lowest_row_on_show(&mut app);
    let pane = super::cover_card::card::card_pane(&app);
    let _ = app.update(Message::Layout(LayoutMessage::ShowTab(
        pane,
        PanelKind::Lyrics,
    )));
    assert_docked(&app, "behind the lyrics");
    let list = &app.queue_page.common.slot_list;
    assert_eq!(list.cursor_on_show(), Some(row));
}

/// A resize fits the panes before anything reads them: a cover pane kept at
/// its width reads as too small for the lifted card beside the new window's
/// width, and the card came up on every halved tile.
#[test]
fn a_halved_window_brings_no_lifted_card_up() {
    let _guard = Look::shipped();
    let spec = "row(300px, now-playing, main)";
    for style in [OverCoverStyle::Card, OverCoverStyle::Bar] {
        let mut app = styled_app(View::Albums, spec, true, style);
        app.window.focused = true;
        sized(&mut app, 2560.0, 1000.0);
        let place = app.bar_place();
        app.lifted_bar.activity_until = None;
        sized(&mut app, 1270.0, 1000.0);
        assert_eq!(app.bar_place(), place, "{style:?}");
        assert_eq!(app.lifted_bar.activity_until, None, "{style:?}");
    }
}

/// With a card pane along the window's top there is no room over it: the
/// toasts and the bottom band stand on the window's bottom, as under a player
/// docked along the top.
#[test]
fn a_card_pane_along_the_top_leaves_the_toasts_the_bottom() {
    let _guard = Look::shipped();
    for nav in [NavLayout::Top, NavLayout::Side, NavLayout::None] {
        theme::set_nav_layout(nav);
        let mut app = at_home(View::Albums, "col(30, now-playing-card, main)");
        sized(&mut app, 1280.0, 900.0);
        assert_eq!(app.bottom_chrome_reserve(), 0.0, "{nav:?}");
        assert!(app.bottom_band_height(0.4) > 100.0, "{nav:?}");
    }
}

/// Put the Queue's cursor on the lowest row its list shows.
fn lowest_row_on_show(app: &mut Nokkvi) -> usize {
    let row = (0..200)
        .rev()
        .find(|row| {
            let list = &mut app.queue_page.common.slot_list;
            list.selected_offset = Some(*row);
            list.cursor_on_show().is_some()
        })
        .expect("a row on show");
    app.queue_page.common.slot_list.selected_offset = Some(row);
    row
}

/// One settle after a resize across the limit, every page counts the rows it
/// draws: nothing is one message late.
#[test]
fn the_counts_are_right_the_moment_the_window_crosses_the_limit() {
    let _guard = Look::shipped();
    // Beside the panes, and alone in a window too narrow for them, where the
    // page has the whole height the player leaves.
    for (spec, width) in [
        (COVERED, 1280.0),
        (
            "row(33, col(-24px, main, now-playing-card), row(50, queue, songs))",
            500.0,
        ),
    ] {
        let mut app = at_home(View::Albums, spec);
        let limit = limit(&mut app, width);
        let mut counts = Vec::new();
        for height in [limit - 1.0, limit, limit - 1.0, limit + 140.0] {
            let _ = app.handle_window_resized(width, height);
            let counted = app.albums_page.common.slot_list.slot_count;
            let _ = app.settle_pane_layout();
            app.resync_slot_counts();
            let drawn = app.albums_page.common.slot_list.slot_count;
            assert_eq!(drawn, counted, "{spec} at {height}");
            counts.push(drawn);
        }
        assert!(
            counts[0] < counts[3],
            "{spec}: the size matters, {counts:?}"
        );
    }
}

/// Settings beside the player that is docked: the form it takes, and what
/// its colour list has of the page.
mod settings_page {
    use iced::{Point, Size, advanced::widget::Tree};

    use super::*;
    use crate::{
        views::settings::{SubListState, takes_narrow_form},
        widgets::slot_list::top_chrome_height,
    };

    /// The size and the place of everything under `tree` that draws.
    fn boxes(tree: &Tree, origin: Point, out: &mut Vec<iced::Rectangle>) {
        let here = origin + tree.translation;
        if tree.children.is_empty() {
            out.push(iced::Rectangle::new(here, tree.size));
        }
        for child in &tree.children {
            boxes(child, here, out);
        }
    }

    /// The page as the window draws it, mounted in the room the bars leave.
    fn page_boxes(app: &Nokkvi, renderer: &iced::Renderer) -> (Vec<iced::Rectangle>, Size) {
        let (width, height) = (app.window.width, app.window.height);
        let room = Size::new(width, height - top_chrome_height() - player_bar_reserve());
        let mut page = app.settings_page.view(width, width, height);
        let tree = mount(renderer, &mut page, room);
        let mut out = Vec::new();
        boxes(&tree, Point::ORIGIN, &mut out);
        (out, room)
    }

    /// The page's form follows the window alone: a pick of another player
    /// while Settings is open never turns it, which would drop the search
    /// field's focus and start the rows over.
    #[test]
    fn its_form_follows_the_window_and_never_the_player() {
        let _guard = Look::shipped();
        for spec in ["main", SHIPPED_LAYOUT] {
            for style in [PlayerBarStyle::Standard, PlayerBarStyle::MiniPlayer] {
                theme::set_player_bar_style(style);
                for (width, height, narrow) in [
                    (1400.0, 683.0, false),
                    (1400.0, 682.0, true),
                    (2560.0, 600.0, true),
                    (1399.0, 1400.0, true),
                    (1920.0, 1007.0, false),
                ] {
                    let mut app = at_home(View::Settings, spec);
                    sized(&mut app, width, height);
                    assert_eq!(
                        takes_narrow_form(app.window.width, app.window.height),
                        narrow,
                        "{style:?} {spec} at {width} x {height}"
                    );
                }
            }
        }
    }

    /// The least window for the wide form gives each category its whole row
    /// beside the docked card, the footer under them.
    #[tokio::test]
    async fn the_wide_forms_sidebar_is_whole_beside_the_card() {
        let renderer = software_renderer().await;
        let _guard = Look::shipped();
        let mut app = at_home(View::Settings, SHIPPED_LAYOUT);
        sized(&mut app, 1400.0, 683.0);
        assert_eq!(app.layout.player_dock, PlayerDock::Card);
        let (boxes, room) = page_boxes(&app, &renderer);
        let icons: Vec<_> = boxes
            .iter()
            .filter(|b| b.x < 340.0 && b.size() == Size::new(18.0, 18.0))
            .collect();
        assert_eq!(icons.len(), 6, "a category each");
        for pair in icons.windows(2) {
            assert!(pair[1].y - pair[0].y >= 67.0 - 0.01, "{pair:?}");
        }
        let bottom = icons.last().map_or(0.0, |icon| icon.y);
        assert!(bottom + 28.0 + 15.0 + 44.0 <= room.height + 0.5);
    }

    /// The colour list fits the page whatever is docked under it and in both
    /// forms: its last row is never behind the player.
    #[tokio::test]
    async fn the_colour_list_ends_above_the_player() {
        let renderer = software_renderer().await;
        let _guard = Look::shipped();
        for spec in ["main", SHIPPED_LAYOUT] {
            for (width, height) in [(1280.0, 760.0), (1920.0, 1007.0), (564.0, 1406.0)] {
                let mut app = at_home(View::Settings, spec);
                app.settings_page.sub_list = Some(SubListState {
                    key: "k".to_string(),
                    label: "Colors".to_string(),
                    colors: vec!["#83a598".to_string(); 60],
                    slot_list: crate::widgets::SlotListView::new(),
                    editing_color_index: None,
                    hex_input: String::new(),
                    parent_offset: 0,
                });
                sized(&mut app, width, height);
                let (boxes, room) = page_boxes(&app, &renderer);
                let lowest = boxes
                    .iter()
                    .filter(|b| b.height < room.height / 2.0)
                    .map(|b| b.y + b.height)
                    .fold(0.0, f32::max);
                assert!(
                    lowest <= room.height + 1.0,
                    "{spec} at {width} x {height}: {lowest} of {}",
                    room.height
                );
            }
        }
    }
}
