//! The pane layout: which views are on screen, where the keyboard is, how
//! pages are sized inside panes, and the layout editor's handlers.

use iced::widget::pane_grid::{Direction, ResizeEvent};
use nokkvi_data::types::pane_layout::{
    Chrome, ChromeDock, ChromeEdge, PaneLayout, PaneView, PanelKind, SideDock, SideEdge, SplitAxis,
};

use crate::{
    View,
    app_message::{LayoutMessage, Message},
    state::{Carried, EDIT_BANNER_HEIGHT, PANE_SPACING, PANE_TITLE_HEIGHT, TAB_STRIP_HEIGHT},
    test_helpers::*,
    update::layout::{ChromePlace, SideNavPlace},
    views::{BrowsingPanel, BrowsingView},
    widgets::side_nav_bar::side_nav_total_width,
};

/// An app showing `spec`, focused on `view`.
fn app_with_layout(view: View, spec: &str) -> crate::Nokkvi {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = view;
    app.sync_main_view();
    let _ = app.apply_pane_layout(&PaneLayout::parse(spec).unwrap());
    // Every root message ends in a settle: the app starts from one.
    let _ = app.settle_pane_layout();
    app
}

/// [`app_with_layout`] in a window wide enough for the queue's pane to hold
/// the browsing panel beside the queue (`SPLIT_IN_PANE_MIN_WIDTH`).
fn wide_app_with_layout(view: View, spec: &str) -> crate::Nokkvi {
    let mut app = app_with_layout(view, spec);
    let _ = app.handle_window_resized(2400.0, 900.0);
    app
}

/// A settings load (a hot reload of config.toml) carrying `spec`.
fn load_layout(app: &mut crate::Nokkvi, spec: &str) -> iced::Task<Message> {
    app.pane_layout_setting_loaded(spec, false)
}

fn pane(app: &crate::Nokkvi, kind: PanelKind) -> iced::widget::pane_grid::Pane {
    app.layout.pane_of(kind).expect("the layout has the panel")
}

const QUEUE: PanelKind = PanelKind::View(PaneView::Queue);
const ALBUMS: PanelKind = PanelKind::View(PaneView::Albums);

// ============================================================================
// The default layout changes nothing
// ============================================================================

#[test]
fn the_default_layout_is_one_view_filling_the_content_area() {
    let mut app = test_app();
    app.current_view = View::Albums;

    assert!(!app.layout_active());
    assert!(app.view_on_screen(View::Albums));
    assert!(!app.view_on_screen(View::Queue));
    assert_eq!(app.views_on_screen(), vec![View::Albums]);
    assert_eq!(app.view_pane_box(View::Albums), None);
    assert_eq!(app.view_box(View::Albums), app.full_content_box());
    assert_eq!(app.focused_pane(), None);
    assert!(!app.now_playing_panel_on_screen());
}

#[test]
fn the_main_view_follows_the_view_switches() {
    let mut app = test_app();
    let _ = app.handle_switch_view(View::Artists);
    assert_eq!(app.layout.main_view, View::Artists);
    // Settings never renders in a pane: the main view keeps what it showed.
    let _ = app.handle_switch_view(View::Settings);
    assert_eq!(app.current_view, View::Settings);
    assert_eq!(app.layout.main_view, View::Artists);
}

// ============================================================================
// Pinned views, the main view and focus
// ============================================================================

#[test]
fn a_layout_puts_its_pinned_views_on_screen_beside_the_main_view() {
    let app = app_with_layout(View::Albums, "row(60, main, queue)");

    assert!(app.layout_active());
    assert_eq!(app.current_view, View::Albums);
    assert_eq!(app.layout.main_view, View::Albums);
    assert!(app.view_on_screen(View::Albums));
    assert!(app.view_on_screen(View::Queue));
    assert!(!app.view_on_screen(View::Artists));
    assert_eq!(app.focused_pane(), Some(pane(&app, PanelKind::Main)));
}

#[test]
fn a_switch_to_a_pinned_view_moves_the_keyboard_and_leaves_the_main_view() {
    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");

    let _ = app.handle_switch_view(View::Queue);

    assert_eq!(app.current_view, View::Queue);
    assert_eq!(app.layout.main_view, View::Albums);
    assert_eq!(app.focused_pane(), Some(pane(&app, QUEUE)));
}

#[test]
fn a_switch_to_an_unpinned_view_opens_it_in_the_main_pane() {
    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    let _ = app.handle_switch_view(View::Queue);

    let _ = app.handle_switch_view(View::Artists);

    assert_eq!(app.current_view, View::Artists);
    assert_eq!(app.layout.main_view, View::Artists);
    assert!(!app.view_on_screen(View::Albums));
    assert_eq!(app.focused_pane(), Some(pane(&app, PanelKind::Main)));
}

#[test]
fn a_layout_that_pins_the_focused_view_gives_the_main_pane_another() {
    let app = app_with_layout(View::Queue, "row(60, main, queue)");

    // The keyboard stays on the queue, now in its own pane.
    assert_eq!(app.current_view, View::Queue);
    assert_eq!(app.focused_pane(), Some(pane(&app, QUEUE)));
    assert_eq!(app.layout.main_view, View::Harbour);
}

#[test]
fn settings_takes_the_whole_content_area_and_gives_it_back() {
    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");

    let _ = app.handle_switch_view(View::Settings);
    assert!(!app.layout_active());
    assert_eq!(app.views_on_screen(), vec![View::Settings]);
    assert!(!app.view_on_screen(View::Queue));

    let _ = app.handle_close_settings();
    assert!(app.layout_active());
    assert_eq!(app.current_view, View::Albums);
    assert!(app.view_on_screen(View::Queue));
}

#[test]
fn a_press_in_a_pane_hands_it_the_keyboard() {
    let mut app = app_with_layout(View::Albums, "row(50, main, col(50, now-playing, queue))");

    let queue = pane(&app, QUEUE);
    let _ = app.update(Message::Layout(LayoutMessage::PaneClicked(queue)));
    assert_eq!(app.current_view, View::Queue);
    // The main view is what it was: nothing was switched.
    assert_eq!(app.layout.main_view, View::Albums);

    // A panel that shows no view takes no keyboard.
    let now_playing = pane(&app, PanelKind::NowPlaying);
    let _ = app.update(Message::Layout(LayoutMessage::PaneClicked(now_playing)));
    assert_eq!(app.current_view, View::Queue);

    let main = pane(&app, PanelKind::Main);
    let _ = app.update(Message::Layout(LayoutMessage::PaneClicked(main)));
    assert_eq!(app.current_view, View::Albums);
}

#[test]
fn focus_moves_to_the_neighbour_and_steps_over_a_panel_without_a_view() {
    // main | now-playing | queue, left to right.
    let mut app = app_with_layout(View::Albums, "row(40, main, row(50, now-playing, queue))");

    let _ = app.update(Message::Layout(LayoutMessage::FocusNeighbour(
        Direction::Right,
    )));
    assert_eq!(app.current_view, View::Queue);

    // Nothing further right: the keyboard stays.
    let _ = app.update(Message::Layout(LayoutMessage::FocusNeighbour(
        Direction::Right,
    )));
    assert_eq!(app.current_view, View::Queue);

    let _ = app.update(Message::Layout(LayoutMessage::FocusNeighbour(
        Direction::Left,
    )));
    assert_eq!(app.current_view, View::Albums);
}

#[test]
fn focus_keys_do_nothing_without_panes() {
    let mut app = test_app();
    app.current_view = View::Songs;
    let _ = app.update(Message::Layout(LayoutMessage::FocusNeighbour(
        Direction::Right,
    )));
    assert_eq!(app.current_view, View::Songs);
}

// ============================================================================
// Geometry: a page is sized by its pane
// ============================================================================

#[test]
fn a_page_is_sized_by_its_pane() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let app = app_with_layout(View::Albums, "row(50, main, queue)");
    let full = app.full_content_box();

    let main = app.view_box(View::Albums);
    let queue = app.view_box(View::Queue);
    // Two columns share the width less the gap; each runs the full height, so
    // its virtual window height is the window's.
    assert_eq!(main.width + queue.width + PANE_SPACING, full.width);
    assert_eq!(main.height, full.height);
    assert_eq!(queue.height, full.height);
    assert_eq!(app.queue_pane_width(), queue.width);
    // A view that is nowhere on screen is sized for the main pane, where a
    // switch to it would show it.
    assert_eq!(app.view_box(View::Artists), main);
}

#[test]
fn stacked_panes_share_the_height() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let app = app_with_layout(View::Albums, "col(50, main, queue)");
    let full = app.full_content_box();
    let grid = app.layout_grid_size();

    let main = app.view_box(View::Albums);
    let queue = app.view_box(View::Queue);
    assert_eq!(main.width, full.width);
    // Each pane's virtual height is its own height plus the docked chrome.
    let docked = full.height - grid.height;
    assert_eq!(
        (main.height - docked) + (queue.height - docked) + PANE_SPACING,
        grid.height
    );
}

#[test]
fn the_editor_takes_its_banner_title_bars_and_bar_handles_out_of_the_panes() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let before = app.view_box(View::Queue);

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(app.layout.editing);
    let editing = app.view_box(View::Queue);
    assert_eq!(editing.width, before.width);
    // The banner, the pane's own title bar, and the handle on each of the
    // two bars along the window's edges.
    assert_eq!(
        editing.height,
        before.height - EDIT_BANNER_HEIGHT - 3.0 * PANE_TITLE_HEIGHT
    );

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(!app.layout.editing);
    assert_eq!(app.view_box(View::Queue), before);
}

#[test]
fn slot_counts_follow_the_panes() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    app.current_view = View::Albums;
    app.resync_slot_counts();
    let full_albums = app.albums_page.common.slot_list.slot_count;
    let full_queue = app.queue_page.common.slot_list.slot_count;

    let _ = app.apply_pane_layout(&PaneLayout::parse("col(50, main, queue)").unwrap());

    // Half the height each: fewer rows than the full window showed, and what
    // is stored is what the page's own chrome says it renders.
    assert!(app.albums_page.common.slot_list.slot_count < full_albums);
    assert!(app.queue_page.common.slot_list.slot_count < full_queue);
    assert_eq!(
        app.albums_page.common.slot_list.slot_count,
        app.library_page_chrome(crate::app_view::LibraryPage::Albums)
            .slot_count()
    );
}

#[test]
fn a_window_too_small_for_the_panes_shows_the_focused_view_alone() {
    let mut app = app_with_layout(View::Albums, "row(50, main, row(50, queue, artists))");
    assert!(app.layout_active());

    // Three columns need three minimum widths.
    let _ = app.handle_window_resized(380.0, 800.0);
    assert!(!app.layout_fits());
    assert!(!app.layout_active());
    assert_eq!(app.views_on_screen(), vec![View::Albums]);

    let _ = app.handle_window_resized(1400.0, 800.0);
    assert!(app.layout_active());
    assert!(app.view_on_screen(View::Queue));
}

// ============================================================================
// Auto's artwork column never stacks over a list in a pane
// ============================================================================

/// The theme lock, with the artwork column on Auto at its shipped sizes.
fn auto_artwork_column() -> crate::theme::ThemeModeGuard {
    use nokkvi_data::types::player_settings::ArtworkColumnMode;

    let guard = crate::theme::THEME_MODE_LOCK.lock();
    crate::theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
    crate::theme::set_artwork_auto_max_pct(0.40);
    guard
}

/// Whether Auto stacks a cover over the list of a page that fills a `width`
/// x `height` content area: the fallback a pane never takes.
fn auto_stacks(width: f32, height: f32) -> bool {
    use crate::widgets::base_slot_list_layout::{
        ArtworkBleed, ArtworkOrientation, BaseSlotListLayoutConfig, resolve_artwork_layout,
    };

    resolve_artwork_layout(&BaseSlotListLayoutConfig {
        window_width: width,
        window_height: height,
        show_artwork_column: true,
        slot_list_chrome: 0.0,
        bleed: ArtworkBleed::NONE,
        in_pane: false,
    })
    .is_some_and(|layout| layout.orientation == ArtworkOrientation::Vertical)
}

/// The count a list renders at `height` under `chrome`.
fn slots(height: f32, chrome: f32) -> usize {
    crate::widgets::slot_list::SlotListConfig::with_dynamic_slots(height, chrome).slot_count
}

#[test]
fn a_queue_in_a_narrow_pane_never_stacks_its_cover() {
    use crate::views::queue::view::{queue_chrome_height, queue_effective_chrome};

    let _guard = auto_artwork_column();
    let mut app = app_with_layout(View::Albums, "row(70, main, queue)");
    let _ = app.handle_window_resized(1700.0, 1300.0);
    assert!(app.layout_active());

    let inputs = app.queue_chrome_inputs();
    assert!(
        auto_stacks(inputs.pane_width, inputs.window_height),
        "setup: a view filling a box this tall and narrow stacks its cover"
    );
    assert!(inputs.in_pane);
    // No stacked cover in the chrome the render budgets...
    let chrome = queue_chrome_height(&inputs);
    assert_eq!(queue_effective_chrome(&inputs), chrome);
    let rendered = slots(inputs.window_height, chrome);
    assert!(
        slots(inputs.window_height, chrome + inputs.pane_width) < rendered,
        "setup: a stacked cover would have cost rows"
    );
    // ...and the stored count is the rendered one.
    assert_eq!(app.queue_page.common.slot_list.slot_count, rendered);
}

#[test]
fn a_library_page_in_a_narrow_pane_never_stacks_its_cover() {
    let _guard = auto_artwork_column();
    let mut app = app_with_layout(View::Queue, "row(70, main, albums)");
    let _ = app.handle_window_resized(1700.0, 1300.0);
    assert!(app.layout_active());

    let chrome = app.library_page_chrome(crate::app_view::LibraryPage::Albums);
    assert!(
        auto_stacks(chrome.pane_width, chrome.pane_height),
        "setup: a view filling a box this tall and narrow stacks its cover"
    );
    assert!(chrome.in_pane);
    assert_eq!(chrome.effective(), chrome.height());
    let rendered = slots(chrome.pane_height, chrome.height());
    assert!(
        slots(chrome.pane_height, chrome.height() + chrome.pane_width) < rendered,
        "setup: a stacked cover would have cost rows"
    );
    assert_eq!(chrome.slot_count(), rendered);
    assert_eq!(app.albums_page.common.slot_list.slot_count, rendered);
}

#[test]
fn the_default_layout_still_stacks_a_cover_in_a_tall_narrow_window() {
    use crate::views::queue::view::{queue_chrome_height, queue_effective_chrome};

    let _guard = auto_artwork_column();
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::Albums;
    app.sync_main_view();
    let _ = app.handle_window_resized(500.0, 1500.0);
    assert!(!app.layout_active());

    let chrome = app.library_page_chrome(crate::app_view::LibraryPage::Albums);
    assert!(!chrome.in_pane);
    assert!(
        chrome.effective() > chrome.height(),
        "the cover is stacked over the list, as it was before the panes"
    );
    assert_eq!(
        app.albums_page.common.slot_list.slot_count,
        chrome.slot_count()
    );

    let inputs = app.queue_chrome_inputs();
    assert!(!inputs.in_pane);
    assert!(queue_effective_chrome(&inputs) > queue_chrome_height(&inputs));
}

#[test]
fn the_editor_open_on_the_default_layout_keeps_the_stacked_cover() {
    let _guard = auto_artwork_column();
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::Albums;
    app.sync_main_view();
    let _ = app.handle_window_resized(500.0, 1500.0);

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    // The grid is drawn, around the one view the window showed anyway.
    assert!(app.layout.editing);
    assert!(app.layout_active());
    assert!(app.view_pane_box(View::Albums).is_some());

    let chrome = app.library_page_chrome(crate::app_view::LibraryPage::Albums);
    assert!(!chrome.in_pane);
    assert!(
        chrome.effective() > chrome.height(),
        "opening the editor must not flip the cover away"
    );
    assert_eq!(
        app.albums_page.common.slot_list.slot_count,
        chrome.slot_count()
    );
}

#[test]
fn a_view_filling_a_window_too_small_for_the_panes_still_stacks_its_cover() {
    let _guard = auto_artwork_column();
    let mut app = app_with_layout(View::Albums, "row(50, main, row(50, queue, artists))");
    assert!(
        app.library_page_chrome(crate::app_view::LibraryPage::Albums)
            .in_pane
    );

    // Three columns need three minimum widths: the focused view has the
    // content area to itself.
    let _ = app.handle_window_resized(380.0, 1300.0);
    assert!(!app.layout_active());

    let chrome = app.library_page_chrome(crate::app_view::LibraryPage::Albums);
    assert!(!chrome.in_pane);
    assert!(chrome.effective() > chrome.height());
    assert_eq!(
        app.albums_page.common.slot_list.slot_count,
        chrome.slot_count()
    );
}

#[test]
fn the_browsing_panel_is_in_a_pane_only_where_the_queue_is() {
    use crate::app_view::LibraryPage;

    let _guard = auto_artwork_column();
    let albums_tab = || {
        Some(BrowsingPanel {
            active_view: BrowsingView::Albums,
        })
    };

    // The classic split view: both halves fill the content area between them.
    let mut classic = test_app();
    classic.screen = crate::Screen::Home;
    classic.current_view = View::Queue;
    classic.sync_main_view();
    classic.browsing_panel = albums_tab();
    let _ = classic.handle_window_resized(1200.0, 1500.0);
    assert!(classic.split_view_active());
    let chrome = classic.library_page_chrome(LibraryPage::Albums);
    assert!(chrome.pane_width < classic.full_content_box().width);
    assert!(!chrome.in_pane);
    assert!(
        chrome.effective() > chrome.height(),
        "setup: the classic split view's tall, narrow library half stacks its cover"
    );
    assert_eq!(
        classic.albums_page.common.slot_list.slot_count,
        chrome.slot_count()
    );
    assert!(!classic.queue_chrome_inputs().in_pane);

    // The same split inside the queue's pane of a custom layout.
    let mut app = app_with_layout(View::Harbour, "row(50, main, queue)");
    app.browsing_panel = albums_tab();
    let _ = app.handle_window_resized(2400.0, 1500.0);
    assert!(app.layout_active());
    assert!(app.split_view_active());
    let chrome = app.library_page_chrome(LibraryPage::Albums);
    assert!(chrome.pane_width < app.view_box(View::Queue).width);
    assert!(
        auto_stacks(chrome.pane_width, chrome.pane_height),
        "setup: a view filling a box this tall and narrow stacks its cover"
    );
    assert!(chrome.in_pane);
    assert_eq!(chrome.effective(), chrome.height());
    assert_eq!(
        app.albums_page.common.slot_list.slot_count,
        chrome.slot_count()
    );
    assert!(app.queue_chrome_inputs().in_pane);
}

// ============================================================================
// Editing
// ============================================================================

#[test]
fn a_split_adds_an_empty_pane() {
    let mut app = test_app();
    let main = pane(&app, PanelKind::Main);

    let _ = app.update(Message::Layout(LayoutMessage::Split(main, SplitAxis::Row)));

    assert_eq!(app.layout.layout().to_spec(), "row(50, main, empty)");
    assert!(app.layout_active());
    assert_eq!(app.settings.pane_layout, "row(50, main, empty)");
}

#[test]
fn the_docked_player_bars_handle_splits_it_into_a_pane() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "empty");
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(matches!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Window(ChromeEdge::Bottom)
    ));
    let bar = bar_height(Chrome::PlayerBar);

    let _ = app.update(Message::Layout(LayoutMessage::SplitPlayerBar(
        SplitAxis::Row,
    )));

    // The bar is a pane now, along the edge it was docked on and as high
    // as it was, with an empty pane to its right.
    assert_eq!(
        app.settings.pane_layout,
        format!("col(-{bar}px, empty, row(50, player-bar, empty))")
    );
    assert!(matches!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Panel(_)
    ));
    assert!(app.layout.editing);

    // It has its pane's title bar from here on: there is no docked bar
    // left to split.
    let spec = app.settings.pane_layout.clone();
    let _ = app.update(Message::Layout(LayoutMessage::SplitPlayerBar(
        SplitAxis::Column,
    )));
    assert_eq!(app.settings.pane_layout, spec);
}

#[test]
fn the_player_bar_is_not_split_into_a_full_layout() {
    use nokkvi_data::types::pane_layout::MAX_PANES;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // Eleven panels: the bar's pane and the empty one would make thirteen.
    let mut app = wide_app_with_layout(
        View::Albums,
        "row(50, col(50, main, tabs(queue, artists, songs, genres, playlists)), \
         col(50, tabs(now-playing, lyrics, visualizer), tabs(track-info, radios)))",
    );
    assert_eq!(app.layout.layout().leaves().len(), MAX_PANES - 1);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let (spec, toasts) = spec_and_toasts(&app);

    let _ = app.update(Message::Layout(LayoutMessage::SplitPlayerBar(
        SplitAxis::Row,
    )));
    assert_eq!(spec_and_toasts(&app), (spec, toasts + 1));
}

#[test]
fn the_editors_banner_hides_the_navigation_and_brings_it_back() {
    use nokkvi_data::types::player_settings::NavLayout;

    use crate::update::pane_settings::{PaneSetting, PaneSettingValue};
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let before = crate::theme::nav_layout();
    crate::theme::set_nav_layout(NavLayout::Top);
    let app = app_with_layout(View::Albums, "empty");

    // The banner lists the Settings row's own choices, the one in force
    // lit, and each sends the row's own write (which needs a session, so
    // the write itself is the Settings view's to test).
    let choices = |app: &crate::Nokkvi| -> Vec<(&'static str, bool)> {
        app.editor_nav_choices()
            .into_iter()
            .map(|(label, lit, message)| {
                assert!(matches!(
                    message,
                    Message::Layout(LayoutMessage::SetPaneSetting(
                        PaneSetting::NavLayout,
                        PaneSettingValue::Choice(sent),
                    )) if sent == label
                ));
                (label, lit)
            })
            .collect()
    };
    assert_eq!(
        choices(&app),
        [("Top", true), ("Side", false), ("None", false)]
    );
    assert_eq!(
        crate::Nokkvi::pane_setting_choices(PaneSetting::NavLayout),
        NavLayout::LABELS
    );

    // Hidden, None is the lit one: where the navigation comes back from.
    crate::theme::set_nav_layout(NavLayout::None);
    assert_eq!(
        choices(&app),
        [("Top", false), ("Side", false), ("None", true)]
    );

    crate::theme::set_nav_layout(before);
}

#[test]
fn a_panel_goes_into_an_empty_pane() {
    let mut app = app_with_layout(View::Songs, "row(50, main, empty)");
    let empty = pane(&app, PanelKind::Empty);

    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(empty, QUEUE)));

    assert_eq!(app.layout.layout().to_spec(), "row(50, main, queue)");
    assert!(app.view_on_screen(View::Queue));
    assert_eq!(app.current_view, View::Songs);
}

#[test]
fn pinning_the_view_the_main_pane_shows_gives_the_main_pane_another() {
    let mut app = app_with_layout(View::Albums, "row(50, main, empty)");
    let empty = pane(&app, PanelKind::Empty);

    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(empty, ALBUMS)));

    // The keyboard follows the view into its own pane.
    assert_eq!(app.current_view, View::Albums);
    assert_eq!(app.focused_pane(), Some(pane(&app, ALBUMS)));
    assert_eq!(app.layout.main_view, View::Harbour);
}

#[test]
fn a_panel_already_in_the_layout_is_refused_with_a_toast() {
    let mut app = app_with_layout(View::Albums, "row(50, main, row(50, queue, empty))");
    let empty = pane(&app, PanelKind::Empty);
    let toasts = app.toast.toasts.len();

    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(empty, QUEUE)));

    assert_eq!(
        app.layout.layout().to_spec(),
        "row(50, main, row(50, queue, empty))"
    );
    assert_eq!(app.toast.toasts.len(), toasts + 1);
}

#[test]
fn closing_a_pane_gives_its_room_to_the_neighbour() {
    let mut app = app_with_layout(View::Albums, "row(50, main, col(50, now-playing, queue))");

    let now_playing = pane(&app, PanelKind::NowPlaying);
    let _ = app.update(Message::Layout(LayoutMessage::Close(now_playing)));
    assert_eq!(app.layout.layout().to_spec(), "row(50, main, queue)");

    let queue = pane(&app, QUEUE);
    let _ = app.update(Message::Layout(LayoutMessage::Close(queue)));
    assert!(app.layout.layout().is_default());
    assert!(!app.layout_active());
    assert_eq!(app.settings.pane_layout, "");
}

#[test]
fn closing_the_focused_pane_hands_the_keyboard_to_the_main_view() {
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let _ = app.handle_switch_view(View::Queue);
    assert_eq!(app.current_view, View::Queue);

    let queue = pane(&app, QUEUE);
    let _ = app.update(Message::Layout(LayoutMessage::Close(queue)));

    // Not the closed view: the main pane keeps what it showed.
    assert_eq!(app.current_view, View::Albums);
    assert_eq!(app.layout.main_view, View::Albums);
}

#[test]
fn the_main_panes_panel_is_replaced_like_any_other() {
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let main = pane(&app, PanelKind::Main);

    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(
        main,
        PanelKind::NowPlaying,
    )));

    assert_eq!(app.layout.layout().to_spec(), "row(50, now-playing, queue)");
    assert!(!app.layout.has_main());
    // The keyboard goes to the list that is still drawn.
    assert_eq!(app.current_view, View::Queue);
    assert!(app.view_on_screen(View::Queue));
    assert!(!app.view_on_screen(View::Albums));
}

#[test]
fn closing_the_main_pane_hands_the_nav_to_a_pinned_views_pane() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, col(60, queue, now-playing))");

    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(
        &app,
        PanelKind::Main,
    ))));

    // The queue's pane is the main pane now, and still shows the queue.
    assert_eq!(app.settings.pane_layout, "col(60, main, now-playing)");
    assert_eq!(app.layout.main_view, View::Queue);
    assert_eq!(app.current_view, View::Queue);
    assert!(app.view_on_screen(View::Queue));
    assert!(!app.view_on_screen(View::Albums));
    assert!(!app.layout.is_pinned(View::Queue));
    // The nav drives it like any main pane.
    let _ = app.handle_switch_view(View::Artists);
    assert_eq!(app.layout.main_view, View::Artists);
    assert!(!app.view_on_screen(View::Queue));
}

#[test]
fn closing_the_main_pane_picks_the_largest_views_pane_and_keeps_the_keyboard() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // Songs has the larger pane; the keyboard is on the queue.
    let mut app = app_with_layout(View::Albums, "row(30, main, row(30, queue, songs))");
    let _ = app.handle_switch_view(View::Queue);
    assert_eq!(app.current_view, View::Queue);

    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(
        &app,
        PanelKind::Main,
    ))));

    assert_eq!(app.settings.pane_layout, "row(30, queue, main)");
    assert_eq!(app.layout.main_view, View::Songs);
    assert_eq!(app.current_view, View::Queue, "the queue stayed on screen");
}

#[test]
fn closing_the_main_pane_moves_the_heirs_bar_and_sends_its_own_home() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(
        View::Albums,
        "row(50, over(main, nav), under(queue, player-bar))",
    );

    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(
        &app,
        PanelKind::Main,
    ))));

    // One pane is left: the bar that was on the queue's is on the window's
    // edge it always was on, and the nav that was on the closed pane too.
    assert_eq!(app.settings.pane_layout, "");
    assert!(app.layout.chrome.is_default());
    assert_eq!(app.layout.main_view, View::Queue);

    // With another pane left, the heir's bar stays on the heir.
    let mut app = app_with_layout(
        View::Albums,
        "row(50, over(main, nav), col(60, under(queue, player-bar), now-playing))",
    );
    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(
        &app,
        PanelKind::Main,
    ))));
    assert_eq!(
        app.settings.pane_layout,
        "col(60, under(main, player-bar), now-playing)"
    );
}

#[test]
fn the_main_pane_closes_like_any_other_when_no_pane_could_take_the_nav() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // No pinned view at all, then one only behind a tab.
    for (spec, left) in [
        (
            "row(50, main, col(50, now-playing, lyrics))",
            "col(50, now-playing, lyrics)",
        ),
        ("row(50, main, tabs(lyrics, queue))", "tabs(lyrics, queue)"),
    ] {
        let mut app = app_with_layout(View::Albums, spec);
        let toasts = app.toast.toasts.len();
        let _ = app.update(Message::Layout(LayoutMessage::Close(pane(
            &app,
            PanelKind::Main,
        ))));
        assert_eq!(app.layout.layout().to_spec(), left);
        assert_eq!(app.toast.toasts.len(), toasts, "{spec}");
        // The panes are still what is drawn, with no view among them.
        assert!(app.layout_active(), "{spec}");
        assert!(app.views_on_screen().is_empty(), "{spec}");
    }
}

#[test]
fn a_preset_replaces_the_layout_and_classic_clears_it() {
    let mut app = test_app();
    app.current_view = View::Albums;

    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("stack")));
    assert_eq!(
        app.settings.pane_layout,
        "row(60, main, col(50, now-playing, queue))"
    );
    assert!(app.now_playing_panel_on_screen());

    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("classic")));
    assert_eq!(app.settings.pane_layout, "");
    assert!(!app.layout_active());
}

#[test]
fn the_editor_opens_over_the_default_layout_and_from_settings() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::Albums;
    app.sync_main_view();
    let _ = app.handle_switch_view(View::Settings);

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));

    // Settings closed first: the panes are behind it.
    assert!(app.layout.editing);
    assert_eq!(app.current_view, View::Albums);
    // The one pane renders through the grid, so it shows its title bar.
    assert!(app.layout_active());
}

#[test]
fn the_playlist_editor_keeps_the_layout_editor_closed() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::PlaylistEditor;

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));

    assert!(!app.layout.editing);
}

#[test]
fn escape_leaves_the_layout_editor_before_it_touches_the_view() {
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    app.albums_page.common.search_query = "blue".to_string();
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(app.layout.editing);

    let _ = app.handle_clear_search();

    assert!(!app.layout.editing);
    assert_eq!(app.albums_page.common.search_query, "blue");
}

#[test]
fn the_login_screen_keeps_the_layout_editor_closed() {
    let mut app = test_app();
    assert_eq!(app.screen, crate::Screen::Login);

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));

    assert!(!app.layout.editing);
}

#[test]
fn a_carried_pane_is_remembered_until_it_lands() {
    use iced::widget::pane_grid::{DragEvent, Region, Target};

    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let queue = pane(&app, QUEUE);
    let main = pane(&app, PanelKind::Main);

    let _ = app.update(Message::Layout(LayoutMessage::Dragged(DragEvent::Picked {
        pane: queue,
    })));
    assert_eq!(app.layout.dragging, Some(queue));
    let _ = app.update(Message::Layout(LayoutMessage::Dragged(
        DragEvent::Canceled { pane: queue },
    )));
    assert_eq!(app.layout.dragging, None);

    // Dropped on the main pane's left edge: the queue moves to its left.
    let _ = app.update(Message::Layout(LayoutMessage::Dragged(DragEvent::Picked {
        pane: queue,
    })));
    let _ = app.update(Message::Layout(LayoutMessage::Dragged(
        DragEvent::Dropped {
            pane: queue,
            target: Target::Pane(main, Region::Edge(iced::widget::pane_grid::Edge::Left)),
        },
    )));
    assert_eq!(app.layout.dragging, None);
    assert_eq!(app.layout.layout().to_spec(), "row(50, queue, main)");
    assert_eq!(app.settings.pane_layout, "row(50, queue, main)");
}

#[test]
fn a_divider_drag_is_saved_once_it_rests() {
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let split = *app.layout.grid.layout().splits().next().expect("one split");

    let _ = app.update(Message::Layout(LayoutMessage::Resized(ResizeEvent {
        split,
        ratio: 0.7,
    })));
    // Shown at once, saved only when the drag rests.
    assert_eq!(app.layout.layout().to_spec(), "row(70, main, queue)");
    assert_eq!(app.settings.pane_layout, "row(50, main, queue)");

    // A timer from an earlier step of the same drag saves nothing.
    let stale = app.layout.resize_generation.wrapping_sub(1);
    let _ = app.update(Message::Layout(LayoutMessage::ResizeSettled(stale)));
    assert_eq!(app.settings.pane_layout, "row(50, main, queue)");

    let latest = app.layout.resize_generation;
    let _ = app.update(Message::Layout(LayoutMessage::ResizeSettled(latest)));
    assert_eq!(app.settings.pane_layout, "row(70, main, queue)");
}

// ============================================================================
// Lock Pane Sizes
// ============================================================================

#[test]
fn the_gaps_between_panes_drag_at_any_time_by_default() {
    let app = app_with_layout(View::Albums, "row(50, main, queue)");
    assert!(!app.settings.lock_pane_sizes, "the lock ships off");
    assert!(!nokkvi_data::types::settings::PersistedPlayerSettings::default().lock_pane_sizes);
    assert!(app.pane_gaps_resize());
}

#[test]
fn locked_pane_sizes_move_only_in_the_layout_editor() {
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let split = *app.layout.grid.layout().splits().next().expect("one split");
    let drag = |app: &mut crate::Nokkvi, ratio: f32| {
        let _ = app.update(Message::Layout(LayoutMessage::Resized(ResizeEvent {
            split,
            ratio,
        })));
    };
    app.settings.lock_pane_sizes = true;

    // The editor closed: the gap is not a handle, and a resize that arrives
    // anyway (one already on its way when the lock went on) moves nothing
    // and arms no save.
    assert!(!app.pane_gaps_resize());
    let generation = app.layout.resize_generation;
    drag(&mut app, 0.7);
    assert_eq!(app.layout.layout().to_spec(), "row(50, main, queue)");
    assert_eq!(app.layout.split_ratio(split), Some(0.5));
    assert_eq!(app.layout.resize_generation, generation);

    // The editor open: the gaps resize as ever.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(app.layout.editing);
    assert!(app.pane_gaps_resize());
    drag(&mut app, 0.7);
    assert_eq!(app.layout.layout().to_spec(), "row(70, main, queue)");

    // Done: the panes keep the sizes the editor gave them.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(!app.layout.editing);
    assert!(!app.pane_gaps_resize());
    drag(&mut app, 0.3);
    assert_eq!(app.layout.layout().to_spec(), "row(70, main, queue)");

    // The lock off again: back to dragging at any time.
    app.settings.lock_pane_sizes = false;
    assert!(app.pane_gaps_resize());
    drag(&mut app, 0.3);
    assert_eq!(app.layout.layout().to_spec(), "row(30, main, queue)");
}

#[test]
fn a_carried_pane_is_let_go_when_its_grid_leaves_the_screen() {
    use iced::widget::pane_grid::DragEvent;

    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let queue = pane(&app, QUEUE);
    let _ = app.update(Message::Layout(LayoutMessage::Dragged(DragEvent::Picked {
        pane: queue,
    })));
    assert_eq!(app.layout.dragging, Some(queue));

    // Settings takes the content area mid-drag: the release never reaches
    // the grid, and the pane must not come back as a slab.
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Settings),
    ));

    assert_eq!(app.layout.dragging, None);
}

#[test]
fn the_editor_does_not_open_behind_the_playlist_editor_from_settings() {
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    // Settings opened over the playlist editor goes back to it.
    app.current_view = View::Settings;
    app.pre_settings_view = View::PlaylistEditor;
    app.playlist_editor = Some(crate::state::PlaylistEditorState::new(
        nokkvi_data::types::playlist_edit::PlaylistEditState::new(
            "p1".to_string(),
            "Mix".to_string(),
            String::new(),
            false,
            Vec::new(),
        ),
    ));

    let _ = app.open_layout_editor();

    assert_eq!(app.current_view, View::PlaylistEditor);
    assert!(!app.layout.editing);
}

// ============================================================================
// The saved layout
// ============================================================================

#[test]
fn a_loaded_layout_rebuilds_the_panes_only_when_it_is_news() {
    let mut app = test_app();
    app.current_view = View::Albums;

    let _ = load_layout(&mut app, "row(60, main, queue)");
    assert_eq!(app.layout.layout().to_spec(), "row(60, main, queue)");

    // The editor makes another layout; a load still carrying the old value
    // (read before the save landed) must not put the old panes back.
    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("stack")));
    let _ = load_layout(&mut app, "row(60, main, queue)");
    assert_eq!(
        app.layout.layout().to_spec(),
        "row(60, main, col(50, now-playing, queue))"
    );

    // The echo of the editor's own save changes nothing either.
    let _ = load_layout(&mut app, "row(60, main, col(50, now-playing, queue))");
    assert_eq!(
        app.layout.layout().to_spec(),
        "row(60, main, col(50, now-playing, queue))"
    );

    // A hand edit is news.
    let _ = load_layout(&mut app, "col(30, albums, main)");
    assert_eq!(app.layout.layout().to_spec(), "col(30, albums, main)");
    // Albums got its own pane, so the main pane moved off it.
    assert_eq!(app.layout.main_view, View::Harbour);
}

#[test]
fn a_hand_edit_back_to_the_replaced_layout_applies_once_the_save_has_settled() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::Albums;
    let _ = load_layout(&mut app, "row(60, main, queue)");
    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("stack")));

    // Moments after the save, the replaced value is a load older than it.
    let _ = load_layout(&mut app, "row(60, main, queue)");
    assert!(app.now_playing_panel_on_screen());

    // Later it can only be the user's own edit of config.toml.
    let (replaced, at) = app.layout.superseded.clone().expect("a save was made");
    app.layout.superseded = Some((replaced, at - crate::state::STALE_LOAD_WINDOW * 2));
    let _ = load_layout(&mut app, "row(60, main, queue)");
    assert_eq!(app.layout.layout().to_spec(), "row(60, main, queue)");
}

#[test]
fn a_save_is_measured_against_the_store_not_against_a_stale_load() {
    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("stack")));
    // A settings load older than that save replaces `settings` wholesale.
    app.settings.pane_layout = "row(60, main, queue)".to_string();

    // Going back to the older layout is a real change against the store,
    // though `settings.pane_layout` already reads like it.
    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("queue-side")));
    let _ = app.apply_pane_layout(&PaneLayout::parse("row(60, main, queue)").unwrap());

    assert_eq!(app.layout.saved_spec, "row(60, main, queue)");
    assert_eq!(app.settings.pane_layout, "row(60, main, queue)");
}

#[test]
fn a_saved_layout_that_cannot_be_read_keeps_the_panes() {
    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    let toasts = app.toast.toasts.len();

    let _ = load_layout(&mut app, "row(60, main, sidebar)");

    assert_eq!(app.layout.layout().to_spec(), "row(60, main, queue)");
    assert_eq!(app.toast.toasts.len(), toasts + 1);
}

// ============================================================================
// What follows "on screen" instead of "current"
// ============================================================================

#[test]
fn lyrics_have_a_surface_while_the_queues_panel_or_now_playing_is_on_screen() {
    let mut app = test_app();
    app.current_view = View::Albums;
    assert!(!app.lyrics_surface_visible());

    // The queue filling the content area has its artwork panel, where the
    // sheet draws.
    app.current_view = View::Queue;
    assert!(app.lyrics_surface_visible());

    let mut app = app_with_layout(View::Albums, "row(60, main, now-playing)");
    assert!(app.lyrics_surface_visible());

    // Behind Settings the panes are off screen.
    let _ = app.handle_switch_view(View::Settings);
    assert!(!app.lyrics_surface_visible());
}

#[test]
fn a_queue_in_a_pane_of_a_layout_is_the_list_alone() {
    use crate::update::layout::OverCoverHost;
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();

    // Pinned or in the main pane, a queue beside other panes is the list:
    // the cover, the lyrics and the visualizer are panels of their own to
    // put beside it.
    for (view, spec) in [
        (View::Albums, "row(60, main, queue)"),
        (View::Queue, "row(60, main, albums)"),
        (View::Queue, "col(10, navigation, main)"),
        // A tab that is not up is sized for the pane it would come up in.
        (View::Albums, "row(60, main, tabs(*lyrics, queue))"),
    ] {
        let app = app_with_layout(view, spec);
        assert!(!app.queue_chrome_inputs().show_artwork, "{spec}");
    }
    let app = app_with_layout(View::Queue, "row(60, main, albums)");
    assert!(!app.lyrics_surface_visible());
    // So Radios, further down the list of hosts, keeps its visualizer.
    let app = app_with_layout(View::Queue, "row(50, main, radios)");
    assert!(app.over_cover_yields(OverCoverHost::Queue));
    assert!(!app.over_cover_yields(OverCoverHost::Radios));

    // Where the queue fills the content area it is the whole view, panel
    // and all: the default layout, the only pane of a layout, and the
    // focused view of a window too small for the panes.
    let mut app = test_app();
    app.current_view = View::Queue;
    assert!(app.queue_chrome_inputs().show_artwork);
    assert!(app.lyrics_surface_visible());
    let app = app_with_layout(View::Queue, "queue");
    assert!(app.queue_chrome_inputs().show_artwork);
    let mut app = app_with_layout(View::Queue, "row(60, main, queue)");
    let _ = app.handle_window_resized(260.0, 900.0);
    assert!(!app.layout_active());
    assert!(app.queue_chrome_inputs().show_artwork);
    assert!(app.lyrics_surface_visible());
}

#[test]
fn the_queues_panel_coming_up_under_a_queue_that_stayed_on_screen_asks_for_the_lyrics() {
    use nokkvi_data::types::player_settings::LyricsMode;

    // A queue in a pane is no lyrics surface: a song that changes there
    // resolves nothing.
    let mut app = app_with_layout(View::Queue, "row(50, main, queue)");
    app.settings.lyrics_mode = LyricsMode::On;
    app.scrobble.tracked_song_id = Some("s1".to_string());
    assert_eq!(app.current_view, View::Queue);
    assert!(!app.on_screen().queue_panel);
    let asked = app.lyrics.load_epoch.current();

    // The window shrinks under the panes: the queue fills it, with its
    // artwork panel. No view came on screen, yet the sheet is asked for.
    let _ = app.update(Message::WindowResized(260.0, 900.0));
    assert!(!app.layout_active());
    assert!(app.on_screen().queue_panel);
    assert!(app.lyrics.load_epoch.current() > asked);

    // The other pane closing leaves the queue the only pane: the same.
    let mut app = app_with_layout(View::Queue, "row(50, now-playing, queue)");
    app.settings.lyrics_mode = LyricsMode::On;
    app.scrobble.tracked_song_id = Some("s1".to_string());
    let asked = app.lyrics.load_epoch.current();
    let cover = pane(&app, PanelKind::NowPlaying);
    let _ = app.update(Message::Layout(LayoutMessage::Close(cover)));
    assert!(app.on_screen().queue_panel);
    assert!(app.lyrics.load_epoch.current() > asked);
}

/// Puts the shipped look back over the theme's globals when a test that ran a
/// settings load ends (the load writes every look flag).
struct ShippedLook;

impl Drop for ShippedLook {
    fn drop(&mut self) {
        crate::theme::apply_settings_look(&nokkvi_data::services::settings::startup_live_settings(
            None,
        ));
        crate::theme::set_nav_in_pane(false);
    }
}

#[test]
fn a_settings_load_that_makes_the_panes_fit_loads_the_panes_it_uncovered() {
    use nokkvi_data::types::player_settings::NavLayout;

    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _look = ShippedLook;
    crate::theme::apply_settings_look(&nokkvi_data::services::settings::startup_live_settings(
        None,
    ));
    assert_eq!(crate::theme::nav_layout(), NavLayout::Top);
    let mut app = app_with_layout(View::Queue, "col(50, main, harbour)");
    app.start_view_applied = true;
    // The tallest window the panes don't fit under the top bar: without it
    // they do.
    let mut height = 900.0;
    while {
        let _ = app.update(Message::WindowResized(1200.0, height));
        app.layout_active()
    } {
        height -= 1.0;
    }
    let mut loaded = app.settings.clone();
    loaded.nav_layout = NavLayout::None;
    let asked = app.harbour.shelves_generation.current();

    // config.toml drops the top bar: the panes fit, and the Harbour pane
    // that came on screen loads its shelves.
    let _ = app.update(Message::Playback(
        crate::app_message::PlaybackMessage::PlayerSettingsLoaded(Box::new(loaded)),
    ));
    assert!(app.layout_active());
    assert!(app.view_on_screen(View::Harbour));
    assert!(app.harbour.shelves_generation.current() > asked);
}

#[test]
fn opening_the_layout_editor_over_panes_the_window_has_no_room_for_loads_them() {
    let mut app = app_with_layout(View::Queue, "row(50, main, harbour)");
    let _ = app.update(Message::WindowResized(200.0, 600.0));
    assert!(!app.layout_active());
    let asked = app.harbour.shelves_generation.current();

    // The editor always draws the grid, so the Harbour pane comes on screen.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(app.layout.editing);
    assert!(app.view_on_screen(View::Harbour));
    assert!(app.harbour.shelves_generation.current() > asked);
}

#[test]
fn the_library_browser_opened_over_a_narrow_queue_pane_asks_for_the_lyrics() {
    use nokkvi_data::types::player_settings::LyricsMode;

    // The queue's pane is too narrow to split, so the split view takes the
    // whole content area: the queue fills it, with its artwork panel.
    let mut app = app_with_layout(View::Queue, "row(60, main, queue)");
    app.settings.lyrics_mode = LyricsMode::On;
    app.scrobble.tracked_song_id = Some("s1".to_string());
    let _ = app.update(Message::Layout(LayoutMessage::PaneClicked(pane(
        &app, QUEUE,
    ))));
    assert_eq!(app.current_view, View::Queue);
    assert!(!app.on_screen().queue_panel);
    let asked = app.lyrics.load_epoch.current();

    let _ = app.update(Message::SplitView(
        crate::app_message::SplitViewMessage::ToggleBrowsingPanel,
    ));
    assert!(app.split_zoomed());
    assert!(app.on_screen().queue_panel);
    assert!(app.lyrics.load_epoch.current() > asked);
}

#[test]
fn what_is_on_screen_is_compared_once_against_the_last_message() {
    use crate::state::{OnScreen, ScreenChange};

    let shown = |views: &[View], playing: &[PanelKind], queue_panel, lyrics| OnScreen {
        views: views.to_vec(),
        playing_panels: playing.to_vec(),
        queue_panel,
        lyrics_drawn: lyrics,
        browsing_tab: None,
    };
    let before = shown(&[View::Albums, View::Queue], &[], false, false);
    assert!(before.change_to(&before).is_quiet());
    // Songs came and Albums left; the queue stayed.
    let now = shown(
        &[View::Songs, View::Queue],
        &[PanelKind::Lyrics],
        false,
        true,
    );
    assert_eq!(
        before.change_to(&now),
        ScreenChange {
            came: vec![View::Songs],
            left: true,
            playing_panel: true,
            queue_panel: false,
            lyrics: true,
        }
    );
    // Only what appeared counts: a panel or the lyrics going is no news.
    let change = now.change_to(&before);
    assert_eq!(change.came, vec![View::Albums]);
    assert!(change.left);
    assert!(!change.playing_panel && !change.lyrics);
    // The queue's panel coming up under a queue that stayed.
    let change = before.change_to(&shown(&[View::Albums, View::Queue], &[], true, true));
    assert!(change.came.is_empty() && !change.left);
    assert!(change.queue_panel && change.lyrics);
}

#[test]
fn a_switch_enters_its_view_once() {
    // Harbour re-rolls its shelves on every entry. Each load below answers
    // at once (`shelves_loading` put back), so a second entry would show.
    let mut app = home_app();
    settle(&mut app);
    let asked = app.harbour.shelves_generation.current();

    // The switch enters the view it brings on screen; the settle after it
    // does not enter it again.
    let _ = app.handle_switch_view(View::Harbour);
    app.harbour.shelves_loading = false;
    settle(&mut app);
    assert_eq!(app.harbour.shelves_generation.current(), asked + 1);

    // A switch to a view on screen in a pane enters it on purpose (the
    // pane re-rolls), once.
    let mut app = app_with_layout(View::Queue, "row(50, main, harbour)");
    let asked = app.harbour.shelves_generation.current();
    let _ = app.handle_switch_view(View::Harbour);
    app.harbour.shelves_loading = false;
    settle(&mut app);
    assert_eq!(app.harbour.shelves_generation.current(), asked + 1);
}

#[test]
fn a_sessions_first_settle_only_records_what_is_on_screen() {
    let mut app = app_with_layout(View::Queue, "row(50, main, harbour)");
    // As after a login: nothing on record.
    app.layout.shown = None;
    let asked = app.harbour.shelves_generation.current();
    settle(&mut app);
    assert_eq!(app.harbour.shelves_generation.current(), asked);
    assert!(app.layout.shown.is_some());
    // Off the home screen nothing is drawn, and nothing stays on record.
    app.screen = crate::Screen::Login;
    settle(&mut app);
    assert!(app.layout.shown.is_none());
}

#[test]
fn a_session_start_loads_every_pane_but_the_start_view() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _look = ShippedLook;
    let start = |start_view: &str, spec: &str| {
        let mut app = home_app();
        settle(&mut app);
        let mut loaded = app.settings.clone();
        loaded.start_view = start_view.to_string();
        loaded.pane_layout = spec.to_string();
        let asked = app.harbour.shelves_generation.current();
        let _ = app.update(Message::Playback(
            crate::app_message::PlaybackMessage::PlayerSettingsLoaded(Box::new(loaded)),
        ));
        assert!(app.view_on_screen(View::Harbour));
        app.harbour.shelves_generation.current() - asked
    };
    // A pane of the restored layout loads in the settle after the load.
    assert_eq!(start("Queue", "row(50, main, harbour)"), 1);
    // The start view loads by its own path (a `LoadHarbour` message), not
    // a second time in the settle.
    assert_eq!(start("Harbour", ""), 0);
}

#[test]
fn entering_theater_mode_asks_for_the_lyrics_once() {
    use nokkvi_data::types::player_settings::LyricsMode;

    // Albums is no lyrics surface; Theater Mode is, and asks itself.
    let mut app = home_app();
    app.current_view = View::Albums;
    app.settings.lyrics_mode = LyricsMode::On;
    app.scrobble.tracked_song_id = Some("s1".to_string());
    settle(&mut app);
    let asked = app.lyrics.load_epoch.current();

    let _ = app.update(Message::Theater(crate::app_message::TheaterMessage::Toggle));
    assert!(app.theater.active);
    assert_eq!(app.lyrics.load_epoch.current(), asked + 1);
}

#[test]
fn a_view_with_no_pane_takes_the_largest_view_pane_of_a_layout_without_a_main_pane() {
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    // The owner's layout, 2026-12-05: a Navigation pane over the queue,
    // the docked navigation hidden. A tab of that pane used to open its
    // view over the panes, the Navigation pane included.
    let mut app = app_with_layout(View::Queue, "col(10, navigation, queue)");
    assert_eq!(app.current_view, View::Queue);

    let _ = app.handle_switch_view(View::Artists);

    // The queue's pane is the main pane now, showing the view asked for,
    // and every other pane is where it was.
    assert_eq!(app.settings.pane_layout, "col(10, navigation, main)");
    assert_eq!(app.layout.main_view, View::Artists);
    assert_eq!(app.current_view, View::Artists);
    assert!(app.layout_active());
    assert!(!app.main_view_zoomed());
    assert_eq!(app.views_on_screen(), vec![View::Artists]);
    assert!(app.panel_on_screen(PanelKind::Navigation));

    // The queue comes back in that pane like any view.
    let _ = app.handle_switch_view(View::Queue);
    assert_eq!(app.settings.pane_layout, "col(10, navigation, main)");
    assert_eq!(app.views_on_screen(), vec![View::Queue]);
    assert!(app.panel_on_screen(PanelKind::Navigation));
}

#[test]
fn a_play_takes_the_queue_into_a_view_pane_of_a_layout_without_a_main_pane() {
    // Every route to a view with no pane gives the layout its main pane,
    // not only a nav tab: here the switch to the Queue that follows a
    // play. The queue takes the larger view pane, as it takes the main
    // pane of a layout that has one, and the other pane stays.
    let mut app = app_with_layout(View::Artists, "row(30, artists, albums)");

    let _ = app.handle_queue_after_play();

    assert_eq!(app.settings.pane_layout, "row(30, artists, main)");
    assert_eq!(app.views_on_screen(), vec![View::Queue, View::Artists]);
    assert!(!app.main_view_zoomed());
}

#[test]
fn the_largest_view_pane_becomes_the_main_pane_and_keeps_its_bars() {
    // Two views pinned, the player bar docked under the larger one.
    let mut app = app_with_layout(View::Queue, "row(30, queue, under(albums, player-bar))");

    let _ = app.handle_switch_view(View::Genres);

    assert_eq!(
        app.settings.pane_layout,
        "row(30, queue, under(main, player-bar))"
    );
    assert_eq!(app.views_on_screen(), vec![View::Genres, View::Queue]);
    // A view that has its pane still only takes the keyboard.
    let _ = app.handle_switch_view(View::Queue);
    assert_eq!(app.layout.main_view, View::Genres);
    assert_eq!(app.current_view, View::Queue);
}

#[test]
fn one_panel_at_a_time_draws_the_over_cover_visualizer() {
    use crate::update::layout::OverCoverHost;

    // Without panes only one of them is on screen: nobody yields.
    let mut app = test_app();
    app.current_view = View::Radios;
    assert!(!app.over_cover_yields(OverCoverHost::Radios));

    // Now Playing beside Radios: the panel draws it, Radios stands down.
    let app = app_with_layout(View::Radios, "row(60, main, now-playing)");
    assert!(app.over_cover_yields(OverCoverHost::Radios));
    assert!(!app.over_cover_yields(OverCoverHost::NowPlaying));

    // The queue beside Radios is the list alone: Radios draws it.
    let mut app = app_with_layout(View::Queue, "row(50, main, radios)");
    assert!(app.over_cover_yields(OverCoverHost::Queue));
    assert!(!app.over_cover_yields(OverCoverHost::Radios));

    // Theater Mode draws its own panel alone, whatever the panes hold.
    app.theater.active = true;
    assert!(!app.over_cover_yields(OverCoverHost::NowPlaying));
}

// ============================================================================
// The now-playing layers as panels of their own
// ============================================================================

#[test]
fn the_visualizer_panel_takes_the_visualizer_from_every_other_panel() {
    use crate::update::layout::OverCoverHost;

    let app = app_with_layout(
        View::Albums,
        "row(50, main, col(40, now-playing, col(50, visualizer, queue)))",
    );
    assert!(app.visualizer_panel_hosts());
    assert!(!app.over_cover_yields(OverCoverHost::Visualizer));
    assert!(app.over_cover_yields(OverCoverHost::NowPlaying));
    assert!(app.over_cover_yields(OverCoverHost::Queue));

    // Theater Mode covers the panes and draws its own panel alone.
    let mut app = app;
    app.theater.active = true;
    assert!(!app.visualizer_panel_hosts());
    assert!(!app.over_cover_yields(OverCoverHost::NowPlaying));
}

#[test]
fn the_lyrics_panel_takes_the_lyrics_from_now_playing_and_the_queue() {
    use crate::update::layout::LyricsHost;

    // Without panes nobody yields.
    let mut app = test_app();
    app.current_view = View::Queue;
    assert!(!app.lyrics_yields(LyricsHost::Queue));

    // Now Playing beside the queue: the panel has them.
    let app = app_with_layout(View::Albums, "row(50, main, col(50, now-playing, queue))");
    assert!(!app.lyrics_yields(LyricsHost::NowPlaying));
    assert!(app.lyrics_yields(LyricsHost::Queue));

    // A Lyrics panel beside both: it has them.
    let app = app_with_layout(
        View::Albums,
        "row(50, main, col(40, now-playing, col(50, lyrics, queue)))",
    );
    assert!(!app.lyrics_yields(LyricsHost::Lyrics));
    assert!(app.lyrics_yields(LyricsHost::NowPlaying));
    assert!(app.lyrics_yields(LyricsHost::Queue));
    assert!(app.lyrics_surface_visible());
}

#[test]
fn the_lyrics_share_a_surface_with_the_visualizer_only_where_one_panel_draws_both() {
    // Without panes, and in Theater Mode, one panel draws both.
    let mut app = test_app();
    app.current_view = View::Queue;
    assert!(app.lyrics_share_the_visualizer());

    let app = app_with_layout(View::Albums, "row(50, main, now-playing)");
    assert!(app.lyrics_share_the_visualizer());

    // A panel of their own for either keeps MilkDrop off the lyrics.
    let app = app_with_layout(View::Albums, "row(50, main, col(50, now-playing, lyrics))");
    assert!(!app.lyrics_share_the_visualizer());
    let mut app = app_with_layout(
        View::Albums,
        "row(50, main, col(50, now-playing, visualizer))",
    );
    assert!(!app.lyrics_share_the_visualizer());

    app.theater.active = true;
    assert!(app.lyrics_share_the_visualizer());
}

#[test]
fn a_lyrics_panel_alone_is_a_lyrics_surface() {
    let app = app_with_layout(View::Albums, "row(60, main, lyrics)");
    assert!(app.lyrics_surface_visible());
    assert!(!app.now_playing_panel_on_screen());
    // It needs the cover at full size for its frosted backdrop.
    assert!(app.playing_art_panel_on_screen());
}

#[test]
fn the_queue_draws_no_artwork_beside_a_playing_panel() {
    use crate::update::layout::OverCoverHost;

    for spec in [
        "row(50, main, now-playing)",
        "row(50, main, visualizer)",
        "row(50, main, lyrics)",
    ] {
        let app = app_with_layout(View::Queue, spec);
        assert!(!app.queue_chrome_inputs().show_artwork, "{spec}");
    }
    // With no cover of its own the queue hosts no visualizer either: beside
    // Now Playing that panel has it, and beside a Lyrics panel nobody does.
    // Either way the queue draws none (it yields to a panel, or to none).
    let app = app_with_layout(View::Queue, "row(50, main, now-playing)");
    assert!(app.over_cover_yields(OverCoverHost::Queue));
    let app = app_with_layout(View::Queue, "row(50, main, lyrics)");
    assert!(app.over_cover_yields(OverCoverHost::Queue));
}

#[test]
fn each_surface_shows_only_its_own_layers() {
    use crate::update::layout::PlayingSurface;

    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let app = app_with_layout(
        View::Albums,
        "row(50, main, col(30, now-playing, col(50, lyrics, visualizer)))",
    );
    // Now Playing shows the cover (Cover Art is on); the other two never
    // do.
    assert!(!app.playing_cover_hidden(PlayingSurface::NowPlaying));
    assert!(app.playing_cover_hidden(PlayingSurface::Visualizer));
    assert!(app.playing_cover_hidden(PlayingSurface::Lyrics));
    // Nothing plays: no lyrics anywhere, and no picture under the two
    // panels that have no cover.
    assert!(app.playing_lyrics(PlayingSurface::Lyrics).is_none());
    assert!(app.playing_lyrics(PlayingSurface::NowPlaying).is_none());
    assert!(app.playing_lyrics(PlayingSurface::Visualizer).is_none());
    assert!(app.surface_cover(PlayingSurface::Visualizer).is_none());
    assert!(app.surface_cover(PlayingSurface::Lyrics).is_none());
}

#[test]
fn an_empty_visualizer_or_lyrics_pane_says_why() {
    use nokkvi_data::types::player_settings::{LyricsMode, VisualizationMode};

    use crate::update::layout::PlayingSurface;

    let mut app = app_with_layout(View::Albums, "row(50, main, col(50, lyrics, visualizer))");

    app.settings.visualization_mode = VisualizationMode::Off;
    assert_eq!(
        app.playing_panel_hint(PlayingSurface::Visualizer),
        Some("The visualizer is off")
    );
    app.settings.visualization_mode = VisualizationMode::Bars;
    assert_eq!(app.playing_panel_hint(PlayingSurface::Visualizer), None);

    app.settings.lyrics_mode = LyricsMode::Off;
    assert_eq!(
        app.playing_panel_hint(PlayingSurface::Lyrics),
        Some("Lyrics are off")
    );
    app.settings.lyrics_mode = LyricsMode::On;
    assert_eq!(
        app.playing_panel_hint(PlayingSurface::Lyrics),
        Some("Lyrics show while a song plays")
    );
    seed_radio_playback(&mut app);
    assert_eq!(
        app.playing_panel_hint(PlayingSurface::Lyrics),
        Some("Stations have no lyrics")
    );
    // Now Playing never needs one.
    assert_eq!(app.playing_panel_hint(PlayingSurface::NowPlaying), None);
}

#[test]
fn the_stage_layout_gives_each_layer_a_pane() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::Albums;
    let _ = app.handle_window_resized(1600.0, 900.0);

    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("stage")));

    assert!(app.layout_active());
    for kind in [
        PanelKind::NowPlaying,
        PanelKind::Lyrics,
        PanelKind::Visualizer,
    ] {
        assert!(app.panel_on_screen(kind), "{kind:?}");
    }
    assert!(app.view_on_screen(View::Queue));
    assert!(app.visualizer_panel_hosts());
}

#[test]
fn a_find_chain_outlives_a_switch_that_leaves_its_pane_on_screen() {
    let mut app = app_with_layout(View::Harbour, "row(50, main, albums)");
    arm_pending_album(&mut app, "al-1");

    // The main pane moves on; Albums keeps its pane.
    let _ = app.handle_switch_view(View::Artists);
    assert!(app.pending_expand.target.is_some());

    // Its pane closes: the chain has nowhere to land.
    let albums = pane(&app, ALBUMS);
    let _ = app.update(Message::Layout(LayoutMessage::Close(albums)));
    assert!(app.pending_expand.target.is_none());
}

#[test]
fn a_find_chain_still_ends_with_a_switch_away_without_panes() {
    let mut app = home_app();
    app.current_view = View::Albums;
    arm_pending_album(&mut app, "al-1");
    settle(&mut app);

    let _ = app.handle_switch_view(View::Artists);
    settle(&mut app);

    assert!(app.pending_expand.target.is_none());
}

#[test]
fn a_step_in_any_pane_steers_the_big_panel() {
    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    let _ = app.handle_switch_view(View::Queue);

    // The keyboard is on the queue; the pointer can still scroll the albums.
    assert!(app.panel_art_steered(Some(View::Albums)));
    assert!(app.panel_art_steered(Some(View::Queue)));
    assert!(!app.panel_art_steered(Some(View::Artists)));
}

// ============================================================================
// The browsing panel beside the queue
// ============================================================================

#[test]
fn the_split_view_opens_beside_a_pinned_queue() {
    let mut app = wide_app_with_layout(View::Albums, "row(50, main, queue)");
    app.browsing_panel = Some(BrowsingPanel {
        active_view: BrowsingView::Songs,
    });

    // On screen though the keyboard is on the main pane.
    assert!(app.split_view_active());
    assert_eq!(app.current_target_view(), Some(View::Albums));
    // The queue gives the panel part of its own pane.
    assert!(app.queue_pane_width() < app.view_box(View::Queue).width);
}

#[test]
fn the_browsing_panel_leaves_out_a_view_that_has_a_pane() {
    let mut app = wide_app_with_layout(View::Songs, "row(50, main, queue)");
    let _ = app.handle_switch_view(View::Queue);

    // Songs is in the main pane: the panel opens on the next tab it may show.
    let _ = app.handle_toggle_browsing_panel();
    let active = app.browsing_panel.as_ref().map(|panel| panel.active_view);
    assert_eq!(active, Some(BrowsingView::Albums));
    assert!(!app.browsing_tab_allowed(BrowsingView::Songs));
    assert!(app.browsing_tab_allowed(BrowsingView::Similar));

    // A press on the hidden tab's message does nothing.
    let _ = app.update(Message::BrowsingPanel(
        crate::views::BrowsingPanelMessage::SwitchView(BrowsingView::Songs),
    ));
    let active = app.browsing_panel.as_ref().map(|panel| panel.active_view);
    assert_eq!(active, Some(BrowsingView::Albums));
}

#[test]
fn the_browsing_panel_moves_off_a_tab_the_main_pane_opens() {
    let mut app = wide_app_with_layout(View::Harbour, "row(50, main, queue)");
    app.browsing_panel = Some(BrowsingPanel {
        active_view: BrowsingView::Albums,
    });

    let _ = app.handle_switch_view(View::Albums);

    let active = app.browsing_panel.as_ref().map(|panel| panel.active_view);
    assert_eq!(active, Some(BrowsingView::Songs));
}

#[test]
fn the_browsing_panel_moves_off_a_tab_when_the_window_grows_back_to_the_panes() {
    let mut app = wide_app_with_layout(View::Queue, "row(50, main, albums)");
    // Too narrow for two panes: the queue fills the window, and every tab
    // may show.
    let _ = app.update(Message::WindowResized(300.0, 900.0));
    assert!(!app.layout_active());
    app.browsing_panel = Some(BrowsingPanel {
        active_view: BrowsingView::Albums,
    });

    // The window grows back: Albums is in its pane again.
    let _ = app.update(Message::WindowResized(2400.0, 900.0));

    assert!(app.layout_active());
    let active = app.browsing_panel.as_ref().map(|panel| panel.active_view);
    assert_eq!(active, Some(BrowsingView::Songs));
}

#[test]
fn every_tab_shows_without_panes() {
    let mut app = test_app();
    app.current_view = View::Albums;
    for tab in BrowsingView::ALL {
        assert!(app.browsing_tab_allowed(*tab), "{tab:?}");
    }
}

#[test]
fn only_the_panels_own_tab_adds_instead_of_playing() {
    let mut app = wide_app_with_layout(View::Albums, "row(50, main, queue)");
    app.browsing_panel = Some(BrowsingPanel {
        active_view: BrowsingView::Songs,
    });
    assert!(app.split_view_active());

    // Albums is in the main pane beside the split view: Enter there plays.
    assert!(!app.library_play_adds_to_queue(View::Albums));
    assert!(app.library_play_adds_to_queue(View::Songs));
}

#[test]
fn a_jump_lands_in_the_panel_only_from_the_queue_and_onto_a_free_tab() {
    let mut app = wide_app_with_layout(View::Albums, "row(50, main, queue)");
    app.browsing_panel = Some(BrowsingPanel {
        active_view: BrowsingView::Songs,
    });

    // The keyboard is on the main pane: a jump from there is a view switch.
    assert!(!app.jump_lands_in_browsing_pane(View::Artists));

    let _ = app.handle_switch_view(View::Queue);
    assert!(app.jump_lands_in_browsing_pane(View::Artists));
    // Albums has the main pane, so a jump to it goes there.
    assert!(!app.jump_lands_in_browsing_pane(View::Albums));
}

#[test]
fn a_narrow_queue_pane_opens_the_split_view_over_the_panes() {
    // 1200 px wide: the queue's half is far under what the split needs.
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let _ = app.handle_switch_view(View::Queue);
    assert!(!app.queue_pane_fits_split());

    let _ = app.handle_toggle_browsing_panel();

    // The split view has the whole content area, as it has without panes.
    assert!(app.split_zoomed());
    assert!(!app.layout_active());
    assert!(app.split_view_active());
    assert_eq!(app.view_box(View::Queue), app.full_content_box());
    // No pane is drawn, so every tab may show.
    assert!(app.browsing_tab_allowed(BrowsingView::Albums));

    // Closing it brings the panes back.
    let _ = app.handle_toggle_browsing_panel();
    assert!(app.layout_active());
    assert!(!app.split_view_active());
}

#[test]
fn the_zoomed_split_view_closes_when_the_keyboard_leaves_the_queue() {
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let _ = app.handle_switch_view(View::Queue);
    let _ = app.handle_toggle_browsing_panel();
    assert!(app.split_zoomed());

    let _ = app.handle_switch_view(View::Albums);

    // The panes are back and the panel is gone: a click on the queue's pane
    // must not throw the full-size split view up again.
    assert!(app.browsing_panel.is_none());
    assert!(app.layout_active());
    let _ = app.handle_switch_view(View::Queue);
    assert!(app.layout_active());
}

#[test]
fn a_narrow_queue_pane_draws_the_queue_alone_while_another_pane_has_the_keyboard() {
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    // A panel left open (a session-long toggle) with the keyboard elsewhere.
    app.browsing_panel = Some(BrowsingPanel {
        active_view: BrowsingView::Songs,
    });

    assert!(app.layout_active());
    assert!(!app.split_view_active());
    assert_eq!(app.queue_pane_width(), app.view_box(View::Queue).width);
}

#[test]
fn the_layout_editor_closes_a_zoomed_split_view() {
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let _ = app.handle_switch_view(View::Queue);
    let _ = app.handle_toggle_browsing_panel();
    assert!(app.split_zoomed());

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));

    assert!(app.layout.editing);
    assert!(app.browsing_panel.is_none());
    assert!(app.layout_active());
}

// ============================================================================
// Dragging rows from a library pane into the queue's pane
// ============================================================================

fn hover(item_index: usize, items_len: usize) -> crate::widgets::HoveredSlot {
    crate::widgets::HoveredSlot::Item {
        slot_index: item_index,
        item_index,
        items_len,
    }
}

#[test]
fn a_press_on_a_row_of_a_library_pane_beside_the_queue_arms_a_drag() {
    let mut app = app_with_layout(View::Harbour, "row(40, albums, row(50, main, queue))");
    seed_albums(&mut app, albums_indexed(5));
    app.albums_page.common.slot_list.hovered_slot = Some(hover(2, 5));

    let _ = app.handle_cross_pane_drag_pressed();

    assert_eq!(
        app.cross_pane_drag.source,
        Some(crate::state::DragSource::Browsing(BrowsingView::Albums))
    );
    assert_eq!(app.cross_pane_drag.pressed_item, Some(2));
    assert!(app.cross_pane_drag.press_origin.is_some());
}

#[test]
fn a_library_pane_arms_no_drag_without_the_queue_on_screen() {
    // No pane shows the queue: there is nothing to drop on.
    let mut app = app_with_layout(View::Harbour, "row(40, albums, main)");
    seed_albums(&mut app, albums_indexed(5));
    app.albums_page.common.slot_list.hovered_slot = Some(hover(2, 5));

    let _ = app.handle_cross_pane_drag_pressed();

    assert_eq!(app.cross_pane_drag.source, None);
    assert!(app.cross_pane_drag.press_origin.is_none());
}

#[test]
fn a_view_filling_the_window_arms_no_drag() {
    // Without panes a library view is alone on screen, as before.
    let mut app = test_app();
    app.current_view = View::Albums;
    seed_albums(&mut app, albums_indexed(5));
    app.albums_page.common.slot_list.hovered_slot = Some(hover(2, 5));

    let _ = app.handle_cross_pane_drag_pressed();

    assert!(app.cross_pane_drag.press_origin.is_none());
}

#[test]
fn each_press_names_its_own_list() {
    let mut app = app_with_layout(View::Harbour, "row(40, albums, row(50, main, queue))");
    seed_albums(&mut app, albums_indexed(5));
    app.albums_page.common.slot_list.hovered_slot = Some(hover(2, 5));
    let _ = app.handle_cross_pane_drag_pressed();
    assert_eq!(
        app.cross_pane_drag.source,
        Some(crate::state::DragSource::Browsing(BrowsingView::Albums))
    );

    // The next press lands on no row: the last drag's list is forgotten.
    app.albums_page.common.slot_list.hovered_slot = None;
    let _ = app.handle_cross_pane_drag_pressed();
    assert_eq!(app.cross_pane_drag.source, None);
}

// ============================================================================
// After a play
// ============================================================================

#[test]
fn a_play_from_a_pane_beside_the_queue_keeps_the_keyboard_there() {
    use crate::app_message::NavigationMessage;

    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");

    let _ = app.update(Message::Navigation(NavigationMessage::QueueAfterPlay));

    // The queue is on screen already: nothing moves.
    assert_eq!(app.current_view, View::Albums);
    assert_eq!(app.layout.main_view, View::Albums);
}

#[test]
fn a_play_shows_the_queue_view_when_no_pane_has_it() {
    use crate::app_message::NavigationMessage;

    // One view filling the content area: the Queue view takes its place.
    let mut app = test_app();
    app.current_view = View::Albums;
    let _ = app.update(Message::Navigation(NavigationMessage::QueueAfterPlay));
    assert_eq!(app.current_view, View::Queue);

    // Panes without the queue: it opens in the main pane.
    let mut app = app_with_layout(View::Albums, "row(50, main, now-playing)");
    let _ = app.update(Message::Navigation(NavigationMessage::QueueAfterPlay));
    assert_eq!(app.current_view, View::Queue);
    assert_eq!(app.layout.main_view, View::Queue);
}

#[test]
fn an_unchanged_layout_at_a_session_start_keeps_its_panes() {
    // Panes a pane was split off and closed among, so that a grid built anew
    // would number them otherwise.
    let mut app = app_with_layout(View::Queue, "row(50, main, queue)");
    let edits = [
        LayoutMessage::Split(pane(&app, PanelKind::Main), SplitAxis::Row),
        LayoutMessage::Close(pane(&app, QUEUE)),
    ];
    for edit in edits {
        let _ = app.update(Message::Layout(edit));
    }
    let empty = pane(&app, PanelKind::Empty);
    let spec = app.settings.pane_layout.clone();
    assert_eq!(spec, app.layout.layout().to_spec());

    // The same layout as the last session's is no news.
    let _ = app.pane_layout_setting_loaded(&spec, true);
    assert_eq!(app.layout.pane_of(PanelKind::Empty), Some(empty));
    assert_eq!(app.layout.layout().to_spec(), spec);
}

// ============================================================================
// Keys and the CLI
// ============================================================================

#[test]
fn the_layout_keys_send_the_layout_messages() {
    use nokkvi_data::types::hotkey_config::HotkeyAction;

    use crate::hotkeys::action_to_message;

    assert!(matches!(
        action_to_message(HotkeyAction::EditLayout),
        Message::Layout(LayoutMessage::ToggleEdit)
    ));
    for (action, direction) in [
        (HotkeyAction::FocusPaneLeft, Direction::Left),
        (HotkeyAction::FocusPaneRight, Direction::Right),
        (HotkeyAction::FocusPaneUp, Direction::Up),
        (HotkeyAction::FocusPaneDown, Direction::Down),
    ] {
        match action_to_message(action) {
            Message::Layout(LayoutMessage::FocusNeighbour(sent)) => assert_eq!(sent, direction),
            other => panic!("{action:?} sent {other:?}"),
        }
    }
}

#[test]
fn the_layout_report_lists_each_pane() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let app = app_with_layout(View::Albums, "row(50, main, queue)");

    let report = app.pane_layout_json();

    assert_eq!(report["layout"], "row(50, main, queue)");
    assert_eq!(report["active"], true);
    assert_eq!(report["focus"], "Albums");
    let panes = report["panes"].as_array().expect("panes");
    assert_eq!(panes.len(), 2);
    assert_eq!(panes[0]["panel"], "main");
    assert_eq!(panes[0]["focused"], true);
    assert_eq!(panes[1]["panel"], "queue");
    assert_eq!(panes[1]["view"], "Queue");
}

// ============================================================================
// The bars: the player bar and the top navigation, docked by the layout
// ============================================================================

fn bar_height(chrome: Chrome) -> f32 {
    crate::Nokkvi::chrome_height(chrome)
}

/// Carry `chrome` by its handle to `at` (a window position) and let go.
fn carry_bar(app: &mut crate::Nokkvi, chrome: Chrome, at: iced::Point) {
    let _ = app.update(Message::Layout(LayoutMessage::ChromeGrabbed(chrome)));
    let _ = app.update(Message::CrossPaneDrag(
        crate::app_message::CrossPaneDragMessage::Moved(at),
    ));
    let _ = app.update(Message::CrossPaneDrag(
        crate::app_message::CrossPaneDragMessage::Released,
    ));
}

/// The centre of the top or bottom quarter of `kind`'s pane, in the window.
fn pane_edge_point(app: &crate::Nokkvi, kind: PanelKind, edge: ChromeEdge) -> iced::Point {
    let origin = app.layout_grid_origin();
    let region = app.layout.regions(app.layout_grid_size())[&pane(app, kind)];
    let y = match edge {
        ChromeEdge::Top => region.y + region.height * 0.25,
        ChromeEdge::Bottom => region.y + region.height * 0.75,
    };
    iced::Point::new(origin.x + region.center_x(), origin.y + y)
}

/// The current tab's line is on the edge that faces the content, so the bar
/// asks where it is drawn: along a bottom edge its content is above it.
#[test]
fn the_top_bar_knows_when_its_content_is_above_it() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    for (spec, at_bottom) in [
        ("row(50, main, queue)", false),
        ("row(50, over(main, nav), queue)", false),
        ("row(50, under(main, nav), queue)", true),
        ("under(row(50, main, queue), nav)", true),
    ] {
        let app = app_with_layout(View::Albums, spec);
        assert_eq!(app.nav_bar_view_data(800.0).at_bottom, at_bottom, "{spec}");
    }
    // Settings opens over the panes and the bar goes home with them.
    let mut app = app_with_layout(View::Albums, "row(50, under(main, nav), queue)");
    app.current_view = View::Settings;
    assert!(!app.nav_bar_view_data(800.0).at_bottom);
}

fn both_bars_at_home(app: &crate::Nokkvi) -> bool {
    Chrome::ALL
        .into_iter()
        .all(|chrome| app.chrome_is_home(chrome))
}

#[test]
fn the_bars_start_where_they_always_were() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let app = app_with_layout(View::Albums, "row(50, main, queue)");

    assert_eq!(
        app.chrome_place(Chrome::NavBar),
        ChromePlace::Window(ChromeEdge::Top)
    );
    assert_eq!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Window(ChromeEdge::Bottom)
    );
    assert!(both_bars_at_home(&app));
    let bar = app.chrome_rect(Chrome::PlayerBar);
    assert_eq!(bar.y + bar.height, app.window.height);
    assert_eq!(bar.width, app.window.width);
    assert_eq!(app.chrome_rect(Chrome::NavBar).y, 0.0);
    assert_eq!(
        app.layout_grid_origin().y,
        bar_height(Chrome::NavBar),
        "the grid starts under the top chrome"
    );
    assert_eq!(app.bottom_chrome_reserve(), bar_height(Chrome::PlayerBar));
}

#[test]
fn a_bar_on_the_other_window_edge_moves_the_panes_and_keeps_their_size() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let home = app_with_layout(View::Albums, "row(50, main, queue)");
    let app = app_with_layout(View::Albums, "over(row(50, main, queue), player-bar)");

    assert_eq!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Window(ChromeEdge::Top)
    );
    assert_eq!(app.layout_grid_size(), home.layout_grid_size());
    assert_eq!(app.view_box(View::Queue), home.view_box(View::Queue));
    // The navigation is the outer bar on a shared edge.
    assert_eq!(
        app.chrome_rect(Chrome::PlayerBar).y,
        bar_height(Chrome::NavBar)
    );
    assert_eq!(
        app.layout_grid_origin().y,
        bar_height(Chrome::NavBar) + bar_height(Chrome::PlayerBar)
    );
    // Nothing is docked along the bottom: what rides on the player bar
    // rides on the window's edge.
    assert_eq!(app.window_chrome_height(ChromeEdge::Bottom), 0.0);
    assert_eq!(app.bottom_chrome_reserve(), 0.0);
}

#[test]
fn a_bar_on_a_pane_takes_its_room_from_that_pane_alone() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let home = app_with_layout(View::Albums, "row(50, main, queue)");
    let app = app_with_layout(View::Albums, "row(50, main, under(queue, player-bar))");
    let player = bar_height(Chrome::PlayerBar);

    assert_eq!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Pane(pane(&app, QUEUE), ChromeEdge::Bottom)
    );
    // The grid runs to the window's bottom edge now.
    assert_eq!(
        app.layout_grid_size().height,
        home.layout_grid_size().height + player
    );
    // The queue's page is the size it was; the main view gained the bar's.
    assert_eq!(app.view_box(View::Queue), home.view_box(View::Queue));
    assert_eq!(
        app.view_box(View::Albums).height,
        home.view_box(View::Albums).height + player
    );
    // The bar is as wide as the pane, at its bottom edge.
    let region = app.layout.regions(app.layout_grid_size())[&pane(&app, QUEUE)];
    let bar = app.chrome_rect(Chrome::PlayerBar);
    assert_eq!(bar.x, region.x);
    assert_eq!(bar.width, region.width);
    assert_eq!(bar.y + bar.height, app.window.height);
    assert_eq!(app.chrome_pane_width(Chrome::PlayerBar), Some(region.width));
    // What rides on the bar rides on it there, across the pane.
    let span = app.bottom_chrome_span();
    assert_eq!((span.left, span.width), (region.x, region.width));
    assert_eq!(app.bottom_chrome_reserve(), player);
}

#[test]
fn two_bars_on_one_pane_edge_stack_with_the_navigation_outside() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let top = app_with_layout(
        View::Albums,
        "row(50, main, over(over(queue, nav), player-bar))",
    );
    assert_eq!(top.layout_grid_origin().y, 0.0);
    assert_eq!(top.chrome_rect(Chrome::NavBar).y, 0.0);
    assert_eq!(
        top.chrome_rect(Chrome::PlayerBar).y,
        bar_height(Chrome::NavBar)
    );

    // Radios: a pinned view that draws the over-cover layers (a pinned
    // queue is the list alone).
    let bottom = app_with_layout(
        View::Albums,
        "row(50, main, under(under(radios, nav), player-bar))",
    );
    let nav = bottom.chrome_rect(Chrome::NavBar);
    let player = bottom.chrome_rect(Chrome::PlayerBar);
    assert_eq!(nav.y + nav.height, bottom.window.height);
    assert_eq!(player.y + player.height, nav.y);
    // The over-cover layers stop where the pane's panel does, above both.
    assert_eq!(bottom.over_cover_pane_floor(), Some(player.y));
}

#[test]
fn a_bar_on_a_pane_goes_home_while_the_panes_are_not_drawn() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, under(queue, player-bar))");

    let _ = app.handle_switch_view(View::Settings);
    assert!(!app.layout_active());
    assert!(both_bars_at_home(&app));
    assert_eq!(app.chrome_pane_width(Chrome::PlayerBar), None);
    assert_eq!(app.bottom_chrome_reserve(), bar_height(Chrome::PlayerBar));

    let _ = app.handle_close_settings();
    assert!(!both_bars_at_home(&app));

    // Theater Mode draws its own bar.
    app.theater.active = true;
    assert!(both_bars_at_home(&app));
}

#[test]
fn a_bar_on_a_window_edge_stays_there_behind_settings_and_ends_the_lowered_bar() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "over(main, player-bar)");

    // One pane: the old single-view path, with the bar along the top.
    assert!(!app.layout_active());
    assert_eq!(app.settings.pane_layout, "over(main, player-bar)");
    assert_eq!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Window(ChromeEdge::Top)
    );
    assert_eq!(app.lowered_player_bar_width(), None);
    assert_eq!(app.view_box(View::Albums), app.full_content_box());

    let _ = app.handle_switch_view(View::Settings);
    assert_eq!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Window(ChromeEdge::Top)
    );
}

#[test]
fn only_the_top_navigation_moves() {
    use nokkvi_data::types::player_settings::NavLayout;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let saved = crate::theme::nav_layout();
    let app = app_with_layout(View::Albums, "row(50, main, under(queue, nav))");
    assert_eq!(
        app.chrome_place(Chrome::NavBar),
        ChromePlace::Pane(pane(&app, QUEUE), ChromeEdge::Bottom)
    );

    crate::theme::set_nav_layout(NavLayout::Side);
    let side = app.chrome_place(Chrome::NavBar);
    let movable = app.chrome_movable(Chrome::NavBar);
    crate::theme::set_nav_layout(saved);

    // The sidebar stays; the strip row it leaves stays along the top.
    assert_eq!(side, ChromePlace::Window(ChromeEdge::Top));
    assert!(!movable);
    // The dock is kept for when the top bar comes back.
    assert_eq!(
        app.layout.chrome.nav,
        ChromeDock::Pane(QUEUE, ChromeEdge::Bottom)
    );
}

/// The player docked while the pane that holds it is behind a tab: its place
/// is that pane's, so a dock would be dropped by the next save. It has no
/// handle to drag then, and none of the room one takes.
#[test]
fn a_player_whose_pane_is_behind_a_tab_has_no_handle() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    for panel in ["player-bar", "now-playing-card"] {
        let spec = format!("row(50, main, tabs(*lyrics, {panel}))");
        let mut app = app_with_layout(View::Albums, &spec);
        let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
        assert!(app.chrome_handles_shown(), "{panel}");
        assert_eq!(
            app.chrome_place(Chrome::PlayerBar),
            ChromePlace::Window(ChromeEdge::Bottom)
        );
        assert_eq!(app.chrome_handle_height(Chrome::PlayerBar), 0.0, "{panel}");
        assert_eq!(
            app.chrome_handle_height(Chrome::NavBar),
            PANE_TITLE_HEIGHT,
            "{panel}"
        );
        let _ = app.update(Message::Layout(LayoutMessage::ChromeGrabbed(
            Chrome::PlayerBar,
        )));
        assert!(app.layout.carrying.is_none(), "{panel}");
    }
}

#[test]
fn the_editor_gives_each_bar_a_handle() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let closed = app.layout_grid_size().height;
    assert_eq!(app.chrome_handle_height(Chrome::PlayerBar), 0.0);

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));

    assert!(app.chrome_handles_shown());
    assert_eq!(
        app.chrome_handle_height(Chrome::PlayerBar),
        PANE_TITLE_HEIGHT
    );
    assert_eq!(
        app.layout_grid_size().height,
        closed - EDIT_BANNER_HEIGHT - 2.0 * PANE_TITLE_HEIGHT
    );
    // Each handle sits above its bar.
    assert_eq!(app.chrome_rect(Chrome::NavBar).y, PANE_TITLE_HEIGHT);
    let player = app.chrome_rect(Chrome::PlayerBar);
    assert_eq!(player.y + player.height, app.window.height);
    assert_eq!(
        app.bottom_chrome_reserve(),
        player.height + PANE_TITLE_HEIGHT
    );
}

#[test]
fn a_carried_bar_docks_on_the_edge_it_is_dropped_at() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));

    // The top half of the queue's pane.
    let at = pane_edge_point(&app, QUEUE, ChromeEdge::Top);
    assert_eq!(
        app.chrome_drop_target(at),
        Some(ChromeDock::Pane(QUEUE, ChromeEdge::Top))
    );
    carry_bar(&mut app, Chrome::PlayerBar, at);
    assert_eq!(app.layout.carrying, None);
    assert_eq!(
        app.layout.chrome.player_bar,
        ChromeDock::Pane(QUEUE, ChromeEdge::Top)
    );
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, over(queue, player-bar))"
    );

    // Its bottom half.
    let at = pane_edge_point(&app, QUEUE, ChromeEdge::Bottom);
    carry_bar(&mut app, Chrome::PlayerBar, at);
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, under(queue, player-bar))"
    );

    // Near the grid's top edge: the window's, over the navigation's room.
    let origin = app.layout_grid_origin();
    let at = iced::Point::new(origin.x + 300.0, origin.y + 10.0);
    assert_eq!(
        app.chrome_drop_target(at),
        Some(ChromeDock::Window(ChromeEdge::Top))
    );
    carry_bar(&mut app, Chrome::PlayerBar, at);
    assert_eq!(
        app.settings.pane_layout,
        "over(row(50, main, queue), player-bar)"
    );

    // The window's bottom edge is where it always was: nothing is written.
    let at = iced::Point::new(origin.x + 300.0, app.window.height - 4.0);
    carry_bar(&mut app, Chrome::PlayerBar, at);
    assert_eq!(app.settings.pane_layout, "row(50, main, queue)");
    assert!(app.layout.chrome.is_default());
}

#[test]
fn a_bar_let_go_over_no_edge_stays_where_it_was() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, empty)");
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));

    // An empty pane has no name a saved layout could dock on.
    let at = pane_edge_point(&app, PanelKind::Empty, ChromeEdge::Bottom);
    assert_eq!(app.chrome_drop_target(at), None);
    carry_bar(&mut app, Chrome::PlayerBar, at);
    assert!(app.layout.chrome.is_default());
    assert_eq!(app.layout.carrying, None);

    // The gap between two panes.
    let origin = app.layout_grid_origin();
    let main = app.layout.regions(app.layout_grid_size())[&pane(&app, PanelKind::Main)];
    let gap = iced::Point::new(
        origin.x + main.width + PANE_SPACING / 2.0,
        origin.y + main.height / 2.0,
    );
    assert_eq!(app.chrome_drop_target(gap), None);
}

#[test]
fn a_bar_is_carried_only_in_the_editor() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");

    let _ = app.update(Message::Layout(LayoutMessage::ChromeGrabbed(
        Chrome::PlayerBar,
    )));
    assert_eq!(app.layout.carrying, None);

    // Carried, then the editor closes under it: nothing stays carried.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let _ = app.update(Message::Layout(LayoutMessage::ChromeGrabbed(
        Chrome::PlayerBar,
    )));
    assert_eq!(app.layout.carrying, Some(Carried::Bar(Chrome::PlayerBar)));
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert_eq!(app.layout.carrying, None);

    // Carried, then Settings opens over the panes.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let _ = app.update(Message::Layout(LayoutMessage::ChromeGrabbed(
        Chrome::PlayerBar,
    )));
    let _ = app.handle_switch_view(View::Settings);
    let _ = app.settle_pane_layout();
    assert_eq!(app.layout.carrying, None);
}

#[test]
fn the_handle_button_puts_a_bar_back() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, over(queue, player-bar))");

    let _ = app.update(Message::Layout(LayoutMessage::DockChrome(
        Chrome::PlayerBar,
        ChromeDock::Default,
    )));

    assert!(both_bars_at_home(&app));
    assert_eq!(app.settings.pane_layout, "row(50, main, queue)");
}

#[test]
fn a_bar_follows_its_pane_through_the_editor() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, under(queue, player-bar))");
    let queue = pane(&app, QUEUE);

    // Another view in the pane: the bar stays on it.
    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(queue, ALBUMS)));
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, under(albums, player-bar))"
    );

    // The pane cleared: an empty pane has no name, so the bar goes back.
    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(
        queue,
        PanelKind::Empty,
    )));
    assert_eq!(app.settings.pane_layout, "row(50, main, empty)");
    assert!(app.layout.chrome.is_default());
}

#[test]
fn closing_the_pane_a_bar_is_docked_on_sends_the_bar_back() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(
        View::Albums,
        "row(50, main, col(50, now-playing, under(queue, player-bar)))",
    );

    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(&app, QUEUE))));

    assert_eq!(app.settings.pane_layout, "row(50, main, now-playing)");
    assert!(both_bars_at_home(&app));
}

#[test]
fn a_built_in_layout_leaves_the_bars_where_they_are() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "over(row(50, main, queue), player-bar)");

    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("stack")));
    assert_eq!(
        app.settings.pane_layout,
        "over(row(60, main, col(50, now-playing, queue)), player-bar)"
    );

    // Classic is one pane, and the bar still sits along the top.
    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("classic")));
    assert_eq!(app.settings.pane_layout, "over(main, player-bar)");

    // A spec is taken as written.
    let layout = app.layout_named("row(50, main, queue)").unwrap();
    let _ = app.apply_pane_layout(&layout);
    assert!(app.layout.chrome.is_default());
}

#[test]
fn a_small_pane_makes_room_for_the_bars_docked_on_it() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // The queue's pane is a fifth of the grid's height.
    let mut app = app_with_layout(View::Albums, "col(78, main, queue)");
    let toasts = app.toast.toasts.len();

    let _ = app.update(Message::Layout(LayoutMessage::DockChrome(
        Chrome::PlayerBar,
        ChromeDock::Pane(QUEUE, ChromeEdge::Bottom),
    )));
    let _ = app.update(Message::Layout(LayoutMessage::DockChrome(
        Chrome::NavBar,
        ChromeDock::Pane(QUEUE, ChromeEdge::Top),
    )));

    // Both dock: the pane grows to keep the queue its room under them, and
    // the split is saved where the user had it.
    assert_eq!(app.toast.toasts.len(), toasts);
    assert_eq!(
        app.settings.pane_layout,
        "col(78, main, under(over(queue, nav), player-bar))"
    );
    assert!(app.layout_active());
    let queue = app.view_box(View::Queue);
    let main = app.view_box(View::Albums);
    let docked = crate::Nokkvi::chrome_height(Chrome::PlayerBar)
        + crate::Nokkvi::chrome_height(Chrome::NavBar);
    assert!(queue.height - docked >= 96.0, "the queue keeps its room");
    assert!(main.height - docked >= 160.0, "and so does the main view");
}

#[test]
fn a_divider_stops_where_a_pane_would_lose_its_room() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "col(50, main, under(queue, player-bar))");
    let iced::widget::pane_grid::Node::Split { id, .. } = app.layout.grid.layout().clone() else {
        panic!("two panes are one split");
    };
    let bar = crate::Nokkvi::chrome_height(Chrome::PlayerBar);
    let queue_region =
        |app: &crate::Nokkvi| app.layout.regions(app.layout_grid_size())[&pane(app, QUEUE)];

    // Dragged all the way down: the divider stops at the queue pane's
    // minimum (its list's 96 px and the bar docked on it, or 160 px).
    let _ = app.update(Message::Layout(LayoutMessage::Resized(ResizeEvent {
        split: id,
        ratio: 0.97,
    })));
    assert_eq!(queue_region(&app).height, (96.0 + bar).max(160.0));
    assert!(app.layout_active());

    // A step that leaves it room lands where it was put.
    let _ = app.update(Message::Layout(LayoutMessage::Resized(ResizeEvent {
        split: id,
        ratio: 0.6,
    })));
    assert_eq!(app.layout.split_ratio(id), Some(0.6));
    let grid = app.layout_grid_size().height;
    assert_eq!(
        queue_region(&app).height,
        grid - (grid * 0.6 - PANE_SPACING / 2.0).round() - PANE_SPACING
    );
}

#[test]
fn a_small_window_squeezes_a_split_without_changing_what_is_saved() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // The queue has 15% of the width: plenty in a wide window.
    let mut app = app_with_layout(View::Albums, "row(85, main, queue)");
    let _ = app.handle_window_resized(1600.0, 800.0);
    assert_eq!(
        app.view_box(View::Queue).width,
        1600.0 - 1358.0 - PANE_SPACING
    );

    // In a narrower one 15% is under a pane's minimum: the queue keeps its
    // 160 px and the main view gives.
    let _ = app.handle_window_resized(700.0, 800.0);
    assert!(app.layout_active());
    assert_eq!(app.view_box(View::Queue).width, 160.0);
    assert_eq!(app.layout.layout().to_spec(), "row(85, main, queue)");

    // Grown back, the split is where it was.
    let _ = app.handle_window_resized(1600.0, 800.0);
    assert_eq!(
        app.view_box(View::Queue).width,
        1600.0 - 1358.0 - PANE_SPACING
    );
}

#[test]
fn the_layout_report_lists_the_bars() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let app = app_with_layout(View::Albums, "row(50, main, under(queue, player-bar))");

    let report = app.pane_layout_json();

    let bars = report["bars"].as_array().expect("bars");
    assert_eq!(bars.len(), 2);
    assert_eq!(bars[0]["bar"], "nav");
    assert_eq!(bars[0]["on"], "window");
    assert_eq!(bars[0]["edge"], "top");
    assert_eq!(bars[1]["bar"], "player-bar");
    assert_eq!(bars[1]["on"], "queue");
    assert_eq!(bars[1]["edge"], "bottom");
}

// ============================================================================
// The sidebar: the navigation of the side-nav layout, docked by the layout
// ============================================================================

/// Run `body` with the side-nav layout on, holding the theme lock.
fn with_side_nav<T>(body: impl FnOnce() -> T) -> T {
    use nokkvi_data::types::player_settings::NavLayout;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let saved = crate::theme::nav_layout();
    crate::theme::set_nav_layout(NavLayout::Side);
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));
    crate::theme::set_nav_layout(saved);
    match out {
        Ok(out) => out,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Carry the sidebar by its handle to `at` (a window position) and let go.
fn carry_side_nav(app: &mut crate::Nokkvi, at: iced::Point) {
    let _ = app.update(Message::Layout(LayoutMessage::SideNavGrabbed));
    let _ = app.update(Message::CrossPaneDrag(
        crate::app_message::CrossPaneDragMessage::Moved(at),
    ));
    let _ = app.update(Message::CrossPaneDrag(
        crate::app_message::CrossPaneDragMessage::Released,
    ));
}

#[test]
fn the_sidebar_starts_along_the_windows_left_edge() {
    with_side_nav(|| {
        let app = app_with_layout(View::Albums, "row(50, main, queue)");
        let sidebar = side_nav_total_width();

        assert_eq!(
            app.side_nav_place(),
            Some(SideNavPlace::Window(SideEdge::Left))
        );
        assert_eq!(app.side_nav_inset(), sidebar);
        assert_eq!(app.side_nav_right_inset(), 0.0);
        assert_eq!(app.content_pane_width(), app.window.width - sidebar);
        assert_eq!(app.layout_grid_origin().x, sidebar);
        assert!(!app.nav_on_far_edge());
    });
}

#[test]
fn the_sidebar_on_the_windows_right_edge_leaves_the_content_starting_at_zero() {
    with_side_nav(|| {
        let home = app_with_layout(View::Albums, "row(50, main, queue)");
        let app = app_with_layout(View::Albums, "right(row(50, main, queue), side-nav)");
        let sidebar = side_nav_total_width();

        assert_eq!(
            app.side_nav_place(),
            Some(SideNavPlace::Window(SideEdge::Right))
        );
        assert_eq!(app.side_nav_inset(), 0.0);
        assert_eq!(app.side_nav_right_inset(), sidebar);
        assert_eq!(app.layout_grid_origin().x, 0.0);
        // The content is the size it was, a sidebar's width to the left.
        assert_eq!(app.content_pane_width(), home.content_pane_width());
        assert_eq!(app.view_box(View::Queue), home.view_box(View::Queue));
        // What rides on the player bar ends where the sidebar starts.
        let span = app.bottom_chrome_span();
        assert_eq!((span.left, span.width), (0.0, app.window.width - sidebar));
        assert_eq!(app.toast_insets(), (0.0, sidebar));
        let bar = app.chrome_rect(Chrome::PlayerBar);
        assert_eq!((bar.x, bar.width), (0.0, app.window.width - sidebar));
        assert!(app.nav_on_far_edge());
    });
}

#[test]
fn the_sidebar_on_a_pane_takes_its_width_from_that_pane_alone() {
    with_side_nav(|| {
        let mut app = app_with_layout(
            View::Albums,
            "row(50, main, right(under(queue, player-bar), side-nav))",
        );
        let sidebar = side_nav_total_width();
        let queue = pane(&app, QUEUE);

        assert_eq!(
            app.side_nav_place(),
            Some(SideNavPlace::Pane(queue, SideEdge::Right))
        );
        // The grid has the window's full width.
        assert_eq!(app.content_pane_width(), app.window.width);
        assert_eq!(app.layout_grid_size().width, app.window.width);
        assert_eq!(app.side_nav_inset(), 0.0);
        let regions = app.layout.regions(app.layout_grid_size());
        let (main, region) = (regions[&pane(&app, PanelKind::Main)], regions[&queue]);
        assert_eq!(app.view_box(View::Albums).width, main.width);
        assert_eq!(app.view_box(View::Queue).width, region.width - sidebar);
        assert_eq!(app.queue_pane_width(), region.width - sidebar);
        // A bar on the same pane sits beside the sidebar.
        let bar = app.chrome_rect(Chrome::PlayerBar);
        assert_eq!((bar.x, bar.width), (region.x, region.width - sidebar));

        // On the pane's left side the bar starts after it.
        let _ = app.update(Message::Layout(LayoutMessage::DockSideNav(SideDock::Pane(
            QUEUE,
            SideEdge::Left,
        ))));
        let bar = app.chrome_rect(Chrome::PlayerBar);
        assert_eq!(
            (bar.x, bar.width),
            (region.x + sidebar, region.width - sidebar)
        );

        // Behind Settings the panes are not drawn: the sidebar is at home.
        let _ = app.handle_switch_view(View::Settings);
        assert_eq!(
            app.side_nav_place(),
            Some(SideNavPlace::Window(SideEdge::Left))
        );
        assert_eq!(app.content_pane_width(), app.window.width - sidebar);
        assert_eq!(app.side_nav_inset(), sidebar);
    });
}

#[test]
fn the_sidebars_dock_waits_while_the_navigation_is_the_top_bar() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let app = app_with_layout(View::Albums, "row(50, main, right(queue, side-nav))");

    assert_eq!(app.side_nav_place(), None);
    assert_eq!(app.content_pane_width(), app.window.width);
    let region = app.layout.regions(app.layout_grid_size())[&pane(&app, QUEUE)];
    assert_eq!(app.view_box(View::Queue).width, region.width);
    // Kept for when the sidebar comes back.
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, right(queue, side-nav))"
    );
}

#[test]
fn a_carried_sidebar_docks_on_the_side_it_is_dropped_at() {
    with_side_nav(|| {
        let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
        let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
        let grid = app.layout_grid_size();
        let origin = app.layout_grid_origin();
        let middle = origin.y + grid.height / 2.0;

        // The right half of the main pane.
        let main = app.layout.regions(grid)[&pane(&app, PanelKind::Main)];
        let at = iced::Point::new(origin.x + main.x + main.width * 0.75, middle);
        assert_eq!(
            app.side_nav_drop_target(at),
            Some(SideDock::Pane(PanelKind::Main, SideEdge::Right))
        );
        carry_side_nav(&mut app, at);
        assert_eq!(app.layout.carrying, None);
        assert_eq!(
            app.settings.pane_layout,
            "row(50, right(main, side-nav), queue)"
        );

        // Near the window's right edge.
        let at = iced::Point::new(app.window.width - 6.0, middle);
        assert_eq!(
            app.side_nav_drop_target(at),
            Some(SideDock::Window(SideEdge::Right))
        );
        carry_side_nav(&mut app, at);
        assert_eq!(
            app.settings.pane_layout,
            "right(row(50, main, queue), side-nav)"
        );

        // Back to the left edge, where it always was: nothing is written.
        carry_side_nav(&mut app, iced::Point::new(4.0, middle));
        assert_eq!(app.settings.pane_layout, "row(50, main, queue)");
    });
}

#[test]
fn a_narrow_pane_makes_room_for_the_sidebar() {
    with_side_nav(|| {
        // The queue's pane is a little over the minimum width.
        let mut app = app_with_layout(View::Albums, "row(85, main, queue)");
        let toasts = app.toast.toasts.len();

        let _ = app.update(Message::Layout(LayoutMessage::DockSideNav(SideDock::Pane(
            QUEUE,
            SideEdge::Left,
        ))));

        assert_eq!(app.toast.toasts.len(), toasts);
        assert_eq!(
            app.layout.chrome.side_nav,
            SideDock::Pane(QUEUE, SideEdge::Left)
        );
        assert!(app.layout_active());
        // The pane widened to keep the queue its 160 px beside the sidebar.
        assert!(app.view_box(View::Queue).width >= 160.0);
    });
}

#[test]
fn the_sidebar_follows_its_pane_and_goes_back_when_the_pane_closes() {
    with_side_nav(|| {
        let mut app = app_with_layout(
            View::Albums,
            "row(50, main, col(50, now-playing, left(queue, side-nav)))",
        );
        let queue = pane(&app, QUEUE);

        let _ = app.update(Message::Layout(LayoutMessage::SetPanel(queue, ALBUMS)));
        assert_eq!(
            app.settings.pane_layout,
            "row(50, main, col(50, now-playing, left(albums, side-nav)))"
        );

        let _ = app.update(Message::Layout(LayoutMessage::Close(queue)));
        assert_eq!(app.settings.pane_layout, "row(50, main, now-playing)");
        assert_eq!(
            app.side_nav_place(),
            Some(SideNavPlace::Window(SideEdge::Left))
        );
    });
}

#[test]
fn the_layout_report_names_the_sidebars_side() {
    with_side_nav(|| {
        let app = app_with_layout(View::Albums, "row(50, main, right(queue, side-nav))");
        let report = app.pane_layout_json();
        assert_eq!(report["side_nav"]["on"], "queue");
        assert_eq!(report["side_nav"]["edge"], "right");
    });
}

// ============================================================================
// Tabs: several panels sharing one pane
// ============================================================================

const STACK: &str = "row(50, main, tabs(lyrics, now-playing, albums))";

fn show_tab(app: &mut crate::Nokkvi, kind: PanelKind) {
    let pane = pane(app, kind);
    let _ = app.update(Message::Layout(LayoutMessage::ShowTab(pane, kind)));
}

#[test]
fn only_the_tab_that_is_up_is_on_screen() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let app = app_with_layout(View::Artists, STACK);

    assert!(app.panel_on_screen(PanelKind::Lyrics));
    assert!(!app.panel_on_screen(PanelKind::NowPlaying));
    assert!(!app.playing_cover_panel_on_screen());
    assert!(!app.view_on_screen(View::Albums));
    assert_eq!(app.views_on_screen(), vec![View::Artists]);
    // The three share one pane, and it gives its strip of tabs a row.
    let stack = pane(&app, PanelKind::Lyrics);
    assert_eq!(pane(&app, PanelKind::NowPlaying), stack);
    assert_eq!(pane(&app, ALBUMS), stack);
    let plain = app_with_layout(View::Artists, "row(50, main, albums)");
    assert_eq!(
        app.view_box(View::Albums).height,
        plain.view_box(View::Albums).height - TAB_STRIP_HEIGHT
    );
    assert_eq!(
        app.view_box(View::Albums).width,
        plain.view_box(View::Albums).width
    );
    // The main pane has none.
    assert_eq!(app.view_box(View::Artists), plain.view_box(View::Artists));
}

#[test]
fn a_tab_comes_up_and_the_one_it_covers_leaves_the_screen() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Artists, STACK);

    show_tab(&mut app, PanelKind::NowPlaying);

    assert!(app.panel_on_screen(PanelKind::NowPlaying));
    assert!(!app.panel_on_screen(PanelKind::Lyrics));
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, tabs(lyrics, *now-playing, albums))"
    );
    // The keyboard stays where it was: the cover takes none.
    assert_eq!(app.current_view, View::Artists);
}

#[test]
fn a_view_tab_takes_the_keyboard_and_gives_it_back_when_covered() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Artists, STACK);

    show_tab(&mut app, ALBUMS);
    assert!(app.view_on_screen(View::Albums));
    assert_eq!(app.current_view, View::Albums);
    assert_eq!(app.layout.main_view, View::Artists);

    show_tab(&mut app, PanelKind::Lyrics);
    assert!(!app.view_on_screen(View::Albums));
    assert_eq!(app.current_view, View::Artists);
}

#[test]
fn a_switch_to_a_view_behind_a_tab_brings_its_tab_up() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Artists, STACK);

    // The Albums nav tab, a number key, `nokkvi switch-view albums`.
    let _ = app.handle_switch_view(View::Albums);

    assert_eq!(app.current_view, View::Albums);
    assert!(app.view_on_screen(View::Albums));
    assert!(!app.panel_on_screen(PanelKind::Lyrics));
    // It came up in its own pane; the main pane kept its view.
    assert_eq!(app.layout.main_view, View::Artists);
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, tabs(lyrics, now-playing, *albums))"
    );
}

#[test]
fn a_layout_that_hides_the_focused_view_behind_a_tab_keeps_the_tab() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // The keyboard is on Albums when the layout arrives.
    let app = app_with_layout(View::Albums, STACK);

    assert_eq!(app.settings.pane_layout, STACK);
    assert!(app.panel_on_screen(PanelKind::Lyrics));
    // The keyboard is on a list that is drawn.
    assert_eq!(app.current_view, app.layout.main_view);
    assert_ne!(app.current_view, View::Albums);
}

#[test]
fn a_play_leaves_a_queue_behind_a_tab_where_it_is() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, tabs(lyrics, queue))");

    let _ = app.handle_queue_after_play();

    assert_eq!(app.current_view, View::Albums);
    assert!(app.panel_on_screen(PanelKind::Lyrics));
    assert!(!app.view_on_screen(View::Queue));
}

#[test]
fn the_editor_adds_a_tab_to_a_pane() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Artists, "row(50, main, lyrics)");
    let lyrics = pane(&app, PanelKind::Lyrics);

    // The picker opens only in the editor.
    let _ = app.update(Message::Layout(LayoutMessage::PickTab(lyrics)));
    assert_eq!(app.layout.adding_tab, None);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let _ = app.update(Message::Layout(LayoutMessage::PickTab(lyrics)));
    assert_eq!(app.layout.adding_tab, Some(lyrics));

    let _ = app.update(Message::Layout(LayoutMessage::AddTab(
        lyrics,
        PanelKind::NowPlaying,
    )));
    assert_eq!(app.layout.adding_tab, None);
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, tabs(lyrics, *now-playing))"
    );
    assert!(app.panel_on_screen(PanelKind::NowPlaying));

    // A view as a tab comes up with the keyboard.
    let _ = app.update(Message::Layout(LayoutMessage::AddTab(lyrics, ALBUMS)));
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, tabs(lyrics, now-playing, *albums))"
    );
    assert_eq!(app.current_view, View::Albums);
}

#[test]
fn a_tab_is_refused_where_it_cannot_go() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Artists, "row(50, main, col(50, lyrics, now-playing))");
    let toasts = app.toast.toasts.len();

    // A panel the layout already holds.
    let lyrics = pane(&app, PanelKind::Lyrics);
    let _ = app.update(Message::Layout(LayoutMessage::AddTab(
        lyrics,
        PanelKind::NowPlaying,
    )));
    assert_eq!(app.toast.toasts.len(), toasts + 1);
    // The main view keeps its pane to itself, and an empty pane is no tab.
    let main = pane(&app, PanelKind::Main);
    let _ = app.update(Message::Layout(LayoutMessage::AddTab(
        main,
        PanelKind::Visualizer,
    )));
    let _ = app.update(Message::Layout(LayoutMessage::AddTab(
        lyrics,
        PanelKind::Empty,
    )));

    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, col(50, lyrics, now-playing))"
    );
    assert!(app.layout.stacks.is_empty());
}

#[test]
fn removing_tabs_leaves_a_plain_pane_and_keeps_its_bar() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(
        View::Artists,
        "row(50, main, under(tabs(lyrics, now-playing, albums), player-bar))",
    );
    let stack = pane(&app, PanelKind::Lyrics);

    // The first tab, which the bar's dock is saved under, and the one up.
    let _ = app.update(Message::Layout(LayoutMessage::RemoveTab(
        stack,
        PanelKind::Lyrics,
    )));
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, under(tabs(now-playing, albums), player-bar))"
    );
    assert!(app.panel_on_screen(PanelKind::NowPlaying));

    let _ = app.update(Message::Layout(LayoutMessage::RemoveTab(stack, ALBUMS)));
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, under(now-playing, player-bar))"
    );
    assert!(app.layout.stacks.is_empty());
}

#[test]
fn a_stack_goes_with_its_pane_and_follows_it_when_dragged() {
    use iced::widget::pane_grid::{DragEvent, Region, Target};
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(
        View::Artists,
        "row(50, main, col(50, queue, tabs(lyrics, now-playing)))",
    );
    let stack = pane(&app, PanelKind::Lyrics);
    let queue = pane(&app, QUEUE);

    // Swapped with the queue's pane.
    let _ = app.update(Message::Layout(LayoutMessage::Dragged(
        DragEvent::Dropped {
            pane: stack,
            target: Target::Pane(queue, Region::Center),
        },
    )));
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, col(50, tabs(lyrics, now-playing), queue))"
    );

    // "Choose another panel" starts the pane over; closing it drops it.
    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(
        stack,
        PanelKind::Empty,
    )));
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, col(50, empty, queue))"
    );
    assert!(app.layout.stacks.is_empty());

    let mut app = app_with_layout(View::Artists, STACK);
    let stack = pane(&app, PanelKind::Lyrics);
    let _ = app.update(Message::Layout(LayoutMessage::Close(stack)));
    assert_eq!(app.settings.pane_layout, "");
    assert!(app.layout.stacks.is_empty());
    assert!(!app.layout.is_pinned(View::Albums));
}

#[test]
fn the_layout_report_lists_a_panes_tabs() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let app = app_with_layout(View::Artists, "row(50, main, tabs(lyrics, *now-playing))");

    let report = app.pane_layout_json();

    let panes = report["panes"].as_array().expect("panes");
    assert_eq!(panes[1]["panel"], "now-playing");
    assert_eq!(panes[1]["tabs"][0], "lyrics");
    assert_eq!(panes[1]["tabs"][1], "now-playing");
    assert!(panes[0]["tabs"].is_null());
}

#[test]
fn the_tab_keys_step_through_a_panes_tabs_and_wrap() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Artists, STACK);
    let next = || Message::Layout(LayoutMessage::CycleTab(true));
    let prev = || Message::Layout(LayoutMessage::CycleTab(false));

    // The keyboard is in the main pane, which has no tabs: the one pane
    // that has them is stepped.
    let _ = app.update(next());
    assert!(app.panel_on_screen(PanelKind::NowPlaying));
    let _ = app.update(next());
    // A view tab takes the keyboard, and the keys keep stepping its pane.
    assert_eq!(app.current_view, View::Albums);
    let _ = app.update(next());
    assert!(app.panel_on_screen(PanelKind::Lyrics));
    assert_eq!(app.current_view, View::Artists);
    let _ = app.update(prev());
    assert!(app.view_on_screen(View::Albums));
    let _ = app.update(prev());
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, tabs(lyrics, *now-playing, albums))"
    );
}

#[test]
fn the_tab_keys_stay_with_the_pane_whose_tabs_were_used_last() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(
        View::Artists,
        "row(40, main, col(50, tabs(lyrics, now-playing), tabs(visualizer, queue)))",
    );
    let next = || Message::Layout(LayoutMessage::CycleTab(true));

    // The first pane with tabs in reading order, to begin with.
    let _ = app.update(next());
    assert!(app.panel_on_screen(PanelKind::NowPlaying));
    // A tab picked in the other pane by hand: the keys follow.
    show_tab(&mut app, QUEUE);
    assert_eq!(app.current_view, View::Queue);
    let _ = app.update(next());
    assert!(app.panel_on_screen(PanelKind::Visualizer));
    assert!(
        app.panel_on_screen(PanelKind::NowPlaying),
        "the first pane is left alone"
    );
    let _ = app.update(next());
    assert!(app.view_on_screen(View::Queue));
}

#[test]
fn the_tab_keys_do_nothing_without_tabs_or_in_theater() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Artists, "row(50, main, queue)");
    let _ = app.update(Message::Layout(LayoutMessage::CycleTab(true)));
    assert_eq!(app.settings.pane_layout, "row(50, main, queue)");

    let mut app = app_with_layout(View::Artists, STACK);
    app.theater.active = true;
    let _ = app.update(Message::Layout(LayoutMessage::CycleTab(true)));
    assert_eq!(app.settings.pane_layout, STACK);
}

#[test]
fn the_tab_keys_are_bound_to_ctrl_tab() {
    use nokkvi_data::types::hotkey_config::HotkeyAction;

    use crate::hotkeys::action_to_message;
    for (action, forward) in [
        (HotkeyAction::NextPaneTab, true),
        (HotkeyAction::PrevPaneTab, false),
    ] {
        match action_to_message(action) {
            Message::Layout(LayoutMessage::CycleTab(sent)) => assert_eq!(sent, forward),
            other => panic!("{action:?} sent {other:?}"),
        }
    }
    let next = HotkeyAction::NextPaneTab.default_binding();
    let prev = HotkeyAction::PrevPaneTab.default_binding();
    assert!(next.ctrl && !next.shift);
    assert!(prev.ctrl && prev.shift);
}

// ============================================================================
// An edit that leaves a pane without room is taken back
// ============================================================================

/// The spec on screen and the toast count, to compare after an edit.
fn spec_and_toasts(app: &crate::Nokkvi) -> (String, usize) {
    (app.layout.layout().to_spec(), app.toast.toasts.len())
}

#[test]
fn a_pane_with_a_bar_dropped_into_a_short_slot_gets_the_room_it_needs() {
    use iced::widget::pane_grid::{DragEvent, Region, Target};
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // The queue's slot is a quarter of the column; the stack below it
    // carries the player bar and its strip of tabs.
    let mut app = app_with_layout(
        View::Artists,
        "row(50, main, col(24, queue, under(tabs(lyrics, now-playing), player-bar)))",
    );
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let toasts = app.toast.toasts.len();
    let stack = pane(&app, PanelKind::Lyrics);

    let _ = app.update(Message::Layout(LayoutMessage::Dragged(
        DragEvent::Dropped {
            pane: stack,
            target: Target::Pane(pane(&app, QUEUE), Region::Center),
        },
    )));

    // Swapped. The stack is in the quarter slot now, which is too short
    // for its bar, its tabs and its panel: the split gives it what it needs
    // (this once made the whole grid disappear under the open editor).
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, col(24, under(tabs(lyrics, now-playing), player-bar), queue))"
    );
    assert_eq!(app.toast.toasts.len(), toasts);
    assert!(app.layout_active());
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let region = app.layout.regions(app.layout_grid_size())[&stack];
    let needs = 96.0 + TAB_STRIP_HEIGHT + crate::Nokkvi::chrome_height(Chrome::PlayerBar);
    assert!(region.height >= needs, "{} < {needs}", region.height);
}

#[test]
fn a_pane_is_not_split_in_a_window_with_no_room_for_one_more() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Artists, "row(50, main, queue)");
    // Two panes side by side fit; three do not.
    let _ = app.handle_window_resized(450.0, 600.0);
    assert!(app.layout_active());
    let (spec, toasts) = spec_and_toasts(&app);

    let _ = app.update(Message::Layout(LayoutMessage::Split(
        pane(&app, QUEUE),
        SplitAxis::Row,
    )));
    assert_eq!(spec_and_toasts(&app), (spec, toasts + 1));
    assert!(app.layout_active());

    // Split the other way it has the room.
    let _ = app.update(Message::Layout(LayoutMessage::Split(
        pane(&app, QUEUE),
        SplitAxis::Column,
    )));
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, col(50, queue, empty))"
    );
    assert!(app.layout_active());
}

#[test]
fn closing_a_pane_is_refused_when_its_bar_would_squeeze_the_others() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // A short window. The player bar is in the queue's pane; the pane below
    // carries the navigation and a strip of tabs. Back on the window's edge
    // the bar would take its height from that pane too.
    let mut app = app_with_layout(
        View::Artists,
        "col(55, row(50, main, under(queue, player-bar)), over(tabs(lyrics, now-playing), nav))",
    );
    // Ten pixels short of two minimum panes once the bar is docked along
    // the window's edge again.
    let height =
        2.0 * 160.0 + PANE_SPACING + crate::Nokkvi::chrome_height(Chrome::PlayerBar) - 10.0;
    let _ = app.handle_window_resized(1200.0, height);
    assert!(app.layout_active(), "the layout fits before the close");
    let (spec, toasts) = spec_and_toasts(&app);

    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(&app, QUEUE))));

    assert_eq!(spec_and_toasts(&app), (spec, toasts + 1));
    assert!(app.layout_active());
    // The keyboard was not taken from a pane that stayed.
    assert_eq!(app.current_view, View::Artists);
}

#[test]
fn a_tab_added_to_a_tight_pane_gets_its_strip_a_row() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Artists, "col(76, main, under(lyrics, player-bar))");
    let lyrics = pane(&app, PanelKind::Lyrics);
    let bar = crate::Nokkvi::chrome_height(Chrome::PlayerBar);
    let before = app.layout.regions(app.layout_grid_size())[&lyrics].height;
    assert!(
        before - bar < 96.0 + TAB_STRIP_HEIGHT,
        "the test's pane has no room for a strip as it is"
    );
    let toasts = app.toast.toasts.len();

    let _ = app.update(Message::Layout(LayoutMessage::AddTab(
        lyrics,
        PanelKind::NowPlaying,
    )));

    assert_eq!(app.toast.toasts.len(), toasts);
    assert_eq!(
        app.settings.pane_layout,
        "col(76, main, under(tabs(lyrics, *now-playing), player-bar))"
    );
    let after = app.layout.regions(app.layout_grid_size())[&lyrics].height;
    assert_eq!(after, 96.0 + TAB_STRIP_HEIGHT + bar);
}

#[test]
fn a_built_in_layout_too_big_for_the_window_is_refused() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Artists, "row(50, main, queue)");
    let _ = app.handle_window_resized(700.0, 520.0);
    assert!(app.layout_active());
    let (spec, toasts) = spec_and_toasts(&app);

    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("stage")));

    assert_eq!(spec_and_toasts(&app), (spec, toasts + 1));
    assert!(app.layout_active());
}

#[test]
fn a_layout_never_holds_more_panels_than_a_saved_one_may() {
    use nokkvi_data::types::pane_layout::MAX_PANES;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // Six panes, with tabs behind one of them: eleven panels.
    let mut app = app_with_layout(
        View::Artists,
        "row(30, main, row(50, col(50, empty, col(50, empty, empty)), \
         col(50, empty, tabs(lyrics, now-playing, visualizer, queue, albums, songs))))",
    );
    let _ = app.handle_window_resized(2400.0, 1600.0);
    assert_eq!(app.layout.layout().leaves().len(), MAX_PANES - 1);
    let stack = pane(&app, PanelKind::Lyrics);

    // The twelfth goes in.
    let _ = app.update(Message::Layout(LayoutMessage::AddTab(
        stack,
        PanelKind::View(PaneView::Genres),
    )));
    assert_eq!(app.layout.layout().leaves().len(), MAX_PANES);
    let (spec, toasts) = spec_and_toasts(&app);

    // A thirteenth is refused, as a tab or as a split, and what is saved
    // still reads back.
    let _ = app.update(Message::Layout(LayoutMessage::AddTab(
        stack,
        PanelKind::NowPlaying,
    )));
    let _ = app.update(Message::Layout(LayoutMessage::Split(
        pane(&app, PanelKind::Main),
        SplitAxis::Column,
    )));
    assert_eq!(spec_and_toasts(&app), (spec, toasts + 2));
    assert!(PaneLayout::parse(&app.settings.pane_layout).is_ok());
}

// ============================================================================
// The cover panes' own fit
// ============================================================================

/// The Cover Fit rows of `surface`'s right-click menu.
fn cover_fit_rows(
    surface: crate::update::layout::PlayingSurface,
) -> Vec<crate::widgets::context_menu::PanelMenuEntry<Message>> {
    use crate::update::pane_settings::PaneSetting;
    test_app()
        .playing_panel_menu(surface, false)
        .into_iter()
        .filter(|entry| {
            matches!(
                entry.message,
                Message::Layout(LayoutMessage::SetPaneSetting(PaneSetting::CoverFit, _))
            )
        })
        .collect()
}

#[test]
fn a_cover_pane_follows_the_cover_pane_fit_and_theater_its_own() {
    use nokkvi_data::types::player_settings::{ArtworkColumnMode, ArtworkCover, CoverPaneFit};

    use crate::{update::layout::PlayingSurface, widgets::base_slot_list_layout::PanelShape};
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let (mode, fit, theater_fit, cover) = (
        crate::theme::artwork_column_mode(),
        crate::theme::cover_pane_fit(),
        crate::theme::theater_cover_fit(),
        crate::theme::artwork_cover(),
    );
    // The artwork column never shows in the views; the cover panes stretch
    // and Theater Mode crops.
    crate::theme::set_artwork_column_mode(ArtworkColumnMode::Never);
    crate::theme::set_cover_pane_fit(CoverPaneFit::Stretch);
    crate::theme::set_theater_cover_fit(CoverPaneFit::Crop);
    crate::theme::set_artwork_cover(ArtworkCover::Show);

    let app = test_app();
    let shape = |surface| app.playing_panel_shape(surface);
    let shapes = [
        shape(PlayingSurface::NowPlaying),
        shape(PlayingSurface::Artwork),
        shape(PlayingSurface::Theater),
        shape(PlayingSurface::Lyrics),
    ];
    // Each pane that shows the cover lists the three fits, the one in force
    // checked; the others' menus do not.
    let entries = cover_fit_rows(PlayingSurface::NowPlaying);
    use crate::widgets::context_menu::{PanelMenuLead, PanelMenuMark};
    let checked: Vec<bool> = entries
        .iter()
        .map(|entry| entry.mark == PanelMenuMark::Choice(true))
        .collect();
    let leads: Vec<PanelMenuLead> = entries.iter().map(|entry| entry.lead).collect();
    let labels: Vec<&str> = entries.iter().map(|entry| entry.label).collect();
    let others = [
        PlayingSurface::Theater,
        PlayingSurface::Visualizer,
        PlayingSurface::Lyrics,
    ]
    .map(|surface| cover_fit_rows(surface).len());
    // A Now Playing pane with its cover hidden has no cover to fit.
    crate::theme::set_artwork_cover(ArtworkCover::HideEverywhere);
    let hidden = (
        cover_fit_rows(PlayingSurface::NowPlaying).len(),
        shape(PlayingSurface::NowPlaying),
    );

    crate::theme::set_artwork_column_mode(mode);
    crate::theme::set_cover_pane_fit(fit);
    crate::theme::set_theater_cover_fit(theater_fit);
    crate::theme::set_artwork_cover(cover);

    assert_eq!(
        shapes,
        [
            PanelShape::CoverPane(CoverPaneFit::Stretch),
            PanelShape::CoverPane(CoverPaneFit::Stretch),
            PanelShape::CoverPane(CoverPaneFit::Crop),
            PanelShape::Fill,
        ]
    );
    assert_eq!(checked, [false, false, true]);
    assert_eq!(labels, ["Native Shape", "Crop to Fill", "Stretch to Fill"]);
    // The three are a titled group of the menu.
    assert_eq!(
        leads,
        [
            PanelMenuLead::Title("Cover Fit"),
            PanelMenuLead::None,
            PanelMenuLead::None
        ]
    );
    assert_eq!(others, [0, 0, 0]);
    assert_eq!(hidden, (0, PanelShape::Fill));
}

#[test]
fn the_covers_menu_sends_its_fit() {
    use nokkvi_data::types::player_settings::CoverPaneFit;

    use crate::update::layout::PlayingSurface;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    use crate::update::pane_settings::{PaneSetting, PaneSettingValue};
    let entries = cover_fit_rows(PlayingSurface::NowPlaying);
    // Each row sends its fit under the Settings row's word for it, which is
    // what the Settings row's own write carries.
    let sent: Vec<CoverPaneFit> = entries
        .into_iter()
        .map(|entry| match entry.message {
            Message::Layout(LayoutMessage::SetPaneSetting(
                PaneSetting::CoverFit,
                PaneSettingValue::Choice(label),
            )) => {
                assert!(CoverPaneFit::LABELS.contains(&label), "{label}");
                CoverPaneFit::from_label(label)
            }
            other => panic!("a fit entry sent {other:?}"),
        })
        .collect();
    assert_eq!(sent, CoverPaneFit::ALL);
}

// ============================================================================
// Pane focus by direction reaches every pane that shows a view
// ============================================================================

fn focus(app: &mut crate::Nokkvi, direction: Direction) {
    let _ = app.update(Message::Layout(LayoutMessage::FocusNeighbour(direction)));
}

#[test]
fn focus_reaches_a_view_further_down_the_next_column() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // The owner's layout: the main view (the queue) with the player bar on
    // it, and to its right a column of cover, lyrics, and a pane whose
    // Songs tab is up. The cover touches the main pane's top-right corner
    // and shows no list; the list is at the bottom of that column.
    let mut app = app_with_layout(
        View::Queue,
        "row(64, over(main, player-bar), col(48, now-playing, col(40, lyrics, tabs(visualizer, *songs))))",
    );
    assert_eq!(app.current_view, View::Queue);

    focus(&mut app, Direction::Right);
    assert_eq!(app.current_view, View::Songs);
    // Nothing further right, above it only panes with no list.
    focus(&mut app, Direction::Right);
    focus(&mut app, Direction::Up);
    assert_eq!(app.current_view, View::Songs);

    focus(&mut app, Direction::Left);
    assert_eq!(app.current_view, View::Queue);
    // With the Visualizer tab up the pane has no list to take the keyboard.
    show_tab(&mut app, PanelKind::Visualizer);
    focus(&mut app, Direction::Right);
    assert_eq!(app.current_view, View::Queue);
}

#[test]
fn focus_prefers_the_pane_straight_across_then_the_nearest() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // Left column: albums over artists. Right column: main over queue.
    let mut app = app_with_layout(
        View::Songs,
        "row(50, col(50, albums, artists), col(50, main, queue))",
    );
    let _ = app.handle_switch_view(View::Artists);

    // Straight across from the bottom-left pane is the bottom-right one.
    focus(&mut app, Direction::Right);
    assert_eq!(app.current_view, View::Queue);
    focus(&mut app, Direction::Up);
    assert_eq!(app.current_view, View::Songs);
    focus(&mut app, Direction::Left);
    assert_eq!(app.current_view, View::Albums);
    focus(&mut app, Direction::Down);
    assert_eq!(app.current_view, View::Artists);
}

#[test]
fn focus_reaches_a_pane_that_is_only_diagonal() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // Top row: main beside the cover. Bottom row: lyrics beside the queue.
    // The queue is below and to the right of the main pane; nothing with a
    // list is straight below or straight right of it.
    let mut app = app_with_layout(
        View::Albums,
        "col(50, row(50, main, now-playing), row(50, lyrics, queue))",
    );

    focus(&mut app, Direction::Down);
    assert_eq!(app.current_view, View::Queue);
    focus(&mut app, Direction::Up);
    assert_eq!(app.current_view, View::Albums);
    focus(&mut app, Direction::Right);
    assert_eq!(app.current_view, View::Queue);
    focus(&mut app, Direction::Left);
    assert_eq!(app.current_view, View::Albums);
}

// ============================================================================
// The focus ring shows after a key or a click, and not in an idle window
// ============================================================================

#[test]
fn the_focus_ring_is_down_until_the_keyboard_or_a_pane_is_used() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    // A layout that just arrived, a window nobody touched: no ring.
    assert!(!app.focus_ring_shown());

    focus(&mut app, Direction::Right);
    assert!(app.focus_ring_shown());
    assert!(app.layout.ring_timer);

    // The timer running out before the ring's time is up re-arms.
    let _ = app.update(Message::Layout(LayoutMessage::FocusRingTick));
    assert!(app.focus_ring_shown());
    assert!(app.layout.ring_timer);
    // Its time up: the ring goes.
    app.layout.ring_until = Some(std::time::Instant::now() - std::time::Duration::from_millis(1));
    let _ = app.update(Message::Layout(LayoutMessage::FocusRingTick));
    assert!(!app.focus_ring_shown());
    assert!(!app.layout.ring_timer);

    // A click in a pane, a key, a nav tab: each brings it back.
    let _ = app.update(Message::Layout(LayoutMessage::PaneClicked(pane(
        &app, QUEUE,
    ))));
    assert!(app.focus_ring_shown());
    app.layout.ring_until = None;
    let _ = app.show_focus_ring();
    assert!(app.focus_ring_shown());
    app.layout.ring_until = None;
    let _ = app.handle_switch_view(View::Queue);
    assert!(app.focus_ring_shown());
}

#[test]
fn the_focus_ring_stays_up_in_the_editor_and_never_shows_without_panes() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(app.focus_ring_shown());
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(!app.focus_ring_shown());

    // One view fills the window: no ring to time, no timer started.
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    let _ = app.show_focus_ring();
    assert!(!app.focus_ring_shown());
    assert!(!app.layout.ring_timer);
}

// ============================================================================
// A pane carried by its title bar
// ============================================================================

#[test]
fn a_held_pane_is_drawn_by_the_overlay_from_the_press_on() {
    use iced::widget::pane_grid::DragEvent;

    use crate::app_message::CrossPaneDragMessage;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let queue = pane(&app, QUEUE);
    let moved = |app: &mut crate::Nokkvi, x: f32, y: f32| {
        let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Moved(
            iced::Point::new(x, y),
        )));
    };
    assert_eq!(app.lifted_pane(), None);
    assert!(app.pane_drag_layers().is_empty());

    // Pressed on its title bar and held still: the grid's own drawing of a
    // picked pane is clipped to a box at the grab point, so the overlay
    // takes over at once, with the pane's place and no tag yet.
    moved(&mut app, 900.0, 140.0);
    let _ = app.update(Message::Layout(LayoutMessage::Dragged(DragEvent::Picked {
        pane: queue,
    })));
    assert_eq!(app.lifted_pane(), Some(queue));
    assert!(!app.pane_carried());
    assert_eq!(app.pane_drag_layers().len(), 1);
    moved(&mut app, 905.0, 144.0);
    assert!(!app.pane_carried(), "inside the deadband");

    // Carried away: the tag joins it at the cursor.
    moved(&mut app, 600.0, 300.0);
    assert!(app.pane_carried());
    assert_eq!(app.pane_drag_layers().len(), 2);

    // Let go over nothing: back as it was.
    let _ = app.update(Message::Layout(LayoutMessage::Dragged(
        DragEvent::Canceled { pane: queue },
    )));
    assert_eq!(app.lifted_pane(), None);
    assert!(!app.pane_carried());
    assert!(app.pane_drag_layers().is_empty());
}

// ============================================================================
// The Track Info panel
// ============================================================================

#[test]
fn the_track_info_panel_shows_the_playing_song_and_its_format() {
    let mut app = app_with_layout(
        View::Albums,
        "row(60, main, col(30, track-info, now-playing))",
    );
    // Nothing loaded: the app's own placeholder title, and no format.
    let idle = app.track_info_lines().expect("the placeholder title");
    assert_eq!(idle.first, app.playback.title);
    assert_eq!(idle.format, None);

    app.playback.title = "Calais Ferryport".to_string();
    app.playback.artist = "Biosphere".to_string();
    app.playback.album = "Shenzhou".to_string();
    app.playback.format_suffix = "flac".to_string();
    app.playback.sample_rate = 44_100;
    app.playback.bitrate = 1482;
    let lines = app.track_info_lines().expect("a song is loaded");
    assert_eq!(
        (
            lines.first.as_str(),
            lines.second.as_str(),
            lines.third.as_str()
        ),
        ("Calais Ferryport", "Biosphere", "Shenzhou")
    );
    assert_eq!(
        lines.format.as_deref(),
        Some("FLAC 44.1kHz \u{b7} 1482kbps")
    );
    assert!(!lines.is_radio);

    // A station: its name first, then what it announces.
    seed_radio_playback(&mut app);
    let lines = app.track_info_lines().expect("a station plays");
    assert!(lines.is_radio);
    assert!(!lines.first.is_empty());
}

#[test]
fn the_track_info_panel_lists_details_only_in_a_pane_with_room_for_them() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // Half the height of the column beside the main view: room for the
    // heading and a table.
    let app = app_with_layout(
        View::Albums,
        "row(60, main, col(50, track-info, now-playing))",
    );
    assert!(app.track_info_lists_details());

    // The owner's row beside the player bar: the heading alone.
    let mut app = app_with_layout(View::Albums, BAR_ROW);
    assert!(app.panel_on_screen(PanelKind::TrackInfo));
    assert!(!app.track_info_lists_details());

    // Nor where the panel is not drawn: behind another tab, behind
    // Settings, in Theater Mode.
    let mut tabbed = app_with_layout(View::Albums, "row(60, main, tabs(now-playing, track-info))");
    assert!(!tabbed.track_info_lists_details());
    show_tab(&mut tabbed, PanelKind::TrackInfo);
    assert!(tabbed.track_info_lists_details());
    tabbed.theater.active = true;
    assert!(!tabbed.track_info_lists_details());
    let _ = app.handle_switch_view(View::Settings);
    assert!(!app.track_info_lists_details());
}

#[test]
fn the_track_info_table_is_the_songs_get_info_less_its_heading() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(
        View::Albums,
        "row(60, main, col(50, track-info, now-playing))",
    );
    app.playback.title = "Calais Ferryport".to_string();
    app.scrobble.tracked_song_id = Some("song-1".to_string());
    assert_eq!(app.track_info_song(), Some("song-1"));
    // Nothing fetched yet: the heading stands alone.
    assert!(app.track_info_details().is_empty());

    let row = |label: &str, value: &str| (label.to_string(), value.to_string());
    let long = "word ".repeat(60);
    let rows = vec![
        row("Title", "Calais Ferryport"),
        row("Path", "Biosphere/Shenzhou/02.flac"),
        row("Artist", "Biosphere"),
        row("Album", "Shenzhou"),
        row("Year", "2002"),
        row("Comment", &long),
        row("Tags", "2"),
        // A tag of the same name as a heading row is a row of its own.
        row("Title", "calais ferryport"),
        row("lyrics", "first line\nsecond line"),
    ];
    // The answer is for the song that plays: it lands.
    let _ = app.track_info.plan(Some("song-1"));
    let _ = app.update(Message::Layout(LayoutMessage::TrackInfoLoaded(
        "song-1".to_string(),
        Some(rows),
    )));
    let shown = app.track_info_details();
    let labels: Vec<&str> = shown.iter().map(|(label, _)| label.as_ref()).collect();
    assert_eq!(
        labels,
        ["Path", "Year", "Comment", "Tags", "Title", "lyrics"]
    );
    // Long and many-line values are cut, as Get Info shows them folded.
    let value = |label: &str| {
        shown
            .iter()
            .rev()
            .find(|(l, _)| l == label)
            .map(|(_, v)| v.to_string())
            .unwrap()
    };
    assert_eq!(value("Year"), "2002");
    assert!(value("Comment").ends_with('\u{2026}'));
    assert!(value("Comment").chars().count() <= 121);
    assert_eq!(value("lyrics"), "first line\u{2026}");

    // An answer for a song the panel has left changes nothing.
    let _ = app.update(Message::Layout(LayoutMessage::TrackInfoLoaded(
        "song-0".to_string(),
        Some(vec![row("Year", "1997")]),
    )));
    assert_eq!(app.track_info_details().len(), 6);

    // The next song: its rows are not the last one's.
    app.scrobble.tracked_song_id = Some("song-2".to_string());
    assert!(app.track_info_details().is_empty());
}

#[test]
fn a_station_lists_its_stream_under_the_heading() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(
        View::Albums,
        "row(60, main, col(50, track-info, now-playing))",
    );
    seed_radio_playback(&mut app);
    app.playback.format_suffix = "mp3".to_string();
    app.playback.bitrate = 128;
    // No song to ask the server about.
    assert_eq!(app.track_info_song(), None);
    let shown = app.track_info_details();
    let labels: Vec<&str> = shown.iter().map(|(label, _)| label.as_ref()).collect();
    assert_eq!(labels, ["Stream URL", "Codec", "Bitrate"]);
    assert_eq!(shown[1].1, "MP3");
    assert_eq!(shown[2].1, "128 kbps");
}

#[test]
fn the_track_info_tick_asks_nothing_without_a_session() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(
        View::Albums,
        "row(60, main, col(50, track-info, now-playing))",
    );
    app.playback.title = "Calais Ferryport".to_string();
    app.scrobble.tracked_song_id = Some("song-1".to_string());
    // No backend (the test app has none): nothing is claimed, so the first
    // tick of a session still asks.
    assert!(app.track_info_tick().is_none());
    assert_eq!(
        app.track_info.plan(Some("song-1")).as_deref(),
        Some("song-1")
    );
}

#[test]
fn the_track_info_panel_is_no_list_for_the_keyboard() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // main | track-info | queue: Ctrl+Right steps over the panel.
    let mut app = app_with_layout(View::Albums, "row(40, main, row(50, track-info, queue))");
    assert!(app.panel_on_screen(PanelKind::TrackInfo));
    focus(&mut app, Direction::Right);
    assert_eq!(app.current_view, View::Queue);
}

// ============================================================================
// The editor always opens
// ============================================================================

#[test]
fn the_editor_opens_on_a_layout_with_no_room_to_spare_for_its_chrome() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // The owner's lockout: a small pane with the player bar docked under
    // it, sized to just fit. With a title bar and the bar's handle added it
    // would not, and the editor used to refuse to open on it.
    let mut app = app_with_layout(View::Albums, "col(70, main, under(track-info, player-bar))");
    let bar = crate::Nokkvi::chrome_height(Chrome::PlayerBar);
    let nav = crate::Nokkvi::chrome_height(Chrome::NavBar);
    // The track-info pane: 30% of the grid, a few pixels over what its
    // panel and the bar need.
    let height = nav + (96.0 + bar + 6.0) / 0.3;
    let _ = app.handle_window_resized(1200.0, height);
    assert!(app.layout_active());
    let toasts = app.toast.toasts.len();

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));

    assert!(app.layout.editing);
    assert!(app.layout_active(), "the panes are drawn for the editor");
    assert!(app.chrome_handles_shown());
    assert_eq!(app.toast.toasts.len(), toasts, "no refusal");
    // And it closes back to the same panes.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(app.layout_active());
}

#[test]
fn the_editor_opens_in_a_window_too_small_for_the_panes() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, row(50, queue, now-playing))");
    let _ = app.handle_window_resized(420.0, 500.0);
    assert!(!app.layout_fits());
    assert!(!app.layout_active(), "the focused view fills the window");

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));

    // The panes are cramped, and there: closing one, or picking a smaller
    // layout, is how this gets fixed.
    assert!(app.layout.editing);
    assert!(app.layout_active());
    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(
        &app,
        PanelKind::NowPlaying,
    ))));
    assert_eq!(app.settings.pane_layout, "row(50, main, queue)");
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(app.layout_active(), "two panes fit where three did not");
}

// ============================================================================
// The player bar as a pane's panel
// ============================================================================

const BAR_ROW: &str = "col(78, row(60, main, queue), row(30, track-info, player-bar))";

#[test]
fn the_player_bar_panel_is_the_player_bar() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, BAR_ROW);
    let bar_pane = pane(&app, PanelKind::PlayerBar);

    assert_eq!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Panel(bar_pane)
    );
    // No bar is docked along the window's bottom edge: the grid runs to it.
    assert_eq!(app.window_chrome_height(ChromeEdge::Bottom), 0.0);
    let region = app.layout.regions(app.layout_grid_size())[&bar_pane];
    let origin = app.layout_grid_origin();
    assert_eq!(origin.y + region.y + region.height, app.window.height);
    // The bar spans its pane, centred in the pane's height, beside the
    // Track Info pane on its left.
    let bar = app.chrome_rect(Chrome::PlayerBar);
    assert_eq!((bar.x, bar.width), (origin.x + region.x, region.width));
    assert_eq!(app.chrome_pane_width(Chrome::PlayerBar), Some(region.width));
    let spare = region.height - bar.height;
    assert_eq!(bar.y, origin.y + region.y + spare / 2.0);
    let info = app.layout.regions(app.layout_grid_size())[&pane(&app, PanelKind::TrackInfo)];
    assert!(info.x + info.width < region.x);
    assert_eq!(info.y, region.y);
    // What rides on the player bar rides over it there.
    let span = app.bottom_chrome_span();
    assert_eq!((span.left, span.width), (bar.x, bar.width));

    // In the editor it has its pane's title bar and no handle of its own.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert_eq!(app.chrome_handle_height(Chrome::PlayerBar), 0.0);
    assert_eq!(app.chrome_handle_height(Chrome::NavBar), PANE_TITLE_HEIGHT);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));

    // Behind Settings the panes are not drawn: the bar is at home.
    let _ = app.handle_switch_view(View::Settings);
    assert_eq!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Window(ChromeEdge::Bottom)
    );
}

#[test]
fn the_player_bar_goes_home_when_its_pane_closes_or_its_tab_is_covered() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let home = ChromePlace::Window(ChromeEdge::Bottom);
    let mut app = app_with_layout(View::Albums, BAR_ROW);
    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(
        &app,
        PanelKind::PlayerBar,
    ))));
    assert_eq!(
        app.settings.pane_layout,
        "col(78, row(60, main, queue), track-info)"
    );
    assert_eq!(app.chrome_place(Chrome::PlayerBar), home);

    // As a tab: the bar is the pane's panel only while its tab is up.
    let mut app = app_with_layout(
        View::Albums,
        "col(78, row(60, main, queue), tabs(player-bar, track-info))",
    );
    assert!(matches!(
        app.chrome_place(Chrome::PlayerBar),
        ChromePlace::Panel(_)
    ));
    show_tab(&mut app, PanelKind::TrackInfo);
    assert_eq!(app.chrome_place(Chrome::PlayerBar), home);
    assert_eq!(
        app.bottom_chrome_reserve(),
        crate::Nokkvi::chrome_height(Chrome::PlayerBar)
    );
}

// ============================================================================
// Each pane has its own minimum size
// ============================================================================

#[test]
fn the_player_bars_row_can_be_as_short_as_the_bar() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // The owner's row: Track Info to the left of the player bar, under the
    // rest. Asked for at 5% of the height, it is the bar's height, not the
    // 160 px a list needs.
    let app = app_with_layout(
        View::Albums,
        "col(95, row(60, main, queue), row(30, track-info, player-bar))",
    );
    let bar = crate::Nokkvi::chrome_height(Chrome::PlayerBar);
    let regions = app.layout.regions(app.layout_grid_size());
    let bar_pane = regions[&pane(&app, PanelKind::PlayerBar)];
    let info_pane = regions[&pane(&app, PanelKind::TrackInfo)];

    assert!(app.layout_active());
    assert_eq!(
        bar_pane.height,
        bar.max(72.0),
        "no band over or under the bar"
    );
    assert_eq!(info_pane.height, bar_pane.height);
    assert_eq!(app.chrome_rect(Chrome::PlayerBar).height, bar);
    // The lists above took what the row left.
    let main = regions[&pane(&app, PanelKind::Main)];
    assert_eq!(
        main.height + PANE_SPACING + bar_pane.height,
        app.layout_grid_size().height
    );
    // Saved as the user set it.
    assert_eq!(
        app.settings.pane_layout,
        "col(95, row(60, main, queue), row(30, track-info, player-bar))"
    );
}

#[test]
fn a_list_keeps_its_160_px_and_a_layout_fits_by_its_shape() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // The queue asked for 3% of the height.
    let mut app = app_with_layout(View::Albums, "col(97, main, queue)");
    let queue = app.layout.regions(app.layout_grid_size())[&pane(&app, QUEUE)];
    assert_eq!(queue.height, 160.0);
    assert!(app.layout_active());

    // Two lists need 324 px of grid whatever the split says: under that the
    // focused view fills the window, as before.
    let chrome = crate::Nokkvi::chrome_height(Chrome::PlayerBar)
        + crate::Nokkvi::chrome_height(Chrome::NavBar);
    let _ = app.handle_window_resized(1200.0, chrome + 323.0);
    assert!(!app.layout_fits());
    let _ = app.handle_window_resized(1200.0, chrome + 324.0);
    assert!(app.layout_fits());
}

#[test]
fn the_editor_gives_each_pane_room_for_its_title_bar() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(
        View::Albums,
        "col(95, main, row(30, track-info, player-bar))",
    );
    let bar = crate::Nokkvi::chrome_height(Chrome::PlayerBar);
    let row = |app: &crate::Nokkvi| {
        app.layout.regions(app.layout_grid_size())[&pane(app, PanelKind::PlayerBar)].height
    };
    assert_eq!(row(&app), bar.max(72.0));

    // Open, the row is taller by the title bar; closed, it is back.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert_eq!(row(&app), bar.max(72.0) + PANE_TITLE_HEIGHT);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert_eq!(row(&app), bar.max(72.0));
    assert_eq!(
        app.settings.pane_layout,
        "col(95, main, row(30, track-info, player-bar))"
    );
}

// ============================================================================
// The metadata strip as a pane's panel
// ============================================================================

/// A strip mode for the length of a test, and the strip back on its bar
/// after it.
struct StripModeGuard(nokkvi_data::types::player_settings::TrackInfoDisplay);

impl StripModeGuard {
    fn set(mode: nokkvi_data::types::player_settings::TrackInfoDisplay) -> Self {
        let saved = crate::theme::track_info_display();
        crate::theme::set_strip_or_mini(mode);
        Self(saved)
    }
}

impl Drop for StripModeGuard {
    fn drop(&mut self) {
        crate::theme::set_strip_or_mini(self.0);
        crate::theme::set_strip_in_pane(false);
        crate::theme::set_seek_in_pane(false);
    }
}

const STRIP_ROW: &str = "col(99, row(60, main, queue), metadata-strip)";

#[test]
fn the_metadata_strip_pane_takes_the_strip_from_the_player_bar() {
    use nokkvi_data::types::player_settings::TrackInfoDisplay;

    use crate::widgets::{
        player_bar::{PLAYER_BAR_STRIP_EXTENT, player_bar_height},
        track_info_strip::STRIP_HEIGHT,
    };
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = StripModeGuard::set(TrackInfoDisplay::PlayerBarAbove);
    let with_strip = player_bar_height();

    let mut app = app_with_layout(View::Albums, STRIP_ROW);
    assert!(app.panel_on_screen(PanelKind::MetadataStrip));
    // The strip is drawn in one place: the bar gave it up, and is shorter.
    assert!(crate::theme::strip_in_pane());
    assert!(!crate::theme::show_player_bar_strip());
    assert_eq!(player_bar_height(), with_strip - PLAYER_BAR_STRIP_EXTENT);
    // Asked for at 1% of the height, the pane is the strip's one row.
    let strip = app.layout.regions(app.layout_grid_size())[&pane(&app, PanelKind::MetadataStrip)];
    assert_eq!(strip.height, STRIP_HEIGHT);

    // Closing the pane puts the strip back on the bar.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(
        &app,
        PanelKind::MetadataStrip,
    ))));
    assert_eq!(app.settings.pane_layout, "row(60, main, queue)");
    assert!(!crate::theme::strip_in_pane());
    assert_eq!(player_bar_height(), with_strip);
}

#[test]
fn the_strip_is_back_on_its_bar_wherever_the_panes_are_not_drawn() {
    use nokkvi_data::types::player_settings::TrackInfoDisplay;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = StripModeGuard::set(TrackInfoDisplay::PlayerBar);
    let mut app = app_with_layout(View::Albums, STRIP_ROW);
    assert!(!crate::theme::show_player_bar_strip());

    // Behind Settings.
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Settings),
    ));
    assert!(crate::theme::show_player_bar_strip());
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Albums),
    ));
    assert!(!crate::theme::show_player_bar_strip());

    // In Theater Mode, where the bar is all there is to name the song.
    app.theater.active = true;
    let _ = app.settle_pane_layout();
    assert!(crate::theme::show_player_bar_strip());
    app.theater.active = false;
    let _ = app.settle_pane_layout();
    assert!(!crate::theme::show_player_bar_strip());

    // In a window too small for the panes.
    let _ = app.update(Message::WindowResized(400.0, 200.0));
    assert!(!app.layout_active());
    assert!(crate::theme::show_player_bar_strip());
    let _ = app.update(Message::WindowResized(1200.0, 800.0));
    assert!(app.layout_active());
    assert!(!crate::theme::show_player_bar_strip());

    // Behind another tab of its pane.
    let mut app = app_with_layout(
        View::Albums,
        "col(80, row(60, main, queue), tabs(metadata-strip, track-info))",
    );
    assert!(!crate::theme::show_player_bar_strip());
    show_tab(&mut app, PanelKind::TrackInfo);
    assert!(crate::theme::show_player_bar_strip());
    show_tab(&mut app, PanelKind::MetadataStrip);
    assert!(!crate::theme::show_player_bar_strip());
}

#[test]
fn whether_the_panes_fit_does_not_depend_on_where_the_strip_is_drawn() {
    use nokkvi_data::types::player_settings::TrackInfoDisplay;

    use crate::widgets::track_info_strip::STRIP_HEIGHT;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = StripModeGuard::set(TrackInfoDisplay::PlayerBarAbove);
    let mut app = app_with_layout(View::Albums, STRIP_ROW);
    // The least window the panes fit in, measured with the strip in its
    // pane: the bars, the lists' 160 px, the gap and the strip's row.
    let least = crate::Nokkvi::chrome_height(Chrome::PlayerBar)
        + crate::Nokkvi::chrome_height(Chrome::NavBar)
        + 160.0
        + PANE_SPACING
        + STRIP_HEIGHT;
    let _ = app.update(Message::WindowResized(1200.0, least));
    assert!(app.layout_active());
    assert!(crate::theme::strip_in_pane());

    // Behind Settings the strip is on the bar again and the bar is taller,
    // but the panes still fit: coming back draws them, where a fit measured
    // with the taller bar would have left one view filling the window.
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Settings),
    ));
    assert!(!crate::theme::strip_in_pane());
    assert!(app.layout_fits());
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Albums),
    ));
    assert!(app.layout_active());

    // One pixel less and they do not, drawn or not.
    let _ = app.update(Message::WindowResized(1200.0, least - 1.0));
    assert!(!app.layout_fits());
    assert!(!crate::theme::strip_in_pane());
    assert!(!app.layout_fits());
}

#[test]
fn the_metadata_strip_pane_takes_the_strip_row_from_the_top_chrome() {
    use nokkvi_data::types::player_settings::TrackInfoDisplay;

    use crate::widgets::{
        slot_list::top_chrome_height, track_info_strip::STRIP_HEIGHT_WITH_SEPARATOR,
    };
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = StripModeGuard::set(TrackInfoDisplay::TopBarUnder);
    let with_strip = top_chrome_height();

    let app = app_with_layout(View::Albums, STRIP_ROW);
    assert!(app.panel_on_screen(PanelKind::MetadataStrip));
    assert!(!crate::theme::show_top_bar_under_strip());
    assert_eq!(
        top_chrome_height(),
        with_strip - STRIP_HEIGHT_WITH_SEPARATOR
    );
}

#[test]
fn a_layout_refused_for_room_leaves_the_strip_in_its_pane() {
    use nokkvi_data::types::player_settings::TrackInfoDisplay;

    use crate::widgets::track_info_strip::STRIP_HEIGHT;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = StripModeGuard::set(TrackInfoDisplay::PlayerBarAbove);
    let mut app = app_with_layout(View::Albums, STRIP_ROW);
    let least = crate::Nokkvi::chrome_height(Chrome::PlayerBar)
        + crate::Nokkvi::chrome_height(Chrome::NavBar)
        + 160.0
        + PANE_SPACING
        + STRIP_HEIGHT;
    let _ = app.update(Message::WindowResized(1200.0, least));
    assert!(app.layout_active());

    // Stack has two panes in a column: no room, with the strip back on the
    // bar (as it would be under Stack) less still. Trying it moves nothing.
    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("stack")));
    assert_eq!(app.settings.pane_layout, STRIP_ROW);
    assert!(app.panel_on_screen(PanelKind::MetadataStrip));
    assert!(crate::theme::strip_in_pane());
    assert!(!crate::theme::show_player_bar_strip());
}

#[test]
fn the_metadata_strip_panel_is_no_list_for_the_keyboard() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = StripModeGuard::set(nokkvi_data::types::player_settings::TrackInfoDisplay::Off);
    // main | metadata-strip | queue: Ctrl+Right steps over the panel.
    let mut app = app_with_layout(
        View::Albums,
        "row(40, main, row(50, metadata-strip, queue))",
    );
    assert!(app.panel_on_screen(PanelKind::MetadataStrip));
    focus(&mut app, Direction::Right);
    assert_eq!(app.current_view, View::Queue);
}

// ============================================================================
// The free canvas: a layout without a main pane
// ============================================================================

fn press_key(app: &mut crate::Nokkvi, key: iced::keyboard::Key) {
    let _ = app.handle_raw_key_event(
        key,
        None,
        iced::keyboard::Modifiers::default(),
        iced::event::Status::Ignored,
    );
}

#[test]
fn the_blank_layout_is_one_empty_pane_with_no_view_drawn() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::Albums;

    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("blank")));

    assert_eq!(app.settings.pane_layout, "empty");
    assert!(app.layout_active());
    assert!(app.layout.is_single());
    assert!(!app.layout.is_classic());
    assert!(app.views_on_screen().is_empty());
    assert!(!app.view_on_screen(View::Albums));
    assert!(!app.keyboard_has_list());
    assert_eq!(app.focused_pane(), None);
}

#[test]
fn the_main_view_goes_into_a_pane_of_a_layout_without_one() {
    let mut app = app_with_layout(View::Albums, "row(50, empty, now-playing)");
    assert!(!app.layout.has_main());
    let empty = pane(&app, PanelKind::Empty);

    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(
        empty,
        PanelKind::Main,
    )));

    assert_eq!(app.layout.layout().to_spec(), "row(50, main, now-playing)");
    assert!(app.view_on_screen(View::Albums));
    assert!(app.keyboard_has_list());
    assert_eq!(app.focused_pane(), Some(pane(&app, PanelKind::Main)));
    // A second one is refused, and it is never a tab.
    let cover = pane(&app, PanelKind::NowPlaying);
    let _ = app.update(Message::Layout(LayoutMessage::AddTab(
        cover,
        PanelKind::Main,
    )));
    assert_eq!(app.layout.layout().to_spec(), "row(50, main, now-playing)");
}

#[test]
fn the_blank_canvas_filled_with_the_main_view_alone_is_the_default_layout() {
    let mut app = app_with_layout(View::Albums, "empty");
    let only = pane(&app, PanelKind::Empty);

    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(
        only,
        PanelKind::Main,
    )));

    assert_eq!(app.settings.pane_layout, "");
    assert!(app.layout.is_classic());
    assert!(!app.layout_active());
    assert!(app.view_on_screen(View::Albums));
}

#[test]
fn one_pinned_view_alone_is_drawn_as_a_pane_that_fills_the_window() {
    let app = app_with_layout(View::Albums, "queue");

    assert!(app.layout_active());
    assert_eq!(app.views_on_screen(), vec![View::Queue]);
    // The keyboard is on the one list there is.
    assert_eq!(app.current_view, View::Queue);
    // One pane is the whole content area: its page may stack its cover.
    assert!(!app.view_box(View::Queue).in_pane);
}

#[test]
fn a_nav_tab_opens_its_view_over_a_layout_without_a_main_pane() {
    let mut app = app_with_layout(View::Albums, "row(50, now-playing, lyrics)");
    assert!(app.layout_active());
    assert!(!app.main_view_zoomed());

    let _ = app.handle_switch_view(View::Artists);

    assert!(app.main_view_zoomed());
    assert!(!app.layout_active());
    assert_eq!(app.views_on_screen(), vec![View::Artists]);
    assert_eq!(app.view_box(View::Artists), app.full_content_box());
    assert!(app.keyboard_has_list());
    assert!(!app.panel_on_screen(PanelKind::NowPlaying));

    // Another tab swaps the view; the same tab again gives the panes back.
    let _ = app.handle_switch_view(View::Songs);
    assert!(app.main_view_zoomed());
    assert_eq!(app.views_on_screen(), vec![View::Songs]);
    let _ = app.handle_switch_view(View::Songs);
    assert!(!app.main_view_zoomed());
    assert!(app.layout_active());
    assert!(app.panel_on_screen(PanelKind::NowPlaying));
    assert!(app.views_on_screen().is_empty());
}

/// A click on the playing song opens its view and leaves it open: the second
/// press of a double click is no nav tab pressed again.
#[test]
fn a_double_click_on_the_song_leaves_the_view_it_opened() {
    use nokkvi_data::types::player_settings::StripClickAction;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let was = crate::theme::strip_click_action();
    crate::theme::set_strip_click_action(StripClickAction::GoToQueue);
    let mut app = app_with_layout(View::Albums, "row(50, now-playing, lyrics)");

    for press in ["first", "second"] {
        let _ = app.update(Message::StripClicked);
        assert!(app.main_view_zoomed(), "{press}");
        assert_eq!(app.views_on_screen(), vec![View::Queue], "{press}");
    }
    // Its tab still gives the panes back.
    let _ = app.handle_switch_view(View::Queue);
    assert!(app.layout_active());
    crate::theme::set_strip_click_action(was);
}

#[test]
fn a_pinned_view_takes_the_keyboard_from_a_view_opened_over_the_panes() {
    // The queue shares its pane with a tab, so that pane cannot become the
    // main pane (which keeps a pane to itself): the view opens over them.
    let mut app = app_with_layout(View::Albums, "row(50, tabs(queue, songs), now-playing)");
    // No main pane: the keyboard starts on the list that is drawn.
    assert_eq!(app.current_view, View::Queue);
    assert!(app.keyboard_has_list());

    let _ = app.handle_switch_view(View::Albums);
    assert!(app.main_view_zoomed());
    assert!(!app.view_on_screen(View::Queue));

    // The queue has a pane: its tab brings the panes back with it focused.
    let _ = app.handle_switch_view(View::Queue);
    assert!(!app.main_view_zoomed());
    assert!(app.layout_active());
    assert_eq!(app.current_view, View::Queue);
    assert_eq!(app.focused_pane(), Some(pane(&app, QUEUE)));
}

#[test]
fn escape_gives_the_panes_back_once_the_view_has_nothing_left_to_back_out_of() {
    let mut app = app_with_layout(View::Albums, "row(50, tabs(queue, songs), now-playing)");
    let _ = app.handle_switch_view(View::Albums);
    app.albums_page.common.search_input_focused = true;
    assert!(app.main_view_zoomed());

    let _ = app.handle_clear_search();

    assert!(!app.main_view_zoomed());
    assert!(app.layout_active());
    assert_eq!(app.current_view, View::Queue);
}

/// Every view pinned in a layout with no main pane: each tab only moves
/// the keyboard, and nothing opens over the panes.
#[test]
fn a_layout_without_a_main_pane_can_show_every_view() {
    let spec = "row(50, col(50, tabs(albums, artists), queue), col(50, tabs(songs, genres), tabs(playlists, radios, harbour)))";
    let mut app = app_with_layout(View::Albums, spec);
    assert_eq!(app.layout.layout().to_spec(), spec);

    for view in [
        View::Radios,
        View::Queue,
        View::Harbour,
        View::Artists,
        View::Songs,
    ] {
        let _ = app.handle_switch_view(view);
        assert_eq!(app.current_view, view);
        assert!(app.view_on_screen(view), "{view:?}");
        assert!(!app.main_view_zoomed(), "{view:?}");
        assert!(app.layout_active(), "{view:?}");
    }
}

#[test]
fn settings_gives_back_what_a_layout_without_a_main_pane_showed() {
    // The panes, with no view among them.
    let mut app = app_with_layout(View::Albums, "row(50, now-playing, lyrics)");
    let _ = app.handle_switch_view(View::Settings);
    assert!(!app.layout_active());
    let _ = app.handle_close_settings();
    assert!(app.layout_active());
    assert!(!app.main_view_zoomed());
    assert!(app.views_on_screen().is_empty());

    // A view opened over them.
    let _ = app.handle_switch_view(View::Artists);
    let _ = app.handle_switch_view(View::Settings);
    let _ = app.handle_close_settings();
    assert!(app.main_view_zoomed());
    assert_eq!(app.views_on_screen(), vec![View::Artists]);

    // A tab pressed in Settings opens its view, as it does anywhere.
    let _ = app.handle_switch_view(View::Songs);
    let _ = app.handle_switch_view(View::Songs);
    assert!(app.layout_active());
    let _ = app.handle_switch_view(View::Settings);
    let _ = app.handle_switch_view(View::Genres);
    assert!(app.main_view_zoomed());
    assert_eq!(app.views_on_screen(), vec![View::Genres]);
}

#[test]
fn the_layout_editor_opens_on_the_panes_under_a_view_opened_over_them() {
    let mut app = app_with_layout(View::Albums, "row(50, now-playing, lyrics)");
    let _ = app.handle_switch_view(View::Artists);
    assert!(!app.layout_active());

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));

    assert!(app.layout.editing);
    assert!(app.layout_active());
    assert!(!app.main_view_zoomed());
    // Closed again, the panes stay: the view does not come back over them.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(app.layout_active());
}

#[test]
fn a_window_too_small_for_the_panes_shows_the_focused_view() {
    let mut app = app_with_layout(View::Albums, "row(50, now-playing, lyrics)");
    let _ = app.handle_window_resized(200.0, 200.0);

    assert!(!app.layout_active());
    assert_eq!(app.views_on_screen(), vec![View::Albums]);
    assert!(app.keyboard_has_list());
}

#[test]
fn list_keys_do_nothing_while_no_pane_shows_a_view() {
    use iced::keyboard::Key;
    use nokkvi_data::types::hotkey_config::HotkeyAction;

    use crate::update::ipc::key_gate_instead;

    let idle = || serde_json::json!({ "ok": true });
    // With the view drawn, a list verb runs as its key does.
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::Albums;
    assert!(key_gate_instead(&mut app, HotkeyAction::SlotListDown, idle()).is_none());
    press_key(&mut app, Key::Character("/".into()));
    assert!(app.albums_page.common.search_input_focused);

    // With the panes up and no view among them, it is answered idle.
    let mut app = app_with_layout(View::Albums, "row(50, now-playing, lyrics)");
    assert!(!app.keyboard_has_list());
    for twin in [
        HotkeyAction::SlotListDown,
        HotkeyAction::Activate,
        HotkeyAction::AddToQueue,
    ] {
        let (_, reply) = key_gate_instead(&mut app, twin, idle()).expect("the verb is held back");
        assert_eq!(reply, idle(), "{twin:?}");
    }
    // The key gate holds the same line: `/` focuses no hidden search box.
    press_key(&mut app, Key::Character("/".into()));
    assert!(!app.albums_page.common.search_input_focused);
    // Escape leaves the hidden list alone too.
    app.albums_page.common.search_input_focused = true;
    let _ = app.handle_clear_search();
    assert!(app.albums_page.common.search_input_focused);

    // A view key still opens its view over the panes.
    press_key(&mut app, Key::Character("2".into()));
    assert!(app.main_view_zoomed());
    assert!(app.keyboard_has_list());
    assert!(key_gate_instead(&mut app, HotkeyAction::SlotListDown, idle()).is_none());
}

#[test]
fn the_keys_that_need_a_list_are_the_ones_theater_mode_only_leaves_on() {
    use nokkvi_data::types::hotkey_config::HotkeyAction;

    use crate::update::layout::needs_a_drawn_list;
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();

    for action in [
        HotkeyAction::SlotListDown,
        HotkeyAction::Activate,
        HotkeyAction::ToggleStar,
        HotkeyAction::AddToQueue,
        HotkeyAction::FocusSearch,
        HotkeyAction::Roulette,
        HotkeyAction::RefreshView,
        HotkeyAction::CenterOnPlaying,
    ] {
        assert!(needs_a_drawn_list(action), "{action:?}");
    }
    for action in [
        HotkeyAction::TogglePlay,
        HotkeyAction::SeekForward,
        HotkeyAction::SwitchToAlbums,
        HotkeyAction::SwitchToSettings,
        HotkeyAction::EditLayout,
        HotkeyAction::OpenTrawl,
        HotkeyAction::ToggleTheater,
        HotkeyAction::Escape,
    ] {
        assert!(!needs_a_drawn_list(action), "{action:?}");
    }
}

// ============================================================================
// The Navigation panel
// ============================================================================

const NAVIGATION: PanelKind = PanelKind::Navigation;

fn nav_pane_labels(app: &crate::Nokkvi) -> Vec<(&'static str, bool)> {
    app.navigation_pane_items()
        .into_iter()
        .map(|item| (item.label, item.active))
        .collect()
}

#[test]
fn a_navigation_pane_lists_the_bars_items_and_lights_the_focused_view() {
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let app = app_with_layout(View::Albums, "row(20, navigation, main)");
    assert!(app.panel_on_screen(NAVIGATION));

    let items = nav_pane_labels(&app);
    // The nine tabs in the bars' order, then Harbour.
    assert_eq!(items.len(), 10);
    assert_eq!(items.last().map(|(label, _)| *label), Some("Harbour"));
    let lit: Vec<_> = items.iter().filter(|(_, active)| *active).collect();
    assert_eq!(lit.len(), 1);
    let (albums, _) = crate::widgets::NavView::Albums.tab();
    assert_eq!(lit[0].0, albums);
}

#[test]
fn a_navigation_pane_follows_the_hidden_items_and_the_tab_order() {
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let mut app = app_with_layout(View::Albums, "row(20, navigation, main)");
    app.settings.nav_hidden_items = vec!["songs".to_string(), "harbour".to_string()];
    app.settings.nav_tab_order = vec!["radio".to_string()];

    let labels: Vec<_> = nav_pane_labels(&app)
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    let (radio, _) = crate::widgets::NavView::Radios.tab();
    let (songs, _) = crate::widgets::NavView::Songs.tab();
    assert_eq!(labels.len(), 8);
    assert_eq!(labels[0], radio);
    assert!(!labels.contains(&songs));
    assert!(!labels.contains(&"Harbour"));
}

#[test]
fn a_navigation_pane_lights_nothing_while_no_pane_shows_a_view() {
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let app = app_with_layout(
        View::Albums,
        "row(20, navigation, col(50, now-playing, lyrics))",
    );
    assert!(!app.keyboard_has_list());
    assert!(nav_pane_labels(&app).iter().all(|(_, active)| !active));
}

#[test]
fn a_press_on_a_navigation_pane_item_switches_the_view() {
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    // With a main pane the view opens in it.
    let mut app = app_with_layout(View::Albums, "row(20, navigation, main)");
    let (artists, _) = crate::widgets::NavView::Artists.tab();
    let item = app
        .navigation_pane_items()
        .into_iter()
        .find(|item| item.label == artists)
        .expect("the Artists item");
    let open = crate::layout_view::nav_pane_actions().on_open;
    let _ = app.update(open(item.target));
    assert_eq!(app.current_view, View::Artists);
    assert!(app.layout_active());

    // Without one it opens over the panes, and Harbour's item works too.
    let mut app = app_with_layout(
        View::Albums,
        "row(20, navigation, col(50, now-playing, lyrics))",
    );
    let item = app
        .navigation_pane_items()
        .into_iter()
        .find(|item| item.label == "Harbour")
        .expect("the Harbour item");
    let _ = app.update(open(item.target));
    assert_eq!(app.current_view, View::Harbour);
    assert!(app.main_view_zoomed());
}

/// The tabs a Navigation pane draws, in its order.
fn nav_pane_tabs(app: &crate::Nokkvi) -> Vec<crate::widgets::NavView> {
    use crate::widgets::{nav_bar::NavFocus, nav_pane::NavPaneTarget};
    app.navigation_pane_items()
        .into_iter()
        .filter_map(|item| match item.target {
            NavPaneTarget::Item(NavFocus::Tab(view)) => Some(view),
            NavPaneTarget::Item(NavFocus::Harbour) | NavPaneTarget::Menu => None,
        })
        .collect()
}

#[test]
fn a_drag_in_a_navigation_pane_moves_the_tab_on_the_bars_too() {
    use crate::widgets::{NavView, nav_bar::NavFocus};
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();

    let mut app = app_with_layout(View::Albums, "row(20, navigation, main)");
    assert_eq!(nav_pane_tabs(&app), NavView::ALL);
    // Playlists dropped at the front of the pane's tabs.
    let actions = crate::layout_view::nav_pane_actions();
    let _ = app.update((actions.on_move)(NavFocus::Tab(NavView::Playlists), 0));
    let moved = nav_pane_tabs(&app);
    assert_eq!(
        moved,
        [
            NavView::Playlists,
            NavView::Queue,
            NavView::Albums,
            NavView::Artists,
            NavView::Songs,
            NavView::Genres,
            NavView::Radios,
            NavView::History,
            NavView::Stats,
        ]
    );
    // One order: the bars' tabs and the saved setting follow.
    assert_eq!(app.shown_tabs().views(), &moved[..]);
    assert_eq!(app.settings.nav_tab_order[0], NavView::Playlists.key());
}

#[test]
fn a_drag_in_a_navigation_pane_counts_the_items_it_draws() {
    use crate::widgets::{
        NavView,
        nav_bar::{NavFocus, NavItem},
    };
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();

    let mut app = app_with_layout(View::Albums, "row(20, navigation, main)");
    app.set_nav_item_hidden(NavItem::Tab(NavView::Albums), true);
    // Harbour first: it is one of the strip's items, so the tabs' indices
    // start behind it.
    app.settings.nav_tab_order = vec!["harbour".to_string()];
    let tabs = nav_pane_tabs(&app);
    assert_eq!(tabs.len(), 8);
    // The pane's last tab dropped right behind its first.
    let last = tabs[7];
    let actions = crate::layout_view::nav_pane_actions();
    let _ = app.update((actions.on_move)(NavFocus::Tab(last), 2));
    let moved = nav_pane_tabs(&app);
    assert_eq!(moved[1], last);
    assert_eq!(moved[0], tabs[0]);
    assert_eq!(moved[2..], tabs[1..7]);
    // The hidden tab kept its place in the saved order, and Harbour its own.
    assert_eq!(app.nav_tab_order().views()[1], NavView::Albums);
    assert_eq!(nav_pane_labels(&app)[0].0, "Harbour");
}

#[test]
fn harbour_drags_among_a_navigation_panes_tabs() {
    use crate::widgets::{NavView, nav_bar::NavFocus};
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();

    let mut app = app_with_layout(View::Albums, "row(20, navigation, main)");
    let labels = |app: &crate::Nokkvi| -> Vec<&'static str> {
        nav_pane_labels(app)
            .into_iter()
            .map(|(label, _)| label)
            .collect()
    };
    let (queue, _) = NavView::Queue.tab();
    let (albums, _) = NavView::Albums.tab();
    let (artists, _) = NavView::Artists.tab();
    assert_eq!(labels(&app).last().copied(), Some("Harbour"));

    // Dropped third: between Albums and Artists, and saved there.
    let actions = crate::layout_view::nav_pane_actions();
    let _ = app.update((actions.on_move)(NavFocus::Harbour, 2));
    assert_eq!(labels(&app)[..4], [queue, albums, "Harbour", artists]);
    assert_eq!(
        app.settings.nav_tab_order[..4],
        ["queue", "albums", "harbour", "artists"]
    );
    // The tabs did not move, and a bar draws it in the same place.
    assert_eq!(nav_pane_tabs(&app), NavView::ALL);
    assert_eq!(app.shown_tabs().views(), NavView::ALL);
    assert_eq!(app.nav_bar_view_data(1200.0).items[2], NavFocus::Harbour);
    assert_eq!(app.side_nav_view_data(false).items[2], NavFocus::Harbour);

    // Dropped first: the bars too.
    let _ = app.update((actions.on_move)(NavFocus::Harbour, 0));
    assert_eq!(labels(&app)[0], "Harbour");
    assert_eq!(app.nav_bar_view_data(1200.0).items[0], NavFocus::Harbour);
    assert_eq!(app.side_nav_view_data(false).items[0], NavFocus::Harbour);

    // Dropped last: the shipped order again, saved as no list at all.
    let _ = app.update((actions.on_move)(NavFocus::Harbour, 9));
    assert_eq!(labels(&app).last().copied(), Some("Harbour"));
    assert!(app.settings.nav_tab_order.is_empty());
}

#[test]
fn the_escape_that_drops_a_navigation_panes_dragged_tab_does_nothing_else() {
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let mut app = app_with_layout(View::Albums, "row(20, navigation, main)");
    let actions = crate::layout_view::nav_pane_actions();
    let _ = app.update(actions.on_drag_cancelled);
    assert!(app.tab_drag_took_escape);
}

fn nav_pane_item_menu(
    target: crate::widgets::nav_pane::NavPaneTarget,
) -> crate::app_message::OpenMenu {
    use crate::app_message::OpenMenu;
    OpenMenu::Context {
        id: crate::app_message::ContextMenuId::NavPaneItem(target),
        position: iced::Point::new(30.0, 90.0),
    }
}

#[test]
fn a_navigation_panes_items_have_their_bar_twins_menus() {
    use crate::widgets::{
        NavView,
        nav_bar::{NavFocus, NavMenuEntry},
        nav_pane::NavPaneTarget,
    };
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();

    let app = app_with_layout(View::Albums, "row(20, navigation, main)");
    let items = app.navigation_pane_items();
    // Every item names what it is: the tabs, then Harbour.
    let targets: Vec<_> = items.iter().map(|item| item.target).collect();
    let expected: Vec<_> = NavView::ALL
        .map(NavFocus::Tab)
        .into_iter()
        .chain([NavFocus::Harbour])
        .map(NavPaneTarget::Item)
        .collect();
    assert_eq!(targets, expected);

    // A tab and Harbour hide; the app menu's item only moves.
    for item in [NavFocus::Tab(NavView::Songs), NavFocus::Harbour] {
        assert_eq!(
            NavPaneTarget::Item(item).entries(),
            [NavMenuEntry::Hide(item)]
        );
    }
    assert_eq!(
        NavPaneTarget::Menu.entries(),
        [NavMenuEntry::MoveToOtherEnd]
    );
}

#[test]
fn a_navigation_pane_items_menu_is_its_own_and_not_a_bars() {
    use crate::widgets::{NavView, nav_bar::NavFocus, nav_pane::NavPaneTarget};
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();

    let mut app = app_with_layout(View::Albums, "row(20, navigation, main)");
    assert_eq!(app.nav_pane_item_menu(), None);

    // A pane item's menu is open in the pane, and on neither bar.
    let songs = NavPaneTarget::Item(NavFocus::Tab(NavView::Songs));
    app.open_menu = Some(nav_pane_item_menu(songs));
    assert_eq!(
        app.nav_pane_item_menu(),
        Some((songs, iced::Point::new(30.0, 90.0)))
    );
    assert_eq!(app.nav_bar_view_data(1200.0).tab_menu, None);
    assert_eq!(app.side_nav_view_data(false).tab_menu, None);

    // And a bar's is not the pane's: the two never open together.
    app.open_menu = Some(crate::app_message::OpenMenu::Context {
        id: crate::app_message::ContextMenuId::NavTab(NavFocus::Tab(NavView::Songs)),
        position: iced::Point::new(30.0, 90.0),
    });
    assert_eq!(app.nav_pane_item_menu(), None);
    app.open_menu = Some(crate::app_message::OpenMenu::Context {
        id: crate::app_message::ContextMenuId::NavMenuButton,
        position: iced::Point::new(30.0, 90.0),
    });
    assert_eq!(app.nav_pane_item_menu(), None);
    assert!(app.nav_bar_view_data(1200.0).app_menu.right_click.is_some());
}

#[test]
fn hiding_from_a_navigation_panes_menu_drops_the_item_and_closes_the_menu() {
    use crate::widgets::{
        NavView,
        nav_bar::{NavFocus, NavItem},
        nav_pane::NavPaneTarget,
    };
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();

    let mut app = app_with_layout(View::Albums, "row(20, navigation, main)");
    let (songs, _) = NavView::Songs.tab();

    app.open_menu = Some(nav_pane_item_menu(NavPaneTarget::Item(NavFocus::Tab(
        NavView::Songs,
    ))));
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::HideNavItem(NavItem::Tab(NavView::Songs)),
    ));
    assert_eq!(app.open_menu, None);
    assert!(
        !nav_pane_labels(&app)
            .iter()
            .any(|(label, _)| *label == songs)
    );

    app.open_menu = Some(nav_pane_item_menu(NavPaneTarget::Item(NavFocus::Harbour)));
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::HideNavItem(NavItem::Harbour),
    ));
    assert_eq!(app.open_menu, None);
    assert!(
        !nav_pane_labels(&app)
            .iter()
            .any(|(label, _)| *label == "Harbour")
    );

    // The app menu's item is not one that hides: its menu stays through
    // another item's going.
    let menu = nav_pane_item_menu(NavPaneTarget::Menu);
    app.open_menu = Some(menu.clone());
    app.set_nav_item_hidden(NavItem::Tab(NavView::Genres), true);
    assert_eq!(app.open_menu, Some(menu));
}

#[test]
fn a_navigation_panes_harbour_item_sits_where_the_order_puts_it() {
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let mut app = app_with_layout(View::Albums, "row(20, navigation, main)");
    let labels = |app: &crate::Nokkvi| -> Vec<&'static str> {
        nav_pane_labels(app)
            .into_iter()
            .map(|(label, _)| label)
            .collect()
    };
    // As shipped: after the tabs, as on the bars.
    assert_eq!(labels(&app).last().copied(), Some("Harbour"));

    let shipped = labels(&app);
    app.settings.nav_tab_order = vec!["harbour".to_string()];
    let moved = labels(&app);
    assert_eq!(moved.first().copied(), Some("Harbour"));
    assert_eq!(moved.len(), 10);
    // The tabs keep their order behind it.
    assert_eq!(moved[1..], shipped[..9]);
    // And anywhere among them.
    app.settings.nav_tab_order = vec!["queue".to_string(), "harbour".to_string()];
    assert_eq!(labels(&app)[1], "Harbour");
    assert_eq!(labels(&app)[0], shipped[0]);
}

/// The pane's app menu once sent its entries in a root message nothing
/// handled, so Settings, Edit Layout and Quit did nothing from it.
#[test]
fn the_navigation_panes_app_menu_entries_act() {
    use crate::widgets::hamburger_menu::MenuAction;
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();

    let mut app = app_with_layout(View::Albums, "row(20, navigation, main)");
    let _ = app.update(crate::layout_view::nav_pane_menu_message(
        MenuAction::OpenSettings,
    ));
    assert_eq!(app.current_view, View::Settings);

    let mut app = app_with_layout(View::Albums, "row(20, navigation, main)");
    assert!(!app.layout.editing);
    let _ = app.update(crate::layout_view::nav_pane_menu_message(
        MenuAction::EditLayout,
    ));
    assert!(app.layout.editing);
}

#[test]
fn a_navigation_pane_is_a_panel_like_the_rest() {
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let app = app_with_layout(View::Albums, "row(50, main, empty)");
    let layout = app.layout.layout();
    assert_eq!(layout.can_place(NAVIGATION, PanelKind::Empty), Ok(()));
    // No list: the pane-focus keys step over it, and no view is pinned by it.
    let app = app_with_layout(View::Albums, "row(20, navigation, main)");
    assert_eq!(app.views_on_screen(), vec![View::Albums]);
    assert_eq!(app.focused_pane(), Some(pane(&app, PanelKind::Main)));
}

// ============================================================================
// Saved layouts
// ============================================================================

#[test]
fn a_layout_is_saved_under_a_name_and_comes_back_by_it() {
    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    assert!(app.saved_layouts().is_empty());
    assert_eq!(app.active_saved_layout(), None);

    assert_eq!(app.save_layout_as("  Desk "), Some("Desk".to_string()));
    assert_eq!(
        app.settings.saved_layouts,
        vec!["Desk: row(60, main, queue)".to_string()]
    );
    assert_eq!(app.active_saved_layout().as_deref(), Some("Desk"));

    // Another layout on screen: none of the saved ones.
    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("stack")));
    assert_eq!(app.active_saved_layout(), None);

    // By its name, whatever the case, from the chip and from `layout <name>`.
    let _ = app.update(Message::Layout(LayoutMessage::ApplySaved(
        "desk".to_string(),
    )));
    assert_eq!(app.layout.layout().to_spec(), "row(60, main, queue)");
    assert_eq!(app.active_saved_layout().as_deref(), Some("Desk"));
    assert_eq!(
        app.layout_named("DESK").map(|layout| layout.to_spec()),
        Ok("row(60, main, queue)".to_string())
    );
}

#[test]
fn saving_under_a_taken_name_updates_it_and_a_refused_name_saves_nothing() {
    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    let _ = app.save_layout_as("Desk");
    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("stack")));

    assert_eq!(app.save_layout_as("desk"), Some("Desk".to_string()));
    assert_eq!(app.saved_layouts().len(), 1);
    assert_eq!(app.active_saved_layout().as_deref(), Some("Desk"));

    // A built-in layout's key, a command word, nothing at all.
    let toasts = app.toast.toasts.len();
    for refused in ["stage", "edit", "   "] {
        assert_eq!(app.save_layout_as(refused), None, "{refused:?}");
    }
    assert_eq!(app.saved_layouts().len(), 1);
    assert_eq!(app.toast.toasts.len(), toasts + 3);
    // A built-in key still names the built-in layout.
    assert_eq!(
        app.layout_named("stage").map(|layout| layout.panes_spec()),
        Ok(
            "col(72, row(22, col(42, now-playing, queue), row(64, main, lyrics)), visualizer)"
                .to_string()
        )
    );
}

/// What a layout is saved as outlives the app: the panes on screen, the ones
/// saved under a name, and the width they are used at.
#[test]
fn a_saved_layout_and_its_width_rule_are_saved_for_the_next_launch() {
    let mut session = crate::test_session::Session::start();
    let was = session.saved().pane_layout;
    session.send(Message::Layout(LayoutMessage::ApplyPreset("stack")));
    let panes = session.app.settings.pane_layout.clone();
    assert_ne!(panes, was, "precondition: other panes");
    session.run(|app| {
        app.save_layout_as("Desk");
        iced::Task::none()
    });
    let width = LayoutMessage::ToggleAutoWidth("Desk".to_owned());
    session.send(Message::Layout(width));

    session.until("the panes are kept", |s| s.saved().pane_layout == panes);
    let saved = session.app.settings.saved_layouts.clone();
    let rules = session.app.settings.layout_rules.clone();
    assert_eq!((saved.len(), rules.len()), (1, 1), "{saved:?} {rules:?}");
    session.until("the saved layout is kept", |s| {
        s.saved().saved_layouts == saved
    });
    session.until("its width is kept", |s| s.saved().layout_rules == rules);
}

#[test]
fn a_saved_layout_brings_its_bars_back_with_it() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let spec = "row(60, main, under(queue, player-bar))";
    let mut app = app_with_layout(View::Albums, spec);
    let _ = app.save_layout_as("Bar on the queue");
    let _ = load_layout(&mut app, "row(50, main, now-playing)");
    assert_eq!(app.layout.layout().to_spec(), "row(50, main, now-playing)");

    let _ = app.update(Message::Layout(LayoutMessage::ApplySaved(
        "Bar on the queue".to_string(),
    )));
    assert_eq!(app.layout.layout().to_spec(), spec);
}

#[test]
fn deleting_a_saved_layout_leaves_the_panes_as_they_are() {
    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    let _ = app.save_layout_as("Desk");

    let _ = app.update(Message::Layout(LayoutMessage::DeleteSaved(
        "DESK".to_string(),
    )));
    assert!(app.saved_layouts().is_empty());
    assert!(app.settings.saved_layouts.is_empty());
    assert_eq!(app.layout.layout().to_spec(), "row(60, main, queue)");
    // Nothing by that name any more: said so, and nothing changes.
    assert!(!app.delete_saved_layout("Desk"));
    let _ = app.update(Message::Layout(LayoutMessage::ApplySaved(
        "Desk".to_string(),
    )));
    assert_eq!(app.layout.layout().to_spec(), "row(60, main, queue)");
}

#[test]
fn the_save_chip_asks_for_a_name_and_offers_the_one_on_screen() {
    use crate::widgets::text_input_dialog::{TextInputDialogAction, TextInputDialogMessage};

    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    let _ = app.update(Message::Layout(LayoutMessage::SaveAs));
    assert!(matches!(
        app.text_input_dialog.action,
        Some(TextInputDialogAction::SaveLayout)
    ));
    assert!(app.text_input_dialog.visible);
    assert_eq!(app.text_input_dialog.value, "");

    // A refused name keeps the dialog up; a good one saves and closes it.
    app.text_input_dialog.value = "classic".to_string();
    let _ = app.handle_text_input_dialog(TextInputDialogMessage::Submit);
    assert!(app.text_input_dialog.visible);
    assert!(app.saved_layouts().is_empty());
    app.text_input_dialog.value = "Desk".to_string();
    let _ = app.handle_text_input_dialog(TextInputDialogMessage::Submit);
    assert!(!app.text_input_dialog.visible);
    assert_eq!(app.active_saved_layout().as_deref(), Some("Desk"));

    // With that layout on screen the dialog starts on its name.
    let _ = app.update(Message::Layout(LayoutMessage::SaveAs));
    assert_eq!(app.text_input_dialog.value, "Desk");
}

#[test]
fn save_offers_no_name_for_a_saved_layout_whose_view_pane_took_the_main_role() {
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let mut app = app_with_layout(View::Queue, "col(10, navigation, queue)");
    let _ = app.save_layout_as("Desk");
    let _ = app.handle_switch_view(View::Artists);
    assert_eq!(app.layout.layout().to_spec(), "col(10, navigation, main)");

    // The chip stays lit: the panes are still that layout in use.
    assert_eq!(app.active_saved_layout().as_deref(), Some("Desk"));
    // But they are not what is saved under the name, so Save does not
    // offer it: Enter on a prefilled name would replace the saved layout
    // with the one a nav click made of it.
    let _ = app.update(Message::Layout(LayoutMessage::SaveAs));
    assert_eq!(app.text_input_dialog.value, "");
}

// ============================================================================
// Layout rules: a saved layout for a window size
// ============================================================================

/// An app on `base` with `Compact` saved and used at 900 px wide or less.
fn app_with_width_rule(base: &str) -> crate::Nokkvi {
    let mut app = app_with_layout(View::Albums, base);
    app.settings.saved_layouts = vec!["Compact: row(50, main, queue)".to_string()];
    app.settings.layout_rules = vec!["w<=900: Compact".to_string()];
    app
}

fn resize_and_settle(app: &mut crate::Nokkvi, width: f32, height: f32) {
    let _ = app.handle_window_resized(width, height);
    let _ = app.settle_auto_layout();
}

#[test]
fn a_rule_puts_its_layout_on_screen_and_the_old_one_comes_back() {
    let base = "row(60, main, col(50, now-playing, queue))";
    let mut app = app_with_width_rule(base);
    app.settings.pane_layout = base.to_string();
    app.layout.saved_spec = base.to_string();

    // Wide: no rule holds, nothing changes.
    resize_and_settle(&mut app, 1600.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), base);
    assert_eq!(app.layout.auto.active, None);

    // Narrow: the rule's layout, and the user's own layout stays the saved
    // choice (`pane_layout`), to come back to.
    resize_and_settle(&mut app, 880.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), "row(50, main, queue)");
    assert_eq!(app.layout.auto.active.as_deref(), Some("Compact"));
    assert_eq!(app.settings.pane_layout, base);

    // Narrower still: the same rule, nothing to do.
    resize_and_settle(&mut app, 700.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), "row(50, main, queue)");

    // Wide again: back to what was there.
    resize_and_settle(&mut app, 1600.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), base);
    assert_eq!(app.layout.auto.active, None);
    assert_eq!(app.settings.pane_layout, base);
}

#[test]
fn a_view_opened_under_a_rules_layout_leaves_the_rule_in_force() {
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    // The rule's layout has no main pane; the user's own does.
    let base = "row(60, main, col(50, now-playing, queue))";
    let mut app = app_with_layout(View::Albums, base);
    app.settings.saved_layouts = vec!["Narrow: col(10, navigation, queue)".to_string()];
    app.settings.layout_rules = vec!["w<=900: Narrow".to_string()];
    app.settings.pane_layout = base.to_string();
    app.layout.saved_spec = base.to_string();
    resize_and_settle(&mut app, 880.0, 900.0);
    assert_eq!(app.layout.auto.active.as_deref(), Some("Narrow"));

    // A tab opens its view in the queue's pane, which becomes the main
    // pane. That is the rule's layout in use, not a layout picked by hand:
    // the user's own stays the saved one, and the chip stays lit.
    let _ = app.handle_switch_view(View::Artists);
    assert_eq!(app.layout.layout().to_spec(), "col(10, navigation, main)");
    assert_eq!(app.settings.pane_layout, base);
    assert_eq!(app.active_saved_layout().as_deref(), Some("Narrow"));

    // Wide again: back to the user's own layout.
    resize_and_settle(&mut app, 1600.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), base);
    assert_eq!(app.layout.auto.active, None);
}

#[test]
fn the_rules_wait_for_the_layout_editor_to_close() {
    let mut app = app_with_width_rule("row(60, main, col(50, now-playing, queue))");
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    resize_and_settle(&mut app, 880.0, 900.0);
    assert_eq!(app.layout.auto.active, None);
    assert_eq!(
        app.layout.layout().to_spec(),
        "row(60, main, col(50, now-playing, queue))"
    );

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert_eq!(app.layout.auto.active.as_deref(), Some("Compact"));
    assert_eq!(app.layout.layout().to_spec(), "row(50, main, queue)");
}

/// The spec saved under `name`.
fn saved_spec_of(app: &crate::Nokkvi, name: &str) -> String {
    app.saved_layouts()
        .get(name)
        .expect("the layout is saved")
        .layout
        .to_spec()
}

/// An app on `base` (the user's own layout, as the store holds it) in a
/// narrow window, with the `Compact` rule's layout on screen.
fn app_under_the_compact_rule(base: &str) -> crate::Nokkvi {
    let mut app = app_with_width_rule(base);
    app.settings.pane_layout = base.to_string();
    app.layout.saved_spec = base.to_string();
    resize_and_settle(&mut app, 880.0, 900.0);
    assert_eq!(app.layout.auto.active.as_deref(), Some("Compact"));
    app
}

#[test]
fn an_edit_under_a_rule_is_an_edit_of_the_rules_layout() {
    let base = "row(60, main, col(50, now-playing, queue))";
    let mut app = app_under_the_compact_rule(base);

    // A hairline drawn in the narrow window (the owner's tweak after a
    // Save, 2026-12-05): it is the narrow layout that changed. The user's
    // own layout is still the saved choice, and the chip stays lit.
    let split = parent_split(&app, PanelKind::Main);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleLine(split)));
    let edited = "row(50, main, queue, line)";
    assert_eq!(app.layout.layout().to_spec(), edited);
    assert_eq!(saved_spec_of(&app, "Compact"), edited);
    assert_eq!(app.settings.pane_layout, base);
    assert_eq!(app.active_saved_layout().as_deref(), Some("Compact"));

    // The wide window gets the user's own layout back, with no Save in
    // between, and the narrow one the layout as it was left.
    resize_and_settle(&mut app, 1600.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), base);
    assert_eq!(app.layout.auto.active, None);
    assert_eq!(app.settings.pane_layout, base);
    resize_and_settle(&mut app, 880.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), edited);
}

#[test]
fn a_divider_dragged_under_a_rule_is_kept_in_the_rules_layout() {
    let base = "row(60, main, col(50, now-playing, queue))";
    let mut app = app_under_the_compact_rule(base);

    let split = parent_split(&app, PanelKind::Main);
    let _ = app.update(Message::Layout(LayoutMessage::Resized(ResizeEvent {
        split,
        ratio: 0.3,
    })));
    let _ = app.update(Message::Layout(LayoutMessage::ResizeSettled(
        app.layout.resize_generation,
    )));
    assert_eq!(saved_spec_of(&app, "Compact"), "row(30, main, queue)");
    assert_eq!(app.settings.pane_layout, base);

    resize_and_settle(&mut app, 1600.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), base);
}

#[test]
fn a_layout_picked_by_hand_under_a_rule_lasts_until_the_window_changes_rule() {
    let base = "row(60, main, col(50, now-playing, queue))";
    let mut app = app_under_the_compact_rule(base);

    // Another whole layout picked in the narrow window is on screen, and
    // is neither the rule's layout nor the user's own.
    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset(
        "now-playing-side",
    )));
    let picked = app.layout.layout().to_spec();
    assert_eq!(picked, "row(66, main, now-playing)");
    assert_eq!(saved_spec_of(&app, "Compact"), "row(50, main, queue)");
    assert_eq!(app.settings.pane_layout, base);

    // The rule still holds and already had its say: the pick stays, and an
    // edit to it is an edit of the pick.
    resize_and_settle(&mut app, 860.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), picked);
    let split = parent_split(&app, PanelKind::Main);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleLine(split)));
    assert_eq!(saved_spec_of(&app, "Compact"), "row(50, main, queue)");
    assert_eq!(app.settings.pane_layout, base);

    // The wide window gets the user's own layout, the narrow one the
    // rule's.
    resize_and_settle(&mut app, 1600.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), base);
    resize_and_settle(&mut app, 880.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), "row(50, main, queue)");
}

#[test]
fn a_pick_saved_under_the_rules_name_is_the_rules_layout() {
    let base = "row(60, main, col(50, now-playing, queue))";
    let mut app = app_under_the_compact_rule(base);

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset(
        "now-playing-side",
    )));
    assert_eq!(app.save_layout_as("Compact").as_deref(), Some("Compact"));
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert_eq!(app.settings.pane_layout, base);

    // What is edited from here on is the rule's layout again.
    let split = parent_split(&app, PanelKind::Main);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleLine(split)));
    let edited = "row(66, main, now-playing, line)";
    assert_eq!(saved_spec_of(&app, "Compact"), edited);

    resize_and_settle(&mut app, 1600.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), base);
    resize_and_settle(&mut app, 880.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), edited);
}

#[test]
fn the_rules_own_layout_picked_again_ends_a_pick() {
    let base = "row(60, main, col(50, now-playing, queue))";
    let mut app = app_under_the_compact_rule(base);

    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset(
        "now-playing-side",
    )));
    let _ = app.update(Message::Layout(LayoutMessage::ApplySaved(
        "Compact".to_string(),
    )));
    assert_eq!(app.layout.layout().to_spec(), "row(50, main, queue)");
    let split = parent_split(&app, PanelKind::Main);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleLine(split)));
    assert_eq!(saved_spec_of(&app, "Compact"), "row(50, main, queue, line)");
    assert_eq!(app.settings.pane_layout, base);
}

#[test]
fn an_edit_after_a_nav_tab_took_a_view_pane_keeps_the_view_pinned_in_the_rules_layout() {
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let base = "row(60, main, col(50, now-playing, queue))";
    let mut app = app_with_layout(View::Albums, base);
    app.settings.saved_layouts = vec!["Narrow: col(10, navigation, queue)".to_string()];
    app.settings.layout_rules = vec!["w<=900: Narrow".to_string()];
    app.settings.pane_layout = base.to_string();
    app.layout.saved_spec = base.to_string();
    resize_and_settle(&mut app, 880.0, 900.0);

    // A tab opens its view in the queue's pane, which becomes the main
    // pane: the rule's layout in use, saved as it was.
    let _ = app.handle_switch_view(View::Artists);
    assert_eq!(app.layout.layout().to_spec(), "col(10, navigation, main)");
    assert_eq!(saved_spec_of(&app, "Narrow"), "col(10, navigation, queue)");

    // An edit made then is the layout's, and the queue is still what the
    // layout pins there.
    let split = parent_split(&app, PanelKind::Main);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleLine(split)));
    assert_eq!(
        saved_spec_of(&app, "Narrow"),
        "col(10, navigation, queue, line)"
    );
    assert_eq!(app.active_saved_layout().as_deref(), Some("Narrow"));
    assert_eq!(app.settings.pane_layout, base);
}

#[test]
fn the_users_own_layout_edited_in_config_under_a_rule_is_what_comes_back() {
    let base = "row(60, main, col(50, now-playing, queue))";
    let mut app = app_under_the_compact_rule(base);

    // config.toml's `pane_layout` is the user's own layout: a hand edit of
    // it under a rule leaves the rule's panes up and is what a wide window
    // gets.
    let own = "row(70, main, queue)";
    let _ = load_layout(&mut app, own);
    assert_eq!(app.layout.layout().to_spec(), "row(50, main, queue)");
    assert_eq!(app.layout.auto.active.as_deref(), Some("Compact"));
    resize_and_settle(&mut app, 1600.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), own);
    assert_eq!(app.settings.pane_layout, own);
}

#[test]
fn a_rule_that_names_no_saved_layout_or_one_with_no_room_is_passed_over() {
    let base = "row(60, main, col(50, now-playing, queue))";
    let mut app = app_with_layout(View::Albums, base);
    app.settings.layout_rules = vec!["w<=900: Gone".to_string()];
    resize_and_settle(&mut app, 880.0, 900.0);
    assert_eq!(app.layout.auto.active, None);
    assert_eq!(app.layout.layout().to_spec(), base);

    // Six columns have no room in 500 px.
    app.settings.saved_layouts = vec![
        "Wide: row(20, queue, row(25, albums, row(33, artists, row(50, songs, row(50, genres, main)))))"
            .to_string(),
    ];
    app.settings.layout_rules = vec!["w<=900: Wide".to_string()];
    resize_and_settle(&mut app, 500.0, 900.0);
    assert_eq!(app.layout.auto.active, None);
}

#[test]
fn only_the_last_resizes_timer_reads_the_rules() {
    let mut app = app_with_width_rule("row(60, main, col(50, now-playing, queue))");
    let _ = app.handle_window_resized(880.0, 900.0);
    let first = app.layout.auto.generation;
    let _ = app.handle_window_resized(870.0, 900.0);
    assert_ne!(app.layout.auto.generation, first);

    let _ = app.update(Message::Layout(LayoutMessage::AutoLayoutSettled(first)));
    assert_eq!(app.layout.auto.active, None);
    let last = app.layout.auto.generation;
    let _ = app.update(Message::Layout(LayoutMessage::AutoLayoutSettled(last)));
    assert_eq!(app.layout.auto.active.as_deref(), Some("Compact"));

    // Without rules a resize starts no timer.
    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    let before = app.layout.auto.generation;
    let _ = app.handle_window_resized(880.0, 900.0);
    assert_eq!(app.layout.auto.generation, before);
}

#[test]
fn a_saved_layouts_size_toggle_writes_its_width_rule_and_takes_it_back() {
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let _ = app.save_layout_as("Compact");
    let _ = app.handle_window_resized(940.0, 700.0);

    let _ = app.update(Message::Layout(LayoutMessage::ToggleAutoWidth(
        "compact".to_string(),
    )));
    assert_eq!(
        app.settings.layout_rules,
        vec!["w<=940: Compact".to_string()]
    );
    assert_eq!(app.layout_rules().width_limit("Compact"), Some(940.0));

    let _ = app.update(Message::Layout(LayoutMessage::ToggleAutoWidth(
        "Compact".to_string(),
    )));
    assert!(app.settings.layout_rules.is_empty());

    // A layout that is deleted takes its rules with it.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleAutoWidth(
        "Compact".to_string(),
    )));
    assert!(!app.settings.layout_rules.is_empty());
    let _ = app.update(Message::Layout(LayoutMessage::DeleteSaved(
        "Compact".to_string(),
    )));
    assert!(app.settings.layout_rules.is_empty());
    // Not a saved layout: nothing is written.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleAutoWidth(
        "Nobody".to_string(),
    )));
    assert!(app.settings.layout_rules.is_empty());
}

// ============================================================================
// A side of a split kept at a pixel size
// ============================================================================

fn region(app: &crate::Nokkvi, kind: PanelKind) -> iced::Rectangle {
    app.layout.regions(app.layout_grid_size())[&pane(app, kind)]
}

#[test]
fn a_fixed_side_keeps_its_pixels_whatever_the_windows_size() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(300px, queue, main)");
    for width in [1600.0, 1200.0, 2400.0] {
        let _ = app.handle_window_resized(width, 900.0);
        assert_eq!(region(&app, QUEUE).width, 300.0, "{width}");
    }
    // The second side, and a height.
    let mut app = app_with_layout(View::Albums, "row(-320px, main, queue)");
    let _ = app.handle_window_resized(1700.0, 900.0);
    assert_eq!(region(&app, QUEUE).width, 320.0);
    let mut app = app_with_layout(View::Albums, "col(-220px, main, queue)");
    for height in [900.0, 1300.0] {
        let _ = app.handle_window_resized(1600.0, height);
        assert_eq!(region(&app, QUEUE).height, 220.0, "{height}");
    }
    // What is saved is the size asked for, not what a window made of it.
    assert_eq!(app.layout.layout().to_spec(), "col(-220px, main, queue)");
}

#[test]
fn a_fixed_side_gives_way_to_the_panes_minimums() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(900px, queue, main)");
    // 700 px of window: the main pane keeps its 160 px, the queue the rest.
    let _ = app.handle_window_resized(700.0, 900.0);
    assert!(app.layout_fits());
    assert_eq!(region(&app, PanelKind::Main).width, 160.0);
    assert!(region(&app, QUEUE).width < 900.0);
    assert_eq!(app.layout.layout().to_spec(), "row(900px, queue, main)");
    // Room again: its pixels again.
    let _ = app.handle_window_resized(1600.0, 900.0);
    assert_eq!(region(&app, QUEUE).width, 900.0);
}

#[test]
fn keep_size_fixes_a_pane_at_the_size_it_has_and_lets_it_go_again() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(25, queue, main)");
    let _ = app.handle_window_resized(1600.0, 900.0);
    let queue = pane(&app, QUEUE);
    let width = region(&app, QUEUE).width;
    assert_eq!(
        app.pane_fixed_state(queue),
        Some((iced::widget::pane_grid::Axis::Vertical, false))
    );

    let _ = app.update(Message::Layout(LayoutMessage::ToggleFixed(queue)));
    assert_eq!(
        app.pane_fixed_state(queue),
        Some((iced::widget::pane_grid::Axis::Vertical, true))
    );
    let spec = format!("row({width}px, queue, main)");
    assert_eq!(app.layout.layout().to_spec(), spec);
    assert_eq!(app.settings.pane_layout, spec);
    let _ = app.handle_window_resized(2200.0, 900.0);
    assert_eq!(region(&app, QUEUE).width, width);

    // Let go at this window size: it keeps the share it has on screen.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleFixed(queue)));
    assert_eq!(
        app.pane_fixed_state(queue),
        Some((iced::widget::pane_grid::Axis::Vertical, false))
    );
    assert_eq!(region(&app, QUEUE).width, width);
    assert!(!app.settings.pane_layout.contains("px"));
    let _ = app.handle_window_resized(1100.0, 900.0);
    assert!(region(&app, QUEUE).width < width);
}

#[test]
fn keep_size_on_the_second_pane_fixes_that_side() {
    let mut app = app_with_layout(View::Albums, "col(70, main, queue)");
    let _ = app.handle_window_resized(1600.0, 900.0);
    let queue = pane(&app, QUEUE);
    let height = region(&app, QUEUE).height;

    let _ = app.update(Message::Layout(LayoutMessage::ToggleFixed(queue)));
    assert_eq!(
        app.layout.layout().to_spec(),
        format!("col(-{height}px, main, queue)")
    );
    // The other pane of the split now: the fixed side moves to it.
    let main = pane(&app, PanelKind::Main);
    let main_height = region(&app, PanelKind::Main).height;
    let _ = app.update(Message::Layout(LayoutMessage::ToggleFixed(main)));
    assert_eq!(
        app.layout.layout().to_spec(),
        format!("col({main_height}px, main, queue)")
    );
    assert_eq!(
        app.pane_fixed_state(queue),
        Some((iced::widget::pane_grid::Axis::Horizontal, false))
    );
}

#[test]
fn dragging_the_gap_of_a_fixed_side_sets_its_new_size() {
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(300px, queue, main)");
    let _ = app.handle_window_resized(1600.0, 900.0);
    let split = *app.layout.grid.layout().splits().next().expect("one split");
    let length = app.layout_grid_size().width;

    let _ = app.update(Message::Layout(LayoutMessage::Resized(ResizeEvent {
        split,
        ratio: 0.25,
    })));
    let dragged = region(&app, QUEUE).width;
    assert!((dragged - (length * 0.25 - PANE_SPACING / 2.0)).abs() <= 1.0);
    assert_eq!(
        app.layout.layout().to_spec(),
        format!("row({dragged}px, queue, main)")
    );
    // Still fixed: another window size leaves it there.
    let _ = app.handle_window_resized(2000.0, 900.0);
    assert_eq!(region(&app, QUEUE).width, dragged);
}

#[test]
fn the_only_pane_has_no_size_to_keep() {
    let mut app = app_with_layout(View::Albums, "queue");
    let only = pane(&app, QUEUE);
    assert_eq!(app.pane_fixed_state(only), None);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleFixed(only)));
    assert_eq!(app.layout.layout().to_spec(), "queue");
}

#[test]
fn a_fixed_side_goes_with_its_split_when_the_panes_change() {
    let mut app = app_with_layout(
        View::Albums,
        "row(300px, queue, row(50, main, now-playing))",
    );
    // Closing a pane of the other split leaves the fixed one alone.
    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(
        &app,
        PanelKind::NowPlaying,
    ))));
    assert_eq!(app.layout.layout().to_spec(), "row(300px, queue, main)");
    // Closing the fixed pane itself takes its split, and the size with it.
    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(&app, QUEUE))));
    assert!(app.layout.fixed.is_empty());
    assert!(app.layout.layout().is_default());
}

#[test]
fn a_rule_can_put_the_plain_single_view_on_screen_and_give_the_panes_back() {
    let wide = "row(26, queue, row(60, main, col(55, now-playing, lyrics)))";
    let mut app = app_with_layout(View::Albums, wide);
    app.settings.pane_layout = wide.to_string();
    app.layout.saved_spec = wide.to_string();
    // The classic layout, saved under a name, for a narrow window; a
    // cover-over-list one for a tall window.
    app.settings.saved_layouts = vec![
        "Plain: main".to_string(),
        "Tall: col(40, now-playing, main)".to_string(),
    ];
    app.settings.layout_rules = vec!["portrait: Tall".to_string(), "w<=900: Plain".to_string()];

    resize_and_settle(&mut app, 860.0, 700.0);
    assert!(app.layout.layout().is_default());
    assert!(!app.layout_active());
    assert_eq!(app.views_on_screen(), vec![View::Albums]);
    assert_eq!(app.settings.pane_layout, wide);

    resize_and_settle(&mut app, 700.0, 1200.0);
    assert_eq!(app.layout.layout().to_spec(), "col(40, now-playing, main)");
    assert_eq!(app.layout.auto.active.as_deref(), Some("Tall"));

    resize_and_settle(&mut app, 1700.0, 900.0);
    assert_eq!(app.layout.layout().to_spec(), wide);
    assert_eq!(app.layout.auto.active, None);
}

// ============================================================================
// The Seek Bar panel
// ============================================================================

const SEEK_ROW: &str = "col(99, row(60, main, queue), seek-bar)";

#[test]
fn the_seek_bar_pane_takes_the_seek_bar_from_the_player_bar() {
    use nokkvi_data::types::player_settings::TrackInfoDisplay;

    use crate::{update::layout::SEEK_PANE_MIN_HEIGHT, widgets::player_bar::player_bar_height};
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = StripModeGuard::set(TrackInfoDisplay::Off);
    let bar = player_bar_height();

    let mut app = app_with_layout(View::Albums, SEEK_ROW);
    assert!(app.panel_on_screen(PanelKind::SeekBar));
    assert!(crate::theme::seek_in_pane());
    // The normal bar carries its seek bar in the control row: no height
    // goes with it.
    assert_eq!(player_bar_height(), bar);
    // Asked for at 1% of the height, the pane is the seek bar's slim row.
    let seek = app.layout.regions(app.layout_grid_size())[&pane(&app, PanelKind::SeekBar)];
    assert_eq!(seek.height, SEEK_PANE_MIN_HEIGHT);

    // Closing the pane puts the seek bar back on the bar.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(
        &app,
        PanelKind::SeekBar,
    ))));
    assert_eq!(app.settings.pane_layout, "row(60, main, queue)");
    assert!(!crate::theme::seek_in_pane());
}

#[test]
fn the_seek_bar_is_back_on_the_player_bar_wherever_the_panes_are_not_drawn() {
    use nokkvi_data::types::player_settings::TrackInfoDisplay;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = StripModeGuard::set(TrackInfoDisplay::Off);
    let mut app = app_with_layout(View::Albums, SEEK_ROW);
    assert!(crate::theme::seek_in_pane());

    // Behind Settings.
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Settings),
    ));
    assert!(!crate::theme::seek_in_pane());
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Albums),
    ));
    assert!(crate::theme::seek_in_pane());

    // In Theater Mode, where the bar is the only way to seek.
    app.theater.active = true;
    let _ = app.settle_pane_layout();
    assert!(!crate::theme::seek_in_pane());
    app.theater.active = false;
    let _ = app.settle_pane_layout();
    assert!(crate::theme::seek_in_pane());

    // In a window too small for the panes.
    let _ = app.update(Message::WindowResized(400.0, 200.0));
    assert!(!app.layout_active());
    assert!(!crate::theme::seek_in_pane());
    let _ = app.update(Message::WindowResized(1200.0, 800.0));
    assert!(app.layout_active());
    assert!(crate::theme::seek_in_pane());

    // Behind another tab of its pane.
    let mut app = app_with_layout(
        View::Albums,
        "col(80, row(60, main, queue), tabs(seek-bar, track-info))",
    );
    assert!(crate::theme::seek_in_pane());
    show_tab(&mut app, PanelKind::TrackInfo);
    assert!(!crate::theme::seek_in_pane());
    show_tab(&mut app, PanelKind::SeekBar);
    assert!(crate::theme::seek_in_pane());
}

#[test]
fn the_mini_player_gives_its_scrub_row_to_a_seek_bar_pane() {
    use nokkvi_data::types::player_settings::TrackInfoDisplay;

    use crate::{
        update::layout::SEEK_PANE_MIN_HEIGHT,
        widgets::player_bar::{MINI_SCRUB_EXTENT, player_bar_height},
    };
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = StripModeGuard::set(TrackInfoDisplay::MiniPlayer);
    let with_scrub = player_bar_height();

    let mut app = app_with_layout(View::Albums, SEEK_ROW);
    assert!(crate::theme::seek_in_pane());
    assert_eq!(player_bar_height(), with_scrub - MINI_SCRUB_EXTENT);

    // Whether the panes fit does not depend on where the seek bar is drawn:
    // the least window they fit in is measured with the scrub row off the
    // bar, and behind Settings (the scrub row back, the bar taller) they
    // still fit.
    let least = crate::Nokkvi::chrome_height(Chrome::PlayerBar)
        + crate::Nokkvi::chrome_height(Chrome::NavBar)
        + 160.0
        + PANE_SPACING
        + SEEK_PANE_MIN_HEIGHT;
    let _ = app.update(Message::WindowResized(1200.0, least));
    assert!(app.layout_active());
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Settings),
    ));
    assert!(!crate::theme::seek_in_pane());
    assert_eq!(player_bar_height(), with_scrub);
    assert!(app.layout_fits());
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Albums),
    ));
    assert!(app.layout_active());
    let _ = app.update(Message::WindowResized(1200.0, least - 1.0));
    assert!(!app.layout_fits());
}

#[test]
fn a_bar_without_its_seek_bar_keeps_more_modes_out_of_the_kebab() {
    use nokkvi_data::types::player_settings::TrackInfoDisplay;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _mode = StripModeGuard::set(TrackInfoDisplay::Off);

    // 900 px: the thresholds fold six modes away to leave the seek bar room.
    let mut with_seek = app_with_layout(View::Albums, "row(60, main, queue)");
    let _ = with_seek.update(Message::WindowResized(900.0, 800.0));
    let folded = with_seek.player_bar_layout.kebab_mode_count;
    assert!(folded > 0, "a 900 px bar folds modes");

    // With the seek bar in a pane the bar has that room for its modes.
    let mut app = app_with_layout(View::Albums, SEEK_ROW);
    let _ = app.update(Message::WindowResized(900.0, 800.0));
    assert!(crate::theme::seek_in_pane());
    assert!(
        app.player_bar_layout.kebab_mode_count < folded,
        "the bar still folds {} modes beside the empty stretch",
        app.player_bar_layout.kebab_mode_count
    );

    // And folds them again as soon as the seek bar is back (Settings).
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Settings),
    ));
    assert_eq!(app.player_bar_layout.kebab_mode_count, folded);
}

// ============================================================================
// A cover pane kept square
// ============================================================================

const SQUARE_COVER: &str = "row(-square, main, now-playing)";

#[test]
fn a_cover_pane_kept_square_is_as_wide_as_it_is_tall() {
    // The pane sizes below are the grid's under the shipped bars.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, SQUARE_COVER);
    for (width, height) in [(1600.0, 700.0), (1600.0, 900.0), (2200.0, 1000.0)] {
        let _ = app.handle_window_resized(width, height);
        let grid = app.layout_grid_size();
        let cover = region(&app, PanelKind::NowPlaying);
        assert_eq!(cover.height, grid.height);
        assert_eq!(cover.width, cover.height, "at {width}x{height}");
        // The list has the rest.
        assert_eq!(
            region(&app, PanelKind::Main).width,
            grid.width - cover.width - PANE_SPACING
        );
        assert!(app.panel_on_screen(PanelKind::NowPlaying));
    }
    // What is saved is the lock, whatever the window made of it.
    assert_eq!(app.layout.layout().to_spec(), SQUARE_COVER);
}

#[test]
fn a_square_cover_pane_steps_aside_where_the_list_would_be_squeezed() {
    // The pane sizes below are the grid's under the shipped bars.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    use crate::update::layout::SQUARE_LIST_MIN_WIDTH;
    let mut app = app_with_layout(View::Albums, SQUARE_COVER);
    let _ = app.handle_window_resized(1600.0, 700.0);
    let side = app.layout_grid_size().height;
    assert!(app.panel_on_screen(PanelKind::NowPlaying));

    // The narrowest window the square fits beside a list with its room.
    let least = side + PANE_SPACING + SQUARE_LIST_MIN_WIDTH;
    let _ = app.handle_window_resized(least, 700.0);
    assert_eq!(region(&app, PanelKind::NowPlaying).width, side);
    assert_eq!(region(&app, PanelKind::Main).width, SQUARE_LIST_MIN_WIDTH);

    // One pixel less: the pane steps aside, like the views' artwork column,
    // and the list has the grid.
    let _ = app.handle_window_resized(least - 1.0, 700.0);
    let grid = app.layout_grid_size();
    assert_eq!(region(&app, PanelKind::NowPlaying).width, 0.0);
    assert_eq!(
        region(&app, PanelKind::Main).width,
        grid.width - PANE_SPACING
    );
    assert!(!app.panel_on_screen(PanelKind::NowPlaying));
    // The panes are still what is drawn, and the layout is still the layout.
    assert!(app.layout_active());
    assert_eq!(app.layout.layout().to_spec(), SQUARE_COVER);
    // A window far too small for a cover and a list still fits the list.
    let _ = app.handle_window_resized(500.0, 700.0);
    assert!(app.layout_fits());
    assert!(!app.panel_on_screen(PanelKind::NowPlaying));

    // With room again it is back, square.
    let _ = app.handle_window_resized(1600.0, 700.0);
    assert!(app.panel_on_screen(PanelKind::NowPlaying));
    assert_eq!(region(&app, PanelKind::NowPlaying).width, side);
}

#[test]
fn the_open_editor_keeps_a_square_pane_on_screen() {
    // The pane sizes below are the grid's under the shipped bars.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, SQUARE_COVER);
    let _ = app.handle_window_resized(800.0, 700.0);
    assert!(!app.panel_on_screen(PanelKind::NowPlaying));

    // The editor is where the lock is taken off: the pane gives way to the
    // list's minimum there, and stays.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(app.panel_on_screen(PanelKind::NowPlaying));
    assert!(region(&app, PanelKind::NowPlaying).width >= 160.0);

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(!app.panel_on_screen(PanelKind::NowPlaying));
    assert_eq!(region(&app, PanelKind::NowPlaying).width, 0.0);
}

#[test]
fn a_square_cover_above_a_list_is_as_tall_as_its_column_is_wide() {
    // The pane sizes below are the grid's under the shipped bars.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    use crate::update::layout::SQUARE_LIST_MIN_HEIGHT;
    // A 300 px column: the cover is 300 px tall and the queue has the rest.
    let mut app = app_with_layout(
        View::Albums,
        "row(-300px, main, col(square, now-playing, queue))",
    );
    let _ = app.handle_window_resized(1600.0, 900.0);
    let cover = region(&app, PanelKind::NowPlaying);
    assert_eq!((cover.width, cover.height), (300.0, 300.0));
    assert!(region(&app, QUEUE).height >= SQUARE_LIST_MIN_HEIGHT);

    // A column wider than the queue can spare: the cover steps aside.
    let mut app = app_with_layout(
        View::Albums,
        "row(-500px, main, col(square, now-playing, queue))",
    );
    let _ = app.handle_window_resized(1600.0, 700.0);
    assert!(!app.panel_on_screen(PanelKind::NowPlaying));
    assert_eq!(region(&app, PanelKind::NowPlaying).height, 0.0);
    assert_eq!(
        region(&app, QUEUE).height,
        app.layout_grid_size().height - PANE_SPACING
    );
}

#[test]
fn a_square_pane_that_carries_a_bar_gives_way_and_stays() {
    // The pane sizes below are the grid's under the shipped bars.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // The player bar docked under the cover would go with it.
    let mut app = app_with_layout(
        View::Albums,
        "row(-square, main, under(now-playing, player-bar))",
    );
    let _ = app.handle_window_resized(800.0, 700.0);
    assert!(app.panel_on_screen(PanelKind::NowPlaying));
    assert!(region(&app, PanelKind::NowPlaying).width >= 160.0);
}

#[test]
fn keep_square_sets_the_lock_and_lets_it_go_again() {
    // The pane sizes below are the grid's under the shipped bars.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(60, main, now-playing)");
    let _ = app.handle_window_resized(1600.0, 700.0);
    let cover = pane(&app, PanelKind::NowPlaying);
    assert_eq!(app.pane_square_state(cover), Some(false));
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));

    let _ = app.update(Message::Layout(LayoutMessage::ToggleSquare(cover)));
    assert_eq!(app.pane_square_state(cover), Some(true));
    assert_eq!(app.settings.pane_layout, SQUARE_COVER);
    // Not a pixel size: the Keep Size lock reads open.
    assert_eq!(
        app.pane_fixed_state(cover),
        Some((iced::widget::pane_grid::Axis::Vertical, false))
    );

    // Its divider is not dragged: the shape gives the size.
    let (split, _, _) = app.pane_parent_split(cover).expect("the cover has a split");
    let width = region(&app, PanelKind::NowPlaying).width;
    let _ = app.update(Message::Layout(LayoutMessage::Resized(ResizeEvent {
        split,
        ratio: 0.3,
    })));
    assert_eq!(region(&app, PanelKind::NowPlaying).width, width);
    assert_eq!(app.pane_square_state(cover), Some(true));

    // Let go: it keeps the share it has on screen.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleSquare(cover)));
    assert_eq!(app.pane_square_state(cover), Some(false));
    assert!(!app.settings.pane_layout.contains("square"));
    assert_eq!(region(&app, PanelKind::NowPlaying).width, width);
}

#[test]
fn keep_square_says_so_when_the_pane_will_hide_once_the_editor_closes() {
    // The pane sizes below are the grid's under the shipped bars.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(60, main, now-playing)");
    let cover = pane(&app, PanelKind::NowPlaying);
    let toasts = |app: &crate::Nokkvi| app.toast.toasts.len();

    // Room for the square beside the list: nothing to say.
    let _ = app.handle_window_resized(1600.0, 700.0);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let before = toasts(&app);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleSquare(cover)));
    assert_eq!(toasts(&app), before);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleSquare(cover)));

    // A window where the square leaves the list too little. Under the open
    // editor the panes are shorter and the square would fit: the question is
    // about the window with the editor closed.
    let _ = app.handle_window_resized(900.0, 700.0);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleSquare(cover)));
    assert_eq!(toasts(&app), before + 1);
    assert!(app.panel_on_screen(PanelKind::NowPlaying));
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(!app.panel_on_screen(PanelKind::NowPlaying));
}

#[test]
fn a_square_cover_works_with_a_layout_for_narrow_windows() {
    // The pane sizes below are the grid's under the shipped bars.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // The user's own layout keeps the cover square beside the list; a saved
    // layout with the square cover stacked over the list takes over in a
    // narrow window, where the side-by-side square would have stepped aside.
    let base = "row(-square, main, now-playing)";
    let stacked = "col(square, now-playing, main)";
    let mut app = app_with_layout(View::Albums, base);
    app.settings.saved_layouts = vec![format!("Tall: {stacked}")];
    app.settings.layout_rules = vec!["w<=900: Tall".to_string()];
    app.settings.pane_layout = base.to_string();
    app.layout.saved_spec = base.to_string();

    // Wide: the user's layout, the cover square beside the list.
    resize_and_settle(&mut app, 1600.0, 700.0);
    assert_eq!(app.layout.auto.active, None);
    let cover = region(&app, PanelKind::NowPlaying);
    assert_eq!(cover.width, cover.height);

    // Narrow and tall: the rule's layout, and its lock holds there too: the
    // cover is as tall as the window is wide, over a list with its rows.
    resize_and_settle(&mut app, 600.0, 1100.0);
    assert_eq!(app.layout.auto.active.as_deref(), Some("Tall"));
    assert_eq!(app.layout.layout().to_spec(), stacked);
    let cover = region(&app, PanelKind::NowPlaying);
    assert_eq!((cover.width, cover.height), (600.0, 600.0));
    assert!(app.panel_on_screen(PanelKind::NowPlaying));
    // The user's own layout is still the saved one.
    assert_eq!(app.settings.pane_layout, base);

    // Narrow and short: the rule still holds, the cover steps aside there.
    resize_and_settle(&mut app, 600.0, 700.0);
    assert_eq!(app.layout.auto.active.as_deref(), Some("Tall"));
    assert!(!app.panel_on_screen(PanelKind::NowPlaying));

    // Wide again: the user's layout and its square are back.
    resize_and_settle(&mut app, 1600.0, 700.0);
    assert_eq!(app.layout.auto.active, None);
    assert_eq!(app.layout.layout().to_spec(), base);
    assert_eq!(app.settings.pane_layout, base);
    let cover = region(&app, PanelKind::NowPlaying);
    assert_eq!(cover.width, cover.height);
}

// Three columns with a square cover.

#[test]
fn a_square_cover_beside_two_columns_leaves_each_list_its_room() {
    // The pane sizes below are the grid's under the shipped bars.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    use crate::update::layout::SQUARE_LIST_MIN_WIDTH;
    // The square is a side of the outer split: the two lists share the rest.
    let mut app = app_with_layout(
        View::Albums,
        "row(-square, row(50, main, queue), now-playing)",
    );
    let _ = app.handle_window_resized(1900.0, 700.0);
    let side = app.layout_grid_size().height;
    let cover = region(&app, PanelKind::NowPlaying);
    assert_eq!((cover.width, cover.height), (side, side));
    assert!(region(&app, PanelKind::Main).width >= SQUARE_LIST_MIN_WIDTH);
    assert!(region(&app, QUEUE).width >= SQUARE_LIST_MIN_WIDTH);

    // It steps aside when EACH list would get under its room, not when the
    // two together would.
    let least = side + PANE_SPACING + 2.0 * SQUARE_LIST_MIN_WIDTH + PANE_SPACING;
    let _ = app.handle_window_resized(least, 700.0);
    assert!(app.panel_on_screen(PanelKind::NowPlaying));
    let _ = app.handle_window_resized(least - 1.0, 700.0);
    assert!(!app.panel_on_screen(PanelKind::NowPlaying));
    let grid = app.layout_grid_size();
    assert_eq!(
        region(&app, PanelKind::Main).width + PANE_SPACING + region(&app, QUEUE).width,
        grid.width - PANE_SPACING
    );
}

#[test]
fn a_square_cover_in_the_middle_column_follows_the_split_it_is_in() {
    // The pane sizes below are the grid's under the shipped bars.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // Beside a column kept at a pixel size, the square and the last column
    // share what is left: the cover is square and the queue has the rest.
    let mut app = app_with_layout(
        View::Albums,
        "row(400px, main, row(square, now-playing, queue))",
    );
    let _ = app.handle_window_resized(1600.0, 700.0);
    let side = app.layout_grid_size().height;
    let cover = region(&app, PanelKind::NowPlaying);
    assert_eq!((cover.width, cover.height), (side, side));
    assert_eq!(region(&app, PanelKind::Main).width, 400.0);
    assert_eq!(
        region(&app, QUEUE).width,
        1600.0 - 400.0 - side - 2.0 * PANE_SPACING
    );

    // Inside a split that is a SHARE of the window, the square only has
    // what that share gives it: 40% of 1600 px has no room for it beside a
    // list, though the window as a whole would.
    let mut app = app_with_layout(
        View::Albums,
        "row(60, main, row(-square, queue, now-playing))",
    );
    let _ = app.handle_window_resized(1600.0, 700.0);
    assert!(!app.panel_on_screen(PanelKind::NowPlaying));
    // A wider window gives the share its room.
    let _ = app.handle_window_resized(2600.0, 700.0);
    assert!(app.panel_on_screen(PanelKind::NowPlaying));
    let cover = region(&app, PanelKind::NowPlaying);
    assert_eq!(cover.width, cover.height);
}

// ============================================================================
// The app menu's button: on the player bar only where no navigation has it
// ============================================================================

/// A nav layout for the length of a test, and what was there before after
/// it, with the navigation back on the bars: an app with a Navigation pane on
/// screen takes it off them.
struct NavGuard(nokkvi_data::types::player_settings::NavLayout);

impl NavGuard {
    fn set(layout: nokkvi_data::types::player_settings::NavLayout) -> Self {
        let saved = crate::theme::nav_layout();
        crate::theme::set_nav_layout(layout);
        Self(saved)
    }

    /// The shipped nav layout (the top bar), for a test that only puts a
    /// Navigation pane on screen.
    fn shipped() -> Self {
        Self::set(nokkvi_data::types::player_settings::NavLayout::Top)
    }
}

impl Drop for NavGuard {
    fn drop(&mut self) {
        crate::theme::set_nav_layout(self.0);
        crate::theme::set_nav_in_pane(false);
    }
}

const NAV_COL: &str = "col(10, navigation, row(60, main, queue))";

#[test]
fn a_navigation_pane_takes_the_app_menu_from_the_player_bar() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::set(nokkvi_data::types::player_settings::NavLayout::None);

    // With no navigation anywhere, the bar is the menu's only place.
    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    assert!(app.bar_has_app_menu());

    // A Navigation pane draws the menu's button, so the bar draws none.
    let _ = app.apply_pane_layout(&PaneLayout::parse(NAV_COL).unwrap());
    assert!(app.panel_on_screen(PanelKind::Navigation));
    assert!(!app.bar_has_app_menu());

    // Closing the pane puts the button back on the bar.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(
        &app,
        PanelKind::Navigation,
    ))));
    assert_eq!(app.settings.pane_layout, "row(60, main, queue)");
    assert!(app.bar_has_app_menu());
}

#[test]
fn the_app_menu_is_back_on_the_player_bar_wherever_the_panes_are_not_drawn() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::set(nokkvi_data::types::player_settings::NavLayout::None);
    let mut app = app_with_layout(View::Albums, NAV_COL);
    assert!(!app.bar_has_app_menu());

    // Behind Settings the Navigation pane is not drawn: the bar is the
    // menu's only place again.
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Settings),
    ));
    assert!(app.bar_has_app_menu());
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Albums),
    ));
    assert!(!app.bar_has_app_menu());
}

#[test]
fn a_bar_menu_left_open_closes_when_a_navigation_pane_takes_its_button() {
    use crate::app_message::OpenMenu;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::set(nokkvi_data::types::player_settings::NavLayout::None);
    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    app.open_menu = Some(OpenMenu::Hamburger);

    let _ = app.apply_pane_layout(&PaneLayout::parse(NAV_COL).unwrap());
    assert!(!app.bar_has_app_menu());
    assert_eq!(app.open_menu, None);
}

#[test]
fn the_bar_has_no_menu_button_while_another_navigation_has_it() {
    use nokkvi_data::types::player_settings::NavLayout;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::set(NavLayout::Top);
    let mut app = app_with_layout(View::Albums, NAV_COL);
    // The Navigation pane has it among its items.
    assert!(!app.bar_has_app_menu());
    // Behind Settings the top bar is back, and has it.
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Settings),
    ));
    assert!(crate::theme::is_top_nav());
    assert!(!app.bar_has_app_menu());
}

// ============================================================================
// A Navigation pane takes the docked navigation's place
// ============================================================================

#[test]
fn a_navigation_pane_takes_the_top_bars_place() {
    use nokkvi_data::types::player_settings::NavLayout;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::set(NavLayout::Top);
    let bar = crate::theme::nav_bar_height();

    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    assert!(crate::theme::is_top_nav());
    let with_bar = app.layout_grid_size().height;
    let chrome = crate::widgets::slot_list::top_chrome_height();

    // The navigation is drawn in one place: the pane has it, the top bar
    // is gone and the grid has its room. The setting is the user's still.
    let _ = app.apply_pane_layout(&PaneLayout::parse(NAV_COL).unwrap());
    assert!(app.panel_on_screen(PanelKind::Navigation));
    assert!(!crate::theme::is_top_nav());
    assert!(crate::theme::is_none_nav());
    assert_eq!(crate::theme::nav_layout(), NavLayout::Top);
    assert_eq!(crate::widgets::slot_list::top_chrome_height(), chrome - bar);
    assert_eq!(app.layout_grid_size().height, with_bar + bar);
    assert_eq!(app.layout_grid_origin().y, chrome - bar);

    // The pane closed: the bar is back where the setting puts it.
    let _ = app.apply_pane_layout(&PaneLayout::parse("row(60, main, queue)").unwrap());
    assert!(crate::theme::is_top_nav());
    assert_eq!(app.layout_grid_size().height, with_bar);
}

#[test]
fn a_navigation_pane_takes_the_sidebars_place() {
    use nokkvi_data::types::player_settings::NavLayout;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::set(NavLayout::Side);
    let sidebar = side_nav_total_width();

    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    assert_eq!(
        app.side_nav_place(),
        Some(SideNavPlace::Window(SideEdge::Left))
    );
    assert_eq!(app.layout_grid_size().width, app.window.width - sidebar);

    let _ = app.apply_pane_layout(&PaneLayout::parse(NAV_COL).unwrap());
    assert!(!crate::theme::is_side_nav());
    assert_eq!(app.side_nav_place(), None);
    assert_eq!(app.side_nav_inset(), 0.0);
    assert_eq!(app.layout_grid_origin().x, 0.0);
    assert_eq!(app.layout_grid_size().width, app.window.width);
    assert_eq!(app.content_pane_width(), app.window.width);

    // A sidebar the layout docks on a pane is gone like one along the
    // window's edge, and its pane has the room.
    let _ = app.apply_pane_layout(
        &PaneLayout::parse("col(10, navigation, row(60, main, left(queue, side-nav)))").unwrap(),
    );
    assert_eq!(app.side_nav_place(), None);
    let queue =
        app.layout.regions(app.layout_grid_size())[&pane(&app, PanelKind::View(PaneView::Queue))];
    assert_eq!(
        app.pane_body_width(pane(&app, PanelKind::View(PaneView::Queue)), &queue),
        queue.width
    );
}

#[test]
fn the_docked_navigation_is_back_wherever_the_panes_are_not_drawn() {
    use nokkvi_data::types::player_settings::NavLayout;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::set(NavLayout::Top);
    let mut app = app_with_layout(View::Albums, NAV_COL);
    assert!(!crate::theme::is_top_nav());

    // Behind Settings no pane draws the navigation: the top bar does.
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Settings),
    ));
    assert!(crate::theme::is_top_nav());
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Albums),
    ));
    assert!(!crate::theme::is_top_nav());

    // A window too small for the panes shows one view under the top bar.
    let _ = app.update(Message::WindowResized(200.0, 200.0));
    assert!(!app.layout_active());
    assert!(crate::theme::is_top_nav());
    let _ = app.update(Message::WindowResized(1200.0, 800.0));
    assert!(app.layout_active());
    assert!(!crate::theme::is_top_nav());

    // The sidebar comes back along the window's edge the same way, a
    // pane's dock included, and the one view is laid out beside it.
    crate::theme::set_nav_layout(NavLayout::Side);
    let _ = app.apply_pane_layout(
        &PaneLayout::parse("col(10, navigation, row(60, main, left(queue, side-nav)))").unwrap(),
    );
    assert_eq!(app.side_nav_place(), None);
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Settings),
    ));
    assert_eq!(
        app.side_nav_place(),
        Some(SideNavPlace::Window(SideEdge::Left))
    );
    assert_eq!(
        app.content_pane_width(),
        app.window.width - side_nav_total_width()
    );
}

#[test]
fn whether_the_panes_fit_never_counts_a_bar_a_navigation_pane_replaces() {
    use nokkvi_data::types::player_settings::NavLayout;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::set(NavLayout::Top);
    let mut app = app_with_layout(View::Albums, NAV_COL);

    // The shortest window the panes fit in, with the pane as the
    // navigation.
    let mut height = app.window.height;
    while app.layout_fits() {
        height -= 1.0;
        let _ = app.update(Message::WindowResized(app.window.width, height));
    }
    let _ = app.update(Message::WindowResized(app.window.width, height + 1.0));
    assert!(app.layout_active());

    // Behind Settings the top bar is drawn again. The panes are measured
    // without it all the same, or they would not come back at this size.
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Settings),
    ));
    assert!(crate::theme::is_top_nav());
    assert!(app.layout_fits());
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Albums),
    ));
    assert!(app.layout_active());
    assert!(app.panel_on_screen(PanelKind::Navigation));
}

#[test]
fn a_navigation_pane_behind_another_tab_leaves_the_bar_docked() {
    use nokkvi_data::types::player_settings::NavLayout;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::set(NavLayout::Top);
    let app = app_with_layout(View::Albums, "row(60, main, tabs(queue, navigation))");
    assert!(!app.panel_on_screen(PanelKind::Navigation));
    assert!(crate::theme::is_top_nav());
    assert!(app.chrome_movable(Chrome::NavBar));

    let app = app_with_layout(View::Albums, "row(60, main, tabs(queue, *navigation))");
    assert!(app.panel_on_screen(PanelKind::Navigation));
    assert!(!crate::theme::is_top_nav());
    // No bar to move: its dock is kept and ignored, like the None layout's.
    assert!(!app.chrome_movable(Chrome::NavBar));
}

#[test]
fn the_editors_banner_places_no_navigation_a_pane_draws() {
    use nokkvi_data::types::player_settings::NavLayout;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::set(NavLayout::Top);
    let app = app_with_layout(View::Albums, "row(60, main, queue)");
    assert_eq!(app.editor_nav_choices().len(), NavLayout::LABELS.len());

    let app = app_with_layout(View::Albums, NAV_COL);
    assert!(app.editor_nav_choices().is_empty());
}

#[test]
fn the_tab_highlight_names_the_pane_that_replaced_its_bar() {
    use nokkvi_data::types::player_settings::NavLayout;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::set(NavLayout::Top);
    let mut app = app_with_layout(View::Albums, NAV_COL);

    let _ = app.handle_focus_navigation();
    assert_eq!(app.nav_focus, None);
    let toast = app.toast.toasts.back().expect("a toast says why");
    assert!(
        toast.message.contains("Navigation pane"),
        "{}",
        toast.message
    );
}

// ============================================================================
// A hairline in the gap between two panes
// ============================================================================

/// The split `kind`'s pane is a side of.
fn parent_split(app: &crate::Nokkvi, kind: PanelKind) -> iced::widget::pane_grid::Split {
    app.pane_parent_split(pane(app, kind)).unwrap().0
}

#[test]
fn the_dot_on_a_gap_draws_a_hairline_there_and_takes_it_away_again() {
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let mut app = app_with_layout(View::Albums, "col(10, navigation, row(60, main, queue))");
    assert!(app.pane_lines(app.layout_grid_size()).is_empty());

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let under_nav = parent_split(&app, PanelKind::Navigation);
    let _ = app.update(Message::Layout(LayoutMessage::ToggleLine(under_nav)));
    // Saved with the layout, on the split it was set on.
    assert_eq!(
        app.settings.pane_layout,
        "col(10, navigation, row(60, main, queue), line)"
    );

    // One line, in the gap under the Navigation pane, as wide as the grid.
    let grid = app.layout_grid_size();
    let nav = app.layout.regions(grid)[&pane(&app, PanelKind::Navigation)];
    let lines = app.pane_lines(grid);
    assert_eq!(lines.len(), 1);
    let line = lines[0];
    assert_eq!(line.height, 1.0);
    assert_eq!(line.width, grid.width);
    assert!(line.y >= nav.y + nav.height);
    assert!(line.y + line.height <= nav.y + nav.height + PANE_SPACING);

    // Pressed again, the line goes.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleLine(under_nav)));
    assert_eq!(
        app.settings.pane_layout,
        "col(10, navigation, row(60, main, queue))"
    );
    assert!(app.pane_lines(app.layout_grid_size()).is_empty());
}

#[test]
fn a_saved_hairline_is_drawn_and_survives_an_edit_beside_it() {
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let mut app = app_with_layout(
        View::Albums,
        "col(10, navigation, row(60, main, queue, line), line)",
    );
    let grid = app.layout_grid_size();
    let lines = app.pane_lines(grid);
    assert_eq!(lines.len(), 2);
    // One runs across (under the navigation), one down (beside the queue).
    assert!(lines.iter().any(|line| line.height == 1.0));
    let down = lines.iter().find(|line| line.width == 1.0).unwrap();
    let main = app.layout.regions(grid)[&pane(&app, PanelKind::Main)];
    assert_eq!(down.height, main.height);
    assert!(down.x >= main.x + main.width);

    // Splitting a pane keeps the lines the layout had.
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let _ = app.update(Message::Layout(LayoutMessage::Split(
        pane(&app, PanelKind::View(PaneView::Queue)),
        SplitAxis::Column,
    )));
    assert_eq!(app.settings.pane_layout.matches("line").count(), 2);

    // Closing the Navigation pane takes its split, and the line, with it.
    let _ = app.update(Message::Layout(LayoutMessage::Close(pane(
        &app,
        PanelKind::Navigation,
    ))));
    assert_eq!(app.settings.pane_layout.matches("line").count(), 1);
}

#[test]
fn a_square_pane_that_stepped_aside_takes_its_gaps_hairline_with_it() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(-square, main, now-playing, line)");
    let _ = app.update(Message::WindowResized(1600.0, 700.0));
    assert!(app.panel_on_screen(PanelKind::NowPlaying));
    assert_eq!(app.pane_lines(app.layout_grid_size()).len(), 1);

    // Too narrow for the square: the cover is not drawn, so nothing is
    // left for the line to divide.
    let _ = app.update(Message::WindowResized(900.0, 700.0));
    assert!(app.layout_active());
    assert!(!app.panel_on_screen(PanelKind::NowPlaying));
    assert!(app.pane_lines(app.layout_grid_size()).is_empty());
}

// ============================================================================
// The Browsing Art pane: the views' artwork column in a pane of its own
// ============================================================================

/// The Browsing Art pane beside the main view.
const ARTWORK: &str = "row(40, browsing-art, main)";
/// The Browsing Art pane beside the main view and a pinned Albums.
const ARTWORK_TWO_VIEWS: &str = "row(40, browsing-art, row(50, main, albums))";

#[test]
fn the_artwork_pane_follows_the_view_the_keyboard_is_in() {
    use crate::state::ArtSubject;

    // No pane, no subject.
    let app = app_with_layout(View::Albums, "row(60, main, now-playing)");
    assert_eq!(app.artwork_pane_subject(), None);

    // Under a library view it is that view's artwork panel.
    let mut app = app_with_layout(View::Albums, ARTWORK);
    assert_eq!(
        app.artwork_pane_subject(),
        Some(ArtSubject::View(View::Albums))
    );
    for view in [
        View::Artists,
        View::Songs,
        View::Genres,
        View::Playlists,
        View::Radios,
        View::Harbour,
    ] {
        let _ = app.handle_switch_view(view);
        assert_eq!(app.artwork_pane_subject(), Some(ArtSubject::View(view)));
    }

    // The queue's own artwork panel is the playing song, so under the
    // Queue the pane is the playing song.
    let _ = app.handle_switch_view(View::Queue);
    assert_eq!(app.artwork_pane_subject(), Some(ArtSubject::Playing));
    assert!(app.artwork_pane_shows_playing());

    // Behind Settings the panes are off screen.
    let _ = app.handle_switch_view(View::Settings);
    assert_eq!(app.artwork_pane_subject(), None);
    assert!(!app.artwork_pane_shows_playing());
}

#[test]
fn the_artwork_pane_follows_a_click_from_one_view_pane_to_another() {
    use crate::state::ArtSubject;

    let mut app = app_with_layout(View::Artists, ARTWORK_TWO_VIEWS);
    assert_eq!(
        app.artwork_pane_subject(),
        Some(ArtSubject::View(View::Artists))
    );

    let _ = app.update(Message::Layout(LayoutMessage::PaneClicked(pane(
        &app, ALBUMS,
    ))));
    assert_eq!(
        app.artwork_pane_subject(),
        Some(ArtSubject::View(View::Albums))
    );

    // A press on the pane itself moves no keyboard: it keeps its subject.
    let _ = app.update(Message::Layout(LayoutMessage::PaneClicked(pane(
        &app,
        PanelKind::Artwork,
    ))));
    assert_eq!(
        app.artwork_pane_subject(),
        Some(ArtSubject::View(View::Albums))
    );
}

#[test]
fn the_artwork_pane_shows_the_playing_song_where_no_pane_shows_the_focused_view() {
    use crate::state::ArtSubject;
    // A Navigation pane on screen takes the docked navigation off it,
    // which the whole test binary reads.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();

    // A layout whose panes show no view: the keyboard is on no list.
    let app = app_with_layout(View::Albums, "col(10, navigation, browsing-art)");
    assert!(!app.view_on_screen(View::Albums));
    assert_eq!(app.artwork_pane_subject(), Some(ArtSubject::Playing));
}

#[test]
fn under_the_queue_the_artwork_pane_is_a_now_playing_surface() {
    use crate::update::layout::{LyricsHost, OverCoverHost};

    let mut app = app_with_layout(View::Queue, ARTWORK);
    // The lyrics and the over-cover visualizer draw there, and the playing
    // cover is wanted at full size.
    assert!(app.lyrics_surface_visible());
    assert!(!app.lyrics_yields(LyricsHost::Artwork));
    assert!(app.lyrics_yields(LyricsHost::Queue));
    assert!(!app.over_cover_yields(OverCoverHost::Artwork));
    assert!(app.playing_cover_panel_on_screen());
    assert!(app.playing_art_panel_on_screen());
    assert!(app.lyrics_share_the_visualizer());
    assert!(app.over_cover_pane_floor().is_some());

    // Under a library view it is that view's panel: no lyrics surface, no
    // visualizer, and nothing asks for the playing cover.
    let _ = app.handle_switch_view(View::Albums);
    assert!(!app.lyrics_surface_visible());
    assert!(!app.playing_cover_panel_on_screen());
    assert!(!app.playing_art_panel_on_screen());
    assert_eq!(app.over_cover_pane_floor(), None);
}

#[test]
fn now_playing_and_its_layers_come_before_the_artwork_pane() {
    use crate::update::layout::{LyricsHost, OverCoverHost};

    // Beside Now Playing the pane shows the cover and leaves both layers.
    let app = app_with_layout(
        View::Queue,
        "row(40, col(50, browsing-art, now-playing), main)",
    );
    assert!(app.lyrics_yields(LyricsHost::Artwork));
    assert!(!app.lyrics_yields(LyricsHost::NowPlaying));
    assert!(app.over_cover_yields(OverCoverHost::Artwork));
    assert!(!app.over_cover_yields(OverCoverHost::NowPlaying));

    // A Lyrics pane takes the sheet, a Visualizer pane the visualizer.
    let app = app_with_layout(
        View::Queue,
        "row(40, col(50, artwork, col(50, lyrics, visualizer)), main)",
    );
    assert!(app.lyrics_yields(LyricsHost::Artwork));
    assert!(app.over_cover_yields(OverCoverHost::Artwork));
    assert!(!app.lyrics_share_the_visualizer());
}

/// A cover pane that leaves a layer off (`now-playing:cover`, its menu's
/// Over the Cover rows) is passed over in that layer's order: the next
/// panel takes it, or none in the panes does. Theater Mode keeps both.
#[test]
fn a_cover_pane_that_leaves_a_layer_off_hands_it_on() {
    use nokkvi_data::types::pane_layout::PlayingLayer;

    use crate::update::layout::{LyricsHost, OverCoverHost};

    // Now Playing without the lyrics: the Browsing Art pane on the playing
    // song takes them; the visualizer stays on Now Playing.
    let app = app_with_layout(
        View::Queue,
        "row(40, col(50, browsing-art, now-playing:visualizer), main)",
    );
    assert!(!app.lyrics_yields(LyricsHost::Artwork));
    assert!(app.lyrics_yields(LyricsHost::NowPlaying));
    assert!(!app.over_cover_yields(OverCoverHost::NowPlaying));
    assert!(app.over_cover_yields(OverCoverHost::Artwork));
    assert!(app.lyrics_surface_visible());
    // The two layers are on two surfaces now.
    assert!(!app.lyrics_share_the_visualizer());

    // Both panes leave both: nobody in the panes draws them.
    let mut app = app_with_layout(
        View::Queue,
        "row(40, col(50, browsing-art:cover, now-playing:cover), main)",
    );
    for host in [
        LyricsHost::NowPlaying,
        LyricsHost::Artwork,
        LyricsHost::Queue,
    ] {
        assert!(app.lyrics_yields(host), "{host:?}");
    }
    for host in [
        OverCoverHost::NowPlaying,
        OverCoverHost::Artwork,
        OverCoverHost::Queue,
    ] {
        assert!(app.over_cover_yields(host), "{host:?}");
    }
    assert!(!app.lyrics_surface_visible());
    assert_eq!(app.over_cover_pane_floor(), None);
    // Both stay the panes' to take back from their menus.
    for panel in [PanelKind::NowPlaying, PanelKind::Artwork] {
        for layer in PlayingLayer::ALL {
            let could = app.panel_could_host(panel, layer);
            // Now Playing comes first, so the Browsing Art pane would only
            // get a layer Now Playing still leaves: here it does.
            assert!(could, "{panel:?} {layer:?}");
        }
    }
    // Theater Mode draws both, whatever the panes leave.
    app.theater.active = true;
    assert!(!app.lyrics_yields(LyricsHost::NowPlaying));
    assert!(!app.over_cover_yields(OverCoverHost::NowPlaying));
    assert!(app.lyrics_surface_visible());
    app.theater.active = false;

    // A Lyrics pane takes the lyrics whatever a cover pane says: no cover
    // pane would draw them, so neither lists the row.
    let app = app_with_layout(
        View::Queue,
        "row(50, main, col(50, now-playing:cover, lyrics))",
    );
    assert!(!app.panel_could_host(PanelKind::NowPlaying, PlayingLayer::Lyrics));
    assert!(app.panel_could_host(PanelKind::NowPlaying, PlayingLayer::Visualizer));
}

/// The layers are the layout's: saved with it in the spec, set and taken
/// back by a menu row, and kept when the pane moves. A cover pane that
/// leaves the layout draws both when it comes back.
#[test]
fn a_cover_panes_layers_live_in_the_layout() {
    use nokkvi_data::types::pane_layout::PlayingLayer;

    let mut app = app_with_layout(View::Albums, "row(50, main, now-playing)");
    let _ = app.set_panel_layer(PanelKind::NowPlaying, PlayingLayer::Visualizer, false);
    assert_eq!(
        app.layout.layout().to_spec(),
        "row(50, main, now-playing:lyrics)"
    );
    assert_eq!(
        app.settings.pane_layout,
        "row(50, main, now-playing:lyrics)"
    );
    // A panel that takes no layers is left alone.
    let _ = app.set_panel_layer(PanelKind::Lyrics, PlayingLayer::Visualizer, false);
    assert_eq!(
        app.layout.layout().to_spec(),
        "row(50, main, now-playing:lyrics)"
    );

    // A built-in layout arranges the panes and keeps the pane's layers,
    // as it keeps the bars' docks.
    let stage = app.layout_named("stage").expect("the Stage preset");
    assert!(
        !stage
            .layers()
            .shows(PanelKind::NowPlaying, PlayingLayer::Visualizer),
        "{}",
        stage.to_spec()
    );

    // Closed from its title bar and put back from the picker: both again.
    let mut app = app_with_layout(
        View::Albums,
        "row(50, main, row(50, now-playing:cover, empty))",
    );
    let now_playing = pane(&app, PanelKind::NowPlaying);
    let _ = app.update(Message::Layout(LayoutMessage::Close(now_playing)));
    assert_eq!(app.layout.layout().to_spec(), "row(50, main, empty)");
    assert!(app.layout.layers.is_default());
    let empty = pane(&app, PanelKind::Empty);
    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(
        empty,
        PanelKind::NowPlaying,
    )));
    assert_eq!(app.layout.layout().to_spec(), "row(50, main, now-playing)");

    // Turned into another panel in place, then back: the same.
    let mut app = app_with_layout(View::Albums, "row(50, main, now-playing:lyrics)");
    let now_playing = pane(&app, PanelKind::NowPlaying);
    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(
        now_playing,
        PanelKind::Lyrics,
    )));
    assert!(app.layout.layers.is_default());
    let lyrics = pane(&app, PanelKind::Lyrics);
    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(
        lyrics,
        PanelKind::NowPlaying,
    )));
    assert_eq!(app.layout.layout().to_spec(), "row(50, main, now-playing)");
}

#[test]
fn no_view_draws_an_artwork_column_of_its_own_beside_the_artwork_pane() {
    use crate::app_view::LibraryPage;

    // A library view in a pane keeps its column...
    let app = app_with_layout(View::Albums, "row(60, main, now-playing)");
    assert!(app.library_page_chrome(LibraryPage::Albums).show_artwork);

    // ...until the Browsing Art pane is that column, for the focused view and
    // for every other view in a pane.
    let mut app = app_with_layout(View::Artists, ARTWORK_TWO_VIEWS);
    assert!(!app.library_page_chrome(LibraryPage::Artists).show_artwork);
    assert!(!app.library_page_chrome(LibraryPage::Albums).show_artwork);
    assert!(app.view_artwork_shown(View::Artists));
    assert!(!app.view_artwork_shown(View::Albums));

    // A window too small for the panes shows the focused view alone, with
    // its own column again.
    let _ = app.handle_window_resized(260.0, 900.0);
    assert!(!app.layout_active());
    assert!(app.library_page_chrome(LibraryPage::Artists).show_artwork);
    assert!(app.view_artwork_shown(View::Artists));
}

#[test]
fn a_stacked_artwork_column_leaves_the_slot_count_beside_the_artwork_pane() {
    use nokkvi_data::types::player_settings::ArtworkColumnMode;

    use crate::app_view::LibraryPage;

    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let before = crate::theme::artwork_column_mode();
    // Always (Vertical Native) stacks a cover above the list in a pane too.
    crate::theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysVerticalNative);

    let app = app_with_layout(View::Albums, "row(60, main, now-playing)");
    let own = app.library_page_chrome(LibraryPage::Albums);
    assert!(own.effective() > own.height());

    // The Browsing Art pane is the column: the list has the pane's full height.
    let app = app_with_layout(View::Albums, "row(60, main, browsing-art)");
    let pane_art = app.library_page_chrome(LibraryPage::Albums);
    assert_eq!(pane_art.effective(), pane_art.height());

    crate::theme::set_artwork_column_mode(before);
}

#[test]
fn a_stations_panel_keeps_its_visualizer_in_the_artwork_pane() {
    use crate::update::layout::OverCoverHost;

    // The pane follows Radios: the station's panel is drawn there, with
    // the visualizer over it.
    let mut app = app_with_layout(View::Radios, ARTWORK_TWO_VIEWS);
    assert!(!app.over_cover_yields(OverCoverHost::Radios));
    assert!(app.over_cover_pane_floor().is_some());

    // The keyboard goes to Albums: the pane shows the album, the station's
    // panel is drawn nowhere and nothing hosts the visualizer.
    let _ = app.handle_switch_view(View::Albums);
    assert!(app.view_on_screen(View::Radios));
    assert_eq!(app.over_cover_pane_floor(), None);
}

#[test]
fn what_only_a_views_panel_shows_waits_for_the_artwork_pane_to_follow_it() {
    let mut app = app_with_layout(View::Harbour, ARTWORK_TWO_VIEWS);
    seed_albums(&mut app, albums_indexed(5));
    // Harbour has the pane: its Trawl scene runs. Albums is on screen but
    // its panel is not, so its centred album is not asked about.
    assert!(app.harbour_scene_on_screen());
    assert!(!app.centred_ask_allowed(View::Albums));

    let _ = app.handle_switch_view(View::Albums);
    assert!(app.view_on_screen(View::Harbour));
    assert!(!app.harbour_scene_on_screen());
    assert!(app.centred_ask_allowed(View::Albums));

    // Without the pane each view has its own column, as before.
    let app = app_with_layout(View::Albums, "row(50, main, harbour)");
    assert!(app.harbour_scene_on_screen());
    assert!(app.centred_ask_allowed(View::Albums));
}

#[test]
fn the_artwork_pane_going_back_to_the_playing_song_asks_for_the_lyrics() {
    use nokkvi_data::types::player_settings::LyricsMode;

    // Following a library view the pane is no lyrics surface: a song that
    // changes there resolves nothing.
    let mut app = app_with_layout(View::Albums, "row(40, browsing-art, row(50, main, queue))");
    app.settings.lyrics_mode = LyricsMode::On;
    app.scrobble.tracked_song_id = Some("s1".to_string());
    // Settle once, so the pane's subject is on record.
    let _ = app.update(Message::Layout(LayoutMessage::PaneClicked(pane(
        &app,
        PanelKind::Main,
    ))));
    assert!(!app.lyrics_surface_visible());
    let asked = app.lyrics.load_epoch.current();

    // A click hands the queue's pane the keyboard. No view was switched
    // and no panel came on screen, yet the pane now shows the playing
    // song, and its sheet is asked for.
    let _ = app.update(Message::Layout(LayoutMessage::PaneClicked(pane(
        &app, QUEUE,
    ))));
    assert_eq!(app.current_view, View::Queue);
    assert!(app.artwork_pane_shows_playing());
    assert!(app.lyrics.load_epoch.current() > asked);

    // Staying on the Queue asks nothing more.
    let asked = app.lyrics.load_epoch.current();
    let _ = app.update(Message::Layout(LayoutMessage::PaneClicked(pane(
        &app,
        PanelKind::Artwork,
    ))));
    assert_eq!(app.lyrics.load_epoch.current(), asked);
}

#[test]
fn a_square_artwork_pane_steps_aside_like_a_cover_pane() {
    // The pane sizes below are the grid's under the shipped bars.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    use crate::update::layout::SQUARE_LIST_MIN_WIDTH;
    let mut app = app_with_layout(View::Albums, "row(-square, main, browsing-art)");
    let _ = app.handle_window_resized(1600.0, 700.0);
    let side = app.layout_grid_size().height;
    assert!(app.artwork_pane_on_screen());
    assert_eq!(region(&app, PanelKind::Artwork).width, side);

    // No room for the square beside the list: the pane is not drawn, and
    // the view has its own artwork column back.
    let least = side + PANE_SPACING + SQUARE_LIST_MIN_WIDTH;
    let _ = app.handle_window_resized(least - 1.0, 700.0);
    assert!(app.layout_active());
    assert!(!app.artwork_pane_on_screen());
    assert_eq!(app.artwork_pane_subject(), None);
    assert!(
        app.library_page_chrome(crate::app_view::LibraryPage::Albums)
            .show_artwork
    );
}

/// Every subject draws its panel from the view's own data: an empty library, a
/// loaded one, the playing song.
#[tokio::test]
async fn the_artwork_pane_draws_every_views_panel() {
    use iced::{Widget as _, widget::image::Handle};
    use nokkvi_data::types::radio_station::RadioStation;

    use crate::state::ArtworkState;

    // The cover of each view's first row in a colour of its own, so that a
    // panel drawn under another view shows.
    type Put = fn(&mut ArtworkState, Handle);
    let covers: [(View, [u8; 3], Put); 7] = [
        (View::Albums, [200, 0, 0], |art, cover| {
            art.large_artwork.put("a0".to_string(), cover);
        }),
        (View::Artists, [0, 200, 0], |art, cover| {
            art.large_artwork.put("ar0".to_string(), cover);
        }),
        (View::Songs, [0, 0, 200], |art, cover| {
            art.large_artwork.put("album_s0".to_string(), cover);
        }),
        (View::Genres, [200, 200, 0], |art, cover| {
            art.genre.mini.put("uuid-0".to_string(), cover);
        }),
        (View::Playlists, [200, 0, 200], |art, cover| {
            art.playlist.mini.put("p0".to_string(), cover);
        }),
        (View::Radios, [0, 200, 200], |art, cover| {
            art.radio_large_art.put("r0".to_string(), cover);
        }),
        (View::Queue, [250, 120, 0], |art, cover| {
            art.large_artwork.put("album_q0".to_string(), cover);
        }),
    ];
    let mut renderer = software_renderer().await;
    let mut app = app_with_layout(View::Albums, ARTWORK);
    for seeded in [false, true] {
        if seeded {
            seed_albums(&mut app, albums_indexed(5));
            seed_artists(&mut app, artists_indexed(5));
            seed_songs(&mut app, songs_indexed(5));
            seed_genres(&mut app, genres_indexed(5));
            let playlists = vec![make_playlist("p0", "Playlist 0")];
            app.library.playlists.set_from_vec(playlists);
            app.library.radio_stations = vec![RadioStation {
                id: "r0".into(),
                name: "Station 0".into(),
                stream_url: "http://station.invalid/stream".into(),
                home_page_url: None,
                cover_art: None,
            }]
            .into();
            app.library.queue_songs = vec![make_queue_song("q0", "Song", "Artist", "Al")].into();
            app.scrobble.tracked_song_id = Some("q0".to_string());
            for (_, [r, g, b], put) in covers {
                let cover = Handle::from_rgba(1, 1, vec![r, g, b, 255]);
                put(&mut app.artwork, cover);
            }
        }
        // Harbour opens on the Trawl scene, which has no cover.
        for view in covers.iter().map(|cover| cover.0).chain([View::Harbour]) {
            let _ = app.handle_switch_view(view);
            assert!(app.artwork_pane_on_screen(), "{view:?}");
            // Large enough for the cover to show around the text over it.
            let size = iced::Size::new(240, 240);
            let drawn = picture(&mut renderer, app.artwork_pane(), size);
            let blank = picture::<Message>(&mut renderer, iced::widget::Space::new().boxed(), size);
            assert!(
                drawn != blank,
                "{view:?}, seeded {seeded}: nothing is drawn"
            );
            let has = |colour: [u8; 3]| drawn.chunks(4).any(|pixel| pixel[..3] == colour);
            for (of, colour, _) in covers {
                assert_eq!(
                    has(colour),
                    seeded && of == view,
                    "the cover of {of:?}, under {view:?}, seeded {seeded}"
                );
            }
        }
    }
}

#[test]
fn a_right_click_on_the_artwork_pane_opens_a_menu_under_every_view() {
    use crate::widgets::base_slot_list_layout::PanelShape;

    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, ARTWORK);
    // The pane's own rows: the Bar style's floor keeps the door-in Player Bar
    // row off this pane (`bar_over_cover.rs` holds the Card style's).
    app.settings.player_bar_over_cover_style =
        nokkvi_data::types::player_settings::OverCoverStyle::Bar;
    seed_albums(&mut app, albums_indexed(5));
    seed_artists(&mut app, artists_indexed(5));
    seed_songs(&mut app, songs_indexed(5));
    // At Native Shape the fit is followed by Extend Cover Edges.
    let prior_fit = crate::theme::cover_pane_fit();
    crate::theme::set_cover_pane_fit(nokkvi_data::types::player_settings::CoverPaneFit::Native);
    let shape = PanelShape::CoverPane(crate::theme::cover_pane_fit());
    let labels = |app: &crate::Nokkvi, view: View| -> Vec<&'static str> {
        let parts = app
            .artwork_view_parts(view, shape)
            .expect("a library view has a panel");
        app.artwork_pane_view_menu(view, parts.menu)
            .iter()
            .map(|entry| entry.label)
            .collect()
    };
    let settings = [
        "Native Shape",
        "Crop to Fill",
        "Stretch to Fill",
        "Extend Cover Edges",
        "Reset to Defaults",
    ];

    // A view whose panel has a menu of its own keeps those rows, ahead of
    // the pane's settings.
    let mut albums = vec!["Refresh Artwork"];
    albums.extend(settings);
    assert_eq!(labels(&app, View::Albums), albums);
    assert_eq!(labels(&app, View::Songs), albums);

    // Artists, Genres and Harbour have none: the pane's menu is its
    // settings, so a right-click there opens a menu too (the owner,
    // 2026-12-06: "It has no right click context menu?").
    for view in [View::Artists, View::Genres, View::Harbour] {
        assert_eq!(labels(&app, view), settings, "{view:?}");
    }
    // Every view's menu ends with the pane's Reset to Defaults.
    for view in [View::Playlists, View::Radios] {
        assert_eq!(
            labels(&app, view).last(),
            Some(&"Reset to Defaults"),
            "{view:?}"
        );
    }

    // The Queue has no panel of its own: the pane is the playing song, with
    // the playing panel's menu.
    assert!(app.artwork_view_parts(View::Queue, shape).is_none());
    assert!(
        !app.playing_panel_menu(crate::update::layout::PlayingSurface::Artwork, false)
            .is_empty()
    );
    crate::theme::set_cover_pane_fit(prior_fit);
}

#[test]
fn the_browsing_panels_tab_keeps_its_own_column_and_asks_beside_the_artwork_pane() {
    use crate::app_view::LibraryPage;

    // The split view inside the queue's pane, beside the Browsing Art pane. The
    // pane follows the keyboard, which the queue has, so it can never
    // follow the tab: the tab keeps the column it has everywhere else, and
    // with it what that column shows (the album's notes, its cover).
    let mut app = app_with_layout(View::Queue, "row(30, browsing-art, main)");
    seed_albums(&mut app, albums_indexed(5));
    app.browsing_panel = Some(BrowsingPanel {
        active_view: BrowsingView::Albums,
    });
    let _ = app.handle_window_resized(3000.0, 1500.0);
    assert!(app.layout_active());
    assert!(app.split_view_active());
    assert!(app.artwork_pane_shows_playing());

    assert!(app.library_page_chrome(LibraryPage::Albums).show_artwork);
    assert!(app.view_artwork_shown(View::Albums));
    assert!(app.centred_ask_allowed(View::Albums));
    // A tab the panel is not on has no panel anywhere.
    assert!(!app.view_artwork_shown(View::Artists));
}

#[test]
fn a_list_the_artwork_pane_does_not_follow_loads_no_full_size_cover() {
    use crate::state::PanelArt;

    let mut app = app_with_layout(View::Artists, ARTWORK_TWO_VIEWS);
    seed_albums(&mut app, albums_indexed(5));
    assert!(app.view_on_screen(View::Albums));

    // A step in the Albums pane (the wheel scrolls any pane) while the
    // Browsing Art pane follows Artists: nothing draws that album's cover.
    let _ = app.panel_art_step(Some(View::Albums), PanelArt::Album("a1".into()));
    assert_eq!(app.artwork.loading_large_artwork, None);

    // The keyboard goes to Albums: the pane follows it, and a step loads.
    let _ = app.update(Message::Layout(LayoutMessage::PaneClicked(pane(
        &app, ALBUMS,
    ))));
    let _ = app.panel_art_step(Some(View::Albums), PanelArt::Album("a1".into()));
    assert_eq!(app.artwork.loading_large_artwork.as_deref(), Some("a1"));

    // Without the pane every view on screen has its own column to load for.
    let mut app = app_with_layout(View::Artists, "row(50, main, albums)");
    let _ = app.panel_art_step(Some(View::Albums), PanelArt::Album("a1".into()));
    assert_eq!(app.artwork.loading_large_artwork.as_deref(), Some("a1"));
}

#[test]
fn an_artwork_tab_behind_another_tab_is_no_artwork_pane() {
    use crate::app_view::LibraryPage;

    // The tab that is up is Lyrics: the Browsing Art pane is not on screen, so
    // the views keep their own columns and no subject is on record.
    let mut app = app_with_layout(View::Albums, "row(40, tabs(*lyrics, browsing-art), main)");
    assert_eq!(app.artwork_pane_subject(), None);
    assert!(app.library_page_chrome(LibraryPage::Albums).show_artwork);
    assert!(app.view_artwork_shown(View::Albums));

    // Brought up, it is the pane.
    let stack = pane(&app, PanelKind::Artwork);
    let _ = app.update(Message::Layout(LayoutMessage::ShowTab(
        stack,
        PanelKind::Artwork,
    )));
    assert!(app.artwork_pane_on_screen());
    assert!(!app.library_page_chrome(LibraryPage::Albums).show_artwork);
}

#[test]
fn the_artwork_panes_subject_is_on_record_only_on_the_home_screen() {
    use crate::state::ArtSubject;

    let mut app = app_with_layout(View::Artists, ARTWORK_TWO_VIEWS);
    // Every message settles the panes, which records what the pane shows.
    let _ = app.update(Message::Layout(LayoutMessage::PaneClicked(pane(
        &app, ALBUMS,
    ))));
    assert_eq!(app.layout.art_subject, Some(ArtSubject::View(View::Albums)));

    // Off the Home screen nothing is drawn: the record is dropped, so the
    // next session's first settle is an edge again and loads for the pane.
    app.screen = crate::Screen::Login;
    let _ = app.update(Message::Layout(LayoutMessage::PaneClicked(pane(
        &app, ALBUMS,
    ))));
    assert_eq!(app.layout.art_subject, None);
}

// ============================================================================
// Choosing another panel for a pane
// ============================================================================

#[test]
fn choosing_another_panel_keeps_the_bar_docked_on_the_pane() {
    // The owner's layout, 2026-12-06: the player bar under the Now Playing
    // pane. "Choose another panel" used to empty the pane first, and an
    // empty pane has no name to dock on, so the bar went home and had to be
    // dragged back under whatever was picked.
    let mut app = app_with_layout(
        View::Albums,
        "row(40, under(now-playing, player-bar), main)",
    );
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let pane = pane(&app, PanelKind::NowPlaying);

    // The picker opens on the pane as it is: its panel and its bar stay.
    let _ = app.update(Message::Layout(LayoutMessage::PickPanel(pane)));
    assert_eq!(app.layout.choosing_panel, Some(pane));
    assert_eq!(
        app.settings.pane_layout,
        "row(40, under(now-playing, player-bar), main)"
    );

    // The pick replaces the panel under the bar.
    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(
        pane,
        PanelKind::Artwork,
    )));
    assert_eq!(
        app.settings.pane_layout,
        "row(40, under(browsing-art, player-bar), main)"
    );
    assert_eq!(app.layout.choosing_panel, None, "the picker closes");
}

#[test]
fn the_panel_picker_opens_only_in_the_editor_and_one_picker_at_a_time() {
    let mut app = app_with_layout(View::Albums, "row(40, now-playing, main)");
    let pane = pane(&app, PanelKind::NowPlaying);

    // Outside the editor a pane has no title bar to open it from.
    let _ = app.update(Message::Layout(LayoutMessage::PickPanel(pane)));
    assert_eq!(app.layout.choosing_panel, None);

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    let _ = app.update(Message::Layout(LayoutMessage::PickPanel(pane)));
    assert_eq!(app.layout.choosing_panel, Some(pane));

    // The "add a tab" picker takes the pane's body from it, and back.
    let _ = app.update(Message::Layout(LayoutMessage::PickTab(pane)));
    assert_eq!(app.layout.adding_tab, Some(pane));
    assert_eq!(app.layout.choosing_panel, None);
    let _ = app.update(Message::Layout(LayoutMessage::PickPanel(pane)));
    assert_eq!(app.layout.choosing_panel, Some(pane));
    assert_eq!(app.layout.adding_tab, None);

    // The same button again cancels, and nothing changed.
    let _ = app.update(Message::Layout(LayoutMessage::PickPanel(pane)));
    assert_eq!(app.layout.choosing_panel, None);
    assert_eq!(app.settings.pane_layout, "row(40, now-playing, main)");

    // Closing the editor closes the picker.
    let _ = app.update(Message::Layout(LayoutMessage::PickPanel(pane)));
    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert_eq!(app.layout.choosing_panel, None);
}

#[test]
fn the_panel_picker_offers_what_may_replace_the_panes_panel() {
    let app = app_with_layout(View::Albums, "row(40, now-playing, row(50, main, queue))");
    let choices = app.panel_choices(pane(&app, PanelKind::NowPlaying));

    // Not the panel it has, nor one the layout already shows elsewhere.
    assert!(!choices.contains(&PanelKind::NowPlaying));
    assert!(!choices.contains(&PanelKind::Main));
    assert!(!choices.contains(&QUEUE));
    assert!(choices.contains(&PanelKind::Artwork));
    assert!(choices.contains(&ALBUMS));
    // Emptying the pane is the last choice, for a pane to fill later.
    assert_eq!(choices.last(), Some(&PanelKind::Empty));
}

#[test]
fn the_panes_that_stand_for_the_queues_cover_reveal_the_theater_icon() {
    // The Queue's own cover reveals Theater Mode's expand icon on hover; a
    // queue in a pane has no cover, so the panes that show the playing
    // song's cover in its place reveal it (the owner, 2026-12-09).
    use crate::update::layout::PlayingSurface;
    assert!(PlayingSurface::NowPlaying.reveals_theater_corner());
    assert!(PlayingSurface::Artwork.reveals_theater_corner());
    assert!(!PlayingSurface::Visualizer.reveals_theater_corner());
    assert!(!PlayingSurface::Lyrics.reveals_theater_corner());
    assert!(!PlayingSurface::Theater.reveals_theater_corner());
}

#[test]
fn theater_lists_its_own_cover_fit_on_its_menu() {
    // Stretching the theater cover took a Stretched artwork column mode
    // plus its fit, found under no Theater setting (the owner, 2026-12-09).
    // Its menu lists Theater Cover Fit, the one in force checked, each row
    // sending that setting and not the panes' Cover Pane Fit.
    use nokkvi_data::types::player_settings::{ArtworkCover, CoverPaneFit};

    use crate::{
        update::{
            layout::PlayingSurface,
            pane_settings::{PaneSetting, PaneSettingValue},
        },
        widgets::context_menu::{PanelMenuLead, PanelMenuMark},
    };
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let (fit, theater_fit, cover) = (
        crate::theme::cover_pane_fit(),
        crate::theme::theater_cover_fit(),
        crate::theme::artwork_cover(),
    );
    crate::theme::set_cover_pane_fit(CoverPaneFit::Native);
    crate::theme::set_theater_cover_fit(CoverPaneFit::Stretch);
    crate::theme::set_artwork_cover(ArtworkCover::Show);

    let theater_rows = |app: &crate::Nokkvi| -> Vec<(PanelMenuLead, bool, CoverPaneFit)> {
        app.playing_panel_menu(PlayingSurface::Theater, false)
            .into_iter()
            .filter_map(|entry| match entry.message {
                Message::Layout(LayoutMessage::SetPaneSetting(
                    PaneSetting::TheaterCoverFit,
                    PaneSettingValue::Choice(label),
                )) => Some((
                    entry.lead,
                    entry.mark == PanelMenuMark::Choice(true),
                    CoverPaneFit::from_label(label),
                )),
                _ => None,
            })
            .collect()
    };
    let app = test_app();
    let shown = theater_rows(&app);
    // With the cover hidden in theater there is no picture to fit.
    crate::theme::set_artwork_cover(ArtworkCover::HideInTheater);
    let hidden = theater_rows(&app).len();

    crate::theme::set_cover_pane_fit(fit);
    crate::theme::set_theater_cover_fit(theater_fit);
    crate::theme::set_artwork_cover(cover);

    assert_eq!(
        shown,
        [
            (
                PanelMenuLead::Title("Cover Fit"),
                false,
                CoverPaneFit::Native
            ),
            (PanelMenuLead::None, false, CoverPaneFit::Crop),
            (PanelMenuLead::None, true, CoverPaneFit::Stretch),
        ]
    );
    assert_eq!(hidden, 0);
}

#[test]
fn theaters_cover_fit_is_its_own_settings_row() {
    // The menu's rows write through the Settings row of Theater Cover Fit,
    // never the panes' Cover Pane Fit.
    use nokkvi_data::types::player_settings::CoverPaneFit;

    use crate::update::pane_settings::{PaneSetting, PaneSettingValue};
    assert_eq!(
        PaneSetting::TheaterCoverFit.settings_key(),
        Some("general.theater_cover_fit")
    );
    assert_eq!(
        crate::Nokkvi::pane_setting_choices(PaneSetting::TheaterCoverFit),
        CoverPaneFit::LABELS
    );
    assert_eq!(
        crate::Nokkvi::pane_setting_default(PaneSetting::TheaterCoverFit),
        Some(PaneSettingValue::Choice(CoverPaneFit::Native.as_label()))
    );
}

// ============================================================================
// The library picker on a toolbar, while a Navigation pane has no bar for it
// ============================================================================

use crate::app_message::{LibraryHost, OpenMenu};

/// The library picker's popover, open under `host`'s trigger.
fn library_popover(host: LibraryHost) -> OpenMenu {
    OpenMenu::LibrarySelector {
        host,
        trigger_bounds: iced::Rectangle::default(),
    }
}

#[test]
fn the_view_the_tabs_change_has_the_library_picker() {
    let _theme = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let cases = [
        // The main pane's view, whichever it is, not the pinned one.
        (View::Albums, NAV_COL, Some(View::Albums)),
        (
            View::Radios,
            "col(10, navigation, row(30, main, queue))",
            Some(View::Radios),
        ),
        // No main pane: the pane a tab would take over, the largest list.
        (
            View::Queue,
            "col(10, navigation, row(60, queue, albums))",
            Some(View::Queue),
        ),
        (
            View::Queue,
            "col(10, navigation, row(30, queue, albums))",
            Some(View::Albums),
        ),
        // No list at all, so no toolbar either.
        (
            View::Queue,
            "col(10, navigation, row(50, now-playing, lyrics))",
            None,
        ),
        // No Navigation pane: the bars have it.
        (View::Queue, "row(60, main, albums)", None),
        (View::Queue, "main", None),
    ];
    for (view, spec, carrier) in cases {
        let app = app_with_layout(view, spec);
        assert_eq!(app.library_toolbar_view(), carrier, "{spec} on {view:?}");
    }
}

#[test]
fn the_library_picker_stays_on_the_main_toolbar_across_views() {
    let _theme = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let mut app = app_with_layout(View::Albums, NAV_COL);
    for view in [View::Artists, View::Songs, View::Harbour, View::Playlists] {
        let _ = app.update(Message::Navigation(
            crate::app_message::NavigationMessage::SwitchView(view),
        ));
        assert_eq!(app.library_toolbar_view(), Some(view));
    }
    // The keyboard in the pinned queue moves nothing: the tabs still change
    // the main pane.
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Queue),
    ));
    assert_eq!(app.library_toolbar_view(), Some(View::Playlists));
    // Settings is drawn over the panes, with the bars and their trigger back.
    let _ = app.update(Message::Navigation(
        crate::app_message::NavigationMessage::SwitchView(View::Settings),
    ));
    assert_eq!(app.library_toolbar_view(), None);
}

#[test]
fn a_hidden_library_picker_is_on_no_toolbar() {
    let _theme = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let mut app = app_with_layout(View::Albums, NAV_COL);
    app.open_menu = Some(library_popover(LibraryHost::Toolbar(View::Albums)));
    app.set_nav_item_hidden(crate::widgets::nav_bar::NavItem::Libraries, true);
    assert_eq!(app.library_toolbar_view(), None);
    assert_eq!(app.open_menu, None, "its popover goes with it");
}

#[test]
fn a_toolbars_library_popover_closes_as_the_header_menus_do() {
    let _theme = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let open_on_albums = || {
        let mut app = app_with_layout(View::Albums, NAV_COL);
        let _ = app.update(Message::SetOpenMenu(Some(library_popover(
            LibraryHost::Toolbar(View::Albums),
        ))));
        app
    };
    let mut app = open_on_albums();
    let _ = app.update(Message::NoOp);
    assert!(app.open_menu.is_some(), "it stays while its trigger does");
    let albums = crate::app_message::MenuHeader::View(View::Albums);
    assert!(
        app.header_menu_open(albums),
        "it holds an auto-hide header open"
    );

    for (what, message) in [
        ("the window lost focus", Message::WindowUnfocused),
        (
            "the search takes the controls' room",
            Message::Hotkey(crate::app_message::HotkeyMessage::FocusSearch),
        ),
        ("a resize moves it", Message::WindowResized(900.0, 700.0)),
        (
            "another view's toolbar has the trigger",
            Message::Navigation(crate::app_message::NavigationMessage::SwitchView(
                View::Songs,
            )),
        ),
    ] {
        let mut app = open_on_albums();
        let _ = app.update(message);
        assert_eq!(app.open_menu, None, "{what}");
    }
}

#[test]
fn the_library_popover_is_open_only_under_a_trigger_that_is_drawn() {
    let _theme = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let cases = [
        (NAV_COL, LibraryHost::Toolbar(View::Albums), true),
        // The main pane went on to another view.
        (NAV_COL, LibraryHost::Toolbar(View::Artists), false),
        // The bar is gone while a Navigation pane draws the navigation.
        (NAV_COL, LibraryHost::Bar, false),
        ("row(60, main, queue)", LibraryHost::Bar, true),
        (
            "row(60, main, queue)",
            LibraryHost::Toolbar(View::Albums),
            false,
        ),
    ];
    for (spec, host, stays) in cases {
        let mut app = app_with_layout(View::Albums, spec);
        app.open_menu = Some(library_popover(host));
        let _ = app.update(Message::NoOp);
        assert_eq!(app.open_menu.is_some(), stays, "{host:?} in {spec}");
    }
}

/// An icon alone in a Navigation pane has a tooltip with its name, none while
/// a menu is open; an item that shows its word has none.
#[test]
fn a_navigation_panes_lone_icons_have_tooltips() {
    use iced::{
        Widget as _,
        advanced::widget::{Tree, tree::Tag},
        widget::{Space, tooltip::Position},
    };
    use nokkvi_data::types::player_settings::NavDisplayMode;

    use crate::widgets::{
        menu_chrome::tooltip_on,
        nav_bar::NavFocus,
        nav_pane::{NavPaneIcon, NavPaneMenu, NavPaneMenus, NavPaneSide, NavPaneTarget, nav_pane},
    };

    fn grown(mut pane: iced::Element<'static, Message>) -> Tree {
        let mut tree = Tree::new(&pane);
        tree.diff(&mut pane);
        tree
    }
    fn tips(tree: &Tree, tag: Tag) -> usize {
        // A container answers with its content's tag; a tooltip has two
        // children, the cell and the tip.
        usize::from(tree.tag == tag && tree.children.len() == 2)
            + tree
                .children
                .iter()
                .map(|child| tips(child, tag))
                .sum::<usize>()
    }
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let app = crate::test_helpers::test_app();
    let tag = grown(tooltip_on(Space::new().boxed(), "", Position::Bottom)).tag;
    let count = |mode, width: f32, open: Option<NavPaneTarget>| {
        let pane = nav_pane(
            &app.navigation_pane_items(),
            crate::layout_view::nav_pane_actions(),
            Some(NavPaneMenu {
                icon: NavPaneIcon::Logo,
                open: false,
                at_end: false,
            }),
            |_, _| Space::new().boxed(),
            NavPaneMenus {
                open: open.map(|target| (target, iced::Point::ORIGIN)),
                any_open: open.is_some(),
                on_toggle: |_, _| Message::StripClicked,
                on_entry: |_| Message::StripClicked,
            },
            width,
            900.0,
            mode,
            NavPaneSide::default(),
        );
        tips(&grown(pane), tag)
    };
    let icons = NavDisplayMode::IconsOnly;
    assert_eq!(count(icons, 60.0, None), 11);
    let harbour = NavPaneTarget::Item(NavFocus::Harbour);
    for own in [harbour, NavPaneTarget::Menu] {
        assert_eq!(count(icons, 60.0, Some(own)), 0, "{own:?}");
    }
    let words = NavDisplayMode::TextOnly;
    assert_eq!(count(words, 240.0, None), 0);
    assert_eq!(count(words, 60.0, None), 11, "no room for the words");
}

/// The names hang into the window: away from the edge the pane is on.
#[test]
fn a_navigation_panes_names_hang_towards_the_middle() {
    use crate::widgets::nav_pane::NavPaneSide;
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let _nav = NavGuard::shipped();
    let side = |spec| app_with_layout(View::Albums, spec).navigation_pane_side();
    assert!(!side("row(20, navigation, main)").right);
    assert!(side("row(80, main, navigation)").right);
    assert!(!side("col(20, navigation, main)").lower);
    assert!(side("col(80, main, navigation)").lower);
    assert_eq!(side("row(60, main, queue)"), NavPaneSide::default());
}

/// The first frame of a resumed session comes before its settings load: it is
/// drawn on the panes, the navigation and the view config.toml names.
#[test]
fn a_launch_starts_on_the_look_config_toml_names() {
    use nokkvi_data::types::{
        library_lists::LibraryList,
        list_columns::{AlbumsListColumn, LibraryListColumn as _},
        name_set::Named as _,
        pane_layout::SHIPPED_LAYOUT,
        player_settings::{CoverCardCorners, CoverCardSurface, QueueLayout},
    };

    let startup = nokkvi_data::types::player_settings::LivePlayerSettings {
        pane_layout: "row(60, main, queue)".to_string(),
        nav_view_button: false,
        nav_tab_order: vec!["songs".to_string()],
        start_view: "Albums".to_string(),
        player_bar_card_surface: CoverCardSurface::Tinted,
        player_bar_card_corners: CoverCardCorners::MatchApp,
        queue_layout: QueueLayout::Slots,
        view_columns: nokkvi_data::types::view_columns::ViewColumns::default(),
        ..nokkvi_data::services::settings_tables::shipped_live_settings()
    };
    let mut app = test_app();
    app.start_on_saved_look(&startup);
    assert_eq!(
        app.settings.player_bar_card_surface,
        CoverCardSurface::Tinted
    );
    assert_eq!(
        app.settings.player_bar_card_corners,
        CoverCardCorners::MatchApp
    );
    assert_eq!(app.settings.queue_layout, QueueLayout::Slots);
    assert!(app.queue_page.column_visibility.index);
    assert!(app.albums_page.column_visibility.songcount);
    assert_eq!(app.layout.layout().to_spec(), startup.pane_layout);
    assert_eq!(app.current_view, View::Albums);
    assert!(!app.settings.nav_view_button);
    assert_eq!(app.settings.nav_tab_order, startup.nav_tab_order);

    let mut fresh = test_app();
    fresh.start_on_saved_look(&nokkvi_data::services::settings_tables::shipped_live_settings());
    assert_eq!(fresh.layout.layout().to_spec(), SHIPPED_LAYOUT);
    // Every view of a new install is a list from its first frame, on the
    // columns it ships with.
    for &view in LibraryList::ALL {
        assert!(fresh.list_shape(view, false).is_some(), "{view:?}");
    }
    assert_eq!(fresh.albums_page.list_columns, AlbumsListColumn::shipped());
}

/// Every navigation and player bar setting is on the first frame: copied by
/// `start_on_saved_look`, or a theme atomic (`apply_settings_look`). One that
/// is neither jumps when the settings load.
#[test]
fn every_bar_setting_is_on_the_first_frame() {
    let copied = include_str!("../layout.rs");
    let copied = &copied[copied.find("fn start_on_saved_look").expect("the seeding")..];
    let copied = &copied[..copied.find("\n    }\n").expect("its end")];
    let themed = include_str!("../../theme/look.rs");
    let settings = nokkvi_data::types::toml_settings::TomlSettings::default();
    let settings = serde_json::to_value(settings).expect("serialize");
    let missing: Vec<&String> = settings
        .as_object()
        .expect("a table")
        .keys()
        .filter(|key| key.starts_with("nav_") || key.starts_with("player_bar_"))
        .filter(|key| {
            let named = |text: &str, of: &str| {
                text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
                    .any(|word| {
                        word.strip_prefix(of)
                            .is_some_and(|rest| rest.split('.').next() == Some(key.as_str()))
                    })
            };
            !named(copied, "startup.") && !named(themed, "settings.")
        })
        .collect();
    assert!(missing.is_empty(), "not on the first frame: {missing:?}");
}

/// A new user who tries another built-in layout can have the one they started
/// with back, the navigation on its list included.
#[test]
fn gallery_brings_back_the_layout_a_new_install_starts_with() {
    use nokkvi_data::types::pane_layout::{PaneLayout, SHIPPED_LAYOUT};

    let mut app = home_app();
    let _ = app.handle_window_resized(1440.0, 900.0);
    let _ = app.apply_pane_layout(&PaneLayout::parse(SHIPPED_LAYOUT).expect("a layout"));
    for (key, want) in [("classic", "main"), ("gallery", SHIPPED_LAYOUT)] {
        let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset(key)));
        assert_eq!(app.layout.layout().to_spec(), want, "{key}");
    }
}

/// Gallery docks the navigation on its list; the next built-in layout has it
/// back where it was. And a layout the user saved as "Gallery" before there
/// was one stays what that name gives them.
#[test]
fn gallery_takes_its_navigation_along_and_leaves_a_saved_name_alone() {
    use nokkvi_data::types::pane_layout::{PaneLayout, SHIPPED_LAYOUT};

    let mut app = home_app();
    let _ = app.handle_window_resized(1440.0, 900.0);
    let _ = app.apply_pane_layout(&PaneLayout::parse(SHIPPED_LAYOUT).expect("a layout"));
    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("queue-side")));
    assert_eq!(app.layout.layout().to_spec(), "row(66, main, queue)");

    app.settings.saved_layouts = vec!["Gallery: row(50, main, queue)".to_string()];
    let named = app.layout_named("gallery").expect("a layout");
    assert_eq!(named.to_spec(), "row(50, main, queue)");
    let _ = app.update(Message::Layout(LayoutMessage::ApplyPreset("gallery")));
    assert_eq!(app.layout.layout().to_spec(), SHIPPED_LAYOUT);
}

/// The playlist editor shows each song's place and album whatever a new
/// install's Queue leaves out: it has no menu to bring them back.
#[test]
fn the_playlist_editor_keeps_its_own_columns() {
    let app = test_app();
    assert!(!app.queue_page.column_visibility.index);
    let edit = nokkvi_data::types::playlist_edit::PlaylistEditState::new(
        "p1".to_string(),
        "Mix".to_string(),
        String::new(),
        false,
        Vec::new(),
    );
    let editor = crate::state::PlaylistEditorState::new_create(edit);
    assert!(editor.columns.index && editor.columns.album);
}
