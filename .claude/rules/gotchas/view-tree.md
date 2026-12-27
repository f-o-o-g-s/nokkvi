---
paths:
  - "src/views/**"
  - "src/widgets/**"
  - "src/app_view.rs"
---

# Gotchas: Widget Tree & Focus

- **Widget tree stability** (CLAUDE.md "Render output"): the same holds for any wrapper on the path to a text input. A view-header cell whose divider can flip between renders goes through `divided_header_cell` (the divider collapses to zero width), or a search-driven count label hides its cell mid-type and blurs the field (`search_input_survives_the_count_cell_hiding`).
- **Search input ID collisions**: each view needs a unique search input ID constant. The id is also what keeps the keyboard with its field: iced hands a widget the state of whatever stood in its place, so a view switch gave the next view's search the last one's focus (a play from the Albums search, and Space was typed into the Queue's). `text_field` starts afresh when its id is another (`no_view_switch_leaves_a_search_field_with_the_keyboard`).
- **Focus a text input through `widgets::focus_text_input`** (Tab: `focus_adjacent_text_input`): iced's `operation::focus` leaves the caret where the input's state has it, which is the front for an input the view rebuilt with text in it, so `/` and then typing landed before the query. `text_inputs_take_focus_with_the_caret_at_the_end` fails on a bare focus call anywhere else.
- **A name dialog takes the keyboard by itself** (`focus_opened_dialog`, after every message): every `open_*` of `TextInputDialogState` sets `just_opened` through `reset_fields`, and the root `update` then focuses the first field, or for a confirmation takes the keyboard off the search behind it. An opener returns no focus task of its own.
- **`Length::Fill` stripe in an unconstrained Row**: `container(Space).height(Fill)` in a row without an explicit height expands to fill the column. Set `height(Shrink)` on the wrapper row.
- **`Stack` diffs by position**: keep a stack whose layers come and go at a fixed layer count (`Space::new()` placeholders; `Stack::push` drops `void()` / `None` children), as the theater `Stack`, the modal layers and `home_view`'s lifted-bar layer do. A `Column` spacer cannot translate a `Fixed`-height child (the child is squashed, and `pin` squashes too): use `OverflowPin`. Never give a moving element's `mouse_area` an `on_move`: it publishes whenever the BOUNDS change under a parked cursor, and a per-frame slide then loops iced's redraw ("3 consecutive RedrawRequested events produced invalidation").
- **Build every text input through `widgets::text_field`** (`src/widgets/text_field.rs`; `text_field(placeholder, value, font, |input| ...)`, the closure sets everything but the font): a bare iced `text_input` draws a value the app sets while it stays mounted, and everything typed after it, in the system sans-serif. The module doc holds the cause and the fix, and `every_text_input_is_a_text_field` fails on a bare one. Not covered: the input inside iced's `combo_box` (the Save Queue dialog). An outside value leaves the caret at its old index, so a handler that replaces a focused field's text and wants typing to continue re-focuses the field (`focus_text_input*` puts the caret at the end; the EQ table's nudge does).
