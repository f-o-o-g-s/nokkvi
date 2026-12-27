//! One Strip: where the navigation shares its line with a list's toolbar, and
//! that the pane grid measures the line it draws (`update/nav_line.rs`).

use iced::widget::pane_grid::Pane;
use nokkvi_data::types::{
    pane_layout::{Chrome, ChromeEdge, PaneLayout, PaneView, PanelKind},
    player_settings::{ArtworkColumnMode, NavLayout, ToolbarStyle, TrackInfoDisplay},
};

use crate::{
    Nokkvi, View,
    app_message::{LayoutMessage, Message, NavigationMessage},
    test_helpers::*,
    theme,
    update::{layout::ChromePlace, nav_line::NavLine},
    widgets::nav_bar::{LineForm, line_needs},
};

/// The owner's wide layout, and the size of the pane its nav sits on.
const OWNER_WIDE: &str = "row(36.8, col(square, browsing-art, now-playing-card), over(main, nav))";
/// Their narrow one: no main pane, the nav at home.
const OWNER_NARROW: &str = "col(48.2, queue, col(square, browsing-art, now-playing-card))";

/// The globals the line turns on, set for One Strip and put back on drop.
/// Take `THEME_MODE_LOCK` first.
struct LineLook {
    nav: NavLayout,
    toolbar: ToolbarStyle,
    strip: TrackInfoDisplay,
    artwork: ArtworkColumnMode,
    /// What Auto's choice between a cover beside the list and one above it
    /// reads: the most of the window it gives a cover, and the column's and
    /// the stacked cover's shares.
    artwork_shares: [f32; 3],
    display: nokkvi_data::types::player_settings::NavDisplayMode,
}

impl LineLook {
    fn set() -> Self {
        let saved = Self {
            nav: theme::nav_layout(),
            toolbar: theme::toolbar_style(),
            strip: theme::track_info_display(),
            artwork: theme::artwork_column_mode(),
            artwork_shares: [
                theme::artwork_auto_max_pct(),
                theme::artwork_column_width_pct(),
                theme::artwork_vertical_height_pct(),
            ],
            display: theme::nav_display_mode(),
        };
        theme::set_nav_layout(NavLayout::Top);
        theme::set_toolbar_style(ToolbarStyle::Compact);
        theme::set_strip_or_mini(TrackInfoDisplay::Off);
        theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
        theme::set_artwork_auto_max_pct(0.40);
        theme::set_artwork_column_width_pct(0.40);
        theme::set_artwork_vertical_height_pct(0.40);
        theme::set_nav_on_line(false);
        theme::set_nav_display_mode(nokkvi_data::types::player_settings::NavDisplayMode::TextOnly);
        saved
    }
}

impl Drop for LineLook {
    fn drop(&mut self) {
        theme::set_nav_layout(self.nav);
        theme::set_toolbar_style(self.toolbar);
        theme::set_strip_or_mini(self.strip);
        theme::set_artwork_column_mode(self.artwork);
        let [auto_max, column, stacked] = self.artwork_shares;
        theme::set_artwork_auto_max_pct(auto_max);
        theme::set_artwork_column_width_pct(column);
        theme::set_artwork_vertical_height_pct(stacked);
        theme::set_nav_in_pane(false);
        theme::set_strip_in_pane(false);
        theme::set_seek_in_pane(false);
        theme::set_nav_on_line(false);
        theme::set_nav_display_mode(self.display);
    }
}

/// The app with One Strip on and its tabs shown ([`button_app`] has the one
/// view button new installs start with), in `spec`'s panes (empty: the classic single
/// view) at the owner's wide window.
fn line_app(view: View, spec: &str) -> Nokkvi {
    line_app_at(view, spec, 1920.0, 1007.0)
}

fn line_app_at(view: View, spec: &str, width: f32, height: f32) -> Nokkvi {
    // The flag is the thread's, and the app's record of it starts at `false`.
    theme::set_nav_on_line(false);
    let mut app = home_app();
    app.settings.nav_one_strip = true;
    app.settings.nav_view_button = false;
    app.current_view = view;
    app.sync_main_view();
    if !spec.is_empty() {
        let _ = app.apply_pane_layout(&PaneLayout::parse(spec).expect("a layout"));
    }
    let _ = app.handle_window_resized(width, height);
    let _ = app.settle_pane_layout();
    app
}

fn pane(app: &Nokkvi, kind: PanelKind) -> Pane {
    app.layout.pane_of(kind).expect("the layout has the panel")
}

/// Every view with a toolbar of its own.
const LISTS: [View; 7] = [
    View::Queue,
    View::Albums,
    View::Artists,
    View::Songs,
    View::Genres,
    View::Playlists,
    View::Radios,
];

/// What must hold of any state a message ends in: the bars, the pages and the
/// pane grid all answer the one question alike.
#[track_caller]
fn agrees(app: &Nokkvi, what: &str) {
    let line = app.nav_line();
    assert_eq!(theme::nav_on_line(), line.is_line(), "{what}: the flag");
    if app.layout_active() {
        assert_eq!(
            app.grid_line_pane(app.layout.editing).is_some(),
            line.is_line(),
            "{what}: the grid's answer"
        );
        // What the grid takes the bar for is what the bar is drawn at.
        if theme::is_top_nav() {
            assert_eq!(
                app.grid_chrome_height(Chrome::NavBar),
                Nokkvi::chrome_height(Chrome::NavBar),
                "{what}: the height measured and the height drawn"
            );
        }
    }
    let shared: Vec<View> = LISTS
        .into_iter()
        .filter(|view| app.view_on_screen(*view) && app.toolbar_on_line(*view))
        .collect();
    let expected: Vec<View> = match line {
        NavLine::Shared(view) if LISTS.contains(&view) => vec![view],
        NavLine::Shared(_) | NavLine::Held | NavLine::TwoStrips => Vec::new(),
    };
    assert_eq!(shared, expected, "{what}: the page without its header");
    assert_eq!(
        app.queue_chrome_inputs().header_on_line,
        app.toolbar_on_line(View::Queue),
        "{what}: the queue's rows"
    );
}

#[track_caller]
fn expect_line(app: &Nokkvi, line: NavLine, what: &str) {
    assert_eq!(app.nav_line(), line, "{what}");
    agrees(app, what);
}

#[test]
fn off_there_are_always_two_strips() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for spec in ["", OWNER_WIDE, OWNER_NARROW] {
        let mut app = line_app(View::Queue, spec);
        app.settings.nav_one_strip = false;
        let _ = app.settle_pane_layout();
        expect_line(&app, NavLine::TwoStrips, spec);
        assert!(LISTS.iter().all(|view| !app.toolbar_on_line(*view)));
    }
}

#[test]
fn one_view_filling_the_window_shares_its_toolbar() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for view in LISTS {
        expect_line(&line_app(view, ""), NavLine::Shared(view), "classic");
    }
    // Harbour has a toolbar too, and no tab.
    expect_line(
        &line_app(View::Harbour, ""),
        NavLine::Shared(View::Harbour),
        "Harbour",
    );
    for view in [View::Settings, View::PlaylistEditor] {
        expect_line(&line_app(view, ""), NavLine::Held, "no toolbar");
    }
    // A page that is not on screen is counted for where it will come up.
    let app = line_app(View::Albums, "");
    assert!(app.toolbar_on_line(View::Queue));
    assert!(app.toolbar_on_line(View::Songs));
}

#[test]
fn the_owners_two_layouts_have_the_line() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let app = line_app(View::Albums, OWNER_WIDE);
    expect_line(&app, NavLine::Shared(View::Albums), "wide");
    assert_eq!(
        app.grid_line_pane(false),
        Some(pane(&app, PanelKind::Main)),
        "the pane the nav is docked on"
    );
    assert!(matches!(
        app.chrome_place(Chrome::NavBar),
        ChromePlace::Pane(_, ChromeEdge::Top)
    ));

    // No main pane: the one list is the pane the tabs change, at the top of
    // the window's whole width.
    let app = line_app_at(View::Queue, OWNER_NARROW, 566.0, 1406.0);
    assert!(app.layout_active());
    expect_line(&app, NavLine::Shared(View::Queue), "narrow");
    assert_eq!(
        app.chrome_place(Chrome::NavBar),
        ChromePlace::Window(ChromeEdge::Top)
    );
}

#[test]
fn lists_side_by_side_under_the_bar_keep_two_strips() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for spec in [
        // The bar is over both, and belongs to neither.
        "row(50, queue, main)",
        "row(50, main, queue)",
        // Docked on the list the tabs do not change.
        "row(50, over(queue, nav), main)",
        // A cover beside the list, under a bar at home.
        "row(30, artwork, main)",
        // The cover is what is right under the bar.
        "col(40, artwork, main)",
        // A square pane with no room is still in the tree.
        "row(square, browsing-art, main)",
        // Two pinned lists: the larger takes the tabs, a question of sizes.
        "col(50, queue, albums)",
        "row(50, over(queue, nav), albums)",
        // Nothing the tabs could open in.
        "row(50, now-playing, lyrics)",
        // The bar along the bottom.
        "under(main, nav)",
        "row(50, artwork, under(main, nav))",
    ] {
        let app = line_app(View::Albums, spec);
        expect_line(&app, NavLine::TwoStrips, spec);
    }
}

#[test]
fn the_tabbed_pane_and_the_only_list_take_the_line() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for (spec, view) in [
        ("col(60, main, queue)", View::Albums),
        ("col(60, main, row(50, lyrics, artwork))", View::Albums),
        ("row(40, artwork, over(main, nav))", View::Albums),
        ("row(40, queue, over(main, nav))", View::Albums),
        ("row(40, artwork, over(queue, nav))", View::Queue),
    ] {
        let app = line_app(view, spec);
        assert!(app.layout_active(), "{spec}");
        expect_line(&app, NavLine::Shared(view), spec);
    }
    // Two lists, one with the main pane's line: the other keeps its header,
    // whichever the keyboard is in.
    let mut app = line_app(View::Albums, "row(40, queue, over(main, nav))");
    for view in [View::Queue, View::Albums] {
        app.focus_view(view);
        let _ = app.settle_pane_layout();
        expect_line(&app, NavLine::Shared(View::Albums), "the keyboard's pane");
        assert!(!app.toolbar_on_line(View::Queue));
    }
}

#[test]
fn a_list_pane_with_tabs_behind_it_has_no_line() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    // The nav's tabs cannot take a tabbed pane for their own
    // (`main_pane_heir`; the main view is never a tab), and the pane's strip
    // of tabs sits between the two.
    let spec = "row(40, artwork, over(tabs(queue, lyrics), nav))";
    let app = line_app(View::Queue, spec);
    assert!(app.layout_active());
    assert!(
        app.layout
            .tabs(pane(&app, PanelKind::View(PaneView::Queue)))
            .is_some()
    );
    expect_line(&app, NavLine::TwoStrips, spec);
}

#[test]
fn a_navigation_pane_leaves_no_bar_to_share() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let spec = "col(10, navigation, row(60, main, queue))";
    let mut app = line_app(View::Albums, spec);
    expect_line(&app, NavLine::TwoStrips, spec);
    // Behind Settings the bar is back, as a strip: no tab has moved for it.
    let _ = app.update(Message::Navigation(NavigationMessage::SwitchView(
        View::Settings,
    )));
    expect_line(&app, NavLine::TwoStrips, "Settings over a Navigation pane");
}

#[test]
fn a_window_too_small_for_its_panes_has_the_one_views_line() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for spec in [OWNER_WIDE, "row(50, queue, main)"] {
        let app = line_app_at(View::Albums, spec, 300.0, 220.0);
        assert!(!app.layout_active(), "{spec}");
        expect_line(&app, NavLine::Shared(View::Albums), spec);
    }
}

#[test]
fn the_limit_the_panes_fit_at_is_one_size_both_ways() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    // Measured with the line the panes are drawn with, never with the bar of
    // the one view that stands in for them: anything else flips each message.
    for spec in [OWNER_WIDE, OWNER_NARROW, "row(50, queue, main)"] {
        let mut app = line_app_at(View::Queue, spec, 900.0, 1000.0);
        let mut seen = Vec::new();
        let heights = || (140..=640_u16).step_by(2).map(f32::from);
        for height in heights().rev().chain(heights()) {
            let _ = app.handle_window_resized(900.0, height);
            let _ = app.settle_pane_layout();
            let active = app.layout_active();
            agrees(&app, spec);
            // A second settle changes nothing: no two answers chase each other.
            let _ = app.settle_pane_layout();
            assert_eq!(app.layout_active(), active, "{spec} at {height}");
            seen.push(active);
        }
        let (down, up) = seen.split_at(seen.len() / 2);
        assert!(down.iter().rev().eq(up), "{spec}: the same limit both ways");
        assert!(down.contains(&true) && down.contains(&false), "{spec}");
    }
}

#[test]
fn a_square_pane_that_steps_aside_changes_no_answer() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let mut collapsed = 0;
    for width in [1920.0, 1200.0, 900.0, 820.0, 760.0] {
        let app = line_app_at(View::Albums, OWNER_WIDE, width, 1007.0);
        if app.layout_active() {
            collapsed += usize::from(!app.layout.collapsed.is_empty());
            expect_line(&app, NavLine::Shared(View::Albums), "the owner's wide");
        }
        // At home the bar is over the square pane too, on screen or not.
        let spec = "row(square, browsing-art, main)";
        let app = line_app_at(View::Albums, spec, width, 1007.0);
        if app.layout_active() {
            collapsed += usize::from(!app.layout.collapsed.is_empty());
            expect_line(&app, NavLine::TwoStrips, spec);
        }
    }
    assert!(collapsed > 0, "a square pane stepped aside in one of them");
}

#[test]
fn a_cover_above_the_list_keeps_two_strips() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for mode in [
        ArtworkColumnMode::AlwaysVerticalNative,
        ArtworkColumnMode::AlwaysVerticalStretched,
    ] {
        theme::set_artwork_column_mode(mode);
        for spec in ["", OWNER_WIDE] {
            let app = line_app(View::Albums, spec);
            expect_line(&app, NavLine::TwoStrips, "Always Vertical");
        }
    }
    // Beside the list it is in nobody's way.
    for mode in [
        ArtworkColumnMode::Never,
        ArtworkColumnMode::AlwaysNative,
        ArtworkColumnMode::AlwaysStretched,
    ] {
        theme::set_artwork_column_mode(mode);
        let app = line_app(View::Albums, "");
        expect_line(&app, NavLine::Shared(View::Albums), "beside the list");
    }
    // Auto stacks it in a tall window: every tab then has two strips, the ones
    // whose page has no cover as well, so a click on one moves nothing.
    theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
    for view in [View::Albums, View::Queue, View::Radios, View::Settings] {
        // At Auto's 40 % the cover is 560 px tall here: as wide as the
        // window, so above the list.
        let app = line_app_at(view, "", 500.0, 1400.0);
        let what = format!(
            "Auto, stacked: {:?} at {} of {}x{}, {} wide, classic {}",
            theme::artwork_column_mode(),
            theme::artwork_auto_max_pct(),
            app.window.width,
            app.window.height,
            app.content_pane_width(),
            app.layout.is_classic(),
        );
        expect_line(&app, NavLine::TwoStrips, &what);
    }
    // A pane's cover never stacks.
    let app = line_app_at(View::Queue, OWNER_NARROW, 500.0, 1400.0);
    assert!(app.layout_active());
    expect_line(&app, NavLine::Shared(View::Queue), "panes in a tall window");
}

#[test]
fn the_split_view_holds_the_line() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let mut app = line_app(View::Queue, "");
    app.browsing_panel = Some(crate::views::BrowsingPanel::new());
    let _ = app.settle_pane_layout();
    assert!(app.split_view_active());
    expect_line(&app, NavLine::Held, "split view");
    assert!(
        !app.toolbar_on_line(View::Queue),
        "its own header, beside the other"
    );
    // Another tab goes over it, and shares.
    let _ = app.handle_switch_view(View::Albums);
    let _ = app.settle_pane_layout();
    expect_line(&app, NavLine::Shared(View::Albums), "over the split view");
    assert!(
        !app.toolbar_on_line(View::Queue),
        "where the queue comes back"
    );
}

#[test]
fn theater_and_the_layout_editor_have_no_line() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for spec in ["", OWNER_WIDE] {
        let mut app = line_app(View::Queue, spec);
        app.theater.active = true;
        let _ = app.settle_pane_layout();
        assert_eq!(app.nav_line(), NavLine::TwoStrips);
        app.theater.active = false;
        let _ = app.settle_pane_layout();
        expect_line(&app, NavLine::Shared(View::Queue), "back from Theater");

        let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
        assert!(app.layout.editing);
        expect_line(&app, NavLine::TwoStrips, "the layout editor");
        let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
        expect_line(&app, NavLine::Shared(View::Queue), "the editor closed");
    }
}

#[test]
fn opening_the_editor_never_changes_whether_the_panes_fit() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for height in (150..700_u16).step_by(7).map(f32::from) {
        let mut app = line_app_at(View::Queue, OWNER_WIDE, 1300.0, height);
        let fits = app.layout_fits();
        app.layout.editing = true;
        assert_eq!(app.layout_fits(), fits, "at {height}");
    }
}

#[test]
fn settings_and_the_editor_keep_the_form_of_the_panes_they_cover() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for (spec, line) in [
        (OWNER_WIDE, NavLine::Held),
        ("col(60, main, queue)", NavLine::Held),
        ("row(50, queue, main)", NavLine::TwoStrips),
    ] {
        for view in [View::Settings, View::PlaylistEditor] {
            let mut app = line_app(View::Albums, spec);
            app.current_view = view;
            let _ = app.settle_pane_layout();
            expect_line(&app, line, spec);
        }
    }
}

#[test]
fn the_strips_places_and_the_toolbar_style_decide() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for (mode, line) in [
        (TrackInfoDisplay::Off, true),
        (TrackInfoDisplay::PlayerBar, true),
        (TrackInfoDisplay::PlayerBarAbove, true),
        // Song info in the bar's own middle, or a row between the two.
        (TrackInfoDisplay::TopBar, false),
        (TrackInfoDisplay::TopBarUnder, false),
    ] {
        theme::set_strip_or_mini(mode);
        for spec in ["", OWNER_WIDE, OWNER_NARROW] {
            let app = line_app(View::Queue, spec);
            assert_eq!(app.nav_line().is_line(), line, "{mode:?} in {spec:?}");
            agrees(&app, "the strip's place");
        }
    }
    // A Metadata Strip pane takes the row from under the bar.
    let app = line_app(View::Queue, "col(90, main, metadata-strip)");
    expect_line(&app, NavLine::Shared(View::Queue), "a strip pane");
    theme::set_strip_or_mini(TrackInfoDisplay::Off);

    theme::set_toolbar_style(ToolbarStyle::Full);
    expect_line(&line_app(View::Queue, ""), NavLine::TwoStrips, "Full");
    theme::set_toolbar_style(ToolbarStyle::Compact);
    for nav in [NavLayout::Side, NavLayout::None] {
        theme::set_nav_layout(nav);
        for spec in ["", OWNER_WIDE, OWNER_NARROW] {
            let app = line_app(View::Queue, spec);
            assert!(!app.nav_line().is_line(), "{nav:?} in {spec:?}");
            agrees(&app, "another navigation");
        }
    }
}

#[test]
fn a_player_bar_between_the_two_keeps_two_strips() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for spec in [
        "over(main, player-bar)",
        "over(row(50, main, queue), player-bar)",
        // Two lists under the bar, one above the other.
        "over(col(60, main, queue), player-bar)",
        "row(40, artwork, over(over(main, nav), player-bar))",
    ] {
        let app = line_app(View::Albums, spec);
        expect_line(&app, NavLine::TwoStrips, spec);
    }
}

/// A player bar on the list's own top edge is under a bar on the window's: the
/// tools would be the bar's height away from their list.
#[test]
fn a_player_bar_on_the_lists_own_top_edge_keeps_two_strips() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for (view, spec) in [
        (View::Albums, "col(60, over(main, player-bar), queue)"),
        (View::Queue, "col(60, over(queue, player-bar), lyrics)"),
    ] {
        let app = line_app(view, spec);
        assert!(app.layout_active(), "{spec}");
        expect_line(&app, NavLine::TwoStrips, spec);
    }
    // At its lower edge it is out of the way.
    let spec = "col(60, under(main, player-bar), queue)";
    expect_line(
        &line_app(View::Albums, spec),
        NavLine::Shared(View::Albums),
        spec,
    );
}

/// A Player Bar pane that stepped aside for Over the Cover comes back when
/// that is turned off, and whether the panes fit is only known once it has:
/// the line's height follows in the same message, not the next one.
#[test]
fn the_flag_follows_a_fit_that_brings_a_pane_back() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let spec = "col(85, row(60, main, row(50, queue, now-playing)), player-bar)";
    let mut drawn = 0;
    for height in (200..700).step_by(4) {
        let mut app = line_app_at(View::Albums, spec, 1600.0, height as f32);
        app.settings.player_bar_over_cover = true;
        let _ = app.settle_pane_layout();
        let _ = app.settle_pane_layout();
        app.settings.player_bar_over_cover = false;
        let _ = app.settle_pane_layout();
        agrees(&app, &format!("{height} px tall"));
        drawn += usize::from(app.layout_active());
    }
    assert!(drawn > 20, "the panes were drawn at {drawn} heights");
}

/// The radius mode's pills need 44 px; the line is never shorter than the bar.
#[test]
fn the_line_is_one_hairlined_row_in_either_shape() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    assert!(theme::nav_line_height() >= theme::nav_strip_height());
    let app = line_app(View::Albums, "");
    assert_eq!(
        Nokkvi::chrome_height(Chrome::NavBar),
        theme::nav_line_height()
    );
    // Two strips and the list's budget: the list gains all but what the line
    // is taller by.
    let on = app.library_page_chrome(crate::app_view::LibraryPage::Albums);
    let mut off = on;
    off.header_on_line = false;
    let gained = off.height() - on.height();
    assert_eq!(gained, crate::widgets::slot_list::view_header_chrome());
}

/// Turning it on or off with a list on screen changes the rows' room and no
/// more: the place in the list and the selection are the page's.
#[test]
fn turning_it_on_keeps_the_place_and_the_selection() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let mut app = line_app(View::Albums, OWNER_WIDE);
    app.settings.nav_one_strip = false;
    let _ = app.settle_pane_layout();
    seed_albums(&mut app, albums_indexed(200));
    app.albums_page.common.slot_list.viewport_offset = 60;
    app.albums_page.common.slot_list.selected_indices.insert(62);
    let (count, offset) = {
        let list = &app.albums_page.common.slot_list;
        (list.slot_count, list.viewport_offset)
    };
    for on in [true, false] {
        app.settings.nav_one_strip = on;
        let _ = app.settle_pane_layout();
        agrees(&app, "toggled");
        let list = &app.albums_page.common.slot_list;
        assert_eq!(list.viewport_offset, offset, "on: {on}");
        assert!(list.selected_indices.contains(&62), "on: {on}");
        assert!(if on {
            list.slot_count >= count
        } else {
            list.slot_count == count
        });
    }
}

/// Every layout above and then some, under every state that moves the bars:
/// the grid measures the bar it draws, and no answer asks itself (a stack
/// overflow ends the test run).
#[test]
fn the_grid_measures_the_bar_it_draws_in_every_layout() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let specs = [
        "",
        OWNER_WIDE,
        OWNER_NARROW,
        "row(50, queue, main)",
        "row(50, over(queue, nav), main)",
        "col(60, main, queue)",
        "col(10, navigation, row(60, main, queue))",
        "row(2.9, navigation, row(36.8, col(square, browsing-art, now-playing-card), over(main, nav)))",
        "row(37.1, col(-square, navigation, under(now-playing, player-bar)), main)",
        "col(50, queue, albums)",
        "row(square, browsing-art, main)",
        "row(square, browsing-art, over(main, nav))",
        "col(square, browsing-art, main)",
        "row(40, artwork, over(tabs(queue, lyrics), nav))",
        "row(40, browsing-art, tabs(main, queue))",
        "col(99, main, metadata-strip)",
        "col(90, main, player-bar)",
        "row(50, artwork, under(main, nav))",
        "under(main, nav)",
        "over(main, player-bar)",
    ];
    let mut lines = 0;
    for strip in [TrackInfoDisplay::Off, TrackInfoDisplay::TopBarUnder] {
        theme::set_strip_or_mini(strip);
        for spec in specs {
            for (width, height) in [(1920.0, 1007.0), (900.0, 1200.0), (500.0, 260.0)] {
                let mut app = line_app_at(View::Queue, spec, width, height);
                for over_cover in [false, true] {
                    app.settings.player_bar_over_cover = over_cover;
                    for view in [View::Albums, View::Settings, View::Queue] {
                        let _ = app.handle_switch_view(view);
                        let _ = app.settle_pane_layout();
                        let what = format!("{strip:?} {spec:?} {width}x{height} {view:?}");
                        agrees(&app, &what);
                        lines += usize::from(app.nav_line().is_line());
                    }
                }
                let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
                agrees(&app, "the editor");
            }
        }
    }
    assert!(lines > 60, "the line was drawn in {lines} of them");
}

/// A search being typed goes with its toolbar when that moves, and nothing
/// else takes the keyboard.
#[test]
fn a_search_in_use_follows_its_toolbar() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let mut app = line_app(View::Albums, "");
    assert!(app.refocus_moved_search().is_none(), "nothing moved");
    app.albums_page.common.search_input_focused = true;
    app.settings.nav_one_strip = false;
    assert!(app.refocus_moved_search().is_some(), "back in the page");
    assert!(app.refocus_moved_search().is_none(), "once");
    app.settings.nav_one_strip = true;
    app.albums_page.common.search_input_focused = false;
    assert!(app.refocus_moved_search().is_none(), "nobody was typing");
}

/// A filled search left at rest comes back on the line, after a view switch,
/// with its caret at the front: a fresh field laid out narrower than its text
/// for a frame kept the text scrolled by a character (`iosphzzq`).
#[test]
fn a_filled_search_comes_back_on_the_line_from_its_start() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let mut app = line_app(View::Albums, "");
    app.albums_page.common.search_query = "biosphzzq".to_string();
    assert!(app.refocus_moved_search().is_none(), "nothing moved");
    app.current_view = View::Artists;
    app.sync_main_view();
    assert!(app.refocus_moved_search().is_none(), "Artists has no query");
    app.current_view = View::Albums;
    app.sync_main_view();
    assert!(
        app.refocus_moved_search().is_some(),
        "back to a filled search"
    );
    assert!(app.refocus_moved_search().is_none(), "once");
}

// ============================================================================
// The line drawn
// ============================================================================

/// The items a bar draws for the saved `order` less the `hidden` ones.
fn items(order: &[&str], hidden: &[NavItem]) -> crate::widgets::nav_bar::ShownItems {
    use crate::widgets::nav_bar::{NavHidden, NavTabOrder};
    let keys: Vec<String> = order.iter().map(|key| (*key).to_string()).collect();
    let hidden = hidden
        .iter()
        .fold(NavHidden::default(), |set, item| set.with(*item, true));
    NavTabOrder::from_keys(&keys).items(&hidden)
}

/// The width the navigation's two ends take as they are laid out, and the
/// width the tools were given, on a line 1400 px wide.
fn laid_out_line(
    renderer: &iced::Renderer,
    data: &crate::widgets::nav_bar::NavBarViewData,
    form: crate::widgets::nav_bar::LineForm,
) -> (f32, f32, iced::Size) {
    use iced::Widget as _;

    use crate::widgets::nav_bar::{LinePlan, NavLineParts, nav_line};
    let width = 1400.0;
    let plan = LinePlan::new(data, form, width);
    let given = plan.tools_width();
    let parts = NavLineParts::new(data, plan);
    let tools = iced::widget::Space::new()
        .width(iced::Length::Fill)
        .height(iced::Length::Fill)
        .boxed();
    let mut line = nav_line(parts, tools, crate::app_view::map_nav_bar_message);
    let tree = mount(renderer, &mut line, iced::Size::new(width, 200.0));
    // container > column > ground > row > [lead, tools, tail]
    let row = &tree.children[0].children[0].children[0];
    assert_eq!(row.children.len(), 3);
    (
        row.children[0].size.width + row.children[2].size.width,
        given,
        tree.size,
    )
}

/// A search in use takes the icon form's name slot, and the line says how
/// much of the tools' room it lent: the fold and the playlist's name at rest
/// read the line without it.
#[test]
fn a_search_in_use_borrows_the_name_slot_and_says_so() {
    use crate::widgets::nav_bar::{LineForm, LinePlan};
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let app = line_app(View::Albums, "");
    let at_rest = app.nav_bar_view_data(600.0);
    let mut searching = at_rest.clone();
    searching.search_in_use = true;
    let rest = LinePlan::new(&at_rest, LineForm::Icons, 600.0).room();
    let busy = LinePlan::new(&searching, LineForm::Icons, 600.0).room();
    assert!(
        busy.width > rest.width,
        "the search has the name slot's room"
    );
    assert!((busy.at_rest_width() - rest.width).abs() < 0.01);
    assert!(rest.lent.abs() < 0.01);
    // The labelled form has no name slot to lend.
    let labels = LinePlan::new(&searching, LineForm::Labels, 1400.0).room();
    assert!(labels.lent.abs() < 0.01);
}

/// The tools are told the room they get: whatever the navigation shows, its
/// width is counted from the numbers it is laid out with.
#[tokio::test]
async fn the_tools_are_told_the_width_the_navigation_leaves() {
    use nokkvi_data::types::player_settings::{NavDisplayMode, RoundedMode};
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let (display, rounded) = (theme::nav_display_mode(), theme::rounded_mode());
    let app = line_app(View::Albums, "");
    let plain = app.nav_bar_view_data(1400.0);
    let mut shown = vec![plain.clone()];
    let mut with = |change: fn(&mut crate::widgets::nav_bar::NavBarViewData)| {
        let mut data = plain.clone();
        change(&mut data);
        shown.push(data);
    };
    with(|data| data.library_count = 2);
    with(|data| {
        data.library_count = 3;
        data.active_library_count = 1;
    });
    with(|data| data.menu_at_end = true);
    // Harbour first, in the middle, hidden; and with every tab hidden.
    with(|data| data.items = items(&["harbour"], &[]));
    with(|data| data.items = items(&["queue", "harbour"], &[]));
    with(|data| data.items = items(&[], &[NavItem::Harbour]));
    with(|data| data.items = items(&[], &NavView::ALL.map(NavItem::Tab)));
    with(|data| data.settings_open = true);
    with(|data| data.editor_session_active = true);
    with(|data| data.search_in_use = true);
    // The one view button in the tabs' place, whatever it says.
    with(|data| data.view_button = true);
    with(|data| {
        data.view_button = true;
        data.settings_open = true;
        data.editor_session_active = true;
    });
    with(|data| {
        data.view_button = true;
        data.lit = Some(NavFocus::Harbour);
        data.menu_at_end = true;
        data.search_in_use = true;
    });
    for mode in [RoundedMode::Off, RoundedMode::On] {
        theme::set_rounded_mode(mode);
        for display in [
            NavDisplayMode::TextOnly,
            NavDisplayMode::TextAndIcons,
            NavDisplayMode::IconsOnly,
        ] {
            theme::set_nav_display_mode(display);
            for (case, data) in shown.iter().enumerate() {
                for form in [LineForm::Labels, LineForm::Icons, LineForm::Bare] {
                    let (nav, tools, size) = laid_out_line(&renderer, data, form);
                    let what = format!("{mode:?} {display:?} {form:?} case {case}");
                    assert_eq!(nav + tools, 1400.0, "{what}");
                    assert_eq!(size.height, theme::nav_line_height(), "{what}");
                }
            }
        }
    }
    theme::set_nav_display_mode(display);
    theme::set_rounded_mode(rounded);
}

/// The lit tab names the tools beside it; the view the keys act on in another
/// pane is marked apart, and the mark goes when the keyboard comes back.
#[test]
fn the_lit_tab_is_the_lines_own_list() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let mut app = line_app(View::Albums, "row(40, queue, over(main, nav))");
    let albums = Some(NavFocus::Tab(NavView::Albums));
    let lit = |app: &Nokkvi| {
        let data = app.nav_bar_view_data(900.0);
        (data.lit, data.keys_elsewhere)
    };
    assert_eq!(lit(&app), (albums, None));
    app.focus_view(View::Queue);
    let _ = app.settle_pane_layout();
    assert_eq!(lit(&app), (albums, Some(NavFocus::Tab(NavView::Queue))));
    // On two strips the lit tab is the keyboard's, as ever.
    app.settings.nav_one_strip = false;
    let _ = app.settle_pane_layout();
    assert_eq!(lit(&app), (Some(NavFocus::Tab(NavView::Queue)), None));
}

/// A press between the tabs and the tools is a press in the list's pane, as
/// one on the page's own header is; a press on a tab is the navigation's.
#[tokio::test]
async fn a_press_on_the_tools_focuses_the_lists_pane() {
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let mut app = line_app(View::Albums, "row(40, queue, over(main, nav))");
    app.focus_view(View::Queue);
    let _ = app.settle_pane_layout();
    let width = 1200.0;
    let focuses = |app: &Nokkvi, x: f32| {
        let line = app.one_strip(app.nav_line(), width);
        let size = iced::Size::new(width, theme::nav_line_height());
        press(&renderer, line, size, (x, 4.0))
            .sent
            .iter()
            .any(|message| {
                matches!(
                    message,
                    Message::Layout(LayoutMessage::PaneClicked(on))
                        if *on == pane(app, PanelKind::Main)
                )
            })
    };
    assert!(focuses(&app, 600.0), "the open stretch");
    assert!(!focuses(&app, 60.0), "a tab");
    // One view filling the window has no pane to focus.
    let app = line_app(View::Albums, "");
    let line = app.one_strip(app.nav_line(), width);
    let size = iced::Size::new(width, theme::nav_line_height());
    assert!(press(&renderer, line, size, (600.0, 4.0)).sent.is_empty());
}

/// A line with no room to speak of is drawn all the same.
#[tokio::test]
async fn a_line_of_any_width_lays_out() {
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for view in [View::Queue, View::Albums, View::Harbour, View::Radios] {
        let app = line_app(view, "");
        for width in [1.0, 40.0, 160.0, 400.0, 566.0, 700.0] {
            let line = app.one_strip(app.nav_line(), width);
            let size = laid_out(&renderer, line, iced::Size::new(width, 100.0));
            assert_eq!(size.height, theme::nav_line_height(), "{view:?} {width}");
        }
    }
}

/// Below the tools' least room the bare line keeps the search: the library
/// picker leaves first, then the tabs are clipped, Harbour with them. The app menu
/// stays at every width, at either end. A pane under ~330 px with the
/// navigation docked on it once lost the whole toolbar, search included,
/// while the picker and Harbour stayed.
#[tokio::test]
async fn a_bare_line_keeps_the_search_before_the_picker_and_the_tabs() {
    use iced::Widget as _;
    use nokkvi_data::types::player_settings::RoundedMode;

    use crate::widgets::{
        nav_bar::{LinePlan, NavLineParts, line_inner_height, nav_line},
        view_header::{ToolbarRoom, line_tools_least},
    };
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let rounded = theme::rounded_mode();
    let app = line_app(View::Albums, "");
    let least = line_tools_least(ToolbarRoom::line(0.0, line_inner_height()));
    for (mode, menu_at_end) in [RoundedMode::Off, RoundedMode::On]
        .into_iter()
        .flat_map(|mode| [(mode, false), (mode, true)])
    {
        theme::set_rounded_mode(mode);
        let mut data = app.nav_bar_view_data(800.0);
        data.library_count = 3;
        data.active_library_count = 3;
        data.show_library_picker = true;
        data.menu_at_end = menu_at_end;
        let menu = usize::from(menu_at_end);
        let what = format!("{mode:?}, menu at end {menu_at_end}");
        // What the tail holds, the tools' width and the navigation's, laid
        // out at `width`.
        let laid = |width: f32| {
            let plan = LinePlan::new(&data, LineForm::Bare, width);
            let given = plan.tools_width();
            let parts = NavLineParts::new(&data, plan);
            let tools = iced::widget::Space::new()
                .width(iced::Length::Fill)
                .height(iced::Length::Fill)
                .boxed();
            let mut line = nav_line(parts, tools, crate::app_view::map_nav_bar_message);
            let tree = mount(&renderer, &mut line, iced::Size::new(width, 100.0));
            // container > column > ground > row > [lead, tools, tail]
            let row = &tree.children[0].children[0].children[0];
            let (lead, tools, tail) = (&row.children[0], &row.children[1], &row.children[2]);
            let nav = lead.size.width + tail.size.width;
            assert_eq!(
                nav + tools.size.width,
                width,
                "{what} at {width}: the parts fill it"
            );
            assert_eq!(
                tools.size.width, given,
                "{what} at {width}: the tools are told"
            );
            (tail.children.len(), tools.size.width, nav)
        };
        // Wide: the rule, the picker (and the menu).
        assert_eq!(laid(800.0).0, 2 + menu, "{what}");
        // Narrower than any pane: the app menu alone, which never goes.
        let menu_alone = laid(60.0).2;
        let mut seen = Vec::new();
        for width in (160..=800).rev() {
            let width = width as f32;
            let (tail, tools, _) = laid(width);
            let keeps = least.min(width - menu_alone);
            assert!(
                tools >= keeps - 0.01,
                "{what} at {width}: the tools keep {keeps}, got {tools}"
            );
            if seen.last() != Some(&tail) {
                seen.push(tail);
            }
        }
        // The picker goes; the menu at the end never does.
        let expected = if menu_at_end { vec![3, 2] } else { vec![2, 0] };
        assert_eq!(seen, expected, "{what}");
    }
    theme::set_rounded_mode(rounded);
}

/// A line's "more" menu, and a menu one of its rows opened at its button,
/// close when the line unfolds by an event from outside: the playing
/// playlist's name leaving it after a play from MPRIS or the CLI. Left in
/// state they were drawn by nothing and came back up at the next fold.
#[test]
fn a_more_menu_closes_when_an_outside_event_unfolds_the_line() {
    use crate::app_message::OpenMenu;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let playlist = || {
        Some(crate::state::ActivePlaylistContext::minimal(
            "pl-1".into(),
            "Best Phonk".into(),
            String::new(),
        ))
    };
    // A window where the queue's tools fold beside the playlist's name and
    // not without it.
    let width = (500..1400)
        .step_by(4)
        .map(|width| width as f32)
        .find(|&width| {
            let mut app = line_app_at(View::Queue, "", width, 1000.0);
            app.active_playlist_info = playlist();
            let with = app.line_tools_folded(View::Queue);
            app.active_playlist_info = None;
            with && !app.line_tools_folded(View::Queue)
        })
        .expect("a width where the playlist's name folds the tools");
    let at = iced::Rectangle::new(iced::Point::new(400.0, 0.0), iced::Size::new(28.0, 37.0));
    let more = OpenMenu::ToolbarMore {
        view: View::Queue,
        trigger_bounds: at,
    };
    let columns = OpenMenu::CheckboxDropdown {
        view: View::Queue,
        trigger_bounds: at,
    };
    for handed_over in [false, true] {
        let mut app = line_app_at(View::Queue, "", width, 1000.0);
        app.active_playlist_info = playlist();
        let _ = app.update(Message::SetOpenMenu(Some(more.clone())));
        if handed_over {
            let _ = app.update(Message::SetOpenMenu(Some(columns.clone())));
            let _ = app.update(Message::SetOpenMenu(None));
        }
        let open = if handed_over { &columns } else { &more };
        let _ = app.update(Message::NoOp);
        assert_eq!(
            app.open_menu.as_ref(),
            Some(open),
            "{width}: folded, it stays"
        );
        app.active_playlist_info = None;
        let _ = app.update(Message::NoOp);
        assert_eq!(app.open_menu, None, "{width}, handed over {handed_over}");
    }
}

/// The text input's node under `tree`, by its widget tag.
fn text_input_node(
    tree: &mut iced::advanced::widget::Tree,
    tag: iced::advanced::widget::tree::Tag,
) -> Option<&mut iced::advanced::widget::Tree> {
    if tree.tag == tag {
        return Some(tree);
    }
    tree.children
        .iter_mut()
        .find_map(|child| text_input_node(child, tag))
}

/// A search typed on the line keeps the keyboard when the panes give way to
/// the one view (a window too small for them) and come back: the line keeps
/// its place on the window's edge, so nothing moves the search, and its
/// widget tree keeps its shape. The press that focuses the list's pane is
/// wrapped round the tools only while the panes are drawn, and the wrapper
/// coming and going rebuilt the field (seen live at 568 px: the letters
/// typed after the flip went nowhere).
#[test]
fn a_search_on_the_line_survives_the_panes_giving_way() {
    use iced::advanced::widget::{Tree, tree::State};
    struct Kept;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let tag = Tree::new::<Message, iced::Theme, iced::Renderer>(&iced::widget::text_input::<
        Message,
        iced::Theme,
    >("", ""))
    .tag;
    let mut app = line_app_at(View::Queue, OWNER_NARROW, 568.0, 1406.0);
    assert!(app.layout_active(), "the panes are drawn");
    expect_line(&app, NavLine::Shared(View::Queue), "the panes");
    let width = app.nav_bar_width();
    let mut line = app.one_strip(app.nav_line(), width);
    let mut tree = Tree::new(&line);
    tree.diff(&mut line);
    drop(line);
    text_input_node(&mut tree, tag)
        .expect("the line's search")
        .state = State::new(Kept);
    for (height, panes) in [(260.0, false), (1406.0, true)] {
        let _ = app.handle_window_resized(568.0, height);
        let _ = app.settle_pane_layout();
        assert_eq!(app.layout_active(), panes, "{height}");
        expect_line(&app, NavLine::Shared(View::Queue), &format!("{height}"));
        let mut next = app.one_strip(app.nav_line(), app.nav_bar_width());
        tree.diff(&mut next);
        assert!(
            matches!(
                &text_input_node(&mut tree, tag).expect("the line's search").state,
                State::Some(state) if state.is::<Kept>()
            ),
            "at {height} px the line's search was built anew"
        );
    }
}

// ============================================================================
// The narrow forms
// ============================================================================

/// The display modes a line can be drawn in.
const DISPLAYS: [nokkvi_data::types::player_settings::NavDisplayMode; 3] = [
    nokkvi_data::types::player_settings::NavDisplayMode::TextOnly,
    nokkvi_data::types::player_settings::NavDisplayMode::TextAndIcons,
    nokkvi_data::types::player_settings::NavDisplayMode::IconsOnly,
];

/// Walking a width down and back up, every form comes in at one width on the
/// way down and leaves at that width plus the hysteresis on the way up, and
/// no two neighbouring widths take turns.
#[test]
fn the_form_follows_the_width_with_hysteresis() {
    use crate::widgets::nav_bar::{LINE_FORM_HYSTERESIS, LineNeeds, plan_line_form};
    for labels in [Some(900.0), None] {
        let needs = LineNeeds {
            labels,
            icons: 500.0,
        };
        let wanted = |width: f32| {
            if labels.is_some_and(|need| width >= need) {
                LineForm::Labels
            } else if width >= needs.icons {
                LineForm::Icons
            } else {
                LineForm::Bare
            }
        };
        let mut form = plan_line_form(1400.0, needs, LineForm::Bare);
        assert_eq!(form, wanted(1400.0), "{labels:?}: from far away");
        let mut width = 1400.0;
        while width > 200.0 {
            width -= 1.0;
            form = plan_line_form(width, needs, form);
            assert_eq!(form, wanted(width), "{labels:?} down at {width}");
        }
        while width < 1400.0 {
            width += 1.0;
            form = plan_line_form(width, needs, form);
            assert_eq!(
                form,
                wanted(width - LINE_FORM_HYSTERESIS),
                "{labels:?} up at {width}"
            );
        }
        // Two neighbouring widths, back and forth: one change at most.
        for start in 400..1000 {
            let (a, b) = (start as f32, start as f32 + 1.0);
            let mut form = plan_line_form(a, needs, LineForm::Labels);
            let mut changes = 0;
            for width in [b, a, b, a, b, a] {
                let next = plan_line_form(width, needs, form);
                changes += usize::from(next != form);
                form = next;
            }
            assert!(
                changes <= 1,
                "{labels:?} between {a} and {b}: {changes} changes"
            );
        }
    }
}

/// Icons Only has no labels to give up: its widest form is the icon cells
/// with the name slot.
#[test]
fn icons_only_has_no_labelled_form() {
    use nokkvi_data::types::player_settings::NavDisplayMode;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let app = line_app(View::Albums, "");
    for display in DISPLAYS {
        theme::set_nav_display_mode(display);
        let needs = line_needs(&app.nav_bar_view_data(1920.0).line_shape());
        assert_eq!(
            needs.labels.is_none(),
            display == NavDisplayMode::IconsOnly,
            "{display:?}"
        );
        if let Some(labels) = needs.labels {
            assert!(labels > needs.icons, "{display:?}: labels need more room");
        }
        assert_eq!(
            app.line_form_at(&app.line_shape(), 4000.0),
            if display == NavDisplayMode::IconsOnly {
                LineForm::Icons
            } else {
                LineForm::Labels
            },
            "{display:?}"
        );
    }
}

/// What the tabs need is one number for every view, and nothing the tools
/// show (a playlist, a long list, radio, a search, a library filter, Settings
/// open) changes it, so a tab click never changes the tabs' form.
#[test]
fn nothing_a_view_does_changes_what_the_tabs_need() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    for display in DISPLAYS {
        theme::set_nav_display_mode(display);
        let base = line_app(View::Albums, "");
        let needs = line_needs(&base.nav_bar_view_data(900.0).line_shape());
        for view in LISTS.into_iter().chain([View::Harbour, View::Settings]) {
            let mut app = line_app(view, "");
            app.queue_page.common.search_query = "a long query".into();
            app.albums_page.common.search_input_focused = true;
            let mut data = app.nav_bar_view_data(900.0);
            // What the settle plans by is what the line is drawn from.
            assert_eq!(app.line_shape(), data.line_shape(), "{display:?} {view:?}");
            assert_eq!(
                line_needs(&data.line_shape()),
                needs,
                "{display:?} {view:?}"
            );
            data.library_count = 3;
            data.active_library_count = 3;
            let unfiltered = line_needs(&data.line_shape());
            data.active_library_count = 1;
            assert_eq!(
                line_needs(&data.line_shape()),
                unfiltered,
                "{display:?} {view:?} filtered"
            );
            data.editor_session_active = true;
            data.search_in_use = true;
            data.lit = Some(NavFocus::Harbour);
            assert_eq!(
                line_needs(&data.line_shape()),
                unfiltered,
                "{display:?} {view:?} editing"
            );
        }
    }
}

/// The x of each tab on a line `width` wide drawn from `data` in `form`.
fn tab_places(
    renderer: &iced::Renderer,
    data: &crate::widgets::nav_bar::NavBarViewData,
    form: LineForm,
    width: f32,
) -> Vec<f32> {
    use iced::Widget as _;

    use crate::widgets::nav_bar::{LinePlan, NavLineParts, nav_line};
    let parts = NavLineParts::new(data, LinePlan::new(data, form, width));
    let tools = iced::widget::Space::new()
        .width(iced::Length::Fill)
        .height(iced::Length::Fill)
        .boxed();
    let mut line = nav_line(parts, tools, crate::app_view::map_nav_bar_message);
    let tree = mount(renderer, &mut line, iced::Size::new(width, 100.0));
    // container > column > ground > row > lead > [cluster, strip, ..]
    let lead = &tree.children[0].children[0].children[0].children[0];
    let strip = &lead.children[1];
    strip
        .children
        .iter()
        .map(|tab| lead.children[1].translation.x + tab.translation.x)
        .collect()
}

/// Every tab stands where it stood whichever view is current, a search in use
/// included, in each form; the icon cells are all one width.
#[tokio::test]
async fn a_tab_keeps_its_place_whatever_view_is_current() {
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let app = line_app(View::Albums, "");
    for display in DISPLAYS {
        theme::set_nav_display_mode(display);
        for form in [LineForm::Labels, LineForm::Icons, LineForm::Bare] {
            let base = app.nav_bar_view_data(800.0);
            let places = tab_places(&renderer, &base, form, 800.0);
            assert_eq!(places.len(), 8, "{display:?} {form:?}");
            for current in NavView::ALL {
                let mut data = base.clone();
                data.lit = Some(NavFocus::Tab(current));
                assert_eq!(
                    tab_places(&renderer, &data, form, 800.0),
                    places,
                    "{display:?} {form:?} {current:?}"
                );
                data.search_in_use = true;
                data.lit = Some(NavFocus::Harbour);
                assert_eq!(
                    tab_places(&renderer, &data, form, 800.0),
                    places,
                    "{display:?} {form:?} {current:?} searching"
                );
            }
            if form != LineForm::Labels {
                let steps: Vec<f32> = places.windows(2).map(|pair| pair[1] - pair[0]).collect();
                assert!(
                    steps.iter().all(|step| (step - steps[0]).abs() < 0.01),
                    "{display:?} {form:?}: equal cells, {steps:?}"
                );
            }
        }
    }
}

/// The owner's windows: the narrow layouts take the icon form with the name
/// slot, the wide one keeps its labels, and the form is settled on the app.
/// (The classic layout's line is the room the queue's artwork column leaves,
/// which the shared artwork atomics decide: the plan's own tests cover it.)
#[test]
fn the_owners_windows_take_their_forms() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let narrow = "col(48.2, queue, col(square, browsing-art, now-playing-card))";
    for (spec, width, height, form) in [
        (narrow, 568.0, 1406.0, LineForm::Icons),
        (narrow, 788.0, 1406.0, LineForm::Icons),
        (
            "row(36.8, col(square, browsing-art, now-playing-card), over(main, nav))",
            1920.0,
            1007.0,
            LineForm::Labels,
        ),
    ] {
        let app = line_app_at(View::Queue, spec, width, height);
        assert!(app.nav_line().is_line(), "{spec} at {width}");
        let data = app.nav_bar_view_data(app.nav_bar_width());
        assert_eq!(
            app.nav_line_form,
            form,
            "{spec} at {width}: the line {} wide needs {:?}, font {}",
            app.nav_bar_width(),
            line_needs(&data.line_shape()),
            theme::font_family(),
        );
    }
}

/// A press moves the keyboard into or out of a toolbar's search without a
/// message of the page's (iced's text input takes a click, and gives the focus
/// up to a press anywhere else), so the focus found after it is what each
/// page's `search_input_focused` holds. A search typed and then left by a
/// click on a row kept the line's name slot away, and the queue's playlist
/// name cut short, until the next `/` and Escape.
#[test]
fn a_press_settles_which_search_holds_the_keyboard() {
    let mut app = test_app();
    // `/` in Albums and in the Queue, then a click on a row.
    app.albums_page.common.search_input_focused = true;
    app.queue_page.common.search_input_focused = true;
    let _ = app.update(Message::SearchFocusSettled(None));
    assert!(!app.search_in_use(View::Albums));
    assert!(!app.search_in_use(View::Queue));

    // A click into Albums' field: it holds the keyboard, no other does.
    let albums = iced::widget::Id::new(crate::views::ALBUMS_SEARCH_ID);
    let _ = app.update(Message::SearchFocusSettled(Some(albums)));
    assert!(app.search_in_use(View::Albums));
    assert!(!app.search_in_use(View::Queue));

    // A query keeps its search in use, wherever the keyboard is.
    app.queue_page.common.search_query = "biosph".into();
    let _ = app.update(Message::SearchFocusSettled(None));
    assert!(!app.search_in_use(View::Albums));
    assert!(app.search_in_use(View::Queue));
}

/// `LINE_TOOL_CELLS` is the most buttons any view's toolbar has: the tools'
/// reserve counts that many cells, and it decides where the tabs give up
/// their labels. Every view's own `toolbar_config` is counted, in the state
/// that shows the most (a song playing, the server queue synced, the default
/// playlist's pin, no playlist name holding the queue's commands), so an
/// eighth button on any view fails here until the reserve holds it.
#[test]
fn line_tool_cells_is_the_most_buttons_any_toolbar_has() {
    use crate::widgets::view_header::{LINE_TOOL_CELLS, ToolbarRoom};
    let mut app = test_app();
    app.queue_current.entry_id = Some(1);
    app.open_subsonic_extensions = Some(["indexBasedQueue".to_string()].into());
    app.settings.queue_show_default_playlist = true;
    app.settings.default_playlist_name = "Workout".into();
    let room = ToolbarRoom::line(1200.0, 38.0);
    let counts: Vec<(View, usize)> = View::ALL
        .iter()
        .filter_map(|&view| Some((view, app.toolbar_tools(view, room)?.buttons)))
        .collect();
    assert!(counts.len() >= 8, "every view with a toolbar: {counts:?}");
    for &(view, buttons) in &counts {
        assert!(
            buttons <= LINE_TOOL_CELLS,
            "{view:?} has {buttons}: {counts:?}"
        );
    }
    assert_eq!(
        counts.iter().map(|&(_, buttons)| buttons).max(),
        Some(LINE_TOOL_CELLS),
        "no view has as many as the reserve counts: {counts:?}"
    );
}

// ============================================================================
// Single View Button
// ============================================================================

use iced::keyboard::key::Named;

use crate::{
    app_message::{ContextMenuId, OpenMenu},
    widgets::nav_bar::{NavFocus, NavItem, NavView},
};

/// [`line_app`] with Single View Button on.
fn button_app(view: View, spec: &str) -> Nokkvi {
    let mut app = line_app(view, spec);
    app.settings.nav_view_button = true;
    let _ = app.settle_pane_layout();
    app
}

/// Something that happens to the app, and its name for a failed assertion.
type Step = (&'static str, fn(&mut Nokkvi));

fn views_menu() -> OpenMenu {
    OpenMenu::NavViews {
        trigger_bounds: iced::Rectangle::new(
            iced::Point::new(38.0, 0.0),
            iced::Size::new(120.0, 37.0),
        ),
    }
}

/// The button is whole or its icon and arrow, whatever the width, the display
/// mode and the form before, a leftover icon form of the tabs' included.
#[test]
fn the_view_button_never_takes_the_icon_form() {
    use nokkvi_data::types::player_settings::NavDisplayMode;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let mut app = button_app(View::Albums, "");
    for display in DISPLAYS {
        theme::set_nav_display_mode(display);
        let needs = line_needs(&app.line_shape());
        assert_eq!(
            needs.labels.is_none(),
            display == NavDisplayMode::IconsOnly,
            "{display:?}"
        );
        for previous in [LineForm::Labels, LineForm::Icons, LineForm::Bare] {
            app.nav_line_form = previous;
            for width in (0..=4000).step_by(7) {
                let form = app.line_form_at(&app.line_shape(), width as f32);
                assert_ne!(form, LineForm::Icons, "{display:?} {previous:?} {width}");
                if let Some(need) = needs.labels
                    && width as f32 >= need + 8.0
                {
                    assert_eq!(form, LineForm::Labels, "{display:?} {previous:?} {width}");
                }
            }
        }
    }
}

/// The name outranks the unfolded tools: the button keeps it at widths where
/// the tabs have long lost their labels, and a whole button leaves a search in
/// use its room.
#[test]
fn the_view_button_keeps_its_name_where_the_tabs_lose_theirs() {
    use crate::widgets::{
        nav_bar::LinePlan,
        view_header::{ToolbarRoom, line_search_growth, line_tools_least},
    };
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let tabs = line_app(View::Albums, "");
    let button = button_app(View::Albums, "");
    let need = |app: &Nokkvi| line_needs(&app.line_shape()).labels.expect("a label");
    assert!(
        need(&button) < need(&tabs) / 2.0,
        "{} {}",
        need(&button),
        need(&tabs)
    );
    let width = need(&button);
    let room = LinePlan::new(&button.nav_bar_view_data(width), LineForm::Labels, width).room();
    let least = ToolbarRoom::line(0.0, 38.0);
    assert!(room.width + 0.01 >= line_tools_least(least) + line_search_growth(least));
    assert!(room.lent.abs() < 0.01, "a search borrows nothing of it");
}

/// Nothing on the line moves with what the button says: the view, Settings,
/// Harbour, an edit, the keyboard highlight, a search.
#[tokio::test]
async fn the_view_button_is_one_width() {
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let app = button_app(View::Albums, "");
    for display in DISPLAYS {
        theme::set_nav_display_mode(display);
        for form in [LineForm::Labels, LineForm::Bare] {
            let base = app.nav_bar_view_data(1400.0);
            assert!(base.view_button);
            let rest = laid_out_line(&renderer, &base, form);
            for view in NavView::ALL {
                let mut data = base.clone();
                data.lit = Some(NavFocus::Tab(view));
                assert_eq!(laid_out_line(&renderer, &data, form), rest, "{view:?}");
                data.nav_focus = Some(NavFocus::Tab(view));
                data.search_in_use = true;
                assert_eq!(laid_out_line(&renderer, &data, form), rest, "{view:?}");
            }
            let mut data = base.clone();
            data.settings_open = true;
            data.editor_session_active = true;
            assert_eq!(laid_out_line(&renderer, &data, form), rest, "Settings");
            // No rows, no arrow, the same width.
            let mut data = base;
            data.items = items(&[], &NavItem::ALL);
            assert_eq!(laid_out_line(&renderer, &data, form), rest, "no tabs");
        }
    }
}

/// The setting acts on the line only, and off it leaves the line's shape as
/// it was.
#[test]
fn the_view_button_is_the_lines_alone() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let mut app = button_app(View::Albums, "");
    assert!(app.draws_view_button());
    assert!(app.nav_bar_view_data(1200.0).view_button);
    app.settings.nav_one_strip = false;
    let _ = app.settle_pane_layout();
    assert!(!app.draws_view_button());
    let data = app.nav_bar_view_data(1200.0);
    assert!(!data.view_button, "two strips keep their tabs");
    app.settings.nav_one_strip = true;
    app.settings.nav_view_button = false;
    let _ = app.settle_pane_layout();
    assert!(!app.nav_bar_view_data(1200.0).view_button);
}

/// A press on the button opens its menu at the button, a second one closes it,
/// and with every item hidden there is nothing to open, except in Settings.
#[tokio::test]
async fn a_press_on_the_view_button_opens_and_closes_its_menu() {
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let mut app = button_app(View::Albums, "");
    let width = 1200.0;
    let pressed = |app: &Nokkvi| {
        let line = app.one_strip(app.nav_line(), width);
        let size = iced::Size::new(width, theme::nav_line_height());
        press(&renderer, line, size, (60.0, 10.0)).sent
    };
    let sent = pressed(&app);
    let [Message::SetOpenMenu(Some(menu @ OpenMenu::NavViews { trigger_bounds }))] =
        sent.as_slice()
    else {
        panic!("{sent:?}");
    };
    assert!(trigger_bounds.contains(iced::Point::new(60.0, 10.0)));
    let _ = app.update(Message::SetOpenMenu(Some(menu.clone())));
    assert_eq!(app.open_menu.as_ref(), Some(menu));
    assert!(matches!(
        pressed(&app).as_slice(),
        [Message::SetOpenMenu(None)]
    ));

    app.open_menu = None;
    for view in NavView::ALL {
        app.set_nav_item_hidden(NavItem::Tab(view), true);
    }
    assert!(!pressed(&app).is_empty(), "Harbour's row is left");
    app.set_nav_item_hidden(NavItem::Harbour, true);
    assert!(pressed(&app).is_empty(), "a plain label");
    app.current_view = View::Settings;
    let _ = app.settle_pane_layout();
    assert!(matches!(
        pressed(&app).as_slice(),
        [Message::SetOpenMenu(Some(OpenMenu::NavViews { .. }))]
    ));
}

/// A pick sends what the tab sends, then the close; from Settings the first
/// row closes Settings.
#[tokio::test]
async fn a_pick_in_the_view_menu_opens_the_view_and_closes_the_menu() {
    use iced::{mouse, touch};
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let window = iced::Size::new(1200.0, 700.0);
    // The messages of a press at `y` px under the menu's top.
    let pick = |app: &Nokkvi, y: f32, event: iced::Event| -> Vec<Message> {
        let line = app.one_strip(app.nav_line(), window.width);
        send_to_overlay(&renderer, line, window, &event, (80.0, 37.0 + 4.0 + y)).sent
    };
    let click = iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let tap = finger(
        |id, position| touch::Event::FingerPressed { id, position },
        (80.0, 51.0),
    );
    for event in [click.clone(), tap] {
        let mut app = button_app(View::Albums, "");
        app.open_menu = Some(views_menu());
        let sent = pick(&app, 10.0, event);
        assert!(
            matches!(
                sent.as_slice(),
                [
                    Message::Navigation(NavigationMessage::SwitchView(View::Queue)),
                    Message::SetOpenMenu(None)
                ]
            ),
            "{sent:?}"
        );
        for message in sent {
            let _ = app.update(message);
        }
        assert_eq!((app.current_view, app.open_menu), (View::Queue, None));
    }

    let mut app = button_app(View::Albums, "");
    let _ = app.update(Message::ToggleSettings);
    assert_eq!(app.current_view, View::Settings);
    app.open_menu = Some(views_menu());
    for message in pick(&app, 10.0, click) {
        let _ = app.update(message);
    }
    assert_eq!((app.current_view, app.open_menu), (View::Albums, None));
}

/// The menu goes with its button: the setting or the line turned off, another
/// host for the navigation, the last item hidden. A tab's own right-click menu,
/// or Harbour's, goes when the button takes the tabs' place.
#[test]
fn the_view_menu_closes_with_its_button() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let cases: [Step; 5] = [
        ("the setting", |app| app.settings.nav_view_button = false),
        ("One Strip", |app| app.settings.nav_one_strip = false),
        ("Theater Mode", |app| app.theater.active = true),
        ("the sidebar", |_| theme::set_nav_layout(NavLayout::Side)),
        ("the last item", |app| {
            app.settings.nav_hidden_items = NavItem::ALL
                .iter()
                .map(|item| item.key().to_string())
                .collect();
        }),
    ];
    for (what, change) in cases {
        theme::set_nav_layout(NavLayout::Top);
        let mut app = button_app(View::Albums, "");
        let _ = app.update(Message::SetOpenMenu(Some(views_menu())));
        let _ = app.update(Message::NoOp);
        assert_eq!(app.open_menu, Some(views_menu()), "{what}: it stays open");
        change(&mut app);
        let _ = app.update(Message::NoOp);
        assert_eq!(app.open_menu, None, "{what}");
    }

    theme::set_nav_layout(NavLayout::Top);
    for item in [NavFocus::Tab(NavView::Songs), NavFocus::Harbour] {
        let menu = OpenMenu::Context {
            id: ContextMenuId::NavTab(item),
            position: iced::Point::new(200.0, 10.0),
        };
        let mut app = line_app(View::Albums, "");
        let _ = app.update(Message::SetOpenMenu(Some(menu.clone())));
        assert_eq!(app.open_menu, Some(menu), "{item:?}: its menu stays open");
        app.settings.nav_view_button = true;
        let _ = app.update(Message::NoOp);
        assert_eq!(app.open_menu, None, "{item:?}");
    }
}

/// A line too narrow for its tabs clips them and draws every one all the same:
/// a drop names a place among the items the order shows, so a Harbour left out
/// ahead of it would put the tab one place off.
#[tokio::test]
async fn a_clipped_line_still_holds_every_item() {
    use iced::Widget as _;

    use crate::widgets::nav_bar::{LinePlan, NavLineParts, nav_line};
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let mut app = line_app(View::Albums, "");
    app.settings.nav_tab_order = vec!["harbour".to_string()];
    let data = app.nav_bar_view_data(260.0);
    assert_eq!(data.items[0], NavFocus::Harbour);
    let plan = LinePlan::new(&data, LineForm::Bare, 260.0);
    let tools = iced::widget::Space::new().width(iced::Length::Fill).boxed();
    let parts = NavLineParts::new(&data, plan);
    let mut line = nav_line(parts, tools, crate::app_view::map_nav_bar_message);
    let tree = mount(&renderer, &mut line, iced::Size::new(260.0, 100.0));
    let lead = &tree.children[0].children[0].children[0].children[0];
    let strip = &lead.children[1];
    assert_eq!(
        strip.children.len(),
        data.items.len(),
        "Harbour and the tabs"
    );
    assert!(
        lead.size.width < 28.0 * data.items.len() as f32,
        "too narrow for the cells: {} px",
        lead.size.width
    );
    // The first tab after Harbour, dropped on the third place.
    let _ = app.update(Message::Navigation(NavigationMessage::MoveNavItem {
        item: NavFocus::Tab(NavView::Queue),
        to: 2,
    }));
    assert_eq!(
        app.settings.nav_tab_order[..3],
        ["harbour", "albums", "queue"]
    );
}

/// The cells a narrow line clips are gone for the pointer too: a press past
/// the clip is the tools', never a tab's under them.
#[tokio::test]
async fn a_clipped_tab_takes_no_press_over_the_tools() {
    use iced::Widget as _;
    use nokkvi_data::types::player_settings::RoundedMode;

    use crate::widgets::nav_bar::{LinePlan, NavLineParts, nav_line};
    let renderer = software_renderer().await;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let rounded = theme::rounded_mode();
    for mode in [RoundedMode::Off, RoundedMode::On] {
        theme::set_rounded_mode(mode);
        let app = line_app(View::Albums, "");
        for width in [230.0, 260.0, 300.0, 340.0] {
            let data = app.nav_bar_view_data(width);
            let plan = LinePlan::new(&data, LineForm::Bare, width);
            let tools_at = width - plan.tools_width();
            let mut hits = 0;
            for x in (0..width as i32).step_by(4) {
                let tools = iced::widget::Space::new().width(iced::Length::Fill).boxed();
                let line = nav_line(
                    NavLineParts::new(&data, plan),
                    tools,
                    crate::app_view::map_nav_bar_message,
                );
                let size = iced::Size::new(width, theme::nav_line_height());
                let took = press(&renderer, line, size, (x as f32, 18.0)).captured;
                hits += usize::from(took);
                assert!(
                    !took || (x as f32) < tools_at,
                    "{mode:?} {width}: a press at {x}, the tools start at {tools_at}"
                );
            }
            assert!(
                hits > 5,
                "{mode:?} {width}: the tabs on screen take presses"
            );
        }
    }
    theme::set_rounded_mode(rounded);
}

/// Focus Navigation starts on the view the button names, the line's, where
/// the tabs start on the keyboard's; it closes the button's menu; from
/// Settings and a hidden tab's view it lands as the ring says.
#[test]
fn the_highlight_starts_on_the_view_the_button_names() {
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let panes = "row(40, queue, over(main, nav))";
    let tab = |view| Some(NavFocus::Tab(view));
    for (on, start) in [(true, NavView::Albums), (false, NavView::Queue)] {
        let mut app = line_app(View::Albums, panes);
        app.settings.nav_view_button = on;
        app.focus_view(View::Queue);
        let _ = app.settle_pane_layout();
        expect_line(&app, NavLine::Shared(View::Albums), "two panes");
        let _ = app.handle_focus_navigation();
        assert_eq!(app.nav_focus, tab(start), "the button {on}");
    }

    let mut app = button_app(View::Albums, "");
    app.open_menu = Some(views_menu());
    let _ = app.handle_focus_navigation();
    assert_eq!(app.nav_focus, tab(NavView::Albums));
    assert_eq!(app.open_menu, None, "the highlight takes the menu's place");
    // The arrows leaf on, and Enter opens the one the button shows.
    for key in [Named::ArrowRight, Named::Enter] {
        let _ = app.nav_focus_key_intercept(&iced::keyboard::Key::Named(key), None);
    }
    assert_eq!((app.current_view, app.nav_focus), (View::Artists, None));

    let mut app = button_app(View::Settings, "");
    let _ = app.handle_focus_navigation();
    assert_eq!(app.nav_focus, tab(NavView::Queue), "Settings");
    let mut app = button_app(View::Songs, "");
    app.set_nav_item_hidden(NavItem::Tab(NavView::Songs), true);
    let _ = app.handle_focus_navigation();
    assert_eq!(app.nav_focus, tab(NavView::Queue), "a hidden tab");
}

/// A search typed on the line keeps the keyboard through everything the
/// button does: its menu, the highlight, an edit session's row.
#[test]
fn a_search_on_the_line_survives_the_view_button() {
    use iced::advanced::widget::{Tree, tree::State};
    struct Kept;
    let _guard = theme::THEME_MODE_LOCK.lock();
    let _look = LineLook::set();
    let tag = Tree::new::<Message, iced::Theme, iced::Renderer>(&iced::widget::text_input::<
        Message,
        iced::Theme,
    >("", ""))
    .tag;
    for width in [1200.0, 300.0] {
        let mut app = button_app(View::Albums, "");
        let mut line = app.one_strip(NavLine::Shared(View::Albums), width);
        let mut tree = Tree::new(&line);
        tree.diff(&mut line);
        drop(line);
        text_input_node(&mut tree, tag)
            .expect("the line's search")
            .state = State::new(Kept);
        let steps: [Step; 4] = [
            ("menu open", |app| app.open_menu = Some(views_menu())),
            ("menu shut", |app| app.open_menu = None),
            ("highlight", |app| {
                app.nav_focus = Some(NavFocus::Tab(NavView::Radios));
            }),
            ("no tabs", |app| {
                app.nav_focus = None;
                app.settings.nav_hidden_items = NavView::ALL
                    .iter()
                    .map(|view| view.key().to_string())
                    .collect();
            }),
        ];
        for (what, step) in steps {
            step(&mut app);
            let mut next = app.one_strip(NavLine::Shared(View::Albums), width);
            tree.diff(&mut next);
            assert!(
                matches!(
                    &text_input_node(&mut tree, tag).expect("the line's search").state,
                    State::Some(state) if state.is::<Kept>()
                ),
                "{what} at {width} px: the search was built anew"
            );
        }
    }
}
