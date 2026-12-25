---
paths:
  - "src/widgets/cover_card/{keys,geometry,rows,mod,tests}.rs"
---

# The Now Playing card's mode keys

A key for each mode the docked bar has a button for, less Shuffle and Repeat, which have toggles in the card's transport row (`widgets/cover_card/keys.rs` draws them, `geometry.rs` places them). What else the card draws is ui-cover-card-rows.md.

## Which modes have one

- **`CardModeKeys` (`player_bar.rs`, from `Nokkvi::card_mode_keys()`) is the one answer**: `All` with All Mode Keys on (`settings.player_bar_card_mode_keys`, the default), else `AsTheBar { menu, show_active }`, the docked bar's own two settings (`player_bar_menu_modes`, `player_bar_show_active_modes`). `card_mode_keys` lists the keys standing now, `card_mode_rows` the ⋯'s rows, both from `mode_descriptor` in `KEBAB_GROUPS` order; no list of modes or states of the card's own.
- **Seats** (`CardKeys`): a mode that always has a key keeps its place whatever other mode goes on or off (`no_mode_moves_a_key_that_always_stands`); with Show Active, the ones the menu keeps come and go round them. Beside the small cover the always-there ones come first, the first column next to the cover, the second left of it from the fifth key; on the artist's line, which ends at the right, they are the last ones and the others open left of them. In list order there, one mode turned on pushed every key left under the pointer.
- **The menu and the dots follow the settings, never what is on**: a mode kept in the menu keeps its row while it also has a key, so no row leaves from under the pointer that ticks it, and the ⋯ never comes or goes with a mode. `has_modes_menu(room, keys, station)` is the one answer to whether the ⋯ is there: some mode lives in it, or the card is too narrow for Shuffle and Repeat (which do nothing on a station). `close_the_cards_menus_once_it_goes` asks it too: an open menu with no ⋯ held the lifted card up.
- **The dot on the ⋯** (`card_menu_hides_a_lit_mode` → `PlayerModesMenu::bare_badge`): a mode in the menu is on and nothing on the card says so. Never with All Mode Keys on, but for a narrow card's Shuffle and Repeat.
- A mode that does nothing on a station keeps its key, dimmed and inert, where it always has one; one out of the menu only while on is left out.

## Where they stand (`key_spot`)

- **Beside the small cover**, 24 px wide, a column of four as tall as it (24 px each in a wide pane, 32 on the tall rows), where it stands beside rows wide enough to give two columns and still hold the song's stars. Asked for two columns also while one is drawn, with or without stars: nothing a mode or a song changes moves the keys. Otherwise **small on the artist's line** (18 x 16, down to 13 wide before the artist's name is under `ARTIST_FLOOR`, by the most keys the settings can put there, never the ones standing), the stars, the heart, the longship and the ⋯ on the title's line over them. Neither costs the card height or a cover to sit on.
- **One column's room is held with no key in it** while a key can stand by the settings (`CardModeKeys::can_stand`), so the first mode turned on moves nothing; none is held with every mode in the menu and Show Active off, where the card is the card without keys to the pixel, but for the ⋯'s dot.
- **Previous, play and next never move for them** (`Sides`): the keys come off the rows' right end, so the seek bar and the volume give the room, and the transport row's left side is held at the width it has without them. The volume keeps its slider wherever the card without keys has one, down to `VOLUME_MIN` (36 px), and gives up length before the `SIDE_CLEAR` between next and the speaker, which read as a fourth transport button without it; only then that space goes, and the air round the icon (`the_mode_keys_move_no_transport_button_and_keep_the_volume_slider` walks every size). In a tall pane eight keys once left the icon alone.
- **The keys beside the cover are a layer of their own** after the small cover, always there (a `Space` without them), and the small ones a layer over the song row, so none coming or going rebuilds a marquee or ends a drag (`a_volume_drag_outlives_a_step_of_the_card`). The song row wraps its stars and buttons in containers with or without small keys: a container passes for its content in the tree, so one coming and going gives the stars back an older song's state.

## How they look

- Unlit is black over the card's ground (`UNLIT_ON_DARK` / `UNLIT_ON_LIGHT`, by the ink's lightness), a darker shade of it on Tinted, Frosted and Theme alike, with a thin edge. Lit is `accent_fill()` with its own ink, or black or white where that ink is under 4.5:1 on it, as an icon this small needs (`a_lit_key_reads_on_every_theme`; 20 of the 46 shipped palettes, most of them light).
- **A tooltip opens over the small cover** (`tooltip_apart`, past the key at its right), the one place where it hides no star, heart or key; the small keys' opens below them. It says the mode and its state, the menu row's words; UI Sounds is shortened to fit the cover.
- A key takes the left press alone, as the bar's buttons: the wheel sets the volume and a right press opens the card's menu.
- **The wheel over UI Sounds sets the sounds' volume while they are on** (`ModeKey::wheel`: `wheel_sfx_volume`, every other key `wheel_volume`), and its tooltip says so. The docked bar has a second slider for it and the card none, so with the bar gone nothing in the app could set it. UI Sounds Volume in Settings (`general.sfx_volume`, Playback tab) is the way that needs neither: it is there with the key in the menu, and with the bar too narrow for the slider.
