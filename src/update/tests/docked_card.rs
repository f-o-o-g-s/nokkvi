//! The Now Playing card docked in the player bar's place: where a layout has
//! a Now Playing Card pane and that pane is not drawn (Settings, the playlist
//! editor, a view zoomed over the panes, a window too small for them, the card
//! behind a tab). `Nokkvi::docked_face` is the one answer (ui-cover-card-dock.md).

use nokkvi_data::types::{
    pane_layout::{Chrome, ChromeDock, ChromeEdge, PaneLayout, PanelKind, SHIPPED_LAYOUT},
    player_settings::{
        CoverCardSurface, NavLayout, OverCoverStyle, PlayerBarStyle, QueueLayout, RoundedMode,
        SeekbarStyle, TrackInfoDisplay,
    },
    playlist_edit::PlaylistEditState,
};

use super::{
    bar_over_cover::{BarGuard, styled_app},
    cover_card::card::card_app,
};
use crate::{
    Nokkvi, View,
    app_message::{
        ContextMenuId, LayoutMessage, Message, NavigationMessage, OpenMenu, SplitViewMessage,
        TheaterMessage,
    },
    state::PlaylistEditorState,
    test_helpers::*,
    theme::{self, PlayerDock, PlayerFace},
    update::{bar_over_cover::CardSite, layout::ChromePlace},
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
    seek: SeekbarStyle,
    _bar: BarGuard,
}

impl Look {
    fn shipped() -> Self {
        let bar = BarGuard::take();
        let look = Self {
            nav: theme::nav_layout(),
            rounded: theme::rounded_mode(),
            seek: theme::seekbar_style(),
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
        theme::set_seekbar_style(self.seek);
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
        let at_home = |spec: &str| {
            let mut app = at_home(View::Albums, spec);
            app.settings.player_bar_style = style;
            let _ = app.settle_pane_layout();
            app
        };
        let mini = style == PlayerBarStyle::MiniPlayer;
        let mut app = at_home(SHIPPED_LAYOUT);
        go(&mut app, View::Settings);
        assert_docked(&app, &format!("{style:?}"));
        for spec in ["main", "row(60, main, queue)", "col(80, main, player-bar)"] {
            let mut app = at_home(spec);
            assert_eq!(theme::is_mini_player(), mini, "{style:?} {spec}");
            assert_bar(&app, &format!("{style:?} {spec}"));
            go(&mut app, View::Settings);
            assert_bar(&app, &format!("{style:?} {spec} in Settings"));
        }
    }
}

/// The login screen draws no player. Theater Mode draws the card itself, and
/// the page behind it keeps the docked one's band.
#[test]
fn theater_and_the_login_screen_draw_no_docked_card() {
    let _guard = Look::shipped();
    let mut app = at_home(View::Settings, SHIPPED_LAYOUT);
    assert_docked(&app, "before");
    app.theater.active = true;
    let _ = app.settle_pane_layout();
    assert!(matches!(app.card_site(), Some(CardSite::Theater(_))));
    assert_eq!(app.window_chrome_height(ChromeEdge::Bottom), 139.0);
    app.theater.active = false;
    let _ = app.settle_pane_layout();
    assert_docked(&app, "after it");
    app.screen = crate::Screen::Login;
    let _ = app.settle_pane_layout();
    assert_bar(&app, "the login screen");
}

/// Over the Cover with one view filling the window: the Queue lifts the card
/// onto its cover, as the setting says, though the layout has a card pane.
/// Every other view, and Settings, docks it, and so does a Queue in a window
/// with no room for its cover: the card is never out of sight.
#[test]
fn over_the_cover_lifts_the_card_off_a_queue_that_fills_the_window() {
    let _guard = Look::shipped();
    let spec = "col(-24px, songs, now-playing-card)";
    for style in [OverCoverStyle::Card, OverCoverStyle::Bar] {
        let mut app = styled_app(View::Songs, spec, true, style);
        assert!(matches!(app.card_site(), Some(CardSite::Pane(_))));
        app.layout.main_zoomed = true;
        go(&mut app, View::Queue);
        assert!(!app.layout_active(), "one view fills the window");
        assert_eq!(app.layout.player_dock, PlayerDock::Lifted, "{style:?}");
        assert!(matches!(app.card_site(), Some(CardSite::Cover(_))));
        sized(&mut app, 500.0, 900.0);
        assert_docked(&app, &format!("{style:?} on a Queue with no cover"));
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
        let mut app = at_home(View::Albums, "row(60, main, lyrics)");
        app.settings.player_bar_card = true;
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

/// Beside a small panel, too, a card's pane at or under the tall card's least
/// is as low as the short card, or keeps the tall one where it was given more:
/// never the short card in a taller pane, on either side of its divider.
#[test]
fn a_card_beside_a_panel_is_short_in_a_pane_as_low() {
    let _guard = Look::shipped();
    for (spec, tall) in [
        (
            "col(-100px, main, row(50, track-info, now-playing-card))",
            false,
        ),
        (
            "col(-135px, main, row(50, track-info, now-playing-card))",
            false,
        ),
        (
            "col(80, main, row(50, track-info, now-playing-card))",
            false,
        ),
        (
            "col(100px, row(50, track-info, now-playing-card), main)",
            false,
        ),
        ("col(-24px, main, now-playing-card)", false),
        ("col(24px, now-playing-card, main)", false),
        (
            "col(-180px, main, row(50, track-info, now-playing-card))",
            true,
        ),
        (
            "col(180px, row(50, track-info, now-playing-card), main)",
            true,
        ),
    ] {
        let mut app = at_home(View::Albums, spec);
        for height in [589.0, 540.0, 500.0] {
            sized(&mut app, 1000.0, height);
            let card = pane_card(&app);
            if tall {
                assert!(card > 132.0, "{spec} at {height}: {card}");
            } else {
                assert_eq!(card, 72.0, "{spec} at {height}");
            }
        }
    }
}

/// A list over the card in one side keeps the share it was given: the divider
/// beside the card alone answers for the card's height.
#[test]
fn a_list_over_the_card_keeps_its_share_in_a_low_window() {
    let _guard = Look::shipped();
    let spec = "col(45, main, col(-24px, queue, now-playing-card))";
    let mut app = at_home(View::Albums, spec);
    sized(&mut app, 1000.0, 580.0);
    assert_eq!(pane_card(&app), 72.0);
    let main = app.layout.pane_of(PanelKind::Main).expect("its pane");
    let grid = app.layout_grid_size();
    let share = app.layout.regions(grid)[&main].height / grid.height;
    assert!((share - 0.45).abs() < 0.01, "{share}");
}

/// Opening the layout editor in a low window turns no tall card into a short
/// one: the title bar it puts on the pane is no part of what was asked for.
#[test]
fn the_editor_leaves_a_tall_card_tall_in_a_low_window() {
    let _guard = Look::shipped();
    for px in [136, 150, 166, 200] {
        for spec in [
            format!("col(-{px}px, main, now-playing-card)"),
            format!("col({px}px, now-playing-card, main)"),
        ] {
            let mut app = at_home(View::Albums, &spec);
            sized(&mut app, 700.0, 560.0);
            let closed = pane_card(&app);
            assert!(closed > 131.5, "{spec}: {closed}");
            app.layout.editing = true;
            let _ = app.settle_pane_layout();
            assert!(pane_card(&app) > 131.5, "{spec}: {}", pane_card(&app));
            app.layout.editing = false;
            let _ = app.settle_pane_layout();
            assert_eq!(pane_card(&app), closed, "{spec}: closed again");
        }
    }
}

/// The card grows from short to tall with the window as it was (the strip
/// along the top turned off lowers the limit): the cursor's row stays in view
/// at every height that happens at, and the counts are right at once.
#[test]
fn the_cursors_row_stays_in_view_as_the_short_card_grows() {
    let _guard = Look::shipped();
    for spec in [COVERED, "col(-24px, main, now-playing-card, line)"] {
        let mut app = card_app(View::Queue, spec, false);
        long_queue(&mut app, QueueLayout::List, 200);
        theme::set_track_info_display(TrackInfoDisplay::TopBarUnder);
        let height = limit(&mut app, 1000.0);
        for under in 1..24_u8 {
            let on = format!("{spec}, {under} px under the limit");
            theme::set_track_info_display(TrackInfoDisplay::TopBarUnder);
            sized(&mut app, 1000.0, height - f32::from(under));
            assert_eq!(app.docked_face(), PlayerFace::ShortCard, "{on}");
            let row = lowest_row_on_show(&mut app);
            theme::set_track_info_display(TrackInfoDisplay::Off);
            let _ = app.update(Message::NoOp);
            assert_eq!(app.docked_face(), PlayerFace::Card, "{on}");
            let shown = app.queue_page.common.slot_list.cursor_and_height();
            assert_eq!(shown.map(|(row, _)| row), Some(row), "{on}");
            let _ = app.update(Message::NoOp);
            let after = app.queue_page.common.slot_list.cursor_and_height();
            assert_eq!(after, shown, "{on}: a message late");
        }
    }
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

/// The card in its pane and the docked one are one widget, which says no
/// second time that the pointer is on it: what it holds goes with it.
#[test]
fn the_hold_goes_with_the_card_to_the_dock() {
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
    assert!(app.card_hold.over && app.card_hold.pressed);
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
    app.screen = crate::Screen::Login;
    let _ = app.settle_pane_layout();
    assert_bar(&app, "the login screen");
    let row = lowest_row_on_show(&mut app);
    app.screen = crate::Screen::Home;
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

/// The Queue as a list of 200 songs, `per_album` to a header.
fn long_queue(app: &mut Nokkvi, layout: QueueLayout, per_album: usize) {
    app.settings.queue_layout = layout;
    app.library.queue_songs = (0..200)
        .map(|n| {
            let album = format!("Album {}", n / per_album);
            let mut song = make_queue_song(&format!("s{n}"), "Song", "Artist", &album);
            song.album_id = album;
            song
        })
        .collect::<Vec<_>>()
        .into();
}

/// Every route that docks the card keeps the cursor's row in view, whichever
/// part of the message counts the rows first: a view switch that brings up
/// the tab over it, and the split view opening over the panes.
#[test]
fn the_cursors_row_stays_in_view_whatever_docks_the_card() {
    let _guard = Look::shipped();
    let to_albums = || Message::Navigation(NavigationMessage::SwitchView(View::Albums));
    let split = || Message::SplitView(SplitViewMessage::ToggleBrowsingPanel);
    let routes: [(&str, &dyn Fn() -> Message); 2] = [
        ("row(60, main, tabs(*now-playing-card, albums))", &to_albums),
        ("row(60, main, now-playing-card)", &split),
    ];
    for (spec, message) in routes {
        let mut app = at_home(View::Queue, spec);
        long_queue(&mut app, QueueLayout::List, 200);
        sized(&mut app, 1000.0, 900.0);
        assert!(matches!(app.card_site(), Some(CardSite::Pane(_))));
        let row = lowest_row_on_show(&mut app);
        let _ = app.update(message());
        assert_docked(&app, spec);
        let list = &app.queue_page.common.slot_list;
        assert_eq!(list.cursor_on_show(), Some(row), "{spec}");
    }
}

/// A list that fills the window reads the docked player's height, which is
/// settled after the message's first count: Theater Mode entered and left over
/// a window too small for the panes keeps the row in view all the same.
#[test]
fn the_cursors_row_stays_in_view_as_theater_gives_the_card_back() {
    let _guard = Look::shipped();
    let mut app = at_home(
        View::Queue,
        "row(33, col(-24px, main, now-playing-card), row(50, queue, songs))",
    );
    long_queue(&mut app, QueueLayout::List, 200);
    sized(&mut app, 500.0, 900.0);
    assert_docked(&app, "too narrow for the panes");
    let toggle = || Message::Theater(TheaterMessage::Toggle);
    let row = lowest_row_on_show(&mut app);
    let _ = app.update(toggle());
    assert!(matches!(app.card_site(), Some(CardSite::Theater(_))));
    let list = &app.queue_page.common.slot_list;
    assert_eq!(list.cursor_on_show(), Some(row), "behind Theater Mode");
    let _ = app.update(toggle());
    assert_docked(&app, "back from it");
    let list = &app.queue_page.common.slot_list;
    assert_eq!(list.cursor_on_show(), Some(row));
}

/// A list that loses no height is left where it was scrolled to, its cursor's
/// row half behind the top edge or not: Settings opened and closed, and
/// another tab picked in the pane of a card that was docked all along.
#[test]
fn a_list_that_loses_no_height_holds_still_as_the_card_docks() {
    let _guard = Look::shipped();
    let scroll = |app: &Nokkvi| {
        let list = app.queue_page.common.slot_list.list();
        list.map(|list| list.viewport().scroll()).expect("a list")
    };
    let half_hidden = |app: &mut Nokkvi| {
        let list = &mut app.queue_page.common.slot_list;
        list.selected_offset = Some(50);
        list.show_item(50);
        app.resync_slot_counts();
        let list = &mut app.queue_page.common.slot_list;
        while list.cursor_on_show().is_some() {
            list.scroll_list_by(1.0);
        }
        list.scroll_list_by(-12.0);
        assert_eq!(list.cursor_on_show(), Some(50), "a part of it shows");
        let _ = app.update(Message::CursorLeftWindow);
    };

    for layout in [QueueLayout::List, QueueLayout::Albums] {
        let mut app = at_home(View::Queue, SHIPPED_LAYOUT);
        long_queue(&mut app, layout, 5);
        sized(&mut app, 1280.0, 900.0);
        half_hidden(&mut app);
        let before = scroll(&app);
        for view in [View::Settings, View::Queue] {
            let _ = app.update(Message::Navigation(NavigationMessage::SwitchView(view)));
        }
        assert_eq!(scroll(&app), before, "{layout:?}: Settings and back");
    }

    let mut app = at_home(
        View::Queue,
        "row(60, main, tabs(*lyrics, now-playing-card, visualizer))",
    );
    long_queue(&mut app, QueueLayout::List, 200);
    sized(&mut app, 1280.0, 900.0);
    half_hidden(&mut app);
    assert_docked(&app, "behind the lyrics");
    let before = scroll(&app);
    let pane = super::cover_card::card::card_pane(&app);
    let _ = app.update(Message::Layout(LayoutMessage::ShowTab(
        pane,
        PanelKind::Visualizer,
    )));
    assert_docked(&app, "behind the visualizer");
    assert_eq!(scroll(&app), before, "docked all along");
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

/// With a pane of the player's along the window's top, the card's or a bar's,
/// there is no room over it: the toasts and the bottom band stand on the
/// window's bottom, as wide as under a player docked along the top.
#[test]
fn a_player_pane_along_the_top_leaves_the_toasts_the_bottom() {
    let _guard = Look::shipped();
    for nav in [NavLayout::Top, NavLayout::Side, NavLayout::None] {
        for spec in [
            "col(30, now-playing-card, main)",
            "col(-24px, player-bar, main)",
            "col(30, player-bar, main)",
            "row(30, col(-24px, now-playing-card, queue), main)",
            "row(50, col(-24px, player-bar, queue), main)",
        ] {
            theme::set_nav_layout(nav);
            let mut app = at_home(View::Albums, spec);
            sized(&mut app, 1280.0, 900.0);
            assert!(app.layout.bar_panel().is_some() && app.layout_active());
            assert_eq!(app.bottom_chrome_reserve(), 0.0, "{nav:?}, {spec}");
            assert!(app.bottom_band_height(0.4) > 100.0, "{nav:?}, {spec}");
            let (span, window) = (app.bottom_chrome_span(), app.window_bar_span());
            assert_eq!(
                (span.left, span.width),
                (window.left, window.width),
                "{nav:?}, {spec}"
            );
        }
    }
}

/// Whether a layout fits is asked with the bar its own player is drawn as, not
/// the one the player is now: the Mini Player is lower than the bar.
#[test]
fn a_layout_is_tried_with_its_own_player() {
    let _guard = Look::shipped();
    for strip in [TrackInfoDisplay::Off, TrackInfoDisplay::PlayerBar] {
        theme::set_track_info_display(strip);
        let mut answers = std::collections::BTreeSet::new();
        for height in 230..330 {
            let mini = |spec: &str| {
                let mut app = at_home(View::Albums, spec);
                app.settings.player_bar_style = PlayerBarStyle::MiniPlayer;
                sized(&mut app, 1280.0, height as f32);
                app
            };
            let wanted = "col(-24px, main, player-bar)";
            let mut app = mini(SHIPPED_LAYOUT);
            let tried = app.layout_would_fit(&PaneLayout::parse(wanted).unwrap());
            let fits = mini(wanted).layout_fits();
            assert_eq!(tried, fits, "{strip:?} at {height} px");
            answers.insert(fits);
        }
        assert_eq!(answers.len(), 2, "{strip:?}: the sweep crosses the limit");
    }
}

/// They stand there however tall the pane is, and with a bar or its tabs on
/// top of it: a divider dragged never carries them across the window.
#[test]
fn a_card_pane_along_the_top_leaves_them_the_bottom_at_any_height() {
    let _guard = Look::shipped();
    let mut specs: Vec<String> = [140, 250, 420, 600]
        .iter()
        .map(|px| format!("col({px}px, now-playing-card, main)"))
        .collect();
    specs.extend(
        [
            "col(190px, over(now-playing-card, nav), main)",
            "col(180px, tabs(*now-playing-card, lyrics), main)",
            "row(40, col(420px, now-playing-card, lyrics), main)",
        ]
        .map(str::to_string),
    );
    for (width, height) in [(1280.0, 900.0), (564.0, 1406.0), (1920.0, 1007.0)] {
        for spec in &specs {
            let mut app = at_home(View::Albums, spec);
            sized(&mut app, width, height);
            if app.card_pane_rect().is_none() {
                continue;
            }
            assert_eq!(
                app.bottom_chrome_reserve(),
                0.0,
                "{spec} at {width} x {height}"
            );
        }
    }
    // A pane that reaches the page's bottom has its rows down there, and they
    // stand on those.
    let mut app = at_home(View::Albums, "row(60, main, now-playing-card)");
    sized(&mut app, 1280.0, 900.0);
    let bar = app.chrome_rect(Chrome::PlayerBar);
    assert_eq!(app.bottom_chrome_reserve(), 900.0 - bar.y);
    assert!(app.bottom_chrome_reserve() > 100.0);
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
        views::settings::{SubListState, chrome_around_detail, takes_narrow_form},
        widgets::slot_list::top_chrome_height,
    };

    /// The size and the place of everything under `tree`, of what draws alone
    /// where `leaves`.
    fn boxes(tree: &Tree, origin: Point, leaves: bool, out: &mut Vec<iced::Rectangle>) {
        let here = origin + tree.translation;
        if !leaves || tree.children.is_empty() {
            out.push(iced::Rectangle::new(here, tree.size));
        }
        for child in &tree.children {
            boxes(child, here, leaves, out);
        }
    }

    /// The page as the window draws it, mounted in the room the bars leave.
    fn page_tree(app: &Nokkvi, renderer: &iced::Renderer) -> (Tree, Size) {
        let (width, height) = (app.window.width, app.window.height);
        let room = Size::new(width, height - top_chrome_height() - player_bar_reserve());
        let mut page = app.settings_page.view(width, width, height);
        (mount(renderer, &mut page, room), room)
    }

    fn page_boxes(app: &Nokkvi, renderer: &iced::Renderer) -> (Vec<iced::Rectangle>, Size) {
        let (tree, room) = page_tree(app, renderer);
        let mut out = Vec::new();
        boxes(&tree, Point::ORIGIN, true, &mut out);
        (out, room)
    }

    /// Every box of the page, the ones that hold others too.
    fn nodes(app: &Nokkvi, renderer: &iced::Renderer) -> Vec<iced::Rectangle> {
        let mut out = Vec::new();
        boxes(&page_tree(app, renderer).0, Point::ORIGIN, false, &mut out);
        out
    }

    /// The page's form follows the window alone: a pick of another player,
    /// navigation or corner while Settings is open never turns it, which
    /// would drop the search field's focus.
    #[test]
    fn its_form_follows_the_window_and_never_the_player() {
        let _guard = Look::shipped();
        for spec in ["main", SHIPPED_LAYOUT] {
            for style in [PlayerBarStyle::Standard, PlayerBarStyle::MiniPlayer] {
                for (width, height, narrow) in [
                    (1400.0, 714.0, false),
                    (1400.0, 713.0, true),
                    (2560.0, 600.0, true),
                    (1399.0, 1400.0, true),
                    (1920.0, 1007.0, false),
                ] {
                    let mut app = at_home(View::Settings, spec);
                    app.settings.player_bar_style = style;
                    sized(&mut app, width, height);
                    let mini = style == PlayerBarStyle::MiniPlayer && spec == "main";
                    assert_eq!(theme::is_mini_player(), mini, "{style:?} {spec}");
                    for nav in [NavLayout::Top, NavLayout::Side, NavLayout::None] {
                        for rounded in [RoundedMode::Off, RoundedMode::On] {
                            theme::set_nav_layout(nav);
                            theme::set_rounded_mode(rounded);
                            assert_eq!(
                                takes_narrow_form(app.window.width, app.window.height),
                                narrow,
                                "{style:?} {nav:?} {rounded:?} {spec} at {width} x {height}"
                            );
                        }
                    }
                    theme::set_nav_layout(NavLayout::Top);
                    theme::set_rounded_mode(RoundedMode::Off);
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
        sized(&mut app, 1400.0, 714.0);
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
                // The height its rows are counted for is the one it is given (a
                // text field is a fraction over its rounded height).
                let narrow = takes_narrow_form(width, height);
                let counted = height - chrome_around_detail(narrow);
                let given = nodes(&app, &renderer).iter().any(|b| {
                    (b.height - counted).abs() <= 1.0 && (b.y + b.height - room.height).abs() <= 1.0
                });
                assert!(given, "{spec} at {width} x {height}: {counted} high");
            }
        }
    }
}

// ============================================================================
// One card, wherever it stands
// ============================================================================

mod one_card {
    use iced::{Event, Point, mouse};

    use super::*;
    use crate::{
        app_message::PlaybackStateUpdate, update::tests::playback::make_playback_update,
        widgets::marquee_text::loops_started,
    };

    /// The owner's tall tile: the Queue over the card, no main pane.
    const TILE: &str = "col(95.2, queue, now-playing-card, line)";

    /// `spec` in a `width` x `height` window on the Queue, a song playing
    /// whose title no card has room for.
    fn playing(spec: &str, width: f32, height: f32) -> Nokkvi {
        let mut app = at_home(View::Queue, spec);
        app.playback.title = "A Dream Sails out to Sea Scene 1 ".repeat(12);
        app.playback.artist = "Takashi Kokubo".into();
        app.playback.duration = 400;
        app.playback.position = 20;
        app.playback.playing = true;
        sized(&mut app, width, height);
        app
    }

    fn with_rules_open(app: &mut Nokkvi) {
        app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
            "p".into(),
            "P".into(),
            String::new(),
            false,
            Vec::new(),
        )));
    }

    /// The card's title scrolls on as the card goes from its pane to the dock
    /// and back, and from page to page there: it is one card, so its widgets
    /// are never built anew. They were on every open and close of Settings,
    /// and the title jumped to its start each time.
    #[tokio::test]
    async fn the_title_scrolls_on_as_the_card_changes_place() {
        const CASES: [(&str, f32, f32); 6] = [
            (TILE, 564.0, 1406.0),
            (SHIPPED_LAYOUT, 1280.0, 760.0),
            (SHIPPED_LAYOUT, 1920.0, 1007.0),
            // A pane tall enough for the full rows, and one with the cover
            // over them.
            (
                "row(60, col(70, main, now-playing-card), lyrics)",
                1400.0,
                1000.0,
            ),
            ("row(70, main, now-playing-card)", 1400.0, 1000.0),
            (COVERED, 1280.0, 760.0),
        ];
        let mut renderers = Vec::new();
        for _ in CASES {
            renderers.push(software_renderer().await);
        }
        let _guard = Look::shipped();
        for ((spec, width, height), renderer) in CASES.into_iter().zip(renderers) {
            let mut app = playing(spec, width, height);
            with_rules_open(&mut app);
            let mut ui = Ui::under_held_lock(app, renderer);
            ui.redraw(5.0);
            let scrolling = loops_started(ui.tree());
            assert!(!scrolling.is_empty(), "{spec}: a title scrolls");
            for view in [
                View::Settings,
                View::PlaylistEditor,
                View::Settings,
                View::Queue,
                View::PlaylistEditor,
                View::Queue,
            ] {
                go(&mut ui.app, view);
                ui.redraw(5.0);
                let now = loops_started(ui.tree());
                assert!(
                    scrolling.iter().all(|started| now.contains(started)),
                    "{spec} at {width}x{height}: anew in {view:?}"
                );
            }
        }
    }

    /// A seek held while Settings opens (or closes) goes on under the hand
    /// and lands where it is let go. The view switch threw it away: the song
    /// played on from the press.
    #[tokio::test]
    async fn a_seek_held_across_a_view_switch_lands_where_it_is_let_go() {
        let renderers = [
            software_renderer().await,
            software_renderer().await,
            software_renderer().await,
        ];
        let _guard = Look::shipped();
        // One that drags from anywhere along the bar.
        theme::set_seekbar_style(SeekbarStyle::Line);
        let switches = [
            // No switch: the drag itself.
            (View::Queue, View::Queue),
            (View::Queue, View::Settings),
            (View::Settings, View::Queue),
        ];
        let mut plain = None;
        for ((from, to), renderer) in switches.into_iter().zip(renderers) {
            let mut app = playing(TILE, 564.0, 1406.0);
            go(&mut app, from);
            let mut ui = Ui::under_held_lock(app, renderer);
            let at = |x: f32| Point::new(x, 1336.0);
            let moved = |x: f32| Event::Mouse(mouse::Event::CursorMoved { position: at(x) });
            let left = mouse::Button::Left;
            ui.send(moved(80.0), at(80.0));
            ui.send(Event::Mouse(mouse::Event::ButtonPressed(left)), at(80.0));
            ui.send(moved(250.0), at(250.0));
            go(&mut ui.app, to);
            ui.send(moved(251.0), at(251.0));
            let sent = ui.send(Event::Mouse(mouse::Event::ButtonReleased(left)), at(251.0));
            let landed = sent.iter().find(|message| message.contains("Seek("));
            assert!(landed.is_some(), "{from:?} to {to:?}: {sent:?}");
            assert_eq!(
                plain.get_or_insert_with(|| landed.cloned()).as_ref(),
                landed,
                "{from:?} to {to:?}: where a plain drag lands"
            );
        }
    }

    /// The next song starts under a held seek: the drag was a place in the
    /// song before, so letting go sends nothing.
    #[tokio::test]
    async fn a_seek_held_into_the_next_song_is_not_sent() {
        let renderers = [software_renderer().await, software_renderer().await];
        let _guard = Look::shipped();
        theme::set_seekbar_style(SeekbarStyle::Line);
        for (next_row, renderer) in [0, 1].into_iter().zip(renderers) {
            let mut app = playing(TILE, 564.0, 1406.0);
            let _ = app.handle_playback_state_updated(make_playback_update());
            let mut ui = Ui::under_held_lock(app, renderer);
            let at = |x: f32| Point::new(x, 1336.0);
            let moved = |x: f32| Event::Mouse(mouse::Event::CursorMoved { position: at(x) });
            let left = mouse::Button::Left;
            ui.send(moved(80.0), at(80.0));
            let pressed = ui.send(Event::Mouse(mouse::Event::ButtonPressed(left)), at(80.0));
            assert!(pressed.iter().any(|message| message.contains("Seek(")));
            ui.send(moved(250.0), at(250.0));

            let _ = ui.app.handle_playback_state_updated(PlaybackStateUpdate {
                position: 1,
                position_ms: 1_000,
                song_id: Some(format!("song_{}", next_row + 1)),
                current_index: Some(next_row),
                current_entry_id: Some(next_row as u64),
                ..make_playback_update()
            });
            ui.send(moved(251.0), at(251.0));
            let sent = ui.send(Event::Mouse(mouse::Event::ButtonReleased(left)), at(251.0));

            assert_eq!(
                sent.iter().any(|message| message.contains("Seek(")),
                next_row == 0,
                "row {next_row}: {sent:?}"
            );
        }
    }

    /// A held seek goes on where the hand strays over the card's buttons: it
    /// lands under the pointer wherever over the card it is let go. The button
    /// there took the pointer, and the drag stood still.
    #[tokio::test]
    async fn a_seek_dragged_over_a_button_lands_under_the_pointer() {
        let mut renderers = Vec::new();
        for _ in 0..2 {
            renderers.push(software_renderer().await);
        }
        let _guard = Look::shipped();
        theme::set_seekbar_style(SeekbarStyle::Line);
        // The narrow card, its transport under the seek line, and the wide one,
        // which has it above.
        for (width, renderer) in [564.0, 1588.0].into_iter().zip(renderers) {
            let app = playing("col(-24px, main, now-playing-card, line)", width, 700.0);
            let mut ui = Ui::under_held_lock(app, renderer);
            let left = mouse::Button::Left;
            // Press at the first point, go by the others, let go at the last.
            let mut drag = |by: &[(f32, f32)]| {
                let mut sent = Vec::new();
                for (step, &(x, y)) in by.iter().enumerate() {
                    let at = Point::new(x, y);
                    ui.send(Event::Mouse(mouse::Event::CursorMoved { position: at }), at);
                    if step == 0 {
                        sent = ui.send(Event::Mouse(mouse::Event::ButtonPressed(left)), at);
                    }
                    if step + 1 == by.len() {
                        sent.extend(ui.send(Event::Mouse(mouse::Event::ButtonReleased(left)), at));
                    }
                }
                sent.into_iter().rfind(|message| message.contains("Seek("))
            };
            let (from, to) = (width / 2.0 - 60.0, width / 2.0);
            let line = (570..696)
                .step_by(4)
                .map(|y| y as f32)
                .find(|y| drag(&[(from, *y)]).is_some())
                .expect("a seek line on the card");
            let plain = drag(&[(from, line), (to, line)]);
            assert!(plain.is_some());
            for up in (570..696).step_by(8) {
                let landed = drag(&[(from, line), (to - 20.0, line), (to, up as f32)]);
                assert_eq!(landed, plain, "{width}: let go at {up}, the line at {line}");
            }
        }
    }

    /// A window dragged under the limit and back takes the card to its short
    /// form and to the tall one again: the title scrolls on through both, and
    /// a seek held meanwhile lands where it is let go. In the card's pane and
    /// at the dock, on the narrow card and in three columns.
    #[tokio::test]
    async fn the_title_and_a_held_seek_outlive_the_step_to_the_short_card() {
        const BOTTOM: &str = "col(-24px, main, now-playing-card, line)";
        let cases = [
            (564.0, View::Queue),
            (1280.0, View::Queue),
            (564.0, View::Settings),
            (1280.0, View::Settings),
        ];
        let mut renderers = Vec::new();
        for _ in cases {
            renderers.push(software_renderer().await);
        }
        let _guard = Look::shipped();
        theme::set_seekbar_style(SeekbarStyle::Line);
        for ((width, view), renderer) in cases.into_iter().zip(renderers) {
            let on = format!("{width} in {view:?}");
            let mut app = playing(BOTTOM, width, 700.0);
            go(&mut app, view);
            let mut ui = Ui::under_held_lock(app, renderer);
            let left = mouse::Button::Left;
            // The seek line's row, found by where a press starts a drag.
            let moved = |at: Point| Event::Mouse(mouse::Event::CursorMoved { position: at });
            let seeks = |ui: &mut Ui, y: f32| {
                let at = Point::new(width / 2.0, y);
                ui.send(moved(at), at);
                let sent = ui.send(Event::Mouse(mouse::Event::ButtonPressed(left)), at);
                ui.send(Event::Mouse(mouse::Event::ButtonReleased(left)), at);
                sent.iter().any(|message| message.contains("Seek("))
            };
            let y = (570..696)
                .step_by(4)
                .map(|y| y as f32)
                .find(|y| seeks(&mut ui, *y))
                .expect("a seek line on the card");
            ui.redraw(5.0);
            let scrolling = loops_started(ui.tree());
            assert!(!scrolling.is_empty(), "{on}: a title scrolls");
            let (from, to) = (width / 2.0 - 30.0, width / 2.0 + 30.0);
            let at = Point::new(from, y);
            ui.send(moved(at), at);
            ui.send(Event::Mouse(mouse::Event::ButtonPressed(left)), at);
            for (height, face) in [
                (500.0, PlayerFace::ShortCard),
                (700.0, PlayerFace::Card),
                (500.0, PlayerFace::ShortCard),
            ] {
                sized(&mut ui.app, width, height);
                assert_eq!(ui.app.docked_face(), face, "{on}");
                ui.redraw(5.0);
                let now = loops_started(ui.tree());
                assert!(
                    scrolling.iter().all(|started| now.contains(started)),
                    "{on}: the title anew at {height}"
                );
            }
            let at = Point::new(to, y - 200.0);
            ui.send(moved(at), at);
            let sent = ui.send(Event::Mouse(mouse::Event::ButtonReleased(left)), at);
            assert!(
                sent.iter().any(|message| message.contains("Seek(")),
                "{on}: {sent:?}"
            );
        }
    }

    /// The pointer rests on the card as Settings opens: the card still knows
    /// it (its keys stand still), until the pointer leaves it, or the card
    /// goes from under the pointer.
    #[tokio::test]
    async fn the_pointer_on_the_card_is_on_it_after_a_view_switch() {
        let renderer = software_renderer().await;
        let _guard = Look::shipped();
        let mut ui = Ui::under_held_lock(playing(SHIPPED_LAYOUT, 1280.0, 760.0), renderer);
        let moved = |ui: &mut Ui, x: f32, y: f32| {
            let position = Point::new(x, y);
            ui.send(
                Event::Mouse(mouse::Event::CursorMoved { position }),
                position,
            );
        };
        moved(&mut ui, 200.0, 700.0);
        assert!(ui.app.card_hold.over, "on the card in its pane");
        go(&mut ui.app, View::Settings);
        assert!(ui.app.card_hold.over, "Settings opened under it");
        moved(&mut ui, 201.0, 700.0);
        assert!(ui.app.card_hold.over);
        // The docked card is wider than its pane, and goes back to it.
        moved(&mut ui, 1000.0, 700.0);
        assert!(ui.app.card_hold.over, "still on the docked card");
        go(&mut ui.app, View::Queue);
        moved(&mut ui, 1001.0, 700.0);
        assert!(!ui.app.card_hold.over, "the card went from under it");
    }

    /// A press on the card in its pane takes the keyboard off a search field,
    /// as a press on any pane does: Space after it is Play / Pause.
    #[tokio::test]
    async fn a_press_on_the_card_in_its_pane_is_a_press_on_that_pane() {
        let renderer = software_renderer().await;
        let _guard = Look::shipped();
        let app = playing(TILE, 564.0, 1406.0);
        let pane = app
            .layout
            .pane_of(PanelKind::NowPlayingCard)
            .expect("its pane");
        let mut ui = Ui::under_held_lock(app, renderer);
        let at = Point::new(200.0, 1371.0);
        ui.sent_by(
            &Event::Mouse(mouse::Event::CursorMoved { position: at }),
            at,
        );
        let sent = ui.sent_by(
            &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            at,
        );
        let clicked = |message: &Message| matches!(message, Message::Layout(LayoutMessage::PaneClicked(on)) if *on == pane);
        assert_eq!(
            sent.iter().filter(|message| clicked(message)).count(),
            1,
            "{sent:?}"
        );
    }

    /// The divider over the card's pane follows the pointer down over the
    /// card, slowly or in one leap: the card's layer lies over the panes, and
    /// kept the pointer from the drag they held, so a pane once made taller
    /// could not be made smaller again.
    #[tokio::test]
    async fn a_divider_is_pulled_down_over_the_card() {
        let renderers = [software_renderer().await, software_renderer().await];
        let _guard = Look::shipped();
        for (step, renderer) in [5.0, 100.0].into_iter().zip(renderers) {
            let mut app = playing("col(-300px, main, now-playing-card, line)", 1000.0, 700.0);
            let (_, _, gap) = app.pane_gaps(app.layout_grid_size())[0];
            let start = app.layout_grid_origin().y + gap.center().y;
            let _ = app.settle_pane_layout();
            let was = pane_card(&app);
            let mut ui = Ui::under_held_lock(app, renderer);
            let at = |y: f32| Point::new(500.0, y);
            let moved = |y: f32| Event::Mouse(mouse::Event::CursorMoved { position: at(y) });
            let left = mouse::Button::Left;
            ui.send(moved(start), at(start));
            ui.send(Event::Mouse(mouse::Event::ButtonPressed(left)), at(start));
            let mut y = start;
            while y < start + 100.0 {
                y += step;
                ui.send(moved(y), at(y));
                assert!(
                    !ui.app.card_hold.pressed,
                    "{step}: the drag is not the card's"
                );
            }
            let now = pane_card(&ui.app);
            assert!((was - now - 100.0).abs() < 1.5, "{step}: {was} to {now}");
            // Let go over the card, which has its pointer back.
            ui.send(Event::Mouse(mouse::Event::ButtonReleased(left)), at(y));
            ui.send(moved(y + 40.0), at(y + 40.0));
            assert!(ui.app.card_hold.over, "{step}: on the card");
            assert_eq!(pane_card(&ui.app), now, "{step}: the drag is over");
        }
    }

    /// The card is drawn inside its own place, wherever it stands: its shadow
    /// ends past the gap beside its pane, and at the dock on the same lines,
    /// so it falls on no list and changes nothing as Settings opens.
    #[test]
    fn the_cards_shadow_ends_at_its_own_place() {
        let _guard = Look::shipped();
        let mut app = playing(TILE, 564.0, 1406.0);
        let pane = app.standing_card().expect("in its pane");
        assert_eq!(
            (pane.clip.x, pane.clip.width),
            (0.0, 564.0),
            "no gap at the window's sides"
        );
        assert_eq!(
            (pane.clip.y, pane.clip.height),
            (1406.0 - DOCK_BAND, DOCK_BAND),
            "with the gap to the list"
        );
        go(&mut app, View::Settings);
        assert!(matches!(app.card_site(), Some(CardSite::Dock(_))));
        assert_eq!(app.standing_card(), Some(pane));

        // Beside another pane, under the top bar: the gap on that side only.
        let app = playing("row(70, main, now-playing-card)", 1400.0, 1000.0);
        let clip = app.standing_card().expect("in its pane").clip;
        let body = app.card_pane_body().expect("its body");
        assert_eq!((clip.x, clip.y), (body.x - 4.0, body.y));
        assert_eq!((clip.width, clip.height), (body.width + 4.0, body.height));
    }

    /// While a pane is carried in the layout editor, or the card's pane picks
    /// another panel, the grid has the card back: it lights the place a drop
    /// would take over it, and draws the picker in its stead.
    #[test]
    fn the_editor_takes_the_card_back_while_a_pane_moves() {
        let _guard = Look::shipped();
        let mut app = playing(SHIPPED_LAYOUT, 1280.0, 760.0);
        let card = app.card_site().and_then(|site| match site {
            CardSite::Pane(card) => Some(card),
            CardSite::Dock(_) | CardSite::Cover(_) | CardSite::Theater(_) => None,
        });
        let own = app.layout.pane_of(PanelKind::NowPlayingCard);
        let other = app.layout.pane_of(PanelKind::Main);
        assert!(card.is_some() && other.is_some());
        app.layout.editing = true;
        let _ = app.settle_pane_layout();
        assert!(app.standing_card().is_some(), "the editor open");
        for pane in [own, other] {
            app.layout.dragging = pane;
            assert_eq!(app.standing_card(), None, "{pane:?} carried");
        }
        app.layout.dragging = None;
        app.layout.choosing_panel = other;
        assert!(app.standing_card().is_some(), "another pane's picker");
        app.layout.choosing_panel = own;
        assert_eq!(app.standing_card(), None, "its picker");
        app.layout.choosing_panel = None;
        app.layout.adding_tab = own;
        assert_eq!(app.standing_card(), None, "its tab picker");
        app.layout.adding_tab = None;
        app.layout.editing = false;
        let _ = app.settle_pane_layout();
        assert_eq!(
            app.standing_card().map(|standing| standing.card),
            card,
            "the editor closed"
        );
    }

    /// The editor's dots stand over the gap beside the card, half on the
    /// card's pane: a press there is the dot's, and none of it is hidden.
    #[tokio::test]
    async fn the_editors_dots_are_over_the_card() {
        let renderer = software_renderer().await;
        let _guard = Look::shipped();
        let mut app = playing("row(70, main, now-playing-card)", 1400.0, 1000.0);
        app.layout.editing = true;
        let _ = app.settle_pane_layout();
        let (_, _, gap) = app.pane_gaps(app.layout_grid_size())[0];
        let origin = app.layout_grid_origin();
        let on_the_card = Point::new(origin.x + gap.center().x + 5.0, origin.y + gap.center().y);
        let Some(CardSite::Pane(card)) = app.card_site() else {
            panic!("{:?}", app.card_site());
        };
        assert!(card.contains(on_the_card), "{card:?} {on_the_card:?}");
        let mut ui = Ui::under_held_lock(app, renderer);
        let sent = ui.sent_by(
            &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            on_the_card,
        );
        assert!(
            sent.iter()
                .any(|m| matches!(m, Message::Layout(LayoutMessage::ToggleLine(_)))),
            "{sent:?}"
        );
    }
}
