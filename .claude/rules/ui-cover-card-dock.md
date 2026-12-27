---
paths:
  - "src/update/bar_over_cover.rs"
  - "src/update/tests/docked_card.rs"
---

# The Now Playing card at a dock

The card standing where the docked player bar would, and what it shares with the card in a pane of its own (ui-cover-card.md "The card as a pane's panel"). Its sizes and the band are ui-cover-card-geometry.md; tests in `src/update/tests/docked_card.rs`.

- **While the player is the card it is the card wherever the player is docked** (`Nokkvi::docked_face()` → `PlayerFace::Card`, or `ShortCard`, from `player_style()`, widgets-chrome.md "Player Style"): with a Now Playing Card pane the pane decides, also over a Mini Player pick, wherever that pane is not drawn (Settings, the playlist editor, a zoomed view, a small window, behind another tab); with no pane for the player the pick decides. With Over the Cover on, the classic Queue still lifts it: `over_the_cover_lifts_the_card_off_a_queue_that_fills_the_window`.
- **A window too low for the tall card has the short one** (`player_form`, `PlayerForm::{Tall, Short}`), in a band no higher than the bar's. One height limit serves every view, from the settings, the tree and the window's size: never from what is drawn, and never from a width, or widening a window would turn the player tall. It counts Settings' least page (`views::settings::LEAST_PAGE_HEIGHT`) and the panes' least height with the tall card (`panes_fit_a_tall_card`). The bar stands in only under `CARD_BAND_MIN_WIDTH`, where no card fits.
- **A card pane at its least height follows the same form** (`card_least_height`, ui-layout-bars.md), so the player is one size in the list and in Settings.
- **It docks wherever the bar does**, on any edge or on a pane. `PaneLayout::sanitized` drops a player dock from a layout that holds the player in a pane, so with a card pane the dock is the window's bottom edge. A list beside the artwork column too narrow for the card leaves it the window's width (`lowered_player_bar_width`).
- **The lists keep their cursors' rows on show as the card takes more room** (`resync_slot_counts_on_the_cursors`), coming to the dock or growing from the short form to the tall. `card_takes_more_room` reads the form the window has (`player_form`), not the card's room, which a pane is fitted to only later, and is asked at EACH count a message makes, since the first one to see the smaller list has to keep the row. **The resize handler fits the panes, then settles the player's face, then counts**: in another order the hosts were read through the old split ratios, and a halved tile brought the lifted card up.
- **In its pane and at a dock it is one card, in one layer of the home stack** (`standing_card_layer`, right over the page; `standing_card()` is its place); the pane and the dock keep its room, empty. Drawn in the grid here and beside the page there, iced built it anew as Settings opened: its title scrolled from the start and a held seek was thrown away. What the layer needs:
  - It is cut to the card's own place (`StandingCard::clip`), so its shadow falls on no list or page, and stands under the bottom band's layer (a cover's Reflection spills over a card below it) and the editor's dots (`gap_dots_layer`).
  - It is behind a `PointerGate`, so the divider over the card can be pulled down onto it (`a_divider_is_pulled_down_over_the_card`).
  - A layer swallows a press, so the card in its pane publishes `PaneClicked` itself, whose handler takes the keyboard off a search field.
  - While the editor carries a pane, or the card's pane shows a picker, the grid draws the card (or leaves it out), under its own drop highlight.
- `CardHold` goes with the card between the pane and the dock (one `mouse_area`, which says no second time that the pointer is on it) and starts over only between them and the lifted card, another widget.
