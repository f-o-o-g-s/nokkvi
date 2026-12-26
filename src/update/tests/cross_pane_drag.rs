//! Cross-pane drag (browsing panel → queue) — structural-resolution tests.
//!
//! Pins the contract that cursor → slot → item resolution flows from the
//! per-slot `mouse_area` hover state instead of chrome reconstruction.
//! Each test exercises one piece of that contract:
//!
//! - `HoverEnterSlot` / `HoverExitSlot` update the view's `hovered_slot`
//!   field and shrug off the cross-view ordering races a coalesced enter+exit
//!   pair can trigger.
//! - `compute_queue_drop_slot` reads the queue's hovered slot directly —
//!   no `cursor_y` argument, no chrome math, no slot-count divergence.
//!   It additionally rejects payloads whose `items_len` no longer matches
//!   the live queue length, so a mid-drag mutation (consume auto-advance,
//!   SSE library refresh) cancels the drop instead of dropping at a stale
//!   index.
//! - `handle_cross_pane_drag_pressed` reads the active browser view's
//!   hovered slot — the press at the "wrong-track-dragged" scenario from
//!   the math-fix branch is now structurally unreachable because the
//!   handler asks the rendered widget tree instead of reconstructing slot
//!   positions from chrome constants.
//!
//! Bug-class coverage relative to the math-fix commit
//! (`worktree-fix-crosspane-drag-vertical-artwork::c19e7ae`):
//!
//! 1. Missing vertical-artwork chrome in `queue_slot_list_start_y` —
//!    structurally unreachable: no chrome math here.
//! 2. Stored vs inline `slot_count` divergence — structurally unreachable:
//!    `HoveredSlot::Item { item_index }` is baked at render time with the
//!    same `effective_center` the slots use, so no separate slot→item
//!    resolution runs at consume time.
//! 3. Nav-mode-insensitive press chrome math → wrong-track-dragged —
//!    structurally unreachable: `handle_cross_pane_drag_pressed` reads
//!    `hovered_slot` published by the slot's own `mouse_area`, so the
//!    press resolves to whichever item the user is actually pointing at.
//! 4. Hand-coded `EDIT_BAR_HEIGHT = 32` vs the queue view's actual 45/33
//!    — structurally unreachable: indicator y is derived from the hovered
//!    slot's index inside the slot list's own coordinate space (see
//!    `slot_list_view_with_drag`), so the constant doesn't exist.

use crate::{
    test_helpers::{
        albums_indexed, artists_indexed, expand_albums_with, expand_artists_with,
        expand_genres_with, genres_indexed, make_album, make_queue_song, make_song,
        press_held_back, seed_albums, seed_artists, seed_genres, test_app,
    },
    views,
    widgets::{HoveredSlot, SlotListPageMessage},
};

fn populate_queue(app: &mut crate::Nokkvi, n: usize) {
    for i in 0..n {
        let id = format!("q{i}");
        app.library
            .queue_songs
            .push(make_queue_song(&id, &id, "ar", "Al"));
    }
}

fn open_browsing_panel(app: &mut crate::Nokkvi, view: views::BrowsingView) {
    let mut panel = views::BrowsingPanel::new();
    panel.active_view = view;
    app.browsing_panel = Some(panel);
}

/// Build an `Item` hover payload with `items_len` matching the live queue.
fn queue_hover(app: &crate::Nokkvi, slot_index: usize, item_index: usize) -> HoveredSlot {
    HoveredSlot::Item {
        slot_index,
        item_index,
        items_len: app.library.queue_songs.len(),
    }
}

/// Build an `Empty` hover payload with `items_len` matching the live queue.
fn queue_empty_hover(app: &crate::Nokkvi, slot_index: usize) -> HoveredSlot {
    HoveredSlot::Empty {
        slot_index,
        items_len: app.library.queue_songs.len(),
    }
}

/// Build an `Item` hover for the browser-pane songs view, with `items_len`
/// matching the live `songs` buffer.
fn songs_hover(app: &crate::Nokkvi, slot_index: usize, item_index: usize) -> HoveredSlot {
    HoveredSlot::Item {
        slot_index,
        item_index,
        items_len: app.library.songs.len(),
    }
}

#[test]
fn hover_enter_records_slot_on_queue_page() {
    // Per-slot `mouse_area::on_enter` publishes HoverEnterSlot; the queue
    // page's update handler stores it on `slot_list.hovered_slot`. This
    // is what `compute_queue_drop_slot` reads later.
    let mut app = test_app();
    populate_queue(&mut app, 20);

    let payload = queue_hover(&app, 4, 4);
    let total = app.library.queue_songs.len();
    app.queue_page
        .common
        .handle(SlotListPageMessage::HoverEnterSlot(payload), total);

    assert_eq!(
        app.queue_page.common.slot_list.hovered_slot,
        Some(payload),
        "HoverEnterSlot must populate `hovered_slot` so downstream readers \
         (compute_queue_drop_slot, drop indicator) see what the user is \
         pointing at"
    );
}

#[test]
fn hover_exit_clears_only_if_payload_matches() {
    // Adjacent-slot moves coalesce into a per-slot exit + per-slot enter
    // pair, dispatched in widget-tree order. If the exit for slot A
    // arrives AFTER the enter for slot B, we must NOT clear B's state.
    // The handler uses `Some == payload` equality, not a blanket clear.
    let mut app = test_app();
    populate_queue(&mut app, 20);

    let slot_a = queue_hover(&app, 3, 3);
    let slot_b = queue_hover(&app, 4, 4);
    let total = app.library.queue_songs.len();

    // Simulate: enter A, then enter B (cursor moved from A → B already
    // landed on B before A's exit fired), then exit A (late delivery).
    app.queue_page
        .common
        .handle(SlotListPageMessage::HoverEnterSlot(slot_a), total);
    app.queue_page
        .common
        .handle(SlotListPageMessage::HoverEnterSlot(slot_b), total);
    app.queue_page
        .common
        .handle(SlotListPageMessage::HoverExitSlot(slot_a), total);

    assert_eq!(
        app.queue_page.common.slot_list.hovered_slot,
        Some(slot_b),
        "late HoverExitSlot for the previous slot must NOT clear the new \
         slot's state — otherwise rapid cursor movement between adjacent \
         slots flickers `hovered_slot` to None and the drop indicator \
         vanishes mid-drag"
    );

    // Now exit B → must clear.
    app.queue_page
        .common
        .handle(SlotListPageMessage::HoverExitSlot(slot_b), total);
    assert_eq!(app.queue_page.common.slot_list.hovered_slot, None);
}

#[test]
fn compute_queue_drop_slot_returns_hovered_item_index() {
    // The fundamental contract: `compute_queue_drop_slot` IS just a
    // structural read of `queue_page.common.slot_list.hovered_slot`. No
    // cursor coordinate. No chrome math. The item index baked into the
    // hover payload at render time IS the insertion index.
    let mut app = test_app();
    populate_queue(&mut app, 50);
    let hover = queue_hover(&app, 6, 27);
    app.queue_page.common.slot_list.hovered_slot = Some(hover);

    assert_eq!(
        app.compute_queue_drop_slot(),
        Some(27),
        "drop slot must echo the hovered item index — structural read, \
         no derivation"
    );
}

#[test]
fn compute_queue_drop_slot_empty_slot_appends() {
    // Hovering a trailing empty slot (queue end or top-packing tail) maps
    // to insert-at-total — the "append" position.
    let mut app = test_app();
    populate_queue(&mut app, 8);
    let hover = queue_empty_hover(&app, 9);
    app.queue_page.common.slot_list.hovered_slot = Some(hover);

    assert_eq!(
        app.compute_queue_drop_slot(),
        Some(8),
        "Empty hovered slot must map to total_items so the drop appends \
         past the last entry"
    );
}

#[test]
fn compute_queue_drop_slot_none_when_no_hover() {
    // No queue slot hovered → no drop target. The release handler
    // interprets this as "release outside queue slots" and cancels.
    let mut app = test_app();
    populate_queue(&mut app, 10);
    app.queue_page.common.slot_list.hovered_slot = None;

    assert_eq!(
        app.compute_queue_drop_slot(),
        None,
        "no hovered queue slot must yield no drop target — drag is then \
         cancelled rather than appended (no chrome heuristic to fill in)"
    );
}

#[test]
fn compute_queue_drop_slot_is_unaffected_by_window_resize() {
    // The bug class the math fix patched: any change in chrome
    // (artwork mode, nav layout, edit bar, select header, window size)
    // shifted `slot_list_start_y` and broke cursor → slot mapping.
    //
    // Structurally, none of those inputs feed `compute_queue_drop_slot`
    // now: it only reads `hovered_slot`. Resizing the window from
    // 1920×1080 down to a 600×400 portrait — the same scenario the math
    // fix had to handle with vertical-artwork chrome compensation — must
    // not change the result for a fixed hover payload.
    let mut app = test_app();
    populate_queue(&mut app, 100);
    let hover = queue_hover(&app, 2, 42);
    app.queue_page.common.slot_list.hovered_slot = Some(hover);

    app.window.width = 1920.0;
    app.window.height = 1080.0;
    let wide = app.compute_queue_drop_slot();

    app.window.width = 600.0;
    app.window.height = 400.0;
    let narrow = app.compute_queue_drop_slot();

    assert_eq!(wide, Some(42));
    assert_eq!(
        narrow, wide,
        "chrome / window-size variation must not perturb the drop slot — \
         the value flows from the hover payload only"
    );
}

#[test]
fn compute_queue_drop_slot_is_unaffected_by_viewport_offset() {
    // Bug 2 from the math-fix commit: forward (cursor→slot) and
    // back-projection (item→slot) used different `effective_center` at
    // any `viewport_offset > 0`, putting the drop line several slots
    // away from the cursor.
    //
    // Structurally, `item_index` is baked into the hover payload at the
    // moment `build_slot_list_slots` rendered the slot — using the same
    // `effective_center` the slot got. The two computations can no
    // longer disagree. Verify by hovering an item far past where the
    // viewport starts and asserting we get the baked index back.
    let mut app = test_app();
    populate_queue(&mut app, 13_500);
    app.queue_page.common.slot_list.viewport_offset = 5_000;
    let hover = queue_hover(&app, 4, 5_001);
    app.queue_page.common.slot_list.hovered_slot = Some(hover);

    assert_eq!(
        app.compute_queue_drop_slot(),
        Some(5_001),
        "scrolled viewport must NOT reapply effective_center — the hover \
         payload was built with the correct value already"
    );
}

#[test]
fn compute_queue_drop_slot_ignores_stale_stored_slot_count() {
    // Bug 2's stored-vs-inline slot_count divergence concretely: in
    // Auto-vertical-artwork split-view, `resync_slot_counts` used to write a
    // slot_count based on the full content-pane width, while the queue
    // pane renders against `content_pane_width * 0.55`. At certain
    // aspect ratios the two diverged (live 13, stored 5 in the user-
    // reported case). The resync now sizes the queue at its pane width
    // (`queue_resync_parity` in `tests/window.rs`); this test pins that the
    // cross-pane drop never depended on the stored count at all.
    //
    // Structurally, `compute_queue_drop_slot` never calls
    // `slot_to_item_index` — it reads the item index straight from a
    // payload baked with the inline (correct) value. Stash a deliberately
    // stale `slot_count = 5` and verify the drop slot is unchanged.
    let mut app = test_app();
    populate_queue(&mut app, 20);
    app.queue_page.common.slot_list.viewport_offset = 18;
    app.queue_page.common.slot_list.slot_count = 5; // stale on purpose
    let hover = queue_hover(&app, 12, 17);
    app.queue_page.common.slot_list.hovered_slot = Some(hover);

    assert_eq!(
        app.compute_queue_drop_slot(),
        Some(17),
        "stored slot_count value MUST NOT enter the calculation — the \
         hover payload's item_index is authoritative"
    );
}

#[test]
fn compute_queue_drop_slot_resolves_to_live_index_when_queue_grows() {
    // The scalability audit's C2 scenario: the cursor is stationary over
    // a queue slot, and `library.queue_songs` mutates beneath it (SSE
    // refresh adds items, optimistic reorder, etc.). iced's
    // `mouse_area::update` only re-fires `on_enter` on cursor- or
    // bounds-change (`reference-iced/widget/src/mouse_area.rs:320`), so a
    // new render's freshly-baked item_index never reaches `hovered_slot`.
    //
    // Under entry_id translation the drop slot is no longer the raw baked
    // item_index — it is re-resolved against the LIVE queue via the row's
    // `entry_id`. Appending rows to the END of the queue does not move the
    // hovered row, so its live index is unchanged: the drop stays correct
    // without depending on a fragile length-equality gate.
    let mut app = test_app();
    populate_queue(&mut app, 10);
    let hover = queue_hover(&app, 4, 4); // points at the row at full index 4
    app.queue_page.common.slot_list.hovered_slot = Some(hover);

    // Mutation between hover-bake and drop-consume: queue grows by 5 at the
    // tail. The hovered row keeps its position 4.
    populate_queue(&mut app, 5);
    assert_eq!(app.library.queue_songs.len(), 15);

    assert_eq!(
        app.compute_queue_drop_slot(),
        Some(4),
        "entry_id translation re-resolves the hovered row against the live \
         queue — a tail append leaves its index at 4, so the drop is still \
         correct (no fragile length gate needed)"
    );
}

#[test]
fn compute_queue_drop_slot_in_range_after_shrink_resolves_to_live_index() {
    // Consume-mode auto-advance removes a song from the FRONT of the queue.
    // With no active search the filtered view IS the live queue, so the
    // hovered index still addresses a live row (12 < 19) and resolves to
    // that live position — no fragile length-equality gate cancels it.
    let mut app = test_app();
    populate_queue(&mut app, 20);
    let hover = queue_hover(&app, 4, 12);
    app.queue_page.common.slot_list.hovered_slot = Some(hover);

    app.library.queue_songs.remove(0);
    assert_eq!(app.library.queue_songs.len(), 19);

    assert_eq!(
        app.compute_queue_drop_slot(),
        Some(12),
        "an in-range hovered index resolves against the live queue — the \
         drop is not cancelled merely because the length changed"
    );
}

#[test]
fn compute_queue_drop_slot_none_when_hovered_index_out_of_range_mid_drag() {
    // The genuinely-unresolvable case the new feedback path exists for:
    // the (filtered) queue shrinks below the hovered `item_index` between
    // hover-bake and drop-consume, so the index no longer addresses any
    // live row. `compute_queue_drop_slot` yields None (the released drag
    // then surfaces a warning toast rather than mis-dropping).
    let mut app = test_app();
    populate_queue(&mut app, 8);
    let hover = queue_hover(&app, 4, 6); // points at the row at index 6
    app.queue_page.common.slot_list.hovered_slot = Some(hover);

    // Queue shrinks to 5 rows — index 6 is now out of range.
    app.library.queue_songs.truncate(5);
    assert_eq!(app.library.queue_songs.len(), 5);

    assert_eq!(
        app.compute_queue_drop_slot(),
        None,
        "a hovered index that no longer addresses a live row is \
         unresolvable and must yield None"
    );
}

#[test]
fn compute_queue_drop_slot_accepts_payload_when_queue_unchanged() {
    // Pair to the resolution tests: when nothing mutates, the hovered row
    // resolves to its own (identical) full index.
    let mut app = test_app();
    populate_queue(&mut app, 20);
    let hover = queue_hover(&app, 4, 12);
    app.queue_page.common.slot_list.hovered_slot = Some(hover);

    assert_eq!(app.compute_queue_drop_slot(), Some(12));
}

#[test]
fn compute_queue_drop_slot_translates_filtered_index_to_full() {
    // The headline I8 fix: when a queue search filters the queue to a
    // strict subset, the hovered `item_index` is in FILTERED slot-list
    // space. It must be translated to the FULL queue index via the row's
    // entry_id so the downstream insert lands at the right place — and
    // drops keep working during an active search instead of being silently
    // cancelled.
    let mut app = test_app();
    // Distinctly-titled rows so a "keep" search matches a strict subset.
    for title in ["keep0", "drop", "keep1", "drop", "keep2"] {
        app.library
            .queue_songs
            .push(make_queue_song(title, title, "ar", "Al"));
    }
    app.queue_page.common.search_query = "keep".to_string();

    // Filtered view is [keep0, keep1, keep2]; filtered index 1 = "keep1",
    // whose FULL-queue index is 2.
    let filtered_len = app.filter_queue_songs().len();
    assert_eq!(filtered_len, 3, "search must filter to the keep* subset");
    let hover = HoveredSlot::Item {
        slot_index: 0,
        item_index: 1,
        items_len: filtered_len,
    };
    app.queue_page.common.slot_list.hovered_slot = Some(hover);

    assert_eq!(
        app.compute_queue_drop_slot(),
        Some(2),
        "filtered item_index 1 ('keep1') must resolve to its FULL-queue \
         index 2 — drops work during search instead of cancelling"
    );
}

#[test]
fn compute_queue_drop_slot_identity_when_search_matches_all() {
    // When the search matches every row (filtered_len == full_len), the
    // order-preserving filter is an identity, so the resolved full index
    // equals the filtered index. Locks in that coincidence so a future
    // fuzzy-ranking change that reorders matches can't silently regress
    // the contract.
    let mut app = test_app();
    for title in ["keep0", "keep1", "keep2", "keep3"] {
        app.library
            .queue_songs
            .push(make_queue_song(title, title, "ar", "Al"));
    }
    app.queue_page.common.search_query = "keep".to_string();

    let filtered_len = app.filter_queue_songs().len();
    assert_eq!(filtered_len, 4, "search must match every row");
    let hover = HoveredSlot::Item {
        slot_index: 0,
        item_index: 2,
        items_len: filtered_len,
    };
    app.queue_page.common.slot_list.hovered_slot = Some(hover);

    assert_eq!(
        app.compute_queue_drop_slot(),
        Some(2),
        "search matching all rows → filtered index equals full index"
    );
}

#[test]
fn cross_pane_drag_released_into_unmatchable_filtered_queue_surfaces_toast() {
    // The now-rare genuinely-unresolvable None path: an active cross-pane
    // drag releases over a queue row whose entry_id no longer exists in the
    // live queue (it was removed mid-drag). Instead of a silent debug-only
    // cancel, the user gets a warning toast. Observable state: no
    // pending_queue_insert_position is set, and the toast vec grows.
    let mut app = test_app();
    populate_queue(&mut app, 10);
    open_browsing_panel(&mut app, views::BrowsingView::Songs);

    // Active drag in flight.
    app.cross_pane_drag.active = Some(crate::state::CrossPaneDragState {
        origin: iced::Point::new(0.0, 0.0),
        cursor: iced::Point::new(0.0, 0.0),
        center_index: Some(0),
        selection_count: 1,
    });

    // Cursor hovers a queue row, then the queue shrinks below that index so
    // the hovered slot no longer addresses a live row.
    let hover = queue_hover(&app, 4, 8);
    app.queue_page.common.slot_list.hovered_slot = Some(hover);
    app.library.queue_songs.truncate(5);

    let toasts_before = app.toast.toasts.len();
    let _ = app.handle_cross_pane_drag_released();

    assert!(
        app.cross_pane_drag.pending_queue_insert_position.is_none(),
        "an unresolvable drop must NOT set a pending insert position"
    );
    assert!(
        app.toast.toasts.len() > toasts_before,
        "an unresolvable drop into a filtered queue must surface feedback \
         instead of a silent debug-only cancel"
    );
}

#[test]
fn press_resolves_from_browser_hovered_item_index() {
    // The "wrong-track-dragged" regression from the math-fix branch
    // (bug 3): the press handler used to reconstruct slot from cursor Y
    // with hardcoded chrome that missed vertical-artwork extent AND
    // over-counted NAV_BAR in nav=None/Side layouts. A press at visual
    // slot 0 resolved to a different item.
    //
    // Structural fix: the press handler reads the active browser view's
    // `hovered_slot.item_index()` — populated by the slot's own
    // `mouse_area::on_enter`, so it MATCHES what the user is pointing
    // at by construction.
    let mut app = test_app();
    let songs: Vec<_> = (0..50)
        .map(|i| make_song(&format!("s{i}"), &format!("Song {i}"), "ar"))
        .collect();
    app.library.songs.set_from_vec(songs);
    open_browsing_panel(&mut app, views::BrowsingView::Songs);

    // Cursor is over visual slot 0 of the songs view — item 0.
    app.songs_page.common.slot_list.hovered_slot = Some(songs_hover(&app, 0, 0));

    let _ = app.handle_cross_pane_drag_pressed();

    assert_eq!(
        app.cross_pane_drag.pressed_item,
        Some(0),
        "press over visual slot 0 must resolve to item 0 — the rendered \
         widget tree IS the source of truth"
    );
    assert!(
        app.cross_pane_drag.press_origin.is_some(),
        "press origin must be recorded so the threshold check in \
         handle_cross_pane_drag_moved can activate the drag"
    );
}

/// The window held the press back (the second click of a double click that
/// rescaled it), so no widget had it, and the root hears it all the same: no
/// row is picked up and the Now Playing card is not held.
#[tokio::test]
async fn a_press_held_back_picks_up_no_row() {
    use crate::app_message::CrossPaneDragMessage;

    let mut app = test_app();
    app.library
        .songs
        .set_from_vec(vec![make_song("s0", "Song 0", "ar")]);
    open_browsing_panel(&mut app, views::BrowsingView::Songs);
    app.songs_page.common.slot_list.hovered_slot = Some(songs_hover(&app, 0, 0));
    app.card_hold.over = true;

    press_held_back().await;
    let _ = app.handle_cross_pane_drag_message(CrossPaneDragMessage::Pressed);
    assert!(app.cross_pane_drag.press_origin.is_none());
    assert!(!app.card_hold.pressed);

    // The next press is one of its own.
    let _ = app.handle_cross_pane_drag_message(CrossPaneDragMessage::Pressed);
    assert!(app.cross_pane_drag.press_origin.is_some());
    assert!(app.card_hold.pressed);
}

#[test]
fn press_resolves_from_browser_hovered_item_at_high_offset() {
    // Same property at a scrolled viewport: the press handler still
    // reads the baked-in item_index, no chrome math, so the cursor maps
    // to the correct item no matter how far the user scrolled.
    let mut app = test_app();
    let songs: Vec<_> = (0..2_000)
        .map(|i| make_song(&format!("s{i}"), &format!("Song {i}"), "ar"))
        .collect();
    app.library.songs.set_from_vec(songs);
    app.songs_page.common.slot_list.viewport_offset = 1_337;
    open_browsing_panel(&mut app, views::BrowsingView::Songs);
    app.songs_page.common.slot_list.hovered_slot = Some(songs_hover(&app, 7, 1_340));

    let _ = app.handle_cross_pane_drag_pressed();
    assert_eq!(app.cross_pane_drag.pressed_item, Some(1_340));
}

#[test]
fn press_no_op_when_no_browser_slot_hovered() {
    // Cursor not over any browser slot (chrome, queue pane, etc.) → no
    // drag arms. Otherwise a click anywhere in the window could begin
    // an off-target drag.
    let mut app = test_app();
    let songs: Vec<_> = (0..50)
        .map(|i| make_song(&format!("s{i}"), &format!("Song {i}"), "ar"))
        .collect();
    app.library.songs.set_from_vec(songs);
    open_browsing_panel(&mut app, views::BrowsingView::Songs);
    app.songs_page.common.slot_list.hovered_slot = None;

    let _ = app.handle_cross_pane_drag_pressed();
    assert_eq!(app.cross_pane_drag.pressed_item, None);
    assert_eq!(app.cross_pane_drag.press_origin, None);
}

#[test]
fn press_no_op_on_empty_trailing_slot() {
    // The browser view has a trailing empty slot under the cursor. With
    // no item to drag, the press handler is a no-op (otherwise the drop
    // preview would be empty and the AddCenterToQueue dispatch would
    // resolve to an unintended center).
    let mut app = test_app();
    let songs: Vec<_> = (0..3)
        .map(|i| make_song(&format!("s{i}"), &format!("Song {i}"), "ar"))
        .collect();
    app.library.songs.set_from_vec(songs);
    open_browsing_panel(&mut app, views::BrowsingView::Songs);
    app.songs_page.common.slot_list.hovered_slot = Some(HoveredSlot::Empty {
        slot_index: 7,
        items_len: app.library.songs.len(),
    });

    let _ = app.handle_cross_pane_drag_pressed();
    assert_eq!(app.cross_pane_drag.pressed_item, None);
    assert_eq!(app.cross_pane_drag.press_origin, None);
}

#[test]
fn press_no_op_when_browsing_panel_closed() {
    // No browsing panel → no cross-pane drag possible.
    let mut app = test_app();
    app.browsing_panel = None;
    // Hover state on songs is irrelevant when no panel is open.
    app.songs_page.common.slot_list.hovered_slot = Some(songs_hover(&app, 2, 2));

    let _ = app.handle_cross_pane_drag_pressed();
    assert_eq!(app.cross_pane_drag.pressed_item, None);
    assert_eq!(app.cross_pane_drag.press_origin, None);
}

#[test]
fn press_reads_from_active_browser_view_not_a_different_one() {
    // The browser panel surfaces one tab at a time. Press must read the
    // active tab's hover state, not whatever the user last hovered on a
    // different tab.
    let mut app = test_app();
    let albums: Vec<_> = (0..10)
        .map(|i| crate::test_helpers::make_album(&format!("a{i}"), &format!("A{i}"), "ar"))
        .collect();
    app.library.albums.set_from_vec(albums);
    open_browsing_panel(&mut app, views::BrowsingView::Albums);

    // Albums (active) has NO hover.
    app.albums_page.common.slot_list.hovered_slot = None;
    // Songs (inactive) has a stale hover — must be ignored.
    app.songs_page.common.slot_list.hovered_slot = Some(songs_hover(&app, 2, 2));

    let _ = app.handle_cross_pane_drag_pressed();
    assert_eq!(
        app.cross_pane_drag.pressed_item, None,
        "press must consult ONLY the active browser view's hover state \
         — a stale hover on an inactive tab must not arm the drag"
    );
}

#[test]
fn press_no_op_with_ctrl_or_shift_modifier() {
    // Ctrl/Shift held = user multi-selecting, not starting a drag. The
    // button's on_press (mouse-release) handles the selection click; we
    // must not arm the drag state machine.
    let mut app = test_app();
    let songs: Vec<_> = (0..10)
        .map(|i| make_song(&format!("s{i}"), &format!("Song {i}"), "ar"))
        .collect();
    app.library.songs.set_from_vec(songs);
    open_browsing_panel(&mut app, views::BrowsingView::Songs);
    app.songs_page.common.slot_list.hovered_slot = Some(songs_hover(&app, 2, 2));

    app.window.keyboard_modifiers = iced::keyboard::Modifiers::CTRL;
    let _ = app.handle_cross_pane_drag_pressed();
    assert_eq!(app.cross_pane_drag.pressed_item, None);

    app.window.keyboard_modifiers = iced::keyboard::Modifiers::SHIFT;
    let _ = app.handle_cross_pane_drag_pressed();
    assert_eq!(app.cross_pane_drag.pressed_item, None);
}

// --- Editor drop-target resolution (empty-playlist drop bug) ---------------

/// Build an empty, *loaded* editor session for `playlist_id`. Mirrors the
/// freshly-created-playlist flow: create + edit an empty playlist, whose async
/// resolve returns an empty `Ok(vec)` → `SongsLoaded` marks it `Loaded`.
fn empty_loaded_editor(app: &mut crate::Nokkvi, playlist_id: &str) {
    use nokkvi_data::types::playlist_edit::PlaylistEditState;

    use crate::{app_message::EditorMessage, state::PlaylistEditorState};
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        playlist_id.into(),
        "New Playlist".into(),
        String::new(),
        false,
        Vec::new(),
    )));
    let _ = app.update(crate::app_message::Message::Editor(
        EditorMessage::SongsLoaded(Vec::new()),
    ));
}

#[test]
fn compute_editor_drop_slot_resolves_zero_for_empty_editor_with_hover() {
    // The fix: a genuinely-empty editor renders its empty state through the
    // hover-capable helper, which publishes `HoveredSlot::Empty { items_len: 0 }`
    // while the cursor is over the pane. `compute_editor_drop_slot` must then
    // accept it (0 == buffer len → not stale) and resolve an insert-at-0 drop,
    // so a song dragged into a brand-new empty playlist actually lands.
    let mut app = test_app();
    empty_loaded_editor(&mut app, "pl_new_empty");
    app.playlist_editor
        .as_mut()
        .expect("editor session present")
        .common
        .slot_list
        .hovered_slot = Some(HoveredSlot::Empty {
        slot_index: 0,
        items_len: 0,
    });

    assert_eq!(
        app.compute_editor_drop_slot(),
        Some(0),
        "empty editor with an Empty{{items_len:0}} hover must resolve insert-at-0"
    );
}

#[test]
fn compute_editor_drop_slot_is_none_for_empty_editor_without_hover() {
    // Documents the bug being fixed: with no hover-emitting widget (the old
    // plain empty state), `hovered_slot` stays None and the drop resolves to
    // None — the silent cancel the user saw as "nothing gets added".
    let mut app = test_app();
    empty_loaded_editor(&mut app, "pl_new_empty");

    assert_eq!(
        app.compute_editor_drop_slot(),
        None,
        "empty editor with no hovered slot must resolve no drop target"
    );
}

// ============================================================================
// A drag out of an expanded list: the pressed index is a FLATTENED index
// ============================================================================

/// Put a single-row drag of flattened row `flat_idx` in flight.
fn drag_row(app: &mut crate::Nokkvi, flat_idx: usize) {
    app.cross_pane_drag.active = Some(crate::state::CrossPaneDragState {
        origin: iced::Point::new(0.0, 0.0),
        cursor: iced::Point::new(0.0, 0.0),
        center_index: Some(flat_idx),
        selection_count: 1,
    });
}

fn drag_title(app: &crate::Nokkvi) -> Option<String> {
    app.drag_preview_row().map(|row| row.title)
}

/// The pressed index counts the expanded artist's album rows, so it only
/// equals the artist's own index above the expansion. Indexing the artist
/// list with it named the wrong artist (or nothing) on the drag label.
#[test]
fn the_drag_label_names_the_row_under_an_expanded_artist() {
    let mut app = test_app();
    seed_artists(&mut app, artists_indexed(3));
    expand_artists_with(
        &mut app,
        "ar0",
        vec![
            make_album("x1", "First LP", "Artist 0"),
            make_album("x2", "Second LP", "Artist 0"),
        ],
    );
    open_browsing_panel(&mut app, views::BrowsingView::Artists);

    drag_row(&mut app, 0);
    assert_eq!(drag_title(&app).as_deref(), Some("Artist 0"));
    drag_row(&mut app, 2);
    assert_eq!(
        drag_title(&app).as_deref(),
        Some("Second LP"),
        "an album row under the expanded artist is labelled as that album",
    );
    drag_row(&mut app, 3);
    assert_eq!(
        drag_title(&app).as_deref(),
        Some("Artist 1"),
        "the artist below the expansion, not the artist list's fourth row",
    );
    drag_row(&mut app, 4);
    assert_eq!(drag_title(&app).as_deref(), Some("Artist 2"));
}

#[test]
fn the_drag_label_names_the_row_under_an_expanded_album() {
    let mut app = test_app();
    seed_albums(&mut app, albums_indexed(2));
    expand_albums_with(
        &mut app,
        "a0",
        vec![make_song("t1", "Opening Track", "Artist")],
    );
    open_browsing_panel(&mut app, views::BrowsingView::Albums);

    drag_row(&mut app, 1);
    assert_eq!(drag_title(&app).as_deref(), Some("Opening Track"));
    drag_row(&mut app, 2);
    assert_eq!(drag_title(&app).as_deref(), Some("Album 1"));
}

#[test]
fn the_drag_label_names_the_row_under_an_expanded_genre() {
    let mut app = test_app();
    seed_genres(&mut app, genres_indexed(2));
    expand_genres_with(
        &mut app,
        "uuid-0",
        vec![make_album("x1", "Genre LP", "Someone")],
    );
    open_browsing_panel(&mut app, views::BrowsingView::Genres);

    drag_row(&mut app, 1);
    assert_eq!(drag_title(&app).as_deref(), Some("Genre LP"));
    drag_row(&mut app, 2);
    assert_eq!(drag_title(&app).as_deref(), Some("Genre 1"));
}

/// The drop marks the dragged row so `AddCenterToQueue` takes it. Bounded by
/// the parent count, a row whose flattened index reached past the artist
/// list was never marked, and the drop queued whatever row was focused.
#[test]
fn a_drop_marks_an_expanded_row_past_the_parent_count() {
    let mut app = test_app();
    populate_queue(&mut app, 3);
    seed_artists(&mut app, artists_indexed(2));
    expand_artists_with(
        &mut app,
        "ar0",
        vec![
            make_album("x1", "First LP", "Artist 0"),
            make_album("x2", "Second LP", "Artist 0"),
            make_album("x3", "Third LP", "Artist 0"),
        ],
    );
    open_browsing_panel(&mut app, views::BrowsingView::Artists);
    app.queue_page.common.slot_list.hovered_slot = Some(queue_hover(&app, 0, 0));

    // Flattened row 3 is "Third LP"; the artist list holds two rows.
    drag_row(&mut app, 3);
    let _ = app.handle_cross_pane_drag_released();

    assert_eq!(
        app.artists_page.common.slot_list.selected_offset,
        Some(3),
        "the dropped album row is the one the add-to-queue takes",
    );
}

// ============================================================================
// A row left hovered by a list that went away
// ============================================================================

mod left_behind {
    use iced::Point;
    use nokkvi_data::types::pane_layout::PaneLayout;

    use super::*;
    use crate::{
        Nokkvi, View,
        app_message::{
            CrossPaneDragMessage, EditorMessage, Message, NavigationMessage, SplitViewMessage,
        },
        test_helpers::{home_app, settle, songs_indexed},
        views::{BrowsingPanelMessage, BrowsingView, SongsMessage},
        widgets::drag_column::DragEvent,
    };

    /// `view` alone in the window over ten songs, and no row hovered yet.
    fn app_on(view: View) -> Nokkvi {
        let mut app = home_app();
        app.current_view = view;
        app.library.songs.set_from_vec(songs_indexed(10));
        populate_queue(&mut app, 10);
        settle(&mut app);
        app
    }

    /// Row 4 of Songs says the pointer is on it. Nothing says it left when the
    /// row goes away under a pointer at rest.
    fn point_at_a_song(app: &mut Nokkvi) {
        let row = SlotListPageMessage::HoverEnterSlot(songs_hover(app, 4, 4));
        let _ = app.update(Message::Songs(SongsMessage::SlotList(row)));
        assert!(app.songs_page.common.slot_list.hovered_slot.is_some());
    }

    fn switch(app: &mut Nokkvi, view: View) {
        let _ = app.update(Message::Navigation(NavigationMessage::SwitchView(view)));
    }

    fn edit_a_playlist(app: &mut Nokkvi) {
        let _ = app.update(Message::SplitView(SplitViewMessage::EnterEditMode {
            playlist_id: "p1".into(),
            playlist_name: "P".into(),
            playlist_comment: String::new(),
            playlist_public: false,
        }));
        let rows = ["a", "b", "c", "d"].map(|id| make_queue_song(id, id, "ar", "Al"));
        let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(rows.into())));
    }

    fn point_at_the_editor(app: &mut Nokkvi, row: usize) {
        let row = SlotListPageMessage::HoverEnterSlot(HoveredSlot::Item {
            slot_index: row,
            item_index: row,
            items_len: 4,
        });
        let _ = app.update(Message::Editor(EditorMessage::SlotList(row)));
    }

    fn lay_out(app: &mut Nokkvi, spec: &str) {
        let layout = PaneLayout::parse(spec).expect("a layout");
        let _ = app.apply_pane_layout(&layout);
        settle(app);
    }

    /// The pointer rests on a song, a key goes to Playlists, and a playlist
    /// opens in the editor beside the Songs tab. A drag in the editor then
    /// moved its row and put that song into the playlist too.
    #[test]
    fn a_drag_in_the_editor_takes_the_picked_row_alone() {
        let _sizes = crate::theme::THEME_MODE_LOCK.lock();
        let mut app = app_on(View::Songs);
        point_at_a_song(&mut app);
        switch(&mut app, View::Playlists);
        edit_a_playlist(&mut app);
        assert!(app.browsing_tab_shows(Some(View::Songs)));

        let send = |app: &mut Nokkvi, message| drop(app.update(Message::CrossPaneDrag(message)));
        let drag = |app: &mut Nokkvi, event| {
            drop(app.update(Message::Editor(EditorMessage::DragReorder(event))));
        };
        send(
            &mut app,
            CrossPaneDragMessage::Moved(Point::new(200., 200.)),
        );
        point_at_the_editor(&mut app, 0);
        send(&mut app, CrossPaneDragMessage::Pressed);
        drag(&mut app, DragEvent::Picked { index: 0 });
        send(
            &mut app,
            CrossPaneDragMessage::Moved(Point::new(200., 300.)),
        );
        point_at_the_editor(&mut app, 2);
        assert!(app.cross_pane_drag.active.is_none(), "one row is carried");
        let (index, target_index) = (0, 2);
        drag(
            &mut app,
            DragEvent::Dropped {
                index,
                target_index,
            },
        );
        send(&mut app, CrossPaneDragMessage::Released);

        let editor = app.playlist_editor.as_ref().expect("an editor");
        let order: Vec<_> = editor.songs.iter().map(|song| song.id.as_str()).collect();
        assert_eq!(order, ["b", "a", "c", "d"]);
        assert_eq!(app.cross_pane_drag.pending_queue_insert_position, None);
        assert!(app.songs_page.common.slot_list.selected_indices.is_empty());
    }

    /// Whatever takes a list off the screen, or draws it anew in another
    /// place, its rows can't say that the pointer left them.
    #[test]
    fn a_list_that_goes_away_forgets_the_row_under_the_pointer() {
        let _sizes = crate::theme::THEME_MODE_LOCK.lock();
        let panel = |app: &mut Nokkvi| open_browsing_panel(app, BrowsingView::Songs);
        let tab = |app: &mut Nokkvi, tab| {
            let _ = app.update(Message::BrowsingPanel(BrowsingPanelMessage::SwitchView(
                tab,
            )));
        };
        type Step<'a> = &'a dyn Fn(&mut Nokkvi);
        let cases: [(&str, View, Step<'_>, Step<'_>); 9] = [
            ("another view", View::Songs, &|_| (), &|app| {
                switch(app, View::Albums);
            }),
            ("Settings", View::Songs, &|_| (), &|app| {
                switch(app, View::Settings);
            }),
            ("the panel's tab", View::Queue, &panel, &|app| {
                tab(app, BrowsingView::Albums);
            }),
            ("the panel", View::Queue, &panel, &|app| {
                let _ = app.update(Message::BrowsingPanel(BrowsingPanelMessage::Close));
            }),
            ("the panel with its queue", View::Queue, &panel, &|app| {
                switch(app, View::Radios);
            }),
            // Songs is drawn before and after: alone, then in the panel.
            ("the same list in the panel", View::Songs, &panel, &|app| {
                switch(app, View::Queue);
            }),
            (
                "its pane",
                View::Harbour,
                &|app| lay_out(app, "row(40, songs, row(50, main, queue))"),
                &|app| lay_out(app, "row(50, main, queue)"),
            ),
            (
                "its pane's place",
                View::Harbour,
                &|app| lay_out(app, "row(40, songs, row(50, main, queue))"),
                &|app| lay_out(app, "row(40, row(50, main, queue), songs)"),
            ),
            ("the session", View::Songs, &|_| (), &|app| {
                app.screen = crate::Screen::Login;
                settle(app);
            }),
        ];
        for (gone, view, before, leave) in cases {
            let mut app = app_on(view);
            before(&mut app);
            settle(&mut app);
            point_at_a_song(&mut app);
            leave(&mut app);
            let hovered = app.songs_page.common.slot_list.hovered_slot;
            assert_eq!(hovered, None, "{gone} went away");
        }
    }

    /// The targets of a drop are rows under the pointer as well: the queue's
    /// and the editor's, whose session lives on behind another view.
    #[test]
    fn a_drop_never_lands_on_a_list_that_went_away() {
        let _sizes = crate::theme::THEME_MODE_LOCK.lock();
        let mut app = app_on(View::Queue);
        app.queue_page.common.slot_list.hovered_slot = Some(queue_hover(&app, 3, 3));
        switch(&mut app, View::Songs);
        assert_eq!(app.compute_queue_drop_slot(), None);

        edit_a_playlist(&mut app);
        point_at_the_editor(&mut app, 2);
        assert_eq!(app.compute_editor_drop_slot(), Some(2));
        switch(&mut app, View::Songs);
        assert_eq!(app.compute_editor_drop_slot(), None);
    }

    /// The panel waits behind a view that fills the window, and a press there
    /// has nothing to drop on.
    #[test]
    fn a_waiting_browsing_panel_starts_no_drag() {
        let _sizes = crate::theme::THEME_MODE_LOCK.lock();
        let mut app = app_on(View::Songs);
        open_browsing_panel(&mut app, BrowsingView::Songs);
        point_at_a_song(&mut app);
        let _ = app.handle_cross_pane_drag_pressed();
        assert_eq!(app.cross_pane_drag.press_origin, None);
    }

    /// What goes on around a list that stays leaves its row hovered: a press
    /// with no move before it still picks that row up.
    #[test]
    fn a_list_that_stays_keeps_the_row_under_the_pointer() {
        let _sizes = crate::theme::THEME_MODE_LOCK.lock();
        let mut app = app_on(View::Queue);
        open_browsing_panel(&mut app, BrowsingView::Songs);
        settle(&mut app);
        point_at_a_song(&mut app);
        let _ = app.update(Message::WindowUnfocused);
        let _ = app.update(Message::WindowFocused);
        let _ = app.update(Message::WindowResized(1500.0, 800.0));
        let _ = app.handle_cross_pane_drag_pressed();
        assert_eq!(app.cross_pane_drag.pressed_item, Some(4));
    }
}
