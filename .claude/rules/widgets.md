---
paths:
  - "src/widgets/*.rs"
  - "src/widgets/cover_card/*.rs"
---

# Widgets

Shared widget rules. Area files: `widgets-overlays.md` (menus, modals, EQ), `widgets-chrome.md` (player bar, seek bar), `widgets-nav.md` (nav bars), `widgets-slot-list.md`, `widgets-harbour.md`, `widgets-icons.md` (SVG icons); `theme.md` for colors, `ui-lyrics.md` for the lyrics viewport.

## iced Widget API (iced 0.15 master)

- **A widget becomes an `Element` with `.boxed()`** (the `iced::Widget` trait, imported `as _`); there are no `From`/`.into()` conversions to `Element`. `row!` / `column!` / `stack!` box their items; `container`, `button`, `mouse_area`, `tooltip`, `HoverOverlay` and `OverflowPin` take any widget unboxed. `.map(f)` returns a `Map` widget: `.boxed()` it where an `Element` is expected.
- **`Row` / `Column` / `Stack` are generic over their child type**, fixed by the first `push`. One that mixes child types is declared `Row::<Element<'_, _>>::new()` with `.boxed()` children. A helper that stores its child takes an `Element`; one that hands it straight to an iced builder takes `impl iced::Widget<M> + 'a`.
- **Containers drop only `void()` / `None` children.** A zero-width `Space` stays a child and takes the container's spacing, so "nothing here" is `iced::widget::void()` or a `None`.
- **A `Stack` takes its size from its base layer** (the first child; `push_under` slides children beneath it) and lays every other layer out inside that size, so an invisible spacer pushed first caps what sits above it. A minimum size goes on the widget itself: `.width(Length::Shrink.min(96.0))`.
- **Every text run is shaped Advanced** (iced's `advanced-shaping` feature): ASCII gets kerning and ligatures, and a glyph the font lacks falls back per cluster. Leave `shaping` at the default; a forced `Basic` site draws in a different face from its neighbours under a font missing glyphs.
- **A paragraph a custom widget draws must outlive the frame**: `fill_paragraph` hands the renderer only `paragraph.downgrade()` and text is drawn after `draw` returns, so a paragraph built inside `draw` paints nothing, silently. Shape it in `layout` into the widget's tree state (a `Plain` paragraph) and fill from there; measuring one in `draw` is fine.
- **`align_x` does not place a paragraph**: the renderer draws from the top-left you pass, and a one-row paragraph is laid out at its own width, so `Center` / `Right` on `fill_paragraph` still draw from the left unless the caller offsets the position (the lyrics viewport's `line_x`).
- **A picture iced has not uploaded yet draws nothing**: the renderer uploads an image off-thread the first time it is drawn and frees one neither drawn last frame nor held by an `Allocation`, so a swap between two pictures blanks for a frame unless both are held: `iced::widget::image::allocate(handle)` each, keep the `Allocation`s, and show the new handle once its answer lands. Collect the request (`Task::collect`) so the answer always arrives (iced allocates in the first window only). Pattern: `hold_lyrics_covers`. The one exception: a decoded RGBA handle (`Handle::from_rgba`) under 2 MiB uploads in the frame that draws it (the locked iced's `wgpu/src/image/cache.rs`), so a picture made that way needs no `Allocation`; the Now Playing card's Frosted pictures rely on it and a test pins their size (ui-cover-card-frosted.md).
- **Custom widgets** `impl Meta for X {}` and lay out into the tree: `layout(&mut self, tree, renderer, limits)` sets `tree.size` and each child's `tree.children[i].translation`; child layouts come from `layout.iter(&tree.children)`. A wrapper whose child fills it exactly keeps the child at zero translation and passes its own `Layout` down. `Widget::overlay` gets the `window` size.

## Shared widgets

- **Text inputs**: build every one through `widgets::text_field` (gotchas/view-tree.md "Build every text input through `widgets::text_field`"; test-enforced).
- **Text widths**: every width estimate goes through `text_measure::text_width` / `clamp_lines`, shaped in the face it is drawn in, never a character count times an advance (`ui_font()` is any family the user picks). Answers are cached in a bounded LRU because some callers run from `update`.
- **Marquee text** scrolls on its own only while `set_marquee_motion` is on (the root `view` sets it from the transport) or under the cursor, else it rests at the start and requests no frames. It measures its unconstrained width once per `measure_key`, never per layout (that was a third of the UI thread).
- **`slider_drag.rs`** is the shared drag machinery for the settings, volume and EQ sliders, deliberately Shell-free: each slider keeps its own publish / capture / redraw and its own `State` type.
- **`sizes.rs`** holds only obviously duplicated geometry; one-off literals stay in their widget.
- **`PointerGate::new(child, live)`** hands the pointer to its child only while `live` and inside the gate's bounds; elsewhere the child still gets every event with no cursor (a release still ends a drag) and the gate reports no interaction, so the layers below keep the pointer. While not live it drops the frames the child asks for, as iced's `hover` does for a hidden layer (the slid-away card's marquee redrew the window 60 times a second). A left press its child captured while live keeps the real pointer until the release (its `State`), so a seek or volume drag past the gate's edge follows the hand as on the docked bar (it froze there), also through a hide. A focus loss ends the hold too (a workspace key pressed with the button held sends the release elsewhere, and a held flag gave the hidden card the pointer), and every left press clears it before the press is handed on. Wrap anything `OverflowPin` slides out of sight in one: the pin forwards every event and only its drawing is scissored, so a hidden child would take clicks (the lifted bar, ui-bar-over-cover.md).
- **Scroll into view** by measuring (`scroll_into_view::center_in_scrollable`, an `Operation` over the real laid-out bounds), never by estimated row heights.

## HoverOverlay + native buttons

`HoverOverlay::new(button)` works where a native `button` is needed (`player_control_button`): the hover/press visual fires because `HoverOverlay::update` calls `shell.request_redraw()`. Clickable cells keep the canonical `mouse_area(HoverOverlay(container))` chassis. `wash_enabled(false)` drops the color wash for rows in a foreign palette; `on_accent_surface(true)` swaps it for a neutral over `accent_fill()` surfaces. A widget whose `draw` reads the clock keeps its own frames the same way, a `RedrawRequested` arm calling `shell.request_redraw()` while in motion: the app's display-rate loop is gated (`Nokkvi::frames_wanted`, ui-lyrics.md), so without that arm the animation steps at the 10 Hz tick.
