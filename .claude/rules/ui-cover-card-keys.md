---
paths:
  - "src/widgets/cover_card/{keys,geometry,rows,mod,tests}.rs"
---

# The Now Playing card's mode keys

A key for each mode the docked bar has a button for, less Shuffle and Repeat, which have toggles in the card's transport row (`widgets/cover_card/keys.rs` draws them, `geometry.rs` places them). What else the card draws is ui-cover-card-rows.md.

## Which modes have one

- **Card Mode Keys (`settings.player_bar_card_keys`, `CoverCardKeys`: `All`, the default, `OnlyActive`, `None`) is the one answer**: the docked bar's settings (`player_bar_menu_modes`, `player_bar_show_active_modes`) have no say, as no layout shows the two at once. `card_mode_keys` lists the keys standing now, `card_mode_rows` the ⋯'s rows, both from `mode_descriptor` in `KEBAB_GROUPS` order; no list of modes or states of the card's own.
- **With Only Active the keys stand still under the pointer** (`HeldKeys`, `Nokkvi.card_hold`, kept by `hold_the_cards_keys` at every settle): a mode switched off keeps its key, unlit, until the pointer leaves, so a second press in the same spot is on the same mode; a new one takes the next free seat and moves none. What ends the hold:
  - the pointer leaving **the card**, not the keys: closing as it left them for the heart slid the heart from under it. A drag begun on the card holds them to its release (or unfocus), a menu hanging from it until it closes (`CardHold::pressed`, `bar_menu_open`).
  - a card that unmounts, which sends no leave: the hold is dropped at a settle without a card, a card lifted onto a cover or put back (from its pane to the dock it is the same card and the hold stays: ui-cover-card-dock.md) and the window closing to the tray. Another `CardRoom` seats the keys anew.
  - a finger never leaves: its keys settle at the next touch off the card.
- **The menu and the dots follow the setting, never what is on**: with Only Active or None the ⋯ lists every mode, one with a key too, so no row leaves from under the pointer that ticks it and the ⋯ never comes or goes with a mode. `has_modes_menu(room, keys, station)` is the one answer to whether the ⋯ is there; `close_the_cards_menus_once_it_goes` asks it too (an open menu with no ⋯ held the lifted card up).
- **The dot on the ⋯** (`card_menu_hides_a_lit_mode` → `PlayerModesMenu::bare_badge`): a mode in the menu is on and nothing on the card says so. Only with None, but for a narrow card's Shuffle and Repeat.
- **The short card's one line has no room for a key** (`CardRoom::mode_keys` answers None there, whatever the setting; in columns the setting is back in force). Ask `room.mode_keys(set)`, never the setting, for what the card draws.
- A mode that does nothing on a station keeps its key with All, dimmed and inert; Only Active leaves it out.

## Where they stand (`key_spot`)

- **Beside the small cover** in columns, where the rows can give two columns and still hold the song's stars; **on the wide card one row over the volume** (`KeySpot::Row`); otherwise **small on the artist's line**. No spot costs the card height or a cover to sit on. The spot and the keys' size are decided by the most keys the setting can put there, never the ones standing: nothing a mode or a song changes moves the keys.
- **One column's room is held with no key in it** while a key can stand by the setting (`CoverCardKeys::can_stand`), so the first mode turned on moves nothing; with None the card is the card without keys to the pixel, but for the ⋯'s dot.
- **Previous, play and next never move for them** (`Seats::in_rows`, `Volume`): the keys come off the rows' right end. The volume keeps its slider wherever the card without keys has one, down to `VOLUME_MIN`, and gives up length before the `SIDE_CLEAR` between next and the speaker (`the_mode_keys_move_no_transport_button_and_keep_the_volume_slider` walks every size).
- **The keys beside the cover are a layer of their own**, and the small ones a part of the controls, both always there (a `Space` without keys), so none coming or going rebuilds a marquee or ends a drag (`a_volume_drag_outlives_a_step_of_the_card`).

## How they look

- Unlit is black over the card's ground on every surface; lit is `accent_fill()` with its own ink, or black or white where that ink is too faint on it for an icon this small (`a_lit_key_reads_on_every_theme`; 20 of the 46 shipped palettes).
- **A tooltip opens where it hides no star, heart or key**: over the small cover for the keys beside it (`tooltip_wrapped`; UI Sounds is shortened to fit), below the small keys, above the wide row. It says the mode and its state in the menu row's words.
- **Bit-Perfect's key says whether it holds** (`ModeKey::output`, `OutputStatus`): its tooltip adds the strip's sentence, or the badge alone over the small cover. While the sound is resampled all the same, the lit key wears a dot in its icon's ink (`fault_dot`; an accent pip is lost on the accent fill).
- A key takes the left press alone, as the bar's buttons: the wheel sets the volume and a right press opens the card's menu. **The wheel over UI Sounds sets the sounds' volume while they are on** (`ModeKey::wheel`: `wheel_sfx_volume`), and its tooltip says so: the docked bar has a second slider for it and the card none. UI Sounds Volume in Settings (`general.sfx_volume`) needs neither.
