//! The pane layout: which views are on screen, where the keyboard is, how
//! pages are sized inside panes, and the layout editor's handlers.

use iced::widget::pane_grid::{Direction, ResizeEvent};
use nokkvi_data::types::pane_layout::{PaneLayout, PaneView, PanelKind, SplitAxis};

use crate::{
    View,
    app_message::{LayoutMessage, Message},
    state::{EDIT_BANNER_HEIGHT, PANE_SPACING, PANE_TITLE_HEIGHT},
    test_helpers::*,
    views::{BrowsingPanel, BrowsingView},
};

/// An app showing `spec`, focused on `view`.
fn app_with_layout(view: View, spec: &str) -> crate::Nokkvi {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = view;
    app.sync_main_view();
    let _ = app.apply_pane_layout(&PaneLayout::parse(spec).unwrap());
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
    let before = app.on_screen();
    app.pane_layout_setting_loaded(spec, false, before)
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
fn the_editor_takes_its_banner_and_title_bars_out_of_the_panes() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let before = app.view_box(View::Queue);

    let _ = app.update(Message::Layout(LayoutMessage::ToggleEdit));
    assert!(app.layout.editing);
    let editing = app.view_box(View::Queue);
    assert_eq!(editing.width, before.width);
    assert_eq!(
        editing.height,
        before.height - EDIT_BANNER_HEIGHT - PANE_TITLE_HEIGHT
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
fn the_main_pane_cannot_be_closed_or_replaced() {
    let mut app = app_with_layout(View::Albums, "row(50, main, queue)");
    let main = pane(&app, PanelKind::Main);

    let _ = app.update(Message::Layout(LayoutMessage::Close(main)));
    let _ = app.update(Message::Layout(LayoutMessage::SetPanel(
        main,
        PanelKind::NowPlaying,
    )));

    assert_eq!(app.layout.layout().to_spec(), "row(50, main, queue)");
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
fn lyrics_have_a_surface_while_the_queue_or_now_playing_is_in_a_pane() {
    let mut app = test_app();
    app.current_view = View::Albums;
    assert!(!app.lyrics_surface_visible());

    let _ = app.apply_pane_layout(&PaneLayout::parse("row(60, main, queue)").unwrap());
    assert!(app.lyrics_surface_visible());

    let _ = app.apply_pane_layout(&PaneLayout::parse("row(60, main, now-playing)").unwrap());
    assert!(app.lyrics_surface_visible());

    // Behind Settings the panes are off screen.
    let _ = app.handle_switch_view(View::Settings);
    assert!(!app.lyrics_surface_visible());
}

#[test]
fn the_queue_draws_no_artwork_beside_a_now_playing_panel() {
    let mut app = app_with_layout(View::Albums, "row(60, main, queue)");
    assert!(app.queue_chrome_inputs().show_artwork);

    let _ = app.apply_pane_layout(
        &PaneLayout::parse("row(60, main, col(50, now-playing, queue))").unwrap(),
    );
    assert!(!app.queue_chrome_inputs().show_artwork);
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

    // The queue and Radios each in a pane: the queue draws it.
    let mut app = app_with_layout(View::Albums, "row(40, main, row(50, queue, radios))");
    assert!(!app.over_cover_yields(OverCoverHost::Queue));
    assert!(app.over_cover_yields(OverCoverHost::Radios));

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
fn the_queue_draws_no_artwork_beside_a_cover_panel() {
    use crate::update::layout::OverCoverHost;

    let app = app_with_layout(View::Albums, "row(50, main, col(40, cover, queue))");
    assert!(!app.queue_chrome_inputs().show_artwork);
    // With no cover of its own the queue hosts no visualizer either, and
    // nobody else is there to yield to.
    assert!(!app.over_cover_yields(OverCoverHost::Queue));

    // A Visualizer or a Lyrics panel alone leaves the queue its cover.
    let app = app_with_layout(View::Albums, "row(50, main, col(40, visualizer, queue))");
    assert!(app.queue_chrome_inputs().show_artwork);
    let app = app_with_layout(View::Albums, "row(50, main, col(40, lyrics, queue))");
    assert!(app.queue_chrome_inputs().show_artwork);
}

#[test]
fn each_surface_shows_only_its_own_layers() {
    use crate::update::layout::PlayingSurface;

    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let app = app_with_layout(
        View::Albums,
        "row(50, main, col(30, cover, col(50, lyrics, visualizer)))",
    );
    // The Cover panel always shows a cover; the other two never do.
    assert!(!crate::Nokkvi::playing_cover_hidden(PlayingSurface::Cover));
    assert!(crate::Nokkvi::playing_cover_hidden(
        PlayingSurface::Visualizer
    ));
    assert!(crate::Nokkvi::playing_cover_hidden(PlayingSurface::Lyrics));
    // Nothing plays: no lyrics anywhere, and no picture under the two
    // panels that have no cover.
    assert!(app.playing_lyrics(PlayingSurface::Lyrics).is_none());
    assert!(app.playing_lyrics(PlayingSurface::Cover).is_none());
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
    // The cover and the combined panel never need one.
    assert_eq!(app.playing_panel_hint(PlayingSurface::Cover), None);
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
    for kind in [PanelKind::Cover, PanelKind::Lyrics, PanelKind::Visualizer] {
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
    let mut app = test_app();
    app.current_view = View::Albums;
    arm_pending_album(&mut app, "al-1");

    let _ = app.handle_switch_view(View::Artists);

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

    assert_eq!(app.cross_pane_drag.source, Some(BrowsingView::Albums));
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
    assert_eq!(app.cross_pane_drag.source, Some(BrowsingView::Albums));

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
fn a_session_start_counts_every_pane_as_coming_on_screen() {
    let mut app = app_with_layout(View::Queue, "row(50, main, queue)");
    let spec = app.settings.pane_layout.clone();
    // The same layout as the last session's is no news, and the panes stay
    // the panes they were.
    let main = pane(&app, PanelKind::Main);
    let before = app.on_screen();
    let _ = app.pane_layout_setting_loaded(&spec, true, before);
    assert_eq!(pane(&app, PanelKind::Main), main);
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
