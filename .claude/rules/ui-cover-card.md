---
paths:
  - "src/update/bar_over_cover.rs"
  - "src/update/tests/bar_over_cover.rs"
  - "src/update/tests/cover_card.rs"
---

# Over the Cover, style Card: the Now Playing card

`settings.player_bar_over_cover_style` (`OverCoverStyle`: `Card`, the default, or `Bar`) picks what Over the Cover draws on its host; a player that is the card always comes up as one (`effective_over_cover_style()`). Card is a panel inset over the cover (`widgets/cover_card/`, one concern per file, each named in its module doc). Where it goes and when it shows are the lifted bar's (ui-bar-over-cover.md, ui-bar-over-cover-motion.md); this file is what the card changes there, its menus and its place as a pane. The rest: ui-cover-card-rows.md (what it draws), -geometry.md (sizes and place), -ground.md, -frosted.md (its pictures), -keys.md, -visualizer.md, -dock.md.

- **`Nokkvi::cover_card_style()` is the LIFTED card's one gate** (the setting on AND that style Card); the same card in a pane, at a dock and in Theater Mode stands without it.
- **`Nokkvi::card_site()` is the one answer to where the card is drawn** (`CardSite::Cover`, `Pane`, `Dock` or `Theater`, one at a time), and `CardSite::room()` what it is fitted to: the drawing, the frost's shape and small cover, and the menus' close rule read them.

## Its menus

- **A right press on the card opens the card's own menu** (`ContextMenuId::CoverCard`, `Nokkvi::cover_card_menu`): the settings that shape the card and none of the docked bar's. `cover_card_setting_groups` is the one list its rows and its Reset to Defaults (`LayoutMessage::ResetCoverCardSettings`) read; it goes through `settings_menu`, the pane menus' builder (the Settings rows' words, ticks and write path). Its reset turns Over the Cover off, as the bar's and the cover's do. A card pane's menu has Card Surface, Card Corners, Card Mode Keys and Rating Stars too; Card Position is on this menu only.
- **Bar or Mini Player picked on a card's menu while Over the Cover is on also sets Over the Cover Style to Bar**, and Card then puts it back (widgets-chrome.md "Player Style").
- **The song (title, artist · album) has its own menu**, `ContextMenuId::CoverCardSong` (ui-cover-card-rows.md "A right press on the song").
- `bar_menu_open()` holds the card up while either is open. **A menu nothing draws can't be dismissed and holds the card up**, so `close_the_cards_menus_once_it_goes` closes them once no card is drawn or it moved to another place, and the song's as a station starts (neither the card's row nor the strip's has a menu for one). A new way for the card to go, or a new menu on it, goes through there.

## Geometry: on the cover, not the host

- **The card's box is the COVER** (`host_cover_rect(host)`: a Native cover's centred square, any other fill the whole host; a Visualizer or Lyrics pane counts as filled), and it is the hover test; the `OverflowPin` scissor and the `PointerGate` are the place's `clip` (the cover, or the card's own slot at Middle), so the card rises from the cover's own edge. Browsing Art following a view goes by Cover Pane Fit, whatever Cover Art says (`host_cover_fills`). Known gap: a collage draws a centred square in any fit, so over a filling fit there the card spans the pane.
- **The card's rect and slide are `card_slid_rect`'s, its clip `card_clip`'s** (ui-cover-card-geometry.md "One function places it"): call them through `CardPlace::rest()` / `slid(offset)` / `cover_card_rect`, never a copy.
- **Its host rule is its own**: `host_roomy(host)` asks `cover_fits_card` for Card, so the card sits on narrow covers the bar passes over, and stays docked beside a short one the bar would take. It reads the style alone, not the setting: with Over the Cover off, the menus' door in names the cover the style would take.
- **`cover_card_place()`** → `CardPlace { host, area, position, clip }`, `None` while docked, withheld or in the Bar style. `position` is the one in force (`card_position_on(host)`): the Card Position setting, but Bottom hangs from the top edge on Browsing Art following a view, whose pill and links sit at the bottom. The hover test keeps the whole `area`; the press and the card's shown rect read `clip`. The layout editor previews and withholds it through `bar_place` / `bar_withheld`, as the bar.
- **A new Card Position shows the card where it went, at once** (`show_a_new_card_position`, in `sync_bar_host`), from any route, a hand edit of config.toml included. Recorded only while a card sits on a cover and shown only on a change between two recorded values: the settle runs on the shipped settings before the user's load, and a change under the Bar style would raise the bar. `last_box` (`LiftedBox`) counts the position, so a stale hover does not hold the card up in its new place.
- Middle covers the synced lyrics' active line on a Lyrics pane or a cover drawing the lyrics: the owner's choice.

## The card as a pane's panel

- **`PanelKind::NowPlayingCard`** (key `now-playing-card`) is the player bar in another shape: its pane takes the docked bar's place, and a layout holds it or the Player Bar panel, never both (`PanelKind::is_player_bar`, `PlaceError::PlayerBarShown`; ui-layout-bars.md "The player bar as a pane's panel"). With Over the Cover on it keeps the card beside any cover in the layout: nothing is lifted onto a pane's cover while the layout holds it, in either style (`layout_lifts_bar`), or the panes beside it seem to merge with the card as its pane steps aside. A Queue that fills the window still lifts it (ui-cover-card-dock.md).
- Its size, stacking and the band its rows report are ui-cover-card-geometry.md "In a pane".
- **A right press on it opens the pane's menu, under the bar's id** (`card_pane_with_menu`: `ContextMenuId::PlayerBar`), docked too: the rows are ui-layout-panels-menus.md's, without Card Position. Docked it lists Over the Cover (with Auto-Hide while on); in its pane neither, since it stays there (`over_cover_moves_the_player`). Theater Mode's leaves out more (ui-theater.md).

## What the card changes in the lifted bar's behaviour

- **`lifted_bar_rect(now)` is the card's shown rect** (`cover_card_rect`), so the hover hold, the theater icon and the toasts read the card. The stopped-pointer re-test in `tick` reads only the shown part that is also its resting place (`cover_card_rest_shown`), so a card passing over a parked pointer on its way in never claims it. The cover, not the pane around it, brings the card up.
- **A left press on the shown card holds it until the release** (`LiftedBarState::card_pressed`, from the window's press stream, captured or not): a slider captures the moves while it drags, so no hover hold sees them. The release then tests the hover where the drag ended; unfocus and a dock / lift flip release it.
- **The card always names the song**: a song that changes by itself reveals it wherever the strip is drawn (`note_bar_changes`).
- **The theater corner icon and the toasts are judged by the card AT REST**, at the position in force: the icon moves only where the resting card covers its rect (`theater_corner_rise_over_card`: gone while the card is down or leaves no room above it, riding on its top while it shows), and a toast rides on the card only where, at rest, it reaches into `TOAST_BAND` under the toast's span. Judged where it slides, a card passed through the band, carried the toast up, then dropped it.
- **The card draws its own seek bar and song name even while a Seek Bar or Metadata Strip pane draws them**: it is one self-contained object.

## Tests

`src/update/tests/cover_card.rs` (on `bar_over_cover.rs`'s helpers): `mod card` (where it sits, when it shows, its ground's reads, the card pane) and `mod card_menu`. The widget's geometry, steps, stacking and fade in `cover_card/tests.rs`; the frost's recipe in `cover_frost.rs`; the tint's tones and `merge_frost` in `update/cover_card.rs`.
