//! Tests for pane-aware hotkey routing in the split-view browsing panel.
//!
//! Covers the bugs where the slot-list nav handlers, Get Info, and roulette
//! resolved their target off the raw `self.current_view` (the host view)
//! instead of the focused browser tab. With the browsing panel open and
//! `pane_focus == Browser`, the focused list is the panel's active tab.

use nokkvi_data::types::song::Song;

use crate::{
    View,
    state::PaneFocus,
    test_helpers::*,
    views::{BrowsingPanel, BrowsingView},
};

/// Open the browsing panel on the given tab with browser focus.
fn open_browser_pane(app: &mut crate::Nokkvi, tab: BrowsingView) {
    app.browsing_panel = Some(BrowsingPanel { active_view: tab });
    app.pane_focus = PaneFocus::Browser;
}

/// Build a minimal Song for the Similar-pane tests (no `Default` impl).
fn similar_song(id: &str, title: &str) -> Song {
    serde_json::from_value(serde_json::json!({ "id": id, "title": title }))
        .expect("minimal Song JSON should deserialize")
}

/// The library browser opens on its Songs tab: the first time, whatever opens
/// it asks for the songs.
#[test]
fn the_library_browser_loads_its_songs_when_it_opens() {
    use crate::{
        app_message::{Message, SplitViewMessage},
        test_session::{loaded, ready},
        views::PlaylistsMessage,
    };
    let edit = SplitViewMessage::EnterEditMode {
        playlist_id: "p1".into(),
        playlist_name: "P".into(),
        playlist_comment: String::new(),
        playlist_public: false,
    };
    for opens in [
        Message::SplitView(SplitViewMessage::ToggleBrowsingPanel),
        Message::SplitView(edit),
        Message::Playlists(PlaylistsMessage::NewPlaylistInEditor),
    ] {
        let mut app = home_app();
        app.current_view = View::Queue;
        let sent = ready(app.update(opens.clone()));
        let panel = app.browsing_panel.as_ref().expect("an open browser");
        assert_eq!(panel.active_view, BrowsingView::Songs);
        assert!(loaded(&sent).contains(&View::Songs), "{opens:?}: {sent:?}");
    }
}

// ============================================================================
// current_target_view() — the shared pane-aware resolver (I10/I11/I12)
// ============================================================================

#[test]
fn current_target_view_returns_browser_tab_under_browser_focus() {
    let mut app = test_app();
    // current_view pinned to the host (playlist edit mode), browser focused on Albums.
    app.current_view = View::PlaylistEditor;
    open_browser_pane(&mut app, BrowsingView::Albums);

    assert_eq!(app.current_target_view(), Some(View::Albums));
}

#[test]
fn current_target_view_returns_current_view_under_queue_focus() {
    let mut app = test_app();
    app.current_view = View::Queue;
    app.browsing_panel = Some(BrowsingPanel {
        active_view: BrowsingView::Albums,
    });
    // Queue focus → the keyboard steers the host (Queue), not the browser tab.
    app.pane_focus = PaneFocus::Queue;

    assert_eq!(app.current_target_view(), Some(View::Queue));
}

#[test]
fn current_target_view_returns_none_for_similar_tab() {
    let mut app = test_app();
    app.current_view = View::PlaylistEditor;
    open_browser_pane(&mut app, BrowsingView::Similar);

    // Similar has no `View` variant — callers needing a concrete View treat
    // None as "Similar focused".
    assert_eq!(app.current_target_view(), None);
}

#[test]
fn current_target_view_no_panel_is_current_view() {
    let mut app = test_app();
    app.current_view = View::Songs;
    assert!(app.browsing_panel.is_none());

    // Regression guard: single-pane behavior is byte-identical.
    assert_eq!(app.current_target_view(), Some(View::Songs));
}

// ============================================================================
// I10 — slot-list nav routes to the focused browser tab, not the host pane
// ============================================================================

#[test]
fn navigate_down_routes_to_focused_browser_tab_not_queue() {
    // With the browser pane focused on Albums, SlotListDown's search-unfocus
    // side effect must land on the focused Albums tab — not the Queue host.
    let mut app = test_app();
    app.current_view = View::Queue;
    open_browser_pane(&mut app, BrowsingView::Albums);

    app.albums_page.common.search_input_focused = true;
    app.queue_page.common.search_input_focused = true;

    let _ = app.handle_slot_list_navigate_down();

    assert!(
        !app.albums_page.common.search_input_focused,
        "focused Albums tab should get unfocused — proves pane-aware nav target"
    );
    assert!(
        app.queue_page.common.search_input_focused,
        "the unfocused (Queue) host pane must be untouched"
    );
}

#[test]
fn navigate_down_routes_to_queue_when_queue_focused() {
    // Inverse control: with Queue focused, the Queue page unfocuses and the
    // (unfocused) Albums tab is left alone.
    let mut app = test_app();
    app.current_view = View::Queue;
    app.browsing_panel = Some(BrowsingPanel {
        active_view: BrowsingView::Albums,
    });
    app.pane_focus = PaneFocus::Queue;

    app.albums_page.common.search_input_focused = true;
    app.queue_page.common.search_input_focused = true;

    let _ = app.handle_slot_list_navigate_down();

    assert!(
        !app.queue_page.common.search_input_focused,
        "focused Queue host should get unfocused"
    );
    assert!(
        app.albums_page.common.search_input_focused,
        "the unfocused Albums browser tab must be untouched"
    );
}

// ============================================================================
// I11 — Get Info (Shift+I) resolves the focused browser tab
// ============================================================================

#[test]
fn get_info_on_focused_albums_browser_tab_opens_modal() {
    // current_view pinned to PlaylistEditor (real edit-mode host), browser
    // focused on Albums with an album centered. Pre-fix: falls through to the
    // PlaylistEditor catch-all and shows a "not available" toast.
    let mut app = test_app();
    app.current_view = View::PlaylistEditor;
    open_browser_pane(&mut app, BrowsingView::Albums);
    seed_albums(&mut app, vec![make_album("a1", "Album One", "Artist")]);
    // viewport_offset 0 + center slot resolves get_center_item_index → Some(0).

    let _ = app.handle_get_info();

    assert!(
        app.info_modal.visible,
        "Get Info on a focused Albums browser tab should open the info modal"
    );
}

#[test]
fn get_info_on_focused_songs_browser_tab_opens_modal() {
    let mut app = test_app();
    app.current_view = View::PlaylistEditor;
    open_browser_pane(&mut app, BrowsingView::Songs);
    seed_songs(&mut app, vec![make_song("s1", "Song One", "Artist")]);

    let _ = app.handle_get_info();

    assert!(
        app.info_modal.visible,
        "Get Info on a focused Songs browser tab should open the info modal"
    );
}

#[test]
fn get_info_on_focused_artists_browser_tab_opens_modal() {
    let mut app = test_app();
    app.current_view = View::PlaylistEditor;
    open_browser_pane(&mut app, BrowsingView::Artists);
    seed_artists(&mut app, vec![make_artist("ar1", "Artist One")]);

    let _ = app.handle_get_info();

    assert!(
        app.info_modal.visible,
        "Get Info on a focused Artists browser tab should open the info modal"
    );
}

#[test]
fn get_info_similar_browser_tab_still_opens() {
    // Regression guard: the dedicated Similar branch must keep working.
    let mut app = test_app();
    app.current_view = View::PlaylistEditor;
    open_browser_pane(&mut app, BrowsingView::Similar);
    app.similar_songs = Some(crate::state::SimilarSongsState {
        songs: vec![similar_song("s1", "Similar One")].into(),
        source: crate::state::SimilarSource::SimilarTo("Test".into()),
        loading: false,
    });

    let _ = app.handle_get_info();

    assert!(
        app.info_modal.visible,
        "Get Info on the Similar browser tab should still open the info modal"
    );
}

// ============================================================================
// A browser-pane focus left behind does not steer a full view
// ============================================================================

#[test]
fn keyboard_steers_the_full_view_after_leaving_the_split_view() {
    // Split view on Queue with the Albums tab focused, then the nav switches
    // to Songs: the panel and the focus survive, but only Songs is on
    // screen, so Enter and the other list keys must act on Songs.
    let mut app = test_app();
    app.current_view = View::Queue;
    open_browser_pane(&mut app, BrowsingView::Albums);
    app.current_view = View::Songs;

    assert_eq!(app.current_target_view(), Some(View::Songs));
    let steered = app
        .current_view_page()
        .map(|page| std::ptr::from_ref(page.common()));
    assert_eq!(
        steered,
        Some(std::ptr::from_ref(&app.songs_page.common)),
        "the keyboard must steer the visible Songs page, not the hidden Albums tab"
    );
}

// ============================================================================
// The star and rating keys act on the focused Similar tab
// ============================================================================

fn last_toast(app: &crate::Nokkvi) -> String {
    app.toast
        .toasts
        .back()
        .map(|t| t.message.clone())
        .unwrap_or_default()
}

#[test]
fn the_centered_item_under_similar_focus_is_the_similar_row() {
    let app = similar_focused_over_a_queue();

    let info = app
        .get_center_item_info()
        .expect("the Similar row is centered");

    assert_eq!(info.id, "sim1", "not the queue row behind it");
    assert_eq!(info.name, "Similar One");
}

#[test]
fn a_rating_key_under_similar_focus_rates_the_similar_row() {
    let mut app = similar_focused_over_a_queue();

    let _ = app.handle_increase_rating();

    let toast = last_toast(&app);
    assert!(
        toast.contains("Similar One"),
        "rated the wrong row: {toast}"
    );
}

#[test]
fn the_love_key_under_similar_focus_loves_the_similar_row() {
    let mut app = similar_focused_over_a_queue();

    let _ = app.handle_toggle_star();

    let toast = last_toast(&app);
    assert!(
        toast.contains("Similar One"),
        "loved the wrong row: {toast}"
    );
}

#[test]
fn the_rating_keys_still_rate_the_queue_under_queue_focus() {
    // Control: the same split view with the queue pane focused.
    let mut app = similar_focused_over_a_queue();
    app.pane_focus = PaneFocus::Queue;

    let info = app.get_center_item_info().expect("a queue row is centered");

    assert_eq!(info.id, "q1");
}

// ============================================================================
// The sort and centre keys act on the focused tab, not the queue beside it
// ============================================================================

/// Which list a sort key sorts, read off the search flag it clears there
/// first (the message itself is a task).
fn sorted_by_a_key(app: &mut crate::Nokkvi, forward: bool) -> (bool, bool) {
    app.queue_page.common.search_input_focused = true;
    app.songs_page.common.search_input_focused = true;
    let _ = app.handle_cycle_sort_mode(forward);
    (
        !app.queue_page.common.search_input_focused,
        !app.songs_page.common.search_input_focused,
    )
}

/// Similar has no order to change. The key re-sorted the queue behind it and
/// saved that over the order the user had queued.
#[test]
fn a_sort_key_under_similar_focus_leaves_the_queue_alone() {
    for forward in [true, false] {
        let mut app = similar_focused_over_a_queue();
        assert_eq!(sorted_by_a_key(&mut app, forward), (false, false));
    }
}

#[test]
fn a_sort_key_under_a_library_tabs_focus_sorts_that_tab() {
    let mut app = similar_focused_over_a_queue();
    open_browser_pane(&mut app, BrowsingView::Songs);
    assert_eq!(sorted_by_a_key(&mut app, true), (false, true));
}

#[test]
fn a_sort_key_still_sorts_the_queue_under_queue_focus() {
    let mut app = similar_focused_over_a_queue();
    app.pane_focus = PaneFocus::Queue;
    assert_eq!(sorted_by_a_key(&mut app, true), (true, false));
}

/// Twenty queue rows `q0..` and twenty Similar rows `s0..`, Similar focused
/// with two rows ticked, both lists at their top.
fn similar_and_queue_of_twenty() -> crate::Nokkvi {
    let mut app = similar_focused_over_a_queue();
    app.library.queue_songs = (0..20)
        .map(|i| make_queue_song(&format!("q{i}"), &format!("Queued {i}"), "A", "Al"))
        .collect();
    app.similar_songs.as_mut().expect("results").songs = (0..20)
        .map(|i| similar_song(&format!("s{i}"), &format!("Similar {i}")))
        .collect();
    app.similar_page.common.handle_selection_toggle(2, 20);
    app.similar_page.common.handle_selection_toggle(4, 20);
    app
}

/// The playing song is in the queue and not among the results: there is
/// nothing to centre, so the ticks stay and the queue doesn't move.
#[test]
fn centering_under_similar_focus_keeps_the_ticks_and_the_queue() {
    let mut app = similar_and_queue_of_twenty();
    app.scrobble.tracked_song_id = Some("q12".into());

    let _ = app.handle_center_on_playing();

    assert_eq!(
        app.similar_page.common.activation_batch(),
        Some(vec![2, 4]),
        "the ticked rows"
    );
    assert_eq!(app.queue_page.common.slot_list.viewport_offset, 0);
}

#[test]
fn centering_under_similar_focus_finds_the_playing_result() {
    let mut app = similar_and_queue_of_twenty();
    app.library.queue_songs[12].id = "s9".into();
    app.scrobble.tracked_song_id = Some("s9".into());

    let _ = app.handle_center_on_playing();

    assert_eq!(app.similar_page.common.slot_list.viewport_offset, 9);
    assert_eq!(app.queue_page.common.slot_list.viewport_offset, 0);
}

#[test]
fn centering_under_a_library_tabs_focus_centres_that_tab() {
    let mut app = similar_and_queue_of_twenty();
    open_browser_pane(&mut app, BrowsingView::Songs);
    seed_songs(&mut app, songs_indexed(20));
    app.library.queue_songs[12].id = "s9".into();
    app.scrobble.tracked_song_id = Some("s9".into());

    let _ = app.handle_center_on_playing();

    assert_eq!(app.songs_page.common.slot_list.viewport_offset, 9);
    assert_eq!(app.queue_page.common.slot_list.viewport_offset, 0);
}

/// A song the tab hasn't loaded yet is looked for in the tab: the search
/// belongs to the browsing pane, so leaving the split view ends it.
#[test]
fn centering_an_unloaded_song_in_a_library_tab_searches_for_the_pane() {
    let mut app = similar_and_queue_of_twenty();
    open_browser_pane(&mut app, BrowsingView::Songs);
    app.scrobble.tracked_song_id = Some("q12".into());

    let _ = app.handle_center_on_playing();

    assert!(
        matches!(
            app.pending_expand.target,
            Some(crate::state::PendingExpand::Song { ref song_id, for_browsing_pane: true })
                if song_id == "q12"
        ),
        "{:?}",
        app.pending_expand.target
    );
}

/// The player strip's "go to the queue" names the view it opened, whichever
/// pane has the keyboard.
#[test]
fn the_strips_go_to_queue_centres_the_queue_under_similar_focus() {
    let mut app = similar_and_queue_of_twenty();
    app.scrobble.tracked_song_id = Some("q12".into());

    let _ = app.strip_navigate(View::Queue, true);

    assert_eq!(app.queue_page.common.slot_list.viewport_offset, 12);
}

// ============================================================================
// Find Similar opens its results through the view switch
// ============================================================================

#[test]
fn find_similar_cancels_a_roulette_spin_on_the_view_it_leaves() {
    let mut app = home_app();
    app.current_view = View::Albums;
    seed_albums(&mut app, albums_indexed(4));
    let _ = app.handle_roulette_message(crate::app_message::RouletteMessage::Start(View::Albums));
    assert!(app.roulette.is_some(), "the spin is running");
    settle(&mut app);

    let _ = app.handle_find_similar("s1".into(), "Seed".into());
    settle(&mut app);

    assert_eq!(app.current_view, View::Queue);
    assert!(app.roulette.is_none(), "the spin stops with its list");
}

#[test]
fn find_similar_cancels_a_find_and_expand_chain_on_the_view_it_leaves() {
    let mut app = home_app();
    app.current_view = View::Albums;
    arm_pending_album(&mut app, "a1");
    settle(&mut app);

    let _ = app.handle_find_similar("s1".into(), "Seed".into());
    settle(&mut app);

    assert!(
        app.pending_expand.target.is_none(),
        "a chain on the hidden Albums view would keep paginating it"
    );
}

#[test]
fn find_similar_from_settings_shows_the_results() {
    // Shift+S and the strip's Find Similar work over Settings too.
    let mut app = test_app();
    let _ = app.handle_switch_view(View::Albums);
    let _ = app.handle_switch_view(View::Settings);

    let _ = app.handle_find_similar("s1".into(), "Seed".into());

    assert_eq!(app.current_view, View::Queue);
    assert_eq!(app.focused_browsing_tab(), Some(BrowsingView::Similar));
}

// ============================================================================
// A press moves the keyboard to the half it lands in
// ============================================================================

fn press_half(app: &mut crate::Nokkvi, pane: PaneFocus) {
    let _ = app.update(crate::app_message::Message::SplitView(
        crate::app_message::SplitViewMessage::PanePressed(pane),
    ));
}

#[test]
fn a_press_in_a_half_of_the_split_view_brings_the_keyboard_there() {
    let mut app = test_app();
    app.current_view = View::Queue;
    app.browsing_panel = Some(BrowsingPanel {
        active_view: BrowsingView::Albums,
    });

    press_half(&mut app, PaneFocus::Browser);
    assert_eq!(app.current_target_view(), Some(View::Albums));

    press_half(&mut app, PaneFocus::Queue);
    assert_eq!(app.current_target_view(), Some(View::Queue));
}

#[test]
fn a_press_that_lands_after_the_library_half_closed_leaves_the_queue_the_keyboard() {
    let mut app = test_app();
    app.current_view = View::Queue;

    press_half(&mut app, PaneFocus::Browser);

    assert_eq!(app.pane_focus, PaneFocus::Queue);
}

#[test]
fn the_queues_edit_keys_leave_it_alone_while_the_library_half_has_the_keyboard() {
    use crate::app_message::{HotkeyMessage, Message};
    let mut app = test_app();
    app.current_view = View::Queue;
    app.library.queue_songs = ["a", "b", "c"]
        .map(|id| make_queue_song(id, id, "Artist", "Album"))
        .to_vec()
        .into();
    open_browser_pane(&mut app, BrowsingView::Songs);
    let ids = |app: &crate::Nokkvi| {
        let rows = app.library.queue_songs.iter();
        rows.map(|row| row.id.clone()).collect::<Vec<_>>()
    };

    let _ = app.update(Message::Hotkey(HotkeyMessage::RemoveFromQueue));
    assert_eq!(ids(&app), ["a", "b", "c"]);
    assert_eq!(app.toast.toasts.len(), 1, "it says where the key works");

    let _ = app.handle_move_track(false);
    assert_eq!(ids(&app), ["a", "b", "c"]);

    press_half(&mut app, PaneFocus::Queue);
    let _ = app.update(Message::Hotkey(HotkeyMessage::RemoveFromQueue));
    assert_eq!(ids(&app).len(), 2);
}
