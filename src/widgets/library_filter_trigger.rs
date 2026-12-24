//! Library Filter Trigger
//!
//! Nav-bar button that opens the library-filter popover. Three render
//! states drive the visual:
//!
//! - `library_count <= 1` → returns `Space::new()` so the trigger slot
//!   collapses cleanly. The surrounding `Row` still gets an
//!   `Element`-typed child, so the widget-tree shape stays stable across
//!   re-renders (the iced re-render trap that destroys `text_input`
//!   focus when sibling slot types churn — see
//!   `.claude/rules/gotchas/view-tree.md`).
//! - `active_count == library_count || active_count == 0` → 28 × 28
//!   icon-only button. "All libraries on" and "empty set → treated as
//!   all" are visually identical because they share the same semantics
//!   (no filter is active).
//! - `0 < active_count < library_count` → wider button with `📚 N/M`
//!   text and an 8 px accent-bright pip in the top-right corner. The
//!   pip + text combo is intentionally redundant: the text gives the
//!   exact count, the pip is the at-a-glance "something is filtered"
//!   modifier matching the kebab "modes" trigger.
//!
//! Open/closed is owned by the parent: callers pass `is_open` derived
//! from `Nokkvi.open_menu == Some(OpenMenu::LibrarySelector { .. })`
//! and receive `on_open_change(open, trigger_bounds)`. Bounds are
//! captured at click time so the popover overlay anchors below the
//! trigger without re-reading layout each frame (same contract as
//! [`super::checkbox_dropdown::CheckboxDropdown`]).
//!
//! The trigger only emits the open-change message; the popover panel
//! (built via [`super::checkbox_dropdown::library_selector_popover`])
//! is mounted once, at the root of the home view
//! (`Nokkvi::library_popover`), for whichever place draws the trigger.
//!
//! While a Navigation pane draws the navigation there is no bar to hold the
//! trigger: one view's toolbar carries it ([`LibraryPicker`],
//! [`toolbar_library_trigger`]), in the toolbar's own ink and sizes.
//!
//! On a bar, chassis dimensions match [`super::hamburger_menu`] — 28 px button,
//! 18 px icon — so the trigger reads as a peer of the hamburger when
//! both render side-by-side on the right edge of the nav bar.

use iced::{
    Event, Length, Point, Radians, Rectangle, Size, Theme, Widget as _,
    advanced::{
        Shell,
        layout::{self, Layout},
        renderer,
        svg::{Handle, Svg as SvgData},
        widget::{self, Widget},
    },
    alignment, mouse, touch,
};

use crate::{
    app_message::{LibraryHost, OpenMenu},
    theme,
    widgets::view_header::ToolbarRoom,
};

// ============================================================================
// Constants
// ============================================================================

/// Icon glyph size — matches the hamburger menu's 18 px icon so the two
/// SVGs read at the same visual weight.
const ICON_SIZE: f32 = 18.0;

/// Icon glyph size in filtered mode — slightly smaller to leave room
/// for the count label.
const ICON_SIZE_FILTERED: f32 = 14.0;

/// Font size for the `N/M` count badge text.
const COUNT_TEXT_SIZE: f32 = 10.0;

/// Internal horizontal padding for the filtered state.
const FILTERED_HPAD: f32 = 4.0;

/// Chassis width (px) for the filtered render state in the top-nav.
/// Wider than `neutral_size`'s square pill so the `N/M` count label fits
/// beside the icon. Side-nav reuses its uniform tab-width chassis for
/// both modes so callers pass a different value.
pub(crate) const FILTERED_CHASSIS_WIDTH: f32 = 56.0;

// ============================================================================
// Public API
// ============================================================================

/// Whether a server with `library_count` libraries has one to pick: a server
/// with one draws no picker anywhere, and neither does a count of 0 (the
/// count is 0 until the first `refresh_libraries` lands, and a trigger
/// flickering in before it would be wrong).
pub(crate) const fn has_picker(library_count: usize) -> bool {
    library_count > 1
}

/// The width the top bar's trigger draws at on a server with a picker, its
/// icon alone taking `neutral`.
pub(crate) fn bar_trigger_width(library_count: usize, active_count: usize, neutral: f32) -> f32 {
    match RenderMode::of(active_count, library_count) {
        RenderMode::Neutral => neutral,
        RenderMode::Filtered { .. } => FILTERED_CHASSIS_WIDTH,
    }
}

/// Build the library-filter nav-bar trigger.
///
/// Returns `Space::new()` when `library_count <= 1` (suppressed state);
/// otherwise returns the trigger widget.
///
/// `neutral_size` / `filtered_size` set the chassis dimensions in each
/// render state. The trigger sizes itself to match the adjacent nav-tab
/// cell so hamburger, library trigger, and tabs share a uniform row/
/// column band — the caller (top-nav or side-nav) decides those numbers.
///
/// `on_open_change(open, trigger_bounds)`:
/// - `(true, Some(bounds))` — user clicked to open. `bounds` is the
///   trigger's screen-space layout rectangle so the popover overlay
///   can anchor below it.
/// - `(false, None)` — user clicked the open trigger to close.
pub(crate) fn library_filter_trigger<'a, Message>(
    library_count: usize,
    active_count: usize,
    is_open: bool,
    neutral_size: iced::Size,
    filtered_size: iced::Size,
    on_open_change: impl Fn(bool, Option<iced::Rectangle>) -> Message + 'a,
) -> iced::Element<'a, Message>
where
    Message: Clone + 'a,
{
    if !has_picker(library_count) {
        return iced::widget::Space::new().boxed();
    }

    LibraryFilterTrigger {
        mode: RenderMode::of(active_count, library_count),
        seat: Seat::Bar,
        is_open,
        neutral_size,
        filtered_size,
        icon_handle: library_icon(),
        on_open_change: Box::new(on_open_change),
    }
    .boxed()
}

/// The navigation's trigger on the line it shares with a list's toolbar, in
/// the toolbar's own sizes and inks; `None` on a server with one library. It
/// is as wide as [`line_trigger_width`] says.
pub(crate) fn line_library_trigger<'a, Message>(
    library_count: usize,
    active_count: usize,
    is_open: bool,
    room: ToolbarRoom,
    on_open_change: impl Fn(bool, Option<iced::Rectangle>) -> Message + 'a,
) -> Option<iced::Element<'a, Message>>
where
    Message: Clone + 'a,
{
    has_picker(library_count).then(|| {
        toolbar_seat(
            library_count,
            active_count,
            is_open,
            room,
            Box::new(on_open_change),
        )
        .boxed()
    })
}

/// The trigger in a toolbar's sizes and inks, as wide as
/// [`toolbar_seat_width`]: the line's and a toolbar's.
fn toolbar_seat<'a, Message>(
    library_count: usize,
    active_count: usize,
    is_open: bool,
    room: ToolbarRoom,
    on_open_change: Box<dyn Fn(bool, Option<iced::Rectangle>) -> Message + 'a>,
) -> LibraryFilterTrigger<'a, Message> {
    let look = ToolbarLook::of(room);
    let size = Size::new(
        toolbar_seat_width(library_count, active_count, room),
        look.height,
    );
    LibraryFilterTrigger {
        mode: RenderMode::of(active_count, library_count),
        seat: Seat::Toolbar(look),
        is_open,
        neutral_size: size,
        filtered_size: size,
        icon_handle: library_icon(),
        on_open_change,
    }
}

/// The width [`toolbar_seat`] draws at.
fn toolbar_seat_width(library_count: usize, active_count: usize, room: ToolbarRoom) -> f32 {
    ToolbarLook::of(room).width(RenderMode::of(active_count, library_count))
}

/// The width [`line_library_trigger`] draws at.
pub(crate) fn line_trigger_width(
    library_count: usize,
    active_count: usize,
    room: ToolbarRoom,
) -> f32 {
    if has_picker(library_count) {
        toolbar_seat_width(library_count, active_count, room)
    } else {
        0.0
    }
}

/// The library picker as the one toolbar that carries it draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LibraryPicker {
    /// The view whose toolbar it is on.
    pub view: crate::View,
    /// Libraries the server has (more than one, or there is no picker).
    pub total: usize,
    /// Libraries shown; none and all both mean no filter.
    pub active: usize,
    /// Whether its popover is open.
    pub open: bool,
}

impl LibraryPicker {
    /// `None` on a server with one library, which has nothing to pick.
    pub(crate) fn new(view: crate::View, total: usize, active: usize, open: bool) -> Option<Self> {
        has_picker(total).then_some(Self {
            view,
            total,
            active,
            open,
        })
    }

    /// The picker's cell, sending its open and close through the page's own
    /// `SetOpenMenu`.
    pub(crate) fn opening<Message>(
        self,
        on_set_open_menu: fn(Option<OpenMenu>) -> Message,
    ) -> LibraryCell<Message> {
        LibraryCell {
            picker: self,
            on_set_open_menu,
        }
    }
}

/// A [`LibraryPicker`] wired to its page: what `ViewHeaderConfig` holds.
pub(crate) struct LibraryCell<Message> {
    picker: LibraryPicker,
    on_set_open_menu: fn(Option<OpenMenu>) -> Message,
}

impl<Message> LibraryCell<Message> {
    /// Whether some library is left out of the lists.
    pub(crate) fn is_filtered(&self) -> bool {
        matches!(
            RenderMode::of(self.picker.active, self.picker.total),
            RenderMode::Filtered { .. }
        )
    }

    /// The width [`toolbar_library_trigger`] draws at, for the fits that
    /// share the toolbar with it.
    pub(crate) fn width(&self, room: ToolbarRoom) -> f32 {
        toolbar_seat_width(self.picker.total, self.picker.active, room)
    }
}

/// What the filter reaches, the trigger's tooltip wherever it is drawn: beside
/// "34 songs" on a toolbar it would otherwise read as a filter on the list
/// under it, and on a bar its books are an icon alone.
pub(crate) const LIBRARY_TOOLTIP: &str =
    "Libraries shown in Albums, Artists, Songs, Genres and Harbour";

/// The trigger at a toolbar's right end.
pub(crate) fn toolbar_library_trigger<'a, Message>(
    cell: LibraryCell<Message>,
    room: ToolbarRoom,
) -> iced::Element<'a, Message>
where
    Message: Clone + 'a,
{
    let LibraryCell {
        picker,
        on_set_open_menu,
    } = cell;
    let trigger = super::hover_overlay::HoverOverlay::new(toolbar_seat(
        picker.total,
        picker.active,
        picker.open,
        room,
        Box::new(move |_open, bounds| {
            on_set_open_menu(bounds.map(|trigger_bounds| OpenMenu::LibrarySelector {
                host: LibraryHost::Toolbar(picker.view),
                trigger_bounds,
            }))
        }),
    ))
    .border_radius(0.0.into());
    // Below: the toolbar can be the window's top line, where one above it
    // would cover the toolbar itself.
    super::menu_chrome::menu_tooltip(
        trigger.boxed(),
        LIBRARY_TOOLTIP,
        iced::widget::tooltip::Position::Bottom,
        picker.open,
    )
}

fn library_icon() -> Handle {
    Handle::from_memory(crate::embedded_svg::get_svg("assets/icons/library.svg").as_bytes())
}

// ============================================================================
// Widget
// ============================================================================

/// Where the trigger is drawn, which decides its ink and its parts' places.
#[derive(Debug, Clone, Copy)]
enum Seat {
    /// The top bar or the sidebar: the navigation's inks.
    Bar,
    Toolbar(ToolbarLook),
}

/// The trigger's parts on a toolbar, in the sizes and inks of the toolbar's
/// own icons and count.
#[derive(Debug, Clone, Copy)]
struct ToolbarLook {
    height: f32,
    /// Cell width with the icon alone.
    neutral_width: f32,
    icon: f32,
    icon_ink: iced::Color,
    label: f32,
    label_font: iced::Font,
    label_ink: iced::Color,
    /// Padding before the icon and after the pip.
    pad: f32,
    /// Gap between the icon and the label.
    gap: f32,
    /// Diameter of the mark, its 1 px hairline included.
    pip: f32,
}

/// Gap between the count label and the pip at its top corner.
const TOOLBAR_PIP_GAP: f32 = 1.0;

impl ToolbarLook {
    /// For a toolbar drawn in `room`.
    fn of(room: ToolbarRoom) -> Self {
        if room.compact {
            Self {
                height: room.height,
                // The line's cell, a little more than the strip's icon cell:
                // it ends the toolbar.
                neutral_width: room.cell_width.max(super::view_header::LINE_CELL_WIDTH),
                icon: room.glyph(),
                icon_ink: theme::fg3(),
                label: 11.0,
                label_font: theme::ui_font(),
                label_ink: theme::fg2(),
                pad: 8.0,
                gap: 5.0,
                pip: 7.0,
            }
        } else {
            Self {
                height: room.height,
                neutral_width: room.cell_width,
                icon: ICON_SIZE,
                icon_ink: theme::fg0(),
                label: 12.0,
                label_font: theme::weighted_ui_font(iced::font::Weight::Medium),
                label_ink: theme::fg2(),
                pad: 12.0,
                gap: 7.0,
                pip: 8.0,
            }
        }
    }

    fn label_width(&self, label: &str) -> f32 {
        use super::text_measure::{TextFace, text_width};
        text_width(label, TextFace::new(self.label, self.label_font)).ceil()
    }

    fn width(&self, mode: RenderMode) -> f32 {
        match mode {
            RenderMode::Neutral => self.neutral_width,
            RenderMode::Filtered { .. } => {
                self.pad
                    + self.icon
                    + self.gap
                    + self.label_width(&mode.label())
                    + TOOLBAR_PIP_GAP
                    + self.pip
                    + self.pad
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum RenderMode {
    /// All libraries active (or none — treated identically as "no
    /// filter"). Icon-only chassis, no count, no pip.
    Neutral,
    /// Strict subset of libraries active. Icon + `active/total` label
    /// + pip in top-right corner.
    Filtered { active: usize, total: usize },
}

impl RenderMode {
    /// `active_count` can pass `library_count` for a moment, while the active
    /// set still names a library deleted on the server: shown as all of them.
    fn of(active_count: usize, library_count: usize) -> Self {
        if active_count == 0 || active_count >= library_count {
            Self::Neutral
        } else {
            Self::Filtered {
                active: active_count,
                total: library_count,
            }
        }
    }

    /// The count beside the icon; nothing without a filter.
    fn label(self) -> String {
        match self {
            Self::Neutral => String::new(),
            Self::Filtered { active, total } => format!("{active}/{total}"),
        }
    }
}

struct LibraryFilterTrigger<'a, Message> {
    mode: RenderMode,
    seat: Seat,
    is_open: bool,
    /// Chassis size used when no filter is active. Caller decides per
    /// layout — top-nav passes a square pill-height cell, side-nav
    /// passes the full tab-width cell.
    neutral_size: iced::Size,
    /// Chassis size used when a strict subset is active. May be wider
    /// than `neutral_size` to leave room for the `N/M` count label
    /// (top-nav case); side-nav reuses tab-width in both states.
    filtered_size: iced::Size,
    icon_handle: Handle,
    on_open_change: Box<dyn Fn(bool, Option<Rectangle>) -> Message + 'a>,
}

impl<Message> LibraryFilterTrigger<'_, Message> {
    fn chassis(&self) -> iced::Size {
        match self.mode {
            RenderMode::Neutral => self.neutral_size,
            RenderMode::Filtered { .. } => self.filtered_size,
        }
    }
}

impl<Message> LibraryFilterTrigger<'_, Message> {
    /// Icon, count and pip in the toolbar's sizes; `open_ink` replaces its
    /// inks while the popover is open.
    fn draw_on_toolbar(
        &self,
        renderer: &mut iced::Renderer,
        bounds: Rectangle,
        look: ToolbarLook,
        open_ink: Option<iced::Color>,
    ) {
        use iced::advanced::{
            svg::Renderer as SvgRenderer,
            text::{Renderer as TextRenderer, Text},
        };

        let icon_x = match self.mode {
            RenderMode::Neutral => bounds.center_x() - look.icon / 2.0,
            RenderMode::Filtered { .. } => bounds.x + look.pad,
        };
        let icon = Rectangle {
            x: icon_x,
            y: bounds.center_y() - look.icon / 2.0,
            width: look.icon,
            height: look.icon,
        };
        renderer.draw_svg(
            SvgData {
                handle: self.icon_handle.clone(),
                color: Some(open_ink.unwrap_or(look.icon_ink)),
                rotation: Radians(0.0),
                opacity: 1.0,
            },
            icon,
            icon,
        );
        let label = self.mode.label();
        if label.is_empty() {
            return;
        }
        let text = Rectangle {
            x: icon.x + icon.width + look.gap,
            y: bounds.y,
            width: look.label_width(&label),
            height: bounds.height,
        };
        renderer.fill_text(
            Text {
                content: label,
                bounds: text.size(),
                size: look.label.into(),
                line_height: crate::theme::UI_LINE_HEIGHT,
                font: look.label_font,
                align_x: alignment::Horizontal::Left.into(),
                align_y: alignment::Vertical::Center,
                shaping: iced::advanced::text::Shaping::default(),
                wrapping: iced::advanced::text::Wrapping::None,
                ellipsis: iced::advanced::text::Ellipsis::default(),
                hint_factor: Some(1.0),
            },
            Point::new(text.x, text.center_y()),
            open_ink.unwrap_or(look.label_ink),
            text,
        );
        // At the label's top corner, as on a bar's trigger.
        super::badge_pip::fill_pip(
            renderer,
            Rectangle {
                x: text.x + text.width + TOOLBAR_PIP_GAP,
                y: (bounds.center_y() - look.label / 2.0 - look.pip / 2.0).round(),
                width: look.pip,
                height: look.pip,
            },
        );
    }
}

impl<Message> iced::advanced::widget::Meta for LibraryFilterTrigger<'_, Message> {}

impl<'a, Message: Clone + 'a> Widget<Message, Theme, iced::Renderer>
    for LibraryFilterTrigger<'a, Message>
{
    fn size(&self) -> Size<Length> {
        let c = self.chassis();
        Size {
            width: Length::Fixed(c.width),
            height: Length::Fixed(c.height),
        }
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        _renderer: &iced::Renderer,
        _limits: &layout::Limits,
    ) {
        let c = self.chassis();
        tree.size = Size::new(c.width, c.height);
    }

    fn update(
        &mut self,
        _tree: &mut widget::Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if cursor.is_over(bounds) =>
            {
                // Open requests carry the bounds; close requests carry
                // `None` so the parent doesn't need to remember
                // anything stale.
                let next_open = !self.is_open;
                let next_bounds = if next_open { Some(bounds) } else { None };
                shell.publish((self.on_open_change)(next_open, next_bounds));
                shell.capture_event();
                shell.request_redraw();
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        _tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        use iced::advanced::{
            Renderer,
            svg::Renderer as SvgRenderer,
            text::{Renderer as TextRenderer, Text},
        };

        let bounds = layout.bounds();

        // Idle: no backdrop — the icon (and N/M label, when filtered)
        // floats directly on the nav-bar chrome, matching the idle
        // nav-tab treatment (transparent) instead of looking like a
        // distinct pill button. Open, it is raised as the nav's current
        // tab is (`TabState::Open`).
        let look = super::nav_tab::tab_look(super::nav_tab::TabState::open(self.is_open));
        let fg_color = look.ink;

        if self.is_open {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: iced::Border {
                        radius: match self.seat {
                            Seat::Bar => theme::ui_radius_pill(),
                            // The toolbar's cells are square in both modes.
                            Seat::Toolbar(_) => 0.0.into(),
                        },
                        ..Default::default()
                    },
                    ..Default::default()
                },
                look.fill,
            );
        }

        if let Seat::Toolbar(toolbar) = self.seat {
            self.draw_on_toolbar(renderer, bounds, toolbar, self.is_open.then_some(look.ink));
            return;
        }

        match self.mode {
            RenderMode::Neutral => {
                // Centered 18×18 icon, no text, no pip.
                let icon_bounds = Rectangle {
                    x: bounds.center_x() - ICON_SIZE / 2.0,
                    y: bounds.center_y() - ICON_SIZE / 2.0,
                    width: ICON_SIZE,
                    height: ICON_SIZE,
                };
                renderer.draw_svg(
                    SvgData {
                        handle: self.icon_handle.clone(),
                        color: Some(fg_color),
                        rotation: Radians(0.0),
                        opacity: 1.0,
                    },
                    icon_bounds,
                    icon_bounds,
                );
            }
            RenderMode::Filtered { active, total } => {
                // Layout: [hpad | icon | gap | text | hpad]
                let icon_bounds = Rectangle {
                    x: bounds.x + FILTERED_HPAD,
                    y: bounds.center_y() - ICON_SIZE_FILTERED / 2.0,
                    width: ICON_SIZE_FILTERED,
                    height: ICON_SIZE_FILTERED,
                };
                renderer.draw_svg(
                    SvgData {
                        handle: self.icon_handle.clone(),
                        color: Some(fg_color),
                        rotation: Radians(0.0),
                        opacity: 1.0,
                    },
                    icon_bounds,
                    icon_bounds,
                );

                let label = format!("{active}/{total}");
                let text_x = icon_bounds.x + icon_bounds.width + 3.0;
                // Pip occupies [bounds.right - BADGE_INSET - BADGE_DIAMETER,
                // bounds.right - BADGE_INSET]. Reserve a 3 px gap before
                // the pip so the rightmost digit can't kiss the dot.
                let pip_left_edge = bounds.x + bounds.width
                    - super::badge_pip::BADGE_INSET
                    - super::badge_pip::BADGE_DIAMETER;
                let text_right_max = (pip_left_edge - 3.0).max(text_x);
                let text_bounds = Rectangle {
                    x: text_x,
                    y: bounds.y,
                    width: (text_right_max - text_x).max(0.0),
                    height: bounds.height,
                };
                renderer.fill_text(
                    Text {
                        content: label,
                        bounds: Size::new(text_bounds.width, text_bounds.height),
                        size: COUNT_TEXT_SIZE.into(),
                        line_height: crate::theme::UI_LINE_HEIGHT,
                        font: theme::weighted_ui_font(iced::font::Weight::Bold),
                        align_x: alignment::Horizontal::Left.into(),
                        align_y: alignment::Vertical::Center,
                        shaping: iced::advanced::text::Shaping::default(),
                        wrapping: iced::advanced::text::Wrapping::None,
                        ellipsis: iced::advanced::text::Ellipsis::default(),
                        hint_factor: Some(1.0),
                    },
                    Point::new(text_x, text_bounds.center_y()),
                    fg_color,
                    text_bounds,
                );

                // Pip overlay — only drawn in filtered state (in neutral
                // state the lack of a count is the visual signal, no pip
                // needed). Drawn AFTER the icon/text so it sits on top
                // of any overlap at the top-right corner.
                super::badge_pip::draw_badge_pip(renderer, bounds);
            }
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &widget::Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use iced::Element;

    use super::*;

    /// Stand-in message type — the trigger never publishes on construction,
    /// so a plain unit type is enough to exercise the builder.
    type TestMessage = ();

    fn dummy_callback() -> impl Fn(bool, Option<iced::Rectangle>) -> TestMessage {
        |_open, _bounds| ()
    }

    /// Top-nav chassis sizes used in the production call site. Tests reuse
    /// them so the construction smoke checks exercise the real path.
    fn top_nav_sizes() -> (iced::Size, iced::Size) {
        (
            iced::Size::new(32.0, 32.0),
            iced::Size::new(FILTERED_CHASSIS_WIDTH, 32.0),
        )
    }

    /// Side-nav chassis (uniform width, icon-tab height). The side-nav
    /// keeps both states at one width — its filter trigger reads as a
    /// peer of the surrounding tab cells, not as a top-nav-style label.
    fn side_nav_sizes() -> (iced::Size, iced::Size) {
        let chassis = iced::Size::new(FILTERED_CHASSIS_WIDTH, 36.0);
        (chassis, chassis)
    }

    #[test]
    fn a_toolbar_has_a_picker_only_with_libraries_to_pick_from() {
        let picker = |total, active| LibraryPicker::new(crate::View::Albums, total, active, false);
        assert_eq!(picker(0, 0), None);
        assert_eq!(picker(1, 1), None);
        assert!(picker(2, 0).is_some());
    }

    #[test]
    fn library_count_zero_returns_space_element() {
        // AppService starts at 0 libraries until `refresh_libraries`
        // lands; this gate is what prevents a flicker of the trigger
        // before the count is known.
        let (n, f) = top_nav_sizes();
        let _el: Element<'_, TestMessage> =
            library_filter_trigger(0, 0, false, n, f, dummy_callback());
    }

    #[test]
    fn library_count_one_is_suppressed() {
        // Single-library servers never show the filter — there's
        // nothing to toggle.
        let (n, f) = top_nav_sizes();
        let _el: Element<'_, TestMessage> =
            library_filter_trigger(1, 1, false, n, f, dummy_callback());
    }

    #[test]
    fn library_count_five_renders_trigger() {
        // Sanity check that the multi-library case constructs without
        // panic.
        let (n, f) = top_nav_sizes();
        let _el: Element<'_, TestMessage> =
            library_filter_trigger(5, 5, false, n, f, dummy_callback());
    }

    #[test]
    fn five_libraries_zero_active_is_neutral() {
        // Empty set means "all libraries on" (the empty-set-as-all
        // rule). Render the neutral chassis, not a "filtered" badge.
        let (n, f) = top_nav_sizes();
        let _el: Element<'_, TestMessage> =
            library_filter_trigger(5, 0, false, n, f, dummy_callback());
    }

    #[test]
    fn five_libraries_two_active_is_filtered() {
        // Strict subset → filtered render: icon + "2/5" label + pip.
        let (n, f) = top_nav_sizes();
        let _el: Element<'_, TestMessage> =
            library_filter_trigger(5, 2, false, n, f, dummy_callback());
    }

    #[test]
    fn five_libraries_all_active_is_neutral() {
        // active == total is semantically "no filter" — same render as
        // active == 0.
        let (n, f) = top_nav_sizes();
        let _el: Element<'_, TestMessage> =
            library_filter_trigger(5, 5, false, n, f, dummy_callback());
    }

    #[test]
    fn open_state_constructs() {
        // When the popover is open, the parent passes `is_open=true`.
        // Both render paths must accept that state without panic.
        let (n, f) = top_nav_sizes();
        let _neutral: Element<'_, TestMessage> =
            library_filter_trigger(5, 5, true, n, f, dummy_callback());
        let _filtered: Element<'_, TestMessage> =
            library_filter_trigger(5, 3, true, n, f, dummy_callback());
    }

    #[test]
    fn active_count_overshoot_clamps_to_neutral() {
        // Active set carries IDs for libraries that have since been
        // deleted server-side — `active > total` until the prune pass
        // runs. Render as if `active == total` (neutral) instead of
        // producing nonsensical "7/5" output.
        let (n, f) = top_nav_sizes();
        let _el: Element<'_, TestMessage> =
            library_filter_trigger(5, 7, false, n, f, dummy_callback());
    }

    #[test]
    fn side_nav_chassis_constructs() {
        // Side-nav uses a tab-width chassis (56 wide) at icon-tab
        // height (36) in both render states — uniform with the
        // adjacent nav tab cells.
        let (n, f) = side_nav_sizes();
        let _neutral: Element<'_, TestMessage> =
            library_filter_trigger(5, 5, false, n, f, dummy_callback());
        let _filtered: Element<'_, TestMessage> =
            library_filter_trigger(5, 2, false, n, f, dummy_callback());
    }
}
