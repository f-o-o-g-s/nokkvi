---
paths:
  - "src/update/bar_over_cover.rs"
  - "src/state/transient_chrome.rs"
  - "src/update/tests/bar_over_cover.rs"
  - "src/widgets/pointer_gate.rs"
---

# Over the Cover: the player bar lifted onto a cover

`settings.player_bar_over_cover` (Settings > Interface > Player Bar, default off). While a cover can host it, the player bar leaves its dock, takes no room, and slides over the bottom of that cover when the pointer moves over it or the controls change, then slides away. Where nothing hosts it, the bar stays docked exactly as before. Theater Mode keeps its own bar (ui-theater.md) and is never asked.

## Where the bar goes

- **`Nokkvi::bar_place()` is the one answer**: `Docked`, `OverCover(BarHost)` or `Floating` (IPC `status` reports `bar` / `bar_host`).
- **Eligibility never reads what is drawn** (`bar_lift_eligible`): the setting, the screen (`screen_can_lift_bar`: Home, not Theater), then either the layout HOLDING a cover pane (`grid_bar_lifted`: Now Playing, Browsing Art, Visualizer or Lyrics, behind a tab or collapsed too) or, without panes, the classic rule (the Queue fills the content area, no Ctrl+E split, Artwork Column not Never). The bar's height changes the panes' sizes, so a test of what is drawn would dock and lift it in a loop; `eligibility_ignores_the_bar` pins this. The classic Albums column hosts nothing while a Browsing Art pane does: a pane stays put across views, the column comes and goes with its view, and the bar would flip at every view switch.
- **What is drawn only picks the host** (`lifted_bar_host`): the first of `COVER_HOSTS` that is shown (tab up, not a collapsed square) and `roomy` (at least `LIFTED_BAR_MIN_WIDTH` logical px, the bar's own `PANE_SCALE_MIN_WIDTH` floor, and the bar's height), then the classic Queue column where it is drawn beside the list (`queue_artwork_rect`, the lowered layout's mirror). Eligible with no host is `Floating` (`floating_bar_rect`: the bottom chrome span, ending above a nav bar on the window's bottom edge). A stacked column, or one beside a bottom nav, floats the bar: it would need a second geometry mirror.
- **Browsing Art following a view hangs the bar from its TOP edge** (`lifted_bar_edge` → `LiftEdge::Top`): its info pill and links sit at the bottom.
- **Reserve vs drawn height**, by the strip's mechanism (ui-layout-bars.md "A panel in place of a bar"): `sync_bar_host` (last in `sync_pane_hosts`) sets `theme::bar_lifted()`, with `LayoutState::bar_lifted` as the app's record, so an app that never lifts never writes it. The callers that take room read `player_bar::player_bar_reserve()` (0 while lifted: `chrome_height_with_header`, `Nokkvi::chrome_height`, `docked_chrome_height`, the lowered list's band); the widget and the layer read the drawn height. The grid never reads the flag: `grid_chrome_height(PlayerBar)` is 0 on `grid_bar_lifted()`, else `docked_player_bar_height()`. In the test build the flag is per thread, so a lifting test moves no other test's slot counts.
- **No new `ChromePlace`**: a lifted bar is its home edge at zero height, so the toasts, the bottom band, the boat and the reflection floor fall back to the window's bottom edge with no new arms. `chrome_movable(PlayerBar)` is false while lifted (no handle, no splits); the saved dock comes back when it docks.
- **A Player Bar pane steps aside** (`bar_pane_steps_aside`: it shows the panel, has no other tab and carries no docked chrome, `pane_carries_chrome`, or the navigation would go with it): no size, listed in `collapsed`, by the square's path in `fit_node`. `node_min_size` and `square_neighbour_room` still count the 4 px gap its split lays out, and its divider does not drag (the drag would save a share nobody saw). In the editor it keeps `STRIP_HEIGHT` with a one-line hint, so it can be removed.

## How it is drawn

- **One bar, one window-level layer** (`Nokkvi::lifted_bar_layer`, at a fixed index after the bottom band; a full-size `Space` while docked, gotchas/view-tree.md "`Stack` diffs by position"). `home_view` builds the bar once and hands it to the dock or the layer, laid out at the host's width through `bar_fold_width`, wrapped by `player_bar_with_menu` (the menu wraps the bar, never its full-size box). The layer is `OverflowPin(host)` → a host-sized box → `PointerGate` → `OverflowPin(slide)` → `opaque(bar)`; the inner pin's bounds are the host, so its `with_layer` is the scissor. Never inside the pane's tree: its `PressFirst` would flash focus on every play click, and a host change would remount the slider and marquee.
- **A hidden bar is inert** (`widgets::PointerGate`, live only while `chrome.is_shown()`): `OverflowPin` forwards every event, so a slid-away bar would still take clicks over the cover. A right press where the hidden bar sits opens the cover's menu.
- **`lifted_bar_box()` and `bar_withheld()`**: no box means docked unless withheld. The editor withholds the bar (drawn nowhere: the dock's reserve is 0) while a pane is held, a bar is carried, or the HOST's body is a picker; otherwise it previews a bar over a cover always shown, and lets a floating bar come and go.
- **The bar names the song where it can** (`theme::player_bar_strip_edge`): a lifted Standard bar carries the strip above its controls unless a Metadata Strip pane or a top-chrome strip row draws it (one place); the grid reads `docked_player_bar_strip_edge`. `theme::lifted_bar_names_song` answers whether it does (the Mini Player always).
- **The bar's own opaque look.** A translucent ground and a progress hairline were mocked up and rejected: the over-cover visualizer's bricks read through the ground.

## When it shows

- **One motion for both auto-hiding bars** (`state/transient_chrome.rs`): the `TransientChrome` trait (`steer` is the one flip, `offset`, `in_motion` is the frame demand) with `HIDE_DELAY`, `SLIDE_DURATION` and `slide_offset`. `TheaterState` and `LiftedBarState` each say only when they are wanted (`chrome_target`, `lifted_bar_target`). A third sliding surface implements the trait.
- **`lifted_bar_target(now)`**: the editor's preview, else focused AND (the pointer on the bar, a menu from the bar, or a hold). Holds (`activity_until`, `pointer_until`): a move over the host holds `HIDE_DELAY`; leaving the host or the window cuts it to `LEAVE_DELAY` (400 ms: a bar left up beside a list read as stuck); floating, the bottom `CATCH_STRIP` (6 px) and the bar hold `LEAVE_DELAY`. The pointer never cuts a key's hold.
- **Hover comes from the cursor stream** (`lifted_bar_pointer` from `CrossPaneDragMessage::Moved`, `lifted_bar_pointer_left` from `Message::CursorLeftWindow`) against `lifted_bar_rect(now)`, never a per-host `mouse_area`, whose exit goes stale on unmount. `tick` re-tests a bar sliding in under a stopped pointer while that pointer's own hold runs.
- **Activity is detected in the settle, not hooked** (`note_bar_changes`, run by `settle_pane_layout`): the song or station by id (`LiftedBarItem`: a tick naming the row again and an ICY title are no change) and what the controls show (`BarFace`), so keys, the bar, MPRIS, the tray and the CLI all count. A handler hook missed the CLI's `shuffle`. A song that changes by itself reveals only while `lifted_bar_names_song`; Next / Previous (`handle_next_track` / `handle_prev_track`) and every seek (`dispatch_seek`) stamp `stamp_lifted_bar_activity`; a new station always reveals. The first values a session sees reveal nothing.
- **The bar shows where it went** (in `sync_bar_host`): the lift, and a move between a cover and the bottom edge (`show_a_move_to_or_from_the_edge`, `last_floating`), reveal it for `HIDE_DELAY`; a host-to-host move and the Browsing Art edge flip do not. A new box forgets the pointer on the bar (`forget_hover_on_a_new_box`, `last_box`); a dock / lift flip clears `bar_hovered`.
- **`bar_menu_open()` is an exhaustive match over the menus**, not `OpenMenu::anchor()`, because `MenuAnchor::Chrome` is every bar's: PlayerModes, `Context(PlayerBar)`, the strip's menu only while the bar carries the strip, the app menu only while `bar_has_app_menu()`. A new menu says there whether it hangs from the player bar.
- **Unfocus** (`lifted_bar_unfocused`) releases every hold and, only while lifted, closes a menu from the bar; refocus alone brings nothing back.
- **The theater corner icon goes with the bar on its host** (`theater_corner_rise(host)` → `Option<f32>`, `theater_corner_rise_on(kind)`, `theater_corner::enter_layer`): `None` while the bar is down where it would slide over the icon (`cover_gap_below`: a Native cover is a centred square), else the rise above the bar. Every other cover keeps its icon at rise 0. The bar slides in where the icon sat, so an icon left there was a misclick trap.
- **Toasts sit flush on the bar's visible part** (`lifted_bar_on_window_bottom`, the max with `bottom_chrome_reserve`), across the window's width as above a docked bar. The bottom-band visualizer does not ride: it would bob at every reveal.
- `reset_session_state` resets `LiftedBarState` with the session.

## Menus

- **The bar's own menu** has an "Over the Cover" group with one "Player Bar" row after Player Bar Style: the way back.
- **Only the cover the bar sits on, or would sit on with the setting on, lists it** (`bar_would_host`, `panel_could_host_bar`): "Player Bar" last in its Over the Cover group (`PaneSetting::BarOverCover`, `PLAYER_BAR_LAYER_LABEL` through `layer_words`), alone under that heading on a Visualizer or Lyrics pane, after Enter Theater on the classic Queue column (`QueueViewData::bar_over_cover_row`, `QueueMessage::SetBarOverCover`). Unticked while off, it is the door in. A row on every cover would do nothing visible on all but one. A host menu's Reset to Defaults turns the setting off.

## Tests

`src/update/tests/bar_over_cover.rs` holds one test per screen state, `mod motion` and `mod menus`. `with_the_setting_off_nothing_changes` and `motion::with_the_setting_off_its_events_change_nothing` pin the off path to the behaviour before the setting existed: keep every new term gated by the setting and they stay green.
