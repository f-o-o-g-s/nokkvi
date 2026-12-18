---
paths:
  - "src/widgets/{context_menu,checkbox_dropdown,checkbox_glyph,hamburger_menu,player_modes_menu}.rs"
  - "src/widgets/{library_filter_trigger,badge_pip,menu_chrome,menu_constants,menu_dismiss}.rs"
  - "src/widgets/{*_modal,*_picker,text_input_dialog,modal_button,default_playlist_chip}.rs"
  - "src/widgets/eq_*.rs"
  - "src/theme/style.rs"
---

# Widgets: Overlay Menus & Modals

## Single-Active Overlay Menu (`Nokkvi.open_menu`)

Every overlay menu is controlled from root (code-standards.md): `Message::SetOpenMenu(Option<OpenMenu>)` replaces the current menu, so opening one closes any other; `SwitchView` and `WindowResized` close it. The `OpenMenu` variants are doc-commented at the enum. Code that closes or holds menus by surface (window unfocus, Theater Mode's sliding bar, the auto-hide header hold) matches on `OpenMenu::anchor()` → `MenuAnchor::{Header(..), Chrome, Content}`, never a hand list of variants; a new menu gets its anchor in that one exhaustive match. The one exception is the lifted player bar's hold, `Nokkvi::bar_menu_open()`: `MenuAnchor::Chrome` is every bar's, so it is its own exhaustive match over the menus, and a new menu gets an arm there too (ui-bar-over-cover-motion.md).

Dismissal goes through `menu_dismiss::handle_dismiss()`: Escape closes and captures; an outside press closes **without** capturing, so the press still reaches another menu's trigger, whose open arrives after the close (iced dispatches overlays before the widget tree) and wins: click-to-switch. Each overlay keeps its own outside-press predicate (`checkbox_dropdown` matches mouse presses only and exempts its trigger).

## Menu Shadow Halo (`menu_constants.rs`)

An `overlay::Overlay` lays itself out when built (from the trigger bounds + `translation`, clamped into the `window`) and keeps the result. iced runs `Overlay::draw` in the caller's layer, so every menu draws inside `renderer.with_layer(menu_layer_bounds(visible), ..)`: a layer of its own, scissored to the visible rect grown by `MENU_SHADOW_PADDING` so the `MENU_SHADOW` halo survives. Hit testing, quads and hosted layouts use the visible rect. Leaf overlays (`hamburger_menu`, `player_modes_menu`, all `fill_quad`) compute it with `menu_bounds(..)`; child-forwarding overlays (`checkbox_dropdown`, `context_menu`) lay the hosted menu out into a persisted `menu_tree` through `MenuOverlay::new`. `MENU_SHADOW_PADDING` is module-private: new overlays call `menu_layer_bounds`. The `const _: () = assert!` blocks pin the shadow geometry.

## Shared chrome

- **Modal panels** take `theme::modal_frame_style(theme)`, so a tweak lands at one site. The settings font + theme pickers have their own chrome (settings-view.md).
- **Overlay menus** take `menu_chrome` (`fill()`, `border()`, `container_style()`), so the `bg1 + border + ui_radius_md + MENU_SHADOW` recipe lives at one site. Dividers use `MENU_SEPARATOR_*` and, like the padding, capture a press and pick nothing.
- **Modal header icon buttons** are `modal_button::modal_icon_button`, the `mouse_area(HoverOverlay(container(svg)))` chassis.
- **Menu check boxes** come from `checkbox_glyph` (`element()` for composed rows, `draw()` for `fill_quad` menus); the slot-list multi-select boxes and the dialog's native checkbox are deliberately other families.
- **Searchable root pickers** build on `picker_modal.rs`: `PickerList<T>` (`refilter(keep)` keeps the centred entry centred while it still passes) and `picker_modal(PickerChrome, &list, render_row)`.
- **Which way a menu opens**: the modes menu (`PlayerModesMenu`, the bar's kebab and the card's ⋯) opens above its trigger and falls back below only at the window's top; `prefer_below(true)` turns that round (the Now Playing card at the top of its cover sets it, ui-cover-card-rows.md). The hamburger menu opens below first; the right-click menus open down at the press and shift into the window.
- **`pick_list`** takes the app font explicitly (`.font(theme::ui_font())`), or it draws in iced's default.

## Widget contracts

- **Context menus** (`context_menu.rs`): what an entry does is `views/row_menu.rs`, and every entry list is groups joined by `join_groups` (ui-views.md "Context Menus & Toasts"). `INSTANT_MIX_ICON` / `INSTANT_MIX_LABEL` / `TOP_SONGS_ICON` are the one definition of those rows. `PanelMenuEntry` is the entry vocabulary of the large-artwork-panel menus, wrapped in `context_menu` only when non-empty. `wrap_strip_context_menu` returns the bare strip while radio is active. **A context menu taller than the window fits inside it and scrolls**: `MenuOverlay::new` lays the menu out against the window's 5 px inset, and `build_menu_element` puts the rows in a scrollable with a 3 px scrollbar over their right padding, drawn only while the rows overflow, so a menu that fits lays out exactly as the bare rows (`tests::fit`, on the software renderer). A click inside closes the menu on its release, except the scrollbar's: a press the content took whose release it did not take (`State::press_taken`; a row's button takes both, a title, a divider or the padding neither) leaves it open, or a drag of the scroller closed the menu it scrolled. Laid out against the whole window, the player bar's menu ran past a 712 px window's bottom edge and lost Reset to Defaults. The checkbox dropdown, the hamburger menu and the modes menu (the bar's kebab, the card's ⋯) have overlays of their own and do not scroll.
- **Checkbox dropdown** hosts two row families: checkbox rows (stay open, multi-toggle) and `action_dropdown` rows (close on click: `on_open_change(None)` on select).
- **Hamburger menu**: `MenuAction` is canonical for `label()`; `GROUPS` / `GROUPS_WITH_TRAY` hold the order and dividers, and `rows()` / `dividers()` feed the drawing, height and hit test, so a new entry is one variant plus its place in each list. It opens below its trigger, or above when there is no room below (the player bar).
- **Text input dialog**: the primary button's label and red come from `submit_label()` / `is_destructive()`, exhaustive over `TextInputDialogAction`, so only deletes are red. The add-conflict confirm submits back through `append_songs_to_playlist_task` with a `DuplicatePolicy`, so the duplicate check runs again at add time (gotchas/async-state.md "One add per playlist at a time"). A conflict that arrives while a root modal is open only toasts: dialogs draw over every modal, so its primary button would sit where the user was about to click.
- **EQ slider** fires `on_change` per visible step and `on_commit` once the value settles; the owner saves on the commit.
- **EQ curve** (`eq_curve.rs`) is a `canvas::Program` with three caches keyed on bands, selection, dimming, theme generation, font and radius: anything new that changes the drawing joins a key.
- **EQ modal** state is `Nokkvi.eq_modal: EqModalState`, a sibling struct so it doesn't drift `WindowState`; the view takes one borrowing `EqModalViewData`.
