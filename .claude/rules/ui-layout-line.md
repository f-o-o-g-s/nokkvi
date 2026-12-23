---
paths:
  - "src/update/nav_line.rs"
  - "src/toolbar_view.rs"
  - "src/update/menus.rs"
  - "src/widgets/tall_target.rs"
  - "src/update/tests/{nav_line,toolbar}.rs"
---

# One Strip: the navigation and a toolbar on one line

`general.nav_one_strip` ("One Strip", on by default, a bool: an older build resets its whole settings over an enum value it does not know). Its Settings row shows only under Nav Layout Top with the Compact toolbar. The state side is `update/nav_line.rs`; the tabs' forms and `LinePlan` are widgets-nav.md "The tabs on One Strip's line"; the grid twin and the height flag are ui-layout-geometry.md "One Strip's line"; the toolbar's data and rooms are ui-views-header.md "Toolbar data and rooms".

## What shares the line

- **`Nokkvi::nav_line()` has three answers** (`NavLine`): `TwoStrips` (the bar and each page's own header), `Held` (the line with its tools' half empty: Settings, the playlist editor, the split view's queue, which keeps its header beside the browser; the tabs keep their places), `Shared(view)`. `one_strip_set` gates it on the setting, Nav Layout Top, no song info in the top bar, the Compact toolbar and no Always Vertical artwork (for every view alike, so a tab click never changes the answer). Past that the line belongs to the pane the nav tabs change, with the bar right above its list (docked on its top edge, or on the window's with that pane alone under it) and no strip row or player bar between them. The layout editor, Theater Mode, a pane with tabs and Auto's stacked cover over a single view give two strips. With the setting off every frame is the two strips', and `settle_line_form` reads the setting first, so the off path costs nothing.
- **Ask per page, never a global "the header is gone" flag**: `toolbar_on_line(view)` feeds `header_on_line` on `SlotListChrome` and `QueueChromeInputs`, set only in `library_page_chrome_on` (never for a page in the browsing panel) and `queue_chrome_inputs_on`, and read by `chrome_height_with_select_header` / `queue_chrome_height`. `header_room()` is `None` while it is set, and that `None` is what makes the page draw no header, so the slot count and the render cannot disagree (a wrong count makes a queue drag grab the wrong row). A page not on screen answers as if its tab had just been pressed. Code asking for every page reads `nav_line()` once and passes it to the `_on` forms (`resync_slot_counts`, the frame's `nav_bar_view_data_on`). `view_header_chrome()` stays unconditional: the playlist editor subtracts it.

## On the line

- **`Nokkvi::one_strip(line, width)` builds the line in the bar's slot**: the nav's parts around `Nokkvi::page_toolbar(view, plan.room())`, the page's own `toolbar()`, in a `keyed_column` keyed by the view, so a search field never hands its caret to the next view's. The page under it draws no header and sums nothing.
- **The lit tab is the line's list** (`Shared(V)` lights V), so it names the tools beside it; the view the keys act on in another pane is `TabState::KeysElsewhere`. The Navigation pane, the sidebar and two strips light the keyboard's view. Under Single View Button one button names that list in place of the tabs (widgets-nav.md "The one view button").
- **A press on the tools focuses the list's pane**, a press on a tab doesn't: `PressFirst::maybe` always wraps the tools and publishes `PaneClicked` only while the panes are drawn. A wrapper that came and went with `layout_active()` rebuilt the tools and dropped a focused search when the panes gave way.

## The more menu

- **The tools fold all at once into "more" (⋮)** when the line cannot hold every button cell with the least open stretch (`view_header::line_folds`): each `HeaderButton` becomes a row of an `action_menu` on the more button (`OpenMenu::ToolbarMore`), in the toolbar's order, sending the button's own message. The sort picker stays a glyph cell over the real `pick_list`. The count and the playlist's name gave way before the fold, and a folded line never brings them back with the room it freed. A search in use folds nothing: the name slot the line lent it (`ToolbarRoom::lent`) is left out of the fold.
- **A row that opens a menu of its own** (columns, the queue's playlist and sync menus, Playlists' create) opens it at the more button's bounds, where the folded toolbar mounts it with no button (`HeaderMenu::unbuttoned`). The action menu sends its own close right after the row: `handle_set_open_menu` drops that one close (`Nokkvi::menu_handed_over`, set when the next menu `OpenMenu::hangs_from` the more button) and records `menu_from_more`.
- **A more menu, or one handed over from it, closes when the line unfolds by itself** (a play clears the playlist, a library count changes): `settle_open_menu` asks `Nokkvi::line_tools_folded(view)` only while such a menu is open. It plans the line and builds the toolbar's config, so asking it per message would put that build back in every update.

## Search on the line

- **The search mirror follows the real focus**: every left press (`CrossPaneDragMessage::Pressed`) sends `Message::SearchFocusSettled(focused_widget_id())`, and `settle_search_focus` sets each page's `search_input_focused`. iced's text input takes and drops the focus with no message of ours, and `search_in_use` reads the flag: a click away left the name slot gone and the playlist's name cut.
- **A toolbar that moved between page and line, or with the line to another edge, is a new widget**: `refocus_moved_search` (in `settle_pane_layout`, against `LayoutState::toolbar_spot`) focuses its search again through `focus_text_input` when it held the keyboard, and puts the caret at the front of a filled search at rest coming onto the line (laid out narrower than its text for a frame, the field stayed scrolled).
- A resting search is a magnifier in a cell; in use it grows leftwards with its right end fixed and the tools moving over (`TailRow::at_end`), taking the name slot's room, never the tabs'. While it is in use the count keeps the widest it has been (`held_tail`), so nothing moves under the caret. The 20 px field takes presses over the line's height (`TallTarget`).
