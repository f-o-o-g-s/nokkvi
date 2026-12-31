//! Checkbox / Action Dropdown Widget
//!
//! The shared header-anchored dropdown chassis: a left-click trigger button that
//! opens an overlay panel anchored below it (single-active `OpenMenu` mutual
//! exclusion, Escape / outside-press dismissal, click-time trigger-bounds
//! anchoring, shadow-halo). It hosts four row families, and one menu that is no
//! list of rows, off one widget so the subtle overlay/dismiss/anchor machinery
//! lives at one site:
//!
//! - **Checkbox rows** (multi-toggle UIs, e.g. per-column visibility): a styled
//!   checkbox glyph (the shared [`super::checkbox_glyph::element`]) + label. The
//!   menu **stays open** on click so the user can flip several toggles in one
//!   open (`close_on_click = false`). See [`MenuRows::Checks`] /
//!   [`library_selector_popover`].
//! - **Choice rows** (one of a few each, e.g. a list's Row Height and Spacing
//!   over its columns): a small title over the app's pill switch
//!   ([`super::pill_segmented_button`]). They stay open like the checkbox rows
//!   they stand above, which go two to a line under a title of their own. See
//!   [`MenuRows::ChoicesAndChecks`].
//! - **Action rows** (one-shot fire-and-close, e.g. the Queue server-sync
//!   push/pull menu): a leading action icon + label + optional dim consequence
//!   subtitle, **no** checkbox glyph. The menu **closes** on click
//!   (`close_on_click = true`, publishing `on_open_change(None)` alongside the
//!   row's action). See [`action_menu`].
//! - **View rows** (the navigation's view button, One Strip's Single View
//!   Button): icon, label, the view's key dim at the right, and the current
//!   view's row marked as a navigation's item is. Closes on click like the
//!   action rows. See [`view_menu`].
//! - **A month** of days to jump to (the listening history's calendar). See
//!   [`MenuRows::Month`] and [`super::month_menu`].
//!
//! Mirrors [`crate::widgets::context_menu`] but with a **left-click trigger**
//! (vs right-click) **anchored below the trigger** (vs at the cursor).
//!
//! A view header's menu button is data, a [`HeaderMenu`], until the toolbar
//! draws it ([`HeaderMenu::button`]): an icon cell that opens its rows.
//! Two more doors onto the chassis take a trigger drawn elsewhere:
//! [`action_menu`] (the queue's playlist name) and [`library_selector_popover`],
//! whose **two-column rows** have an owned `String` name + right-aligned dim
//! metadata label and whose trigger is the navigation's or a toolbar's
//! `library_filter_trigger`.

use std::borrow::Cow;

use iced::{
    Element, Event, Length, Point, Rectangle, Size, Theme, Vector, Widget as _,
    advanced::{
        Layout, Renderer as _, Shell, Widget, layout, overlay, renderer,
        widget::{self, tree},
    },
    mouse,
    widget::{column, container, mouse_area, row, svg, text},
};
use nokkvi_data::types::day_picker::DayPickerMessage;

use crate::{
    app_message::OpenMenu,
    theme,
    widgets::{
        menu_constants::{MENU_ICON_SIZE, MENU_MIN_WIDTH, MENU_TEXT_SIZE, menu_layer_bounds},
        menu_dismiss,
        month_menu::{self, DayMenu, MonthMenu},
        nav_tab::TabState,
        pill_segmented_button::{
            PillOption, PillRowParams, PillVariant, pill_row_width, pill_segmented_button,
        },
        view_header::IconCell,
    },
};

/// The columns cog every column-visibility menu opens from.
const COLUMNS_ICON: &str = "assets/icons/columns-3-cog.svg";
const COLUMNS_LABEL: &str = "Show/hide columns";

/// Wider popover width used by [`library_selector_popover`]. The column
/// dropdowns (Albums/Artists/Songs header gear) keep using
/// `MENU_MIN_WIDTH` — only the library selector overrides this.
const LIBRARY_SELECTOR_WIDTH: f32 = 340.0;

/// Narrowest an action menu gets (px): wider than the column dropdowns'
/// `MENU_MIN_WIDTH`, for its two-line rows. A row that needs more in the font
/// in use widens the menu ([`action_row_width`]).
const ACTION_MENU_WIDTH: f32 = 300.0;
/// Text size of an action row's subtitle.
const ACTION_SUBTITLE_SIZE: f32 = MENU_TEXT_SIZE - 2.0;
/// Gap between an action row's icon and its text.
const ACTION_ICON_GAP: f32 = 10.0;
/// An action row's side padding.
const ACTION_PAD_LEFT: f32 = 10.0;
const ACTION_PAD_RIGHT: f32 = 16.0;
/// Least gap between a view row's label and its key.
const VIEW_KEY_GAP: f32 = 24.0;
/// Padding between a menu's rows and its frame.
const MENU_PADDING: f32 = 4.0;
/// Text size of the small titles over a choice and over a group of rows.
const GROUP_TITLE_SIZE: f32 = MENU_TEXT_SIZE - 2.0;
/// Text size of a choice's chips, as the EQ's switch has them.
const CHOICE_TEXT_SIZE: f32 = 11.0;
/// Space on the left of a title and a choice (a checkbox row's), and the least
/// on their right.
const GROUP_PAD: f32 = 8.0;

/// One row in the dropdown menu. Single-column rows carry a static label
/// (used by view-header column dropdowns); two-column rows carry an owned
/// name + dim right-aligned metadata label (constructed by
/// [`library_selector_popover`] for the runtime-data library filter).
enum DropdownItemData<Key> {
    SingleColumn {
        key: Key,
        label: &'static str,
        checked: bool,
    },
    TwoColumn {
        key: Key,
        name: String,
        right_label: String,
        checked: bool,
    },
    /// A one-shot ACTION row (not a toggle): a leading action icon + a label +
    /// an optional dim consequence subtitle. Rendered by [`dropdown_item_action`]
    /// and used only by [`action_menu`], whose widget is built with
    /// `close_on_click = true` so selecting a row fires its action and closes
    /// the menu (the checkbox rows stay open across toggles).
    Action {
        key: Key,
        icon: &'static str,
        label: &'static str,
        /// Dim second line naming the action's effect; an empty string renders
        /// no subtitle (keeps the row single-line).
        subtitle: &'static str,
    },
    /// Two toggles on one line, `(key, label, checked)`; the last may be alone.
    CheckPair(Vec<(Key, &'static str, bool)>),
    /// A toggle that does nothing for now, dim, and why.
    IdleCheck {
        key: Key,
        label: &'static str,
        checked: bool,
        reason: &'static str,
    },
    /// One of a few side by side, `(key, label, picked)`, under a title
    /// ([`dropdown_choice`]).
    Choice {
        title: &'static str,
        options: Vec<(Key, Cow<'static, str>, bool)>,
    },
    /// A divider and the title of the rows after it.
    Group(&'static str),
    /// All of a menu that is no list of rows ([`MenuRows::Month`]). It is
    /// built with the widget ([`CheckboxDropdown::menu`]), not from here.
    Whole,
    /// A view to go to, marked by its [`TabState`] ([`dropdown_item_view`]).
    View {
        key: Key,
        icon: &'static str,
        label: &'static str,
        /// The key that opens the view, dim at the right.
        hotkey: Option<String>,
        state: TabState,
    },
}

/// Build a checkbox dropdown anchored to a trigger icon button.
///
/// `is_open` and `on_open_change` make this a controlled component — open
/// state lives on the parent (so a single root-level menu coordinator can
/// enforce mutual exclusion with other overlay menus). When opening, the
/// callback receives the trigger's screen-space bounds so the parent can
/// stash them in `OpenMenu::CheckboxDropdown`. The bounds come back via
/// `trigger_bounds` so the overlay can anchor below the trigger.
fn checkbox_dropdown<'a, Key, Message>(
    trigger: Element<'a, Message>,
    items: Vec<(Key, &'static str, bool)>,
    on_item_toggle: impl Fn(Key) -> Message + 'a,
    on_open_change: impl Fn(Option<Rectangle>) -> Message + 'a,
    is_open: bool,
    trigger_bounds: Option<Rectangle>,
) -> CheckboxDropdown<'a, Key, Message>
where
    Key: Copy + 'a,
    Message: Clone + 'a,
{
    let items = items
        .into_iter()
        .map(|(key, label, checked)| DropdownItemData::SingleColumn {
            key,
            label,
            checked,
        })
        .collect();

    CheckboxDropdown {
        trigger,
        edge: MenuEdge::Right,
        items,
        on_item_toggle: Box::new(on_item_toggle),
        on_open_change: Box::new(on_open_change),
        is_open,
        trigger_bounds,
        header: None,
        menu_width: MENU_MIN_WIDTH,
        menu: None,
        close_on_click: false,
    }
}

/// A view header's menu button as data: the toolbar draws it as an icon cell
/// that opens the menu ([`Self::button`]), and whoever lists the toolbar's
/// buttons has its icon, its name and its rows.
pub(crate) struct HeaderMenu<'a, Message> {
    pub icon: &'static str,
    pub label: &'static str,
    pub rows: MenuRows<Message>,
    /// Sent with the button's bounds when a press opens the menu (the overlay
    /// hangs from them) and with `None` when it closes.
    pub on_open_change: Box<dyn Fn(Option<Rectangle>) -> Message + 'a>,
    /// Those bounds while the menu is open. Empty ones, of a menu that a key
    /// opened: it hangs from its own trigger.
    pub open_at: Option<Rectangle>,
}

/// A [`HeaderMenu`]'s rows, each with the message it sends.
pub(crate) enum MenuRows<Message> {
    /// Toggles, `(message, label, checked)`: the menu stays open across them.
    Checks(Vec<(Message, &'static str, bool)>),
    /// Choices over a titled group of toggles, two to a line. The menu stays
    /// open across all of them.
    ChoicesAndChecks {
        choices: Vec<MenuChoice<Message>>,
        /// The title over the toggles.
        group: &'static str,
        /// None for a view without columns: the choices stand alone.
        checks: Vec<MenuCheck<Message>>,
    },
    /// One-shot commands, `(message, icon, label, subtitle)`: picking one
    /// closes the menu. An empty subtitle keeps the row to one line.
    ///
    /// Precedent: group **two or more related, occasional, consequential**
    /// commands behind one neutral button; keep frequent or standalone ones
    /// (Refresh, center-on-playing) as buttons of their own.
    Actions(Vec<(Message, &'static str, &'static str, &'static str)>),
    /// A month to take a day from ([`HeaderMenu::days`]). It stays open across
    /// its presses: the root closes it once a day is taken.
    Month {
        /// `None` while the menu is closed.
        shown: Option<Box<MonthMenu>>,
        send: fn(DayPickerMessage) -> Message,
    },
}

/// One of a few, side by side: `(message, label, picked)` each.
pub(crate) struct MenuChoice<Message> {
    pub title: &'static str,
    pub options: Vec<(Message, Cow<'static, str>, bool)>,
}

/// A toggle under a [`MenuRows::ChoicesAndChecks`]'s choices.
pub(crate) struct MenuCheck<Message> {
    pub message: Message,
    pub label: &'static str,
    pub checked: bool,
    /// Why it does nothing for now. It is dim then, on a line of its own, and
    /// can still be ticked.
    pub idle: Option<&'static str>,
}

impl<'a, Message: Clone + 'a> HeaderMenu<'a, Message> {
    /// The same button over other rows.
    pub(crate) fn with_rows(self, rows: MenuRows<Message>) -> Self {
        Self { rows, ..self }
    }

    /// The same menu of toggles with `choice` over what it has. `group` is the
    /// title a plain list of toggles gets under it.
    pub(crate) fn led_by(self, choice: MenuChoice<Message>, group: &'static str) -> Self {
        let rows = match self.rows {
            MenuRows::Checks(checks) => MenuRows::ChoicesAndChecks {
                choices: vec![choice],
                group,
                checks: checks
                    .into_iter()
                    .map(|(message, label, checked)| MenuCheck {
                        message,
                        label,
                        checked,
                        idle: None,
                    })
                    .collect(),
            },
            MenuRows::ChoicesAndChecks {
                mut choices,
                group,
                checks,
            } => {
                choices.insert(0, choice);
                MenuRows::ChoicesAndChecks {
                    choices,
                    group,
                    checks,
                }
            }
            rows @ (MenuRows::Actions(_) | MenuRows::Month { .. }) => rows,
        };
        Self { rows, ..self }
    }

    /// A menu of one-shot commands. `opens` names the `OpenMenu` it is while
    /// open.
    pub(crate) fn actions(
        icon: &'static str,
        label: &'static str,
        rows: Vec<(Message, &'static str, &'static str, &'static str)>,
        opens: impl Fn(Rectangle) -> OpenMenu + 'a,
        on_set_open_menu: fn(Option<OpenMenu>) -> Message,
        open_at: Option<Rectangle>,
    ) -> Self {
        Self {
            icon,
            label,
            rows: MenuRows::Actions(rows),
            on_open_change: Box::new(move |bounds| on_set_open_menu(bounds.map(&opens))),
            open_at,
        }
    }

    /// The columns cog: one toggle per column.
    pub(crate) fn columns<Key>(
        columns: Vec<(Key, &'static str, bool)>,
        on_toggle: impl Fn(Key) -> Message,
        opens: impl Fn(Rectangle) -> OpenMenu + 'a,
        on_set_open_menu: fn(Option<OpenMenu>) -> Message,
        open_at: Option<Rectangle>,
    ) -> Self {
        Self {
            icon: COLUMNS_ICON,
            label: COLUMNS_LABEL,
            rows: MenuRows::Checks(
                columns
                    .into_iter()
                    .map(|(key, label, checked)| (on_toggle(key), label, checked))
                    .collect(),
            ),
            on_open_change: Box::new(move |bounds| on_set_open_menu(bounds.map(&opens))),
            open_at,
        }
    }

    /// [`Self::columns`] on the toolbar of one of the app's views.
    pub(crate) fn view_columns<Key>(
        view: crate::View,
        columns: Vec<(Key, &'static str, bool)>,
        on_toggle: impl Fn(Key) -> Message,
        on_set_open_menu: fn(Option<OpenMenu>) -> Message,
        open_at: Option<Rectangle>,
    ) -> Self {
        Self::columns(
            columns,
            on_toggle,
            move |trigger_bounds| OpenMenu::CheckboxDropdown {
                view,
                trigger_bounds,
            },
            on_set_open_menu,
            open_at,
        )
    }

    /// The calendar of a view's toolbar: a month whose days are taken to jump
    /// there. `open` is the menu open now, `opens` what a press opens (its
    /// month is asked for by the root), `send` what the calendar's own messages
    /// become; the root's `Message::DayPicker` works them.
    pub(crate) fn days(
        icon: &'static str,
        label: &'static str,
        view: crate::View,
        open: Option<&OpenMenu>,
        opens: impl Fn() -> DayMenu + 'a,
        on_set_open_menu: fn(Option<OpenMenu>) -> Message,
        send: fn(DayPickerMessage) -> Message,
    ) -> Self {
        let open = match open {
            Some(OpenMenu::Days {
                view: on,
                trigger_bounds,
                days,
            }) if *on == view => Some((*trigger_bounds, days)),
            _ => None,
        };
        Self {
            icon,
            label,
            rows: MenuRows::Month {
                shown: open.map(|(_, days)| Box::new(MonthMenu::of(&days.picker))),
                send,
            },
            on_open_change: Box::new(move |bounds| {
                on_set_open_menu(bounds.map(|trigger_bounds| OpenMenu::Days {
                    view,
                    trigger_bounds,
                    days: Box::new(opens()),
                }))
            }),
            open_at: open.map(|(bounds, _)| bounds),
        }
    }

    /// The icon button that opens it, `cell` in size: the menu hangs from the
    /// cell's lower edge. A tooltip that hangs below the cell (on the line the
    /// toolbar shares with the tabs) is left out while the menu is open: the
    /// menu covered all of it but its end.
    pub(crate) fn button(self, cell: IconCell) -> CheckboxDropdown<'a, usize, Message> {
        let trigger = trigger_button(self.icon, self.label, cell, self.open_at.is_some());
        self.under(trigger)
    }

    /// The menu alone, with no button of its own: it hangs from the bounds it
    /// was opened at. A toolbar that folds this button into its "more" menu
    /// mounts it there, and the "more" row opens it at that menu's button.
    pub(crate) fn unbuttoned(self) -> CheckboxDropdown<'a, usize, Message> {
        self.under(
            iced::widget::Space::new()
                .width(Length::Fixed(0.0))
                .height(Length::Fixed(0.0))
                .boxed(),
        )
    }

    pub(crate) fn under(
        self,
        trigger: Element<'a, Message>,
    ) -> CheckboxDropdown<'a, usize, Message> {
        let Self {
            icon: _,
            label: _,
            rows,
            on_open_change,
            open_at,
        } = self;
        match rows {
            MenuRows::Checks(rows) => {
                let (messages, items): (Vec<_>, Vec<_>) = rows
                    .into_iter()
                    .enumerate()
                    .map(|(row, (message, label, checked))| (message, (row, label, checked)))
                    .unzip();
                checkbox_dropdown(
                    trigger,
                    items,
                    move |row: usize| messages[row].clone(),
                    on_open_change,
                    open_at.is_some(),
                    open_at,
                )
            }
            MenuRows::ChoicesAndChecks {
                choices,
                group,
                checks,
            } => {
                // Measured only for a menu that is drawn.
                let menu_width = if open_at.is_some() {
                    choices_menu_width(&choices, group, &checks)
                } else {
                    MENU_MIN_WIDTH
                };
                let mut messages = Vec::new();
                let mut key = |message| {
                    messages.push(message);
                    messages.len() - 1
                };
                let mut items: Vec<_> = choices
                    .into_iter()
                    .map(|choice| DropdownItemData::Choice {
                        title: choice.title,
                        options: choice
                            .options
                            .into_iter()
                            .map(|(message, label, picked)| (key(message), label, picked))
                            .collect(),
                    })
                    .collect();
                if !checks.is_empty() {
                    items.push(DropdownItemData::Group(group));
                }
                let (idle, pairs): (Vec<_>, Vec<_>) =
                    checks.into_iter().partition(|check| check.idle.is_some());
                let pairs: Vec<_> = pairs
                    .into_iter()
                    .map(|check| (key(check.message), check.label, check.checked))
                    .collect();
                items.extend(
                    pairs
                        .chunks(2)
                        .map(|pair| DropdownItemData::CheckPair(pair.to_vec())),
                );
                items.extend(idle.into_iter().map(|check| DropdownItemData::IdleCheck {
                    key: key(check.message),
                    label: check.label,
                    checked: check.checked,
                    reason: check.idle.unwrap_or_default(),
                }));
                CheckboxDropdown {
                    trigger,
                    edge: MenuEdge::Right,
                    items,
                    on_item_toggle: Box::new(move |row: usize| messages[row].clone()),
                    on_open_change,
                    is_open: open_at.is_some(),
                    trigger_bounds: open_at,
                    header: None,
                    menu_width,
                    menu: None,
                    close_on_click: false,
                }
            }
            MenuRows::Month { shown, send } => CheckboxDropdown {
                trigger,
                edge: MenuEdge::Right,
                items: vec![DropdownItemData::Whole],
                // No row of it is pressed: the month sends its own.
                on_item_toggle: Box::new(move |_| send(DayPickerMessage::PickCursor)),
                on_open_change,
                is_open: open_at.is_some(),
                trigger_bounds: open_at,
                header: None,
                menu_width: month_menu::PANEL_W,
                menu: shown.map(|month| month_menu::panel(&month, send)),
                close_on_click: false,
            },
            MenuRows::Actions(rows) => {
                let (messages, items): (Vec<_>, Vec<_>) = rows
                    .into_iter()
                    .enumerate()
                    .map(|(row, (message, icon, label, subtitle))| {
                        (message, (row, icon, label, subtitle))
                    })
                    .unzip();
                action_menu(
                    trigger,
                    MenuEdge::Right,
                    items,
                    move |row: usize| messages[row].clone(),
                    on_open_change,
                    open_at.is_some(),
                    open_at,
                )
            }
        }
    }
}

/// A menu of one-shot commands under a trigger the caller draws (the queue's
/// playlist name), hung from the `edge` of it the caller picks: a
/// *fire-and-close* menu, where each row publishes `on_select(key)` and the
/// widget publishes `on_open_change(None)` in the same frame. The whole trigger
/// is the button: a left press on it opens and closes the menu and reaches
/// nothing inside it.
///
/// Items are `(key, icon_path, label, subtitle)`; pass `""` for `subtitle` to
/// keep a row single-line.
pub(crate) fn action_menu<'a, Key, Message>(
    trigger: Element<'a, Message>,
    edge: MenuEdge,
    items: Vec<(Key, &'static str, &'static str, &'static str)>,
    on_select: impl Fn(Key) -> Message + 'a,
    on_open_change: impl Fn(Option<Rectangle>) -> Message + 'a,
    is_open: bool,
    trigger_bounds: Option<Rectangle>,
) -> CheckboxDropdown<'a, Key, Message>
where
    Key: Copy + 'a,
    Message: Clone + 'a,
{
    let menu_width = items
        .iter()
        .map(|(_, _, label, subtitle)| action_row_width(label, subtitle))
        .fold(ACTION_MENU_WIDTH, f32::max);
    let items = items
        .into_iter()
        .map(|(key, icon, label, subtitle)| DropdownItemData::Action {
            key,
            icon,
            label,
            subtitle,
        })
        .collect();

    CheckboxDropdown {
        trigger,
        edge,
        items,
        on_item_toggle: Box::new(on_select),
        on_open_change: Box::new(on_open_change),
        is_open,
        trigger_bounds,
        header: None,
        menu_width,
        menu: None,
        close_on_click: true,
    }
}

/// One row of a [`view_menu`].
#[derive(Debug, Clone)]
pub(crate) struct ViewRow<Message> {
    pub message: Message,
    pub icon: &'static str,
    pub label: &'static str,
    /// The key that opens the view, as Settings writes it.
    pub hotkey: Option<String>,
    /// How the row is marked: the current view's, the view the keys act on in
    /// another pane, or neither.
    pub state: TabState,
}

/// The menu of the views under the navigation's one view button, hung from the
/// button's left edge: a pick sends its row's message and closes the menu. It
/// is as wide as its widest row. With no rows the trigger is a plain label.
pub(crate) fn view_menu<'a, Message: Clone + 'a>(
    trigger: Element<'a, Message>,
    rows: Vec<ViewRow<Message>>,
    on_open_change: impl Fn(Option<Rectangle>) -> Message + 'a,
    open_at: Option<Rectangle>,
) -> CheckboxDropdown<'a, usize, Message> {
    // Measured only for a menu that is drawn.
    let menu_width = if open_at.is_some() {
        rows.iter()
            .map(|row| view_row_width(row.label, row.hotkey.as_deref()))
            .fold(MENU_MIN_WIDTH, f32::max)
    } else {
        MENU_MIN_WIDTH
    };
    let (messages, items): (Vec<_>, Vec<_>) = rows
        .into_iter()
        .enumerate()
        .map(|(key, row)| {
            (
                row.message,
                DropdownItemData::View {
                    key,
                    icon: row.icon,
                    label: row.label,
                    hotkey: row.hotkey,
                    state: row.state,
                },
            )
        })
        .unzip();
    CheckboxDropdown {
        trigger,
        edge: MenuEdge::Left,
        items,
        on_item_toggle: Box::new(move |row: usize| messages[row].clone()),
        on_open_change: Box::new(on_open_change),
        is_open: open_at.is_some(),
        trigger_bounds: open_at,
        header: None,
        menu_width,
        menu: None,
        close_on_click: true,
    }
}

/// Overlay-only constructor for the library-filter popover. Renders the
/// two-column row variant with owned `String` name + dim right-aligned
/// metadata label; the trigger lives outside this widget (the nav-bar
/// `library_filter_trigger` has its own icon + count + pip chrome that
/// the standard internal trigger button cannot represent).
///
/// The widget itself renders a zero-size `Space` as its "trigger" — it
/// takes no layout space and intercepts no clicks. The overlay still
/// anchors to the externally-captured `trigger_bounds`, so the popover
/// appears below the parent's visible trigger button.
///
/// The parent's trigger button is responsible for emitting the
/// open / close `on_open_change` messages on left-click; this widget
/// only handles row clicks, click-outside-to-close, and Escape.
///
/// Each item is `(id, name, right_label, checked)`:
/// - `name` is the primary label (ellipsized where the metadata starts).
/// - `right_label` is the dim right-aligned metadata (e.g. a song count).
///   Pass an empty string when no metadata is available.
/// - `checked` drives the leading filled-or-outlined checkbox glyph.
///
/// `active_count` / `total_count` populate the header row's right-side
/// counter ("Active Libraries — 3 / 5").
pub(crate) fn library_selector_popover<'a, Message>(
    items: Vec<(i32, String, String, bool)>,
    active_count: usize,
    total_count: usize,
    on_item_toggle: impl Fn(i32) -> Message + 'a,
    on_open_change: impl Fn(Option<Rectangle>) -> Message + 'a,
    is_open: bool,
    trigger_bounds: Option<Rectangle>,
) -> CheckboxDropdown<'a, i32, Message>
where
    Message: Clone + 'a,
{
    let items = items
        .into_iter()
        .map(
            |(key, name, right_label, checked)| DropdownItemData::TwoColumn {
                key,
                name,
                right_label,
                checked,
            },
        )
        .collect();

    CheckboxDropdown {
        trigger: iced::widget::Space::new().boxed(),
        edge: MenuEdge::Right,
        items,
        on_item_toggle: Box::new(on_item_toggle),
        on_open_change: Box::new(on_open_change),
        is_open,
        trigger_bounds,
        header: Some(DropdownHeader {
            label: "Active Libraries".to_string(),
            counter: format!("{active_count} / {total_count}"),
        }),
        menu_width: LIBRARY_SELECTOR_WIDTH,
        menu: None,
        close_on_click: false,
    }
}

/// The columns cog of the smart-playlist rules editor's preview/results pane,
/// which is no view header and uses `OpenMenu::CheckboxDropdownPreview`
/// because that surface has no matching `View` variant.
pub(crate) fn preview_columns_dropdown<'a, Key, Message>(
    items: Vec<(Key, &'static str, bool)>,
    on_toggle: impl Fn(Key) -> Message + 'a,
    on_set_open_menu: impl Fn(Option<OpenMenu>) -> Message + 'a,
    is_open: bool,
    trigger_bounds: Option<iced::Rectangle>,
) -> CheckboxDropdown<'a, Key, Message>
where
    Key: Copy + 'a,
    Message: Clone + 'a,
{
    checkbox_dropdown(
        trigger_button(COLUMNS_ICON, COLUMNS_LABEL, IconCell::full(), is_open),
        items,
        on_toggle,
        move |rect| match rect {
            Some(b) => on_set_open_menu(Some(OpenMenu::CheckboxDropdownPreview {
                trigger_bounds: b,
            })),
            None => on_set_open_menu(None),
        },
        is_open,
        trigger_bounds,
    )
}

/// Build the trigger element — a transparent icon cell matching the
/// surrounding `view_header` icon buttons, with a `HoverOverlay` for the
/// hover/press feedback. Square hover corners regardless of the global
/// rounded-mode toggle: the view header itself stays flat in both modes,
/// so its embedded trigger must too. No `on_press` here —
/// `CheckboxDropdown`'s widget impl intercepts the left-click itself.
fn trigger_button<'a, Message: 'a>(
    icon_path: &'static str,
    tooltip_text: &'static str,
    cell: IconCell,
    open: bool,
) -> Element<'a, Message> {
    let icon = crate::embedded_svg::svg_widget(icon_path)
        .width(Length::Fixed(cell.icon))
        .height(Length::Fixed(cell.icon))
        .style(move |_theme, _status| svg::Style {
            color: Some(cell.ink),
        });

    let chassis = container(icon)
        .width(Length::Fixed(cell.width))
        .height(Length::Fixed(cell.height))
        .align_x(iced::Alignment::Center)
        .align_y(iced::Alignment::Center);

    let with_hover = super::hover_overlay::HoverOverlay::new(chassis).border_radius(0.0.into());
    super::menu_chrome::menu_tooltip(with_hover.boxed(), tooltip_text, cell.tip(), open)
}

/// Render a single dropdown item: styled checkbox glyph + label. The glyph is
/// the shared [`super::checkbox_glyph::element`] — identical to the two-column
/// (library-filter) rows and the kebab `player_modes_menu`, so the three menu
/// families stay visually in lockstep.
fn dropdown_item<'a, Message: Clone + 'a>(
    label: &str,
    checked: bool,
    on_press: Message,
) -> Element<'a, Message> {
    dropdown_item_padded(label, checked, on_press, 16.0)
}

fn dropdown_item_padded<'a, Message: Clone + 'a>(
    label: &str,
    checked: bool,
    on_press: Message,
    pad_right: f32,
) -> Element<'a, Message> {
    let check_element = super::checkbox_glyph::element::<Message>(checked);

    let row_content = row![
        check_element,
        text(label.to_string())
            .size(MENU_TEXT_SIZE)
            .font(theme::ui_font())
            .color(theme::fg0()),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center);
    check_row(row_content, on_press, pad_right)
}

/// A checkbox row's chrome: its padding, the tint under the pointer, the press.
fn check_row<'a, Message: Clone + 'a>(
    content: impl iced::Widget<Message, Theme, iced::Renderer> + 'a,
    on_press: Message,
    pad_right: f32,
) -> Element<'a, Message> {
    // `HoverOverlay(container)` so the hover tint resolves cleanly
    // across themes (see CLAUDE.md "`HoverOverlay`"). `ui_radius_xs()`
    // matches the panel's `ui_radius_md()` outline at concentric scale.
    mouse_area(
        super::hover_overlay::HoverOverlay::new(
            container(content)
                .width(Length::Fill)
                .padding(iced::Padding {
                    left: 8.0,
                    right: pad_right,
                    top: 4.0,
                    bottom: 4.0,
                })
                .style(|_theme| container::Style {
                    background: None,
                    border: iced::Border {
                        radius: theme::ui_radius_xs(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
        )
        .border_radius(theme::ui_radius_xs()),
    )
    .on_press(on_press)
    .interaction(iced::mouse::Interaction::Pointer)
    .boxed()
}

/// Padding on the right of a toggle that has another beside it.
const PAIR_PAD_RIGHT: f32 = 10.0;

/// Two toggles side by side, each half the menu wide.
fn dropdown_check_pair<'a, Key: Copy, Message: Clone + 'a>(
    pair: &[(Key, &'static str, bool)],
    on_toggle: &dyn Fn(Key) -> Message,
) -> Element<'a, Message> {
    let half = |cell: Element<'a, Message>| container(cell).width(Length::FillPortion(1)).boxed();
    let mut cells: Vec<_> = pair
        .iter()
        .map(|(key, label, checked)| {
            let cell = dropdown_item_padded(label, *checked, on_toggle(*key), PAIR_PAD_RIGHT);
            half(cell)
        })
        .collect();
    if cells.len() == 1 {
        cells.push(half(iced::widget::Space::new().boxed()));
    }
    iced::widget::Row::with_children(cells).boxed()
}

/// A toggle that does nothing for now: dim, the reason after its label.
fn dropdown_item_idle<'a, Message: Clone + 'a>(
    label: &'static str,
    checked: bool,
    reason: &'static str,
    on_press: Message,
) -> Element<'a, Message> {
    let dim = |label: &'static str, size: f32| {
        text(label)
            .size(size)
            .font(theme::ui_font())
            .color(theme::fg4())
            .wrapping(iced::widget::text::Wrapping::None)
    };
    let line = row![
        super::checkbox_glyph::faint::<Message>(checked),
        dim(label, MENU_TEXT_SIZE),
        dim(reason, GROUP_TITLE_SIZE),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center);
    check_row(line, on_press, PAIR_PAD_RIGHT)
}

/// Width of the menu that shows each of `choices` on one line, two of the
/// `checks` side by side, and every title and reason whole; `MENU_MIN_WIDTH` at
/// least.
fn choices_menu_width<Message>(
    choices: &[MenuChoice<Message>],
    group: &str,
    checks: &[MenuCheck<Message>],
) -> f32 {
    use crate::widgets::text_measure::{TextFace, text_width};
    let title = TextFace::new(
        GROUP_TITLE_SIZE,
        theme::weighted_ui_font(iced::font::Weight::Medium),
    );
    let label = TextFace::new(MENU_TEXT_SIZE, theme::ui_font());
    let reason = TextFace::new(GROUP_TITLE_SIZE, theme::ui_font());
    let least = MENU_MIN_WIDTH - 2.0 * MENU_PADDING;
    let titled = std::iter::once(group)
        .chain(choices.iter().map(|choice| choice.title))
        .map(|text| text_width(text, title).ceil() + 2.0 * GROUP_PAD);
    let switches = choices.iter().map(|choice| {
        let labels: Vec<&str> = choice
            .options
            .iter()
            .map(|(_, label, _)| &**label)
            .collect();
        pill_row_width(&labels, CHOICE_TEXT_SIZE) + 2.0 * GROUP_PAD
    });
    let ticks = checks.iter().map(|check| {
        let cell = GROUP_PAD
            + super::checkbox_glyph::GLYPH_SIZE
            + 8.0
            + text_width(check.label, label).ceil()
            + PAIR_PAD_RIGHT;
        match check.idle {
            Some(why) => cell + 8.0 + text_width(why, reason).ceil(),
            None => 2.0 * cell,
        }
    });
    titled.chain(switches).chain(ticks).fold(least, f32::max) + 2.0 * MENU_PADDING
}

/// The small dim title over a choice or a group of rows.
fn group_title<'a, Message: 'a>(title: &'static str) -> Element<'a, Message> {
    container(
        text(title)
            .size(GROUP_TITLE_SIZE)
            .font(theme::weighted_ui_font(iced::font::Weight::Medium))
            .color(theme::fg3())
            .wrapping(iced::widget::text::Wrapping::None),
    )
    .padding(iced::Padding {
        left: GROUP_PAD,
        right: GROUP_PAD,
        top: 5.0,
        bottom: 3.0,
    })
    .boxed()
}

/// Render a choice: its title over the app's pill switch, the picked chip
/// filled.
fn dropdown_choice<'a, Key: Copy, Message: Clone + 'a>(
    title: &'static str,
    options: &[(Key, Cow<'static, str>, bool)],
    on_pick: &dyn Fn(Key) -> Message,
) -> Element<'a, Message> {
    let chips: Vec<PillOption> = options
        .iter()
        .enumerate()
        .map(|(index, (_, label, picked))| PillOption {
            display: label.to_string(),
            key: index.to_string(),
            on: *picked,
        })
        .collect();
    let switch = pill_segmented_button(
        &chips,
        PillVariant::Single,
        PillRowParams {
            font_size: CHOICE_TEXT_SIZE,
            opacity: 1.0,
        },
        |index: String| {
            let picked = index.parse().unwrap_or(0_usize);
            on_pick(options[picked].0)
        },
    );
    column![
        group_title(title),
        container(switch)
            .padding(iced::Padding {
                left: GROUP_PAD,
                right: GROUP_PAD,
                top: 1.0,
                bottom: 6.0,
            })
            .boxed(),
    ]
    .boxed()
}

/// Render a two-column dropdown item: styled checkbox glyph + name
/// (ellipsized in what the label leaves it) + dim right-aligned metadata
/// label.
///
/// Used by the library selector. The checkbox glyph is a filled
/// `accent_bright` rounded square with a centered `check.svg` (checked)
/// or an outlined rounded square (unchecked) — see
/// [`super::checkbox_glyph::element`]. Padding is roomier than
/// [`dropdown_item`] to give the library names breathing space and match
/// the airier design intent.
fn dropdown_item_two_column<'a, Message: Clone + 'a>(
    name: &str,
    right_label: &str,
    checked: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let check_element = super::checkbox_glyph::element::<Message>(checked);

    let name_text = text(name.to_string())
        .size(MENU_TEXT_SIZE)
        .font(theme::ui_font())
        .color(theme::fg0())
        .width(Length::Fill)
        .wrapping(iced::widget::text::Wrapping::None)
        .ellipsis(iced::widget::text::Ellipsis::End);

    let right_text = text(right_label.to_string())
        .size(MENU_TEXT_SIZE)
        .font(theme::ui_font())
        .color(theme::fg2());

    let row_content = row![check_element, name_text, right_text]
        .spacing(10)
        .align_y(iced::Alignment::Center);

    // Same hover-overlay pattern as `dropdown_item` — see comment there.
    // Padding is roomier here (12 / 8 vs 8 / 4) because library names
    // need more breathing space than column-toggle labels.
    mouse_area(
        super::hover_overlay::HoverOverlay::new(
            container(row_content)
                .width(Length::Fill)
                .padding(iced::Padding {
                    left: 12.0,
                    right: 16.0,
                    top: 8.0,
                    bottom: 8.0,
                })
                .style(|_theme| container::Style {
                    background: None,
                    border: iced::Border {
                        radius: theme::ui_radius_xs(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
        )
        .border_radius(theme::ui_radius_xs()),
    )
    .on_press(on_press)
    .interaction(iced::mouse::Interaction::Pointer)
    .boxed()
}

/// Width of the action menu that shows this row on one line per text.
fn action_row_width(label: &str, subtitle: &str) -> f32 {
    use crate::widgets::text_measure::{TextFace, text_width};
    let label = text_width(
        label,
        TextFace::new(
            MENU_TEXT_SIZE,
            theme::weighted_ui_font(iced::font::Weight::Medium),
        ),
    );
    let subtitle = text_width(
        subtitle,
        TextFace::new(ACTION_SUBTITLE_SIZE, theme::ui_font()),
    );
    // Laid out on whole pixels.
    label.max(subtitle).ceil()
        + 2.0 * MENU_PADDING
        + ACTION_PAD_LEFT
        + MENU_ICON_SIZE
        + ACTION_ICON_GAP
        + ACTION_PAD_RIGHT
}

/// Render a one-shot ACTION row: leading action icon + label, with an optional
/// dim consequence subtitle stacked under the label. No checkbox glyph (nothing
/// is toggled). Same `HoverOverlay(container)` hover chassis as [`dropdown_item`]
/// so the tint resolves cleanly across themes; the whole row publishes
/// `on_press` and the widget closes the menu (`close_on_click = true`).
fn dropdown_item_action<'a, Message: Clone + 'a>(
    icon: &'static str,
    label: &str,
    subtitle: &str,
    on_press: Message,
) -> Element<'a, Message> {
    let icon_svg = crate::embedded_svg::svg_widget(icon)
        .width(Length::Fixed(MENU_ICON_SIZE))
        .height(Length::Fixed(MENU_ICON_SIZE))
        .style(|_theme, _status| svg::Style {
            color: Some(theme::fg0()),
        });

    let mut text_col = column![
        text(label.to_string())
            .size(MENU_TEXT_SIZE)
            .font(theme::weighted_ui_font(iced::font::Weight::Medium))
            .color(theme::fg0()),
    ]
    .spacing(2);
    if !subtitle.is_empty() {
        text_col = text_col.push(
            text(subtitle.to_string())
                .size(ACTION_SUBTITLE_SIZE)
                .font(theme::ui_font())
                .color(theme::fg2())
                .boxed(),
        );
    }

    let row_content = row![
        container(icon_svg).align_y(iced::Alignment::Center),
        text_col,
    ]
    .spacing(ACTION_ICON_GAP)
    .align_y(iced::Alignment::Center);

    mouse_area(
        super::hover_overlay::HoverOverlay::new(
            container(row_content)
                .width(Length::Fill)
                .padding(iced::Padding {
                    left: ACTION_PAD_LEFT,
                    right: ACTION_PAD_RIGHT,
                    top: 6.0,
                    bottom: 6.0,
                })
                .style(|_theme| container::Style {
                    background: None,
                    border: iced::Border {
                        radius: theme::ui_radius_xs(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
        )
        .border_radius(theme::ui_radius_xs()),
    )
    .on_press(on_press)
    .interaction(iced::mouse::Interaction::Pointer)
    .boxed()
}

/// Width of the view menu that shows this row on one line.
fn view_row_width(label: &str, hotkey: Option<&str>) -> f32 {
    use crate::widgets::text_measure::{TextFace, text_width};
    let label = text_width(
        label,
        TextFace::new(
            MENU_TEXT_SIZE,
            theme::weighted_ui_font(iced::font::Weight::Medium),
        ),
    );
    let hotkey = hotkey.map_or(0.0, |key| {
        VIEW_KEY_GAP + text_width(key, TextFace::new(ACTION_SUBTITLE_SIZE, theme::ui_font())).ceil()
    });
    label.ceil()
        + hotkey
        + 2.0 * MENU_PADDING
        + ACTION_PAD_LEFT
        + MENU_ICON_SIZE
        + ACTION_ICON_GAP
        + ACTION_PAD_RIGHT
}

/// Render a view row: icon, label, the view's key dim at the right, on the
/// ground its `state` gives ([`super::nav_tab::menu_row_look`]).
fn dropdown_item_view<'a, Message: Clone + 'a>(
    icon: &'static str,
    label: &'static str,
    hotkey: Option<&str>,
    state: TabState,
    on_press: Message,
) -> Element<'a, Message> {
    use iced::widget::text::Wrapping;
    let ink = super::nav_tab::menu_row_look(state).ink;
    let row_content = row![
        super::nav_bar::colored_icon(icon, MENU_ICON_SIZE, ink),
        iced::widget::Space::new().width(Length::Fixed(ACTION_ICON_GAP)),
        text(label)
            .size(MENU_TEXT_SIZE)
            .font(theme::weighted_ui_font(iced::font::Weight::Medium))
            .color(ink)
            .wrapping(Wrapping::None),
        iced::widget::Space::new().width(Length::Fill),
    ]
    .extend(hotkey.map(|key| {
        text(key.to_string())
            .size(ACTION_SUBTITLE_SIZE)
            .font(theme::ui_font())
            .color(theme::fg2())
            .wrapping(Wrapping::None)
            .boxed()
    }))
    .align_y(iced::Alignment::Center);
    let cell = container(row_content)
        .width(Length::Fill)
        .padding(iced::Padding {
            left: ACTION_PAD_LEFT,
            right: ACTION_PAD_RIGHT,
            top: 6.0,
            bottom: 6.0,
        });
    mouse_area(
        super::hover_overlay::HoverOverlay::new(super::nav_tab::menu_row_face(
            cell,
            state,
            MENU_ICON_SIZE,
        ))
        .border_radius(theme::ui_radius_xs()),
    )
    .on_press(on_press)
    .interaction(iced::mouse::Interaction::Pointer)
    .boxed()
}

/// Build the menu element that floats below the trigger when open. Dispatches
/// each item to the matching row renderer based on its variant. When `header`
/// is set, prepends the header row + a 1 px separator above the items.
fn build_menu_element<'a, Key, Message>(
    items: &[DropdownItemData<Key>],
    header: Option<&DropdownHeader>,
    menu_width: f32,
    on_item_toggle: &dyn Fn(Key) -> Message,
) -> Element<'a, Message>
where
    Key: Copy,
    Message: Clone + 'a,
{
    let mut rows: Vec<Element<'a, Message>> = Vec::with_capacity(items.len() + 2);
    if let Some(h) = header {
        rows.push(dropdown_header_row(&h.label, &h.counter));
        // 1 px separator under the header so the title row reads as
        // its own band. Color matches `theme::border()` (the panel
        // outline) for visual coherence with the new chrome.
        rows.push(
            container(iced::widget::Space::new())
                .width(Length::Fill)
                .height(Length::Fixed(1.0))
                .style(|_| container::Style {
                    background: Some(theme::border().into()),
                    ..Default::default()
                })
                .boxed(),
        );
    }
    for item in items {
        let row = match item {
            DropdownItemData::Whole => iced::widget::void().boxed(),
            DropdownItemData::SingleColumn {
                key,
                label,
                checked,
            } => dropdown_item(label, *checked, on_item_toggle(*key)),
            DropdownItemData::CheckPair(pair) => dropdown_check_pair(pair, on_item_toggle),
            DropdownItemData::IdleCheck {
                key,
                label,
                checked,
                reason,
            } => dropdown_item_idle(label, *checked, reason, on_item_toggle(*key)),
            DropdownItemData::Choice { title, options } => {
                dropdown_choice(title, options, on_item_toggle)
            }
            DropdownItemData::Group(title) => {
                rows.push(super::context_menu::menu_separator());
                group_title(title)
            }
            DropdownItemData::TwoColumn {
                key,
                name,
                right_label,
                checked,
            } => dropdown_item_two_column(name, right_label, *checked, on_item_toggle(*key)),
            DropdownItemData::Action {
                key,
                icon,
                label,
                subtitle,
            } => dropdown_item_action(icon, label, subtitle, on_item_toggle(*key)),
            DropdownItemData::View {
                key,
                icon,
                label,
                hotkey,
                state,
            } => dropdown_item_view(icon, label, hotkey.as_deref(), *state, on_item_toggle(*key)),
        };
        rows.push(row);
    }

    // Shared menu-panel chrome — see `widgets::menu_chrome`.
    container(column(rows).spacing(0))
        .width(Length::Fixed(menu_width))
        .padding(MENU_PADDING)
        .style(super::menu_chrome::container_style)
        .boxed()
}

/// Non-clickable title row at the top of a header-equipped popover.
/// Renders `[ label (bold fg0) ........ counter (dim fg2) ]` at the same
/// padding profile as the data rows so the two read as one stack.
fn dropdown_header_row<'a, Message: 'a>(label: &str, counter: &str) -> Element<'a, Message> {
    let label_text = text(label.to_string())
        .size(MENU_TEXT_SIZE)
        .font(theme::weighted_ui_font(iced::font::Weight::Bold))
        .color(theme::fg0());

    let counter_text = text(counter.to_string())
        .size(MENU_TEXT_SIZE)
        .font(theme::ui_font())
        .color(theme::fg2());

    let row_content = row![
        label_text,
        iced::widget::Space::new().width(Length::Fill),
        counter_text,
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center);

    container(row_content)
        .width(Length::Fill)
        .padding(iced::Padding {
            left: 12.0,
            right: 16.0,
            top: 8.0,
            bottom: 8.0,
        })
        .boxed()
}

// ============================================================================
// Widget
// ============================================================================

/// Optional menu header — a single non-clickable row at the top of the
/// dropdown panel that names the menu and shows a "{active} / {total}"
/// counter. Used by [`library_selector_popover`] to surface the popover
/// title + active-libraries count without burning one of the toggle
/// rows for it.
#[derive(Clone)]
struct DropdownHeader {
    label: String,
    counter: String,
}

/// The edge of its trigger a menu lines up with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuEdge {
    /// Under a trigger at the far end of a bar's controls: the menu reaches
    /// back over the content.
    Right,
    /// Under a trigger that leads its bar.
    Left,
}

pub(crate) struct CheckboxDropdown<'a, Key, Message> {
    trigger: Element<'a, Message>,
    /// Which edge of the trigger the menu hangs from.
    edge: MenuEdge,
    items: Vec<DropdownItemData<Key>>,
    on_item_toggle: Box<dyn Fn(Key) -> Message + 'a>,
    /// Emitted with `Some(trigger_bounds)` to request open at those bounds, or
    /// `None` to request close.
    on_open_change: Box<dyn Fn(Option<Rectangle>) -> Message + 'a>,
    /// Whether the dropdown should currently render. Mirrors the parent's
    /// `Nokkvi.open_menu == Some(OpenMenu::CheckboxDropdown { .. })` for this
    /// widget's view.
    is_open: bool,
    /// Trigger bounds captured by the parent at open time (lives in
    /// `OpenMenu::CheckboxDropdown { trigger_bounds }`). The overlay anchors
    /// below this rectangle.
    trigger_bounds: Option<Rectangle>,
    /// Optional non-clickable header row at the top of the menu. `None`
    /// (the default) preserves the original headless layout used by the
    /// view-column dropdowns.
    header: Option<DropdownHeader>,
    /// Fixed menu width in pixels. Column dropdowns use
    /// [`MENU_MIN_WIDTH`]; the library selector overrides this with
    /// [`LIBRARY_SELECTOR_WIDTH`] for the wider two-column layout.
    menu_width: f32,
    /// Cached menu element, rebuilt each frame the dropdown is open. A
    /// [`MenuRows::Month`] brings its own.
    menu: Option<Element<'a, Message>>,
    /// When `true` (action dropdowns), selecting a row publishes
    /// `on_open_change(None)` in the same frame the row fires its action, so the
    /// menu closes on click. Checkbox dropdowns pass `false` and stay open.
    close_on_click: bool,
}

/// A left press or a finger's: what opens a menu and picks its rows.
fn is_primary_press(event: &Event) -> bool {
    matches!(
        event,
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(iced::touch::Event::FingerPressed { .. })
    )
}

/// Tree-state. We still keep `menu_tree` because the overlay's button widgets
/// need their hover/press state to persist across frames; only `Status` is
/// lifted out (now controlled by the parent via `is_open`).
#[derive(Debug)]
struct State {
    menu_tree: widget::Tree,
}

impl State {
    fn new() -> Self {
        Self {
            menu_tree: widget::Tree::empty(),
        }
    }
}

impl<Key, Message> iced::advanced::widget::Meta for CheckboxDropdown<'_, Key, Message> {}

impl<'a, Key, Message> Widget<Message, Theme, iced::Renderer> for CheckboxDropdown<'a, Key, Message>
where
    Key: Copy + 'a,
    Message: Clone + 'a,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::new())
    }

    fn diff(&mut self, tree: &mut widget::Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.trigger));
    }

    fn size(&self) -> Size<Length> {
        self.trigger.size()
    }

    // The trigger fills our bounds exactly (zero translation, same size), so
    // it shares our `Layout` everywhere below.
    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) {
        self.trigger.layout(&mut tree.children[0], renderer, limits);

        tree.size = tree.children[0].size;
    }

    fn operate(
        &mut self,
        tree: &mut widget::Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.trigger
            .operate(&mut tree.children[0], layout, viewport, renderer, operation);
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.trigger.draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // Intercept a left press (or a finger's) on the trigger bounds to
        // toggle open/closed. A menu with no rows never opens: its trigger is
        // a plain label.
        if !self.items.is_empty()
            && is_primary_press(event)
            && cursor.position_over(layout.bounds()).is_some()
        {
            let intent = if self.is_open {
                None
            } else {
                Some(layout.bounds())
            };
            shell.publish((self.on_open_change)(intent));
            shell.capture_event();
            shell.request_redraw();
            return;
        }

        // Forward all other events to the trigger child (e.g. for cursor
        // interaction tracking — the trigger is a plain container, so nothing
        // load-bearing happens here, but pass through for completeness).
        self.trigger.update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if !self.items.is_empty() && cursor.position_over(layout.bounds()).is_some() {
            return mouse::Interaction::Pointer;
        }
        self.trigger
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut widget::Tree,
        layout: Layout,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        let Some(trigger_state) = tree.children.first_mut() else {
            return Vec::new();
        };
        let mut overlays = self.trigger.overlay(
            trigger_state,
            layout,
            renderer,
            viewport,
            translation,
            window,
        );

        let state = tree.state.downcast_mut::<State>();
        let our_overlay = if self.is_open {
            build_overlay(
                state,
                &mut self.menu,
                &self.items,
                self.header.as_ref(),
                self.menu_width,
                self.edge,
                &*self.on_item_toggle,
                &*self.on_open_change,
                (self.trigger_bounds).map(|at| {
                    if at == Rectangle::default() {
                        layout.bounds()
                    } else {
                        at
                    }
                }),
                translation,
                self.close_on_click,
                renderer,
                window,
            )
        } else {
            // Drop any cached menu element + reset the persisted tree so the
            // next open starts fresh.
            self.menu = None;
            state.menu_tree = widget::Tree::empty();
            None
        };

        // The menu goes last so it draws above the trigger's own overlays.
        overlays.extend(our_overlay);
        overlays
    }
}

// ============================================================================
// Overlay Builder
// ============================================================================

#[expect(
    clippy::too_many_arguments,
    reason = "called once, from overlay(), with the widget's fields borrowed separately"
)]
fn build_overlay<'a, 'b, Key, Message>(
    state: &'b mut State,
    menu: &'b mut Option<Element<'a, Message>>,
    items: &[DropdownItemData<Key>],
    header: Option<&DropdownHeader>,
    menu_width: f32,
    edge: MenuEdge,
    on_item_toggle: &dyn Fn(Key) -> Message,
    on_open_change: &'b dyn Fn(Option<Rectangle>) -> Message,
    trigger_bounds: Option<Rectangle>,
    translation: Vector,
    close_on_click: bool,
    renderer: &iced::Renderer,
    window: Size,
) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>>
where
    Key: Copy,
    Message: Clone + 'a,
{
    if items.is_empty() {
        return None;
    }
    // Without trigger bounds we can't anchor the overlay; bail out (this is a
    // transient state — the parent will dispatch the bounds in the same frame).
    let trigger_bounds = trigger_bounds?;

    let m =
        menu.get_or_insert_with(|| build_menu_element(items, header, menu_width, on_item_toggle));
    // diff unconditionally: iced's `Tree::new` no longer eagerly populates children,
    // so the old `is_empty()` guard would leave the overlay rendering against an empty
    // child tree. diff allocates+populates a fresh tree and reconciles a populated one,
    // preserving the menu buttons' state across the per-frame view rebuild.
    state.menu_tree.diff(&mut *m as &mut Element<'a, Message>);

    menu.as_mut().map(|m| {
        overlay::Element::new(Box::new(MenuOverlay::new(
            m,
            state,
            on_open_change,
            trigger_bounds + translation,
            edge,
            close_on_click,
            renderer,
            window,
        )))
    })
}

// ============================================================================
// Menu Overlay
// ============================================================================

/// Space kept between a menu and the window's edges.
const MENU_WINDOW_INSET: f32 = 5.0;
/// Gap between a trigger and its menu.
const MENU_GAP: f32 = 4.0;

/// Where a menu of size `menu` goes for `trigger`: below it and level with its
/// `edge`, so it never looks pulled away from what opened it, then moved
/// inside the `window`. With no room below it goes above the trigger.
fn menu_origin(trigger: Rectangle, edge: MenuEdge, menu: Size, window: Size) -> Point {
    let x = match edge {
        MenuEdge::Right => trigger.x + trigger.width - menu.width,
        MenuEdge::Left => trigger.x,
    };
    let below = trigger.y + trigger.height + MENU_GAP;
    let max_x = window.width - MENU_WINDOW_INSET - menu.width;
    let max_y = window.height - MENU_WINDOW_INSET - menu.height;
    let y = if below > max_y {
        trigger.y - menu.height - MENU_GAP
    } else {
        below
    };
    Point::new(
        x.min(max_x).max(MENU_WINDOW_INSET),
        y.max(MENU_WINDOW_INSET),
    )
}

struct MenuOverlay<'a, 'b, Message> {
    menu: &'b mut Element<'a, Message>,
    state: &'b mut State,
    on_open_change: &'b dyn Fn(Option<Rectangle>) -> Message,
    trigger_bounds: Rectangle,
    /// Action dropdowns (`close_on_click = true`) dismiss on row selection;
    /// checkbox dropdowns stay open. See [`MenuRows`].
    close_on_click: bool,
    /// The menu content's layout: the visible menu, in window coordinates.
    layout: Layout,
}

impl<'a, 'b, Message> MenuOverlay<'a, 'b, Message> {
    /// Lays the menu out by `trigger_bounds` (window coordinates); see
    /// [`menu_origin`].
    #[expect(
        clippy::too_many_arguments,
        reason = "called once, from build_overlay(), which holds each part on its own"
    )]
    fn new(
        menu: &'b mut Element<'a, Message>,
        state: &'b mut State,
        on_open_change: &'b dyn Fn(Option<Rectangle>) -> Message,
        trigger_bounds: Rectangle,
        edge: MenuEdge,
        close_on_click: bool,
        renderer: &iced::Renderer,
        window: Size,
    ) -> Self {
        let limits = layout::Limits::new(Size::ZERO, window)
            .width(Length::Shrink)
            .height(Length::Shrink);

        menu.layout(&mut state.menu_tree, renderer, &limits);

        let menu_size = state.menu_tree.size;
        let origin = menu_origin(trigger_bounds, edge, menu_size, window);

        Self {
            menu,
            state,
            on_open_change,
            trigger_bounds,
            close_on_click,
            layout: Layout::new(menu_size).move_to(origin),
        }
    }
}

impl<Message> overlay::Overlay<Message, Theme, iced::Renderer> for MenuOverlay<'_, '_, Message> {
    fn update(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        shell: &mut Shell<'_, Message>,
    ) {
        // Escape / outside-press dismissal — see `widgets::menu_dismiss` for
        // the capture semantics (outside presses deliberately stay
        // uncaptured). The trigger rect counts as inside because the trigger's
        // own Widget::update toggles when pressed, so we leave that case alone.
        if menu_dismiss::handle_dismiss(
            event,
            shell,
            || {
                menu_dismiss::press_began(event)
                    && cursor.position_over(self.layout.bounds()).is_none()
                    && cursor.position_over(self.trigger_bounds).is_none()
            },
            || (self.on_open_change)(None),
        ) {
            return;
        }

        let menu_layout = self.layout;
        let menu_bounds = menu_layout.bounds();

        // Forward to menu content so item mouse_areas fire on_press. Checkbox
        // rows stay open on click (the user can flip several toggles in one
        // open); action rows are closed just below via `close_on_click`.
        self.menu.update(
            &mut self.state.menu_tree,
            event,
            menu_layout,
            cursor,
            renderer,
            shell,
            &menu_bounds,
        );

        // A press inside stops here, between the rows (a title, a divider, the
        // frame) too: what the menu covers must not take it.
        //
        // Action dropdowns dismiss on selection: the child `mouse_area` above
        // already published the row's action into `shell` for this press (and
        // captured the event); publish the close in the same frame so the menu
        // goes away, then capture so a press that landed on the menu's own
        // padding (not on a row, so the child never captured) can't also click
        // through to the view behind. Outside presses were handled by
        // `handle_dismiss` (deliberately uncaptured so the click can switch to
        // another menu's trigger), and a press on the trigger never reaches this
        // overlay — the trigger's own `Widget::update` toggles it. Mirrors the
        // "publish action then SetOpenMenu(None)" contract of the context-menu /
        // hamburger action menus. The left button and a finger, as the rows
        // and the trigger take them.
        if is_primary_press(event) && cursor.position_over(menu_bounds).is_some() {
            if self.close_on_click {
                shell.publish((self.on_open_change)(None));
            }
            shell.capture_event();
        }
        menu_dismiss::keep_wheel(event, cursor.is_over(menu_bounds), shell);
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        cursor: mouse::Cursor,
    ) {
        let menu_layout = self.layout;

        // The menu draws in its own layer (above the widgets under it), grown
        // so the drop shadow isn't scissored.
        renderer.with_layer(menu_layer_bounds(menu_layout.bounds()), |renderer| {
            self.menu.draw(
                &self.state.menu_tree,
                renderer,
                theme,
                style,
                menu_layout,
                cursor,
                &menu_layout.bounds(),
            );
        });
    }

    fn mouse_interaction(
        &self,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let menu_layout = self.layout;
        let over = self.menu.mouse_interaction(
            &self.state.menu_tree,
            menu_layout,
            cursor,
            &menu_layout.bounds(),
            renderer,
        );
        // Between the rows the pointer is still the menu's: `None` would hand
        // it to what lies under, which lit up as if it were hovered.
        if over == mouse::Interaction::None && cursor.is_over(menu_layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            over
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On the line the toolbar shares with the tabs a menu button's tooltip
    /// hangs below it, where its open menu covered all of it but its end. A
    /// page's own toolbar keeps it (above the button, clear of the menu).
    #[test]
    fn an_open_menu_drops_the_tooltip_it_would_cover() {
        use crate::widgets::view_header::ToolbarRoom;
        let line = ToolbarRoom::line(600.0, 38.0).icon_cell();
        let page = ToolbarRoom::header(600.0, false).icon_cell();
        use crate::widgets::menu_chrome::tip_shows;
        assert!(tip_shows(line.tip(), false));
        assert!(!tip_shows(line.tip(), true));
        assert!(tip_shows(page.tip(), false));
        assert!(tip_shows(page.tip(), true));
    }

    /// Placeholder message used by the smoke tests below. Mirrors the shape a
    /// real call site (e.g. the library-filter popover) would use: one Toggle
    /// arm for item presses and one OpenChange arm for trigger / outside-click
    /// / Escape events.
    #[derive(Debug, Clone)]
    enum TestMessage {
        Toggle(i32),
        OpenChange(Option<iced::Rectangle>),
    }

    /// Where a 300 x 120 menu lands in a 566 x 700 window, for a trigger
    /// 24 px tall at `(x, y)`.
    fn origin(edge: MenuEdge, x: f32, y: f32, width: f32) -> (f32, f32) {
        let trigger = Rectangle {
            x,
            y,
            width,
            height: 24.0,
        };
        let at = menu_origin(
            trigger,
            edge,
            Size::new(300.0, 120.0),
            Size::new(566.0, 700.0),
        );
        (at.x, at.y)
    }

    #[test]
    fn a_menu_hangs_from_the_edge_its_trigger_asks_for() {
        assert_eq!(origin(MenuEdge::Right, 400.0, 32.0, 24.0), (124.0, 60.0));
        assert_eq!(origin(MenuEdge::Left, 120.0, 32.0, 200.0), (120.0, 60.0));
    }

    /// A view menu is as wide as its rows need, from the menus' least width,
    /// not an action menu's 300 px; a long key widens it.
    #[test]
    fn a_view_menu_is_as_wide_as_its_rows_need() {
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        let width = |hotkey: Option<&str>| {
            view_menu(
                iced::widget::Space::new().boxed(),
                vec![ViewRow {
                    message: TestMessage::Toggle(0),
                    icon: "assets/icons/disc-3.svg",
                    label: "Albums",
                    hotkey: hotkey.map(str::to_string),
                    state: TabState::Current,
                }],
                TestMessage::OpenChange,
                Some(Rectangle::default()),
            )
            .menu_width
        };
        assert_eq!(width(Some("2")), MENU_MIN_WIDTH);
        let long = "Super + Ctrl + Shift + Alt + PageDown";
        assert_eq!(width(Some(long)), view_row_width("Albums", Some(long)));
        assert!(width(Some(long)) > MENU_MIN_WIDTH);
    }

    /// A press on a trigger with no rows opens nothing and passes on; with
    /// rows a mouse press and a finger both open the menu at the trigger.
    #[tokio::test]
    async fn a_menu_with_no_rows_takes_no_press() {
        let renderer = crate::test_helpers::software_renderer().await;
        let menu = |rows: usize| {
            view_menu(
                iced::widget::Space::new()
                    .width(Length::Fixed(80.0))
                    .height(Length::Fixed(24.0))
                    .boxed(),
                vec![
                    ViewRow {
                        message: TestMessage::Toggle(0),
                        icon: "assets/icons/disc-3.svg",
                        label: "Albums",
                        hotkey: None,
                        state: TabState::Idle,
                    };
                    rows
                ],
                TestMessage::OpenChange,
                None,
            )
            .boxed()
        };
        let size = Size::new(80.0, 24.0);
        let pressed = crate::test_helpers::press(&renderer, menu(0), size, (10.0, 10.0));
        assert!(pressed.sent.is_empty() && !pressed.captured);
        let pressed = crate::test_helpers::press(&renderer, menu(1), size, (10.0, 10.0));
        assert!(pressed.captured);
        assert!(matches!(
            pressed.sent.as_slice(),
            [TestMessage::OpenChange(Some(at))] if *at == Rectangle::with_size(size)
        ));
        // Nothing to press, no hand over it.
        let hand = |rows| {
            let mut shown = menu(rows);
            let tree = crate::test_helpers::mount(&renderer, &mut shown, size);
            let over = shown.mouse_interaction(
                &tree,
                Layout::new(tree.size),
                mouse::Cursor::Available(Point::new(10.0, 10.0)),
                &Rectangle::with_size(size),
                &renderer,
            );
            over == mouse::Interaction::Pointer
        };
        assert_eq!([hand(0), hand(1)], [false, true]);
        assert!(is_primary_press(&Event::Touch(
            iced::touch::Event::FingerPressed {
                id: iced::touch::Finger(0),
                position: Point::ORIGIN,
            }
        )));
        assert!(!is_primary_press(&Event::Mouse(
            mouse::Event::ButtonPressed(mouse::Button::Right)
        )));
    }

    /// A finger works a menu as the left button does: on the trigger it opens
    /// and closes it, on a row it picks (a toggle's menu stays, a command's
    /// goes), outside it closes the menu and passes on to what it landed on (a
    /// list to scroll, another menu's trigger). Sliding and lifting do nothing.
    #[tokio::test]
    async fn a_finger_works_a_menu_as_the_mouse_does() {
        use iced::touch::Event::{FingerLifted, FingerMoved, FingerPressed};

        use crate::test_helpers::{finger, send, send_to_overlay};
        let renderer = crate::test_helpers::software_renderer().await;
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        let window = Size::new(600.0, 400.0);
        let at = Rectangle::new(Point::ORIGIN, Size::new(80.0, 24.0));
        let trigger = || {
            iced::widget::Space::new()
                .width(Length::Fixed(at.width))
                .height(Length::Fixed(at.height))
                .boxed()
        };
        let checks = |open: bool| {
            let rows = vec![(1, "Stars", true), (2, "Plays", false)];
            let open_at = open.then_some(at);
            checkbox_dropdown(
                trigger(),
                rows,
                TestMessage::Toggle,
                TestMessage::OpenChange,
                open,
                open_at,
            )
            .boxed()
        };
        let actions = || {
            action_menu(
                trigger(),
                MenuEdge::Left,
                vec![(1, "assets/icons/disc-3.svg", "Push", "")],
                TestMessage::Toggle,
                TestMessage::OpenChange,
                true,
                Some(at),
            )
            .boxed()
        };
        let pressed = |at| finger(|id, position| FingerPressed { id, position }, at);
        let others = |at| {
            [
                finger(|id, position| FingerMoved { id, position }, at),
                finger(|id, position| FingerLifted { id, position }, at),
            ]
        };
        let (on_trigger, on_row, outside) = ((10.0, 10.0), (40.0, 42.0), (500.0, 300.0));

        for open in [false, true] {
            let event = pressed(on_trigger);
            let took = send(&renderer, checks(open), window, &event, on_trigger);
            assert!(took.captured);
            assert!(matches!(
                took.sent.as_slice(),
                [TestMessage::OpenChange(bounds)] if bounds.is_none() == open
            ));
            for event in others(on_trigger) {
                let took = send(&renderer, checks(open), window, &event, on_trigger);
                assert!(took.sent.is_empty() && !took.captured, "{event:?}");
            }
        }

        let menu =
            |element, event: &Event, at| send_to_overlay(&renderer, element, window, event, at);
        let took = menu(checks(true), &pressed(on_row), on_row);
        assert!(took.captured);
        assert!(matches!(took.sent.as_slice(), [TestMessage::Toggle(1)]));
        let took = menu(actions(), &pressed(on_row), on_row);
        assert!(took.captured);
        assert!(matches!(
            took.sent.as_slice(),
            [TestMessage::Toggle(1), TestMessage::OpenChange(None)]
        ));

        for element in [checks(true), actions()] {
            let took = menu(element, &pressed(outside), outside);
            assert!(!took.captured, "the press goes on to what is under it");
            assert!(matches!(
                took.sent.as_slice(),
                [TestMessage::OpenChange(None)]
            ));
        }
        // The trigger's own press closes it, once.
        assert!(
            menu(actions(), &pressed(on_trigger), on_trigger)
                .sent
                .is_empty()
        );
        for at in [on_row, outside] {
            for event in others(at) {
                let took = menu(actions(), &event, at);
                assert!(took.sent.is_empty(), "{event:?} at {at:?}");
            }
        }
    }

    /// The columns menu of a list: a chip picks and leaves the menu open, as a
    /// tick does, each of the two on a line and the dim one too. A title, the
    /// divider, the frame and the place beside a last lone tick pick nothing,
    /// and the press stops there: the row under the menu must not take it, nor
    /// light up under the pointer.
    #[tokio::test]
    async fn a_choice_over_checks_stays_open_and_takes_every_press_on_it() {
        use crate::test_helpers::{mount, send_to_overlay};
        let renderer = crate::test_helpers::software_renderer().await;
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        let window = Size::new(600.0, 400.0);
        let at = Rectangle::new(Point::new(300.0, 0.0), Size::new(80.0, 24.0));
        let menu = || {
            HeaderMenu::view_columns(
                crate::View::Queue,
                Vec::new(),
                |column: i32| format!("tick {column}"),
                |menu| format!("{:?}", menu.is_some()),
                Some(at),
            )
            .with_rows(list_rows())
        };
        let width = menu().unbuttoned().menu_width;
        assert!(width >= MENU_MIN_WIDTH);

        // Press and let go down the whole menu, over the first chip's middle.
        let mut element = menu().unbuttoned().boxed();
        let mut tree = mount(&renderer, &mut element, window);
        let laid = Layout::new(tree.size);
        let mut overlays = element.overlay(
            &mut tree,
            laid,
            &renderer,
            &Rectangle::with_size(window),
            Vector::ZERO,
            window,
        );
        let overlay = overlays.last_mut().expect("the menu").as_overlay_mut();
        let left = at.x + at.width - width + MENU_PADDING + GROUP_PAD + 20.0;
        let right = at.x + at.width - width / 2.0 + GROUP_PAD + 20.0;
        let mut picked = Vec::new();
        let mut inside = 0;
        for (x, y) in (0..800).map(|at| (if at < 400 { left } else { right }, at % 400)) {
            let position = Point::new(x, y as f32 + 0.5);
            let cursor = mouse::Cursor::Available(position);
            if overlay.mouse_interaction(cursor, &renderer) == mouse::Interaction::None {
                continue;
            }
            inside += 1;
            for event in [
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ] {
                let press = matches!(event, mouse::Event::ButtonPressed(_));
                let took = crate::test_helpers::answer(|shell| {
                    overlay.update(&Event::Mouse(event), cursor, &renderer, shell);
                });
                assert!(took.captured || !press, "a press at {y} went through");
                picked.extend(took.sent);
            }
        }
        assert!(inside > 200, "{inside} px of menu");
        picked.dedup();
        let chips = |name: &String| !name.starts_with("tick");
        let (chips, ticks): (Vec<_>, Vec<_>) = picked.into_iter().partition(chips);
        assert_eq!(chips[..2], ["one", "tight"], "down the left side");
        assert_eq!(
            ticks,
            ["tick 1", "tick 3", "tick 4", "tick 2", "tick 4"],
            "the lone third tick has nothing beside it, the dim one a whole line"
        );

        // Outside it the menu closes, as ever.
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let out = send_to_overlay(
            &renderer,
            menu().unbuttoned().boxed(),
            window,
            &press,
            (20.0, 380.0),
        );
        assert_eq!(out.sent, ["false"]);
        assert!(!out.captured);
    }

    /// The rows of a list's menu: two choices, three ticks and a dim one.
    fn list_rows() -> MenuRows<String> {
        let choice = |title, options: &[(&str, &'static str)]| MenuChoice {
            title,
            options: (options.iter().enumerate())
                .map(|(at, (key, label))| ((*key).to_string(), (*label).into(), at == 0))
                .collect(),
        };
        let checks = [
            (1, "Song Count", None),
            (2, "Plays", None),
            (3, "Love", None),
            (4, "Album Headers", Some("(sort by Album or Artist)")),
        ];
        MenuRows::ChoicesAndChecks {
            choices: vec![
                choice(
                    "Row Height in Every List",
                    &[("one", "One Line"), ("two", "Two Lines")],
                ),
                choice(
                    "Spacing in Every List",
                    &[("tight", "Tight"), ("medium", "Medium"), ("roomy", "Roomy")],
                ),
            ],
            group: "Columns in Songs",
            checks: (checks.into_iter())
                .map(|(column, label, idle)| MenuCheck {
                    message: format!("tick {column}"),
                    label,
                    checked: true,
                    idle,
                })
                .collect(),
        }
    }

    /// The menu is wide enough for its chips and its ticks on one line and its
    /// titles whole, in either corner style.
    #[tokio::test]
    async fn a_choice_menu_holds_its_chips_on_one_line() {
        let renderer = crate::test_helpers::software_renderer().await;
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        let rounded = crate::theme::rounded_mode();
        for mode in [
            nokkvi_data::types::player_settings::RoundedMode::Off,
            nokkvi_data::types::player_settings::RoundedMode::On,
        ] {
            crate::theme::set_rounded_mode(mode);
            let MenuRows::ChoicesAndChecks {
                choices,
                group,
                checks,
            } = list_rows()
            else {
                unreachable!("a list's rows")
            };
            let inner = choices_menu_width(&choices, group, &checks) - 2.0 * MENU_PADDING;
            let tall = |row, width: f32| {
                crate::test_helpers::laid_out(&renderer, row, Size::new(width, 200.0)).height
            };
            for choice in choices {
                let options: Vec<_> = (choice.options.into_iter())
                    .map(|(_, label, picked)| (1, label, picked))
                    .collect();
                let row = || dropdown_choice(choice.title, &options, &TestMessage::Toggle);
                assert_eq!(tall(row(), inner), tall(row(), 1000.0), "{mode:?}");
            }
            let pair = || dropdown_check_pair(&[(1, "Song Count", true)], &TestMessage::Toggle);
            assert_eq!(tall(pair(), inner), tall(pair(), 1000.0), "{mode:?}");
        }
        crate::theme::set_rounded_mode(rounded);
    }

    #[test]
    fn an_action_menu_is_as_wide_as_its_widest_row_needs() {
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        let menu = |subtitle: &'static str| -> CheckboxDropdown<'static, i32, TestMessage> {
            action_menu(
                iced::widget::Space::new().boxed(),
                MenuEdge::Left,
                vec![(0, "assets/icons/save.svg", "Save", subtitle)],
                TestMessage::Toggle,
                TestMessage::OpenChange,
                false,
                None,
            )
        };
        assert_eq!(menu("").menu_width, ACTION_MENU_WIDTH);
        let long = "A consequence so long that no font fits it into the usual width";
        assert_eq!(menu(long).menu_width, action_row_width("Save", long));
        assert!(menu(long).menu_width > ACTION_MENU_WIDTH);
    }

    #[test]
    fn a_menu_stays_inside_the_window() {
        // Leading the window: the inset, not the trigger's own edge.
        assert_eq!(origin(MenuEdge::Left, 0.0, 32.0, 200.0).0, 5.0);
        // A pane against the window's right side has no room to its right.
        assert_eq!(origin(MenuEdge::Left, 400.0, 32.0, 160.0).0, 261.0);
        // Too near the left for a right-aligned one.
        assert_eq!(origin(MenuEdge::Right, 100.0, 32.0, 24.0).0, 5.0);
        // No room below: above the trigger.
        assert_eq!(origin(MenuEdge::Left, 120.0, 660.0, 200.0).1, 536.0);
    }

    /// Which of `names` have their box ticked in the menu of `dropdown`, as it
    /// is drawn.
    fn ticked<Key: Copy, Message: Clone>(
        renderer: &mut iced::Renderer,
        dropdown: &CheckboxDropdown<'_, Key, Message>,
        names: &[&str],
    ) -> Vec<bool> {
        let menu = || {
            let (items, header) = (&dropdown.items, dropdown.header.as_ref());
            build_menu_element(
                items,
                header,
                dropdown.menu_width,
                &*dropdown.on_item_toggle,
            )
        };
        let width = dropdown.menu_width;
        let shown = crate::views::header_row::shown::texts(menu(), width, 200.0, renderer);
        let size = Size::new(width as u32, 200);
        let shot = crate::test_helpers::picture(renderer, menu(), size);
        let fill = theme::accent_fill().into_rgba8();
        let is_ticked = |name: &&str| {
            let row = shown.iter().find(|(text, _)| text == name);
            let (_, bounds) = row.expect("its row");
            // The pixels before the name, along its middle.
            let line = bounds.center_y() as usize * width as usize;
            let before = &shot[4 * line..4 * (line + bounds.x as usize)];
            before.chunks(4).any(|px| px[..3] == fill[..3])
        };
        names.iter().map(is_ticked).collect()
    }

    /// The columns menu: a tick at each column that shows, and a press on a
    /// row switches that column with the menu left open.
    #[tokio::test]
    async fn a_columns_menu_ticks_and_switches_its_own_columns() {
        let mut renderer = crate::test_helpers::software_renderer().await;
        let columns = [("Stars", true), ("Album", false), ("Duration", true)];
        let menu = || {
            HeaderMenu::columns(
                columns.map(|(name, on)| (name, name, on)).to_vec(),
                str::to_string,
                |trigger_bounds| OpenMenu::CheckboxDropdownPreview { trigger_bounds },
                |menu| format!("{menu:?}"),
                Some(Rectangle::with_size(Size::new(44.0, 50.0))),
            )
            .button(IconCell::full())
        };
        let names = columns.map(|(name, _)| name);
        let shows = columns.map(|(_, on)| on);
        assert_eq!(ticked(&mut renderer, &menu(), &names), shows);
        let window = Size::new(300.0, 300.0);
        let sent = crate::test_helpers::Hand::new(&renderer, menu(), window).down(None);
        // On the button over it and below it, a press closes the menu.
        assert_eq!(sent, ["None", "Stars", "Album", "Duration", "None"]);
    }

    /// A menu of commands runs the one that is pressed and closes.
    #[tokio::test]
    async fn a_header_menu_of_commands_runs_the_one_pressed_and_closes() {
        let renderer = crate::test_helpers::software_renderer().await;
        let command = |name: &'static str, icon| (name.to_string(), icon, name, "What it does");
        let menu = HeaderMenu::actions(
            "assets/icons/arrow-down-up.svg",
            "Server queue (push / pull)",
            vec![
                command("Push", "assets/icons/arrow-up-to-line.svg"),
                command("Pull", "assets/icons/arrow-down-to-line.svg"),
            ],
            |trigger_bounds| OpenMenu::QueueSync { trigger_bounds },
            |menu| format!("{menu:?}"),
            Some(Rectangle::with_size(Size::new(44.0, 50.0))),
        )
        .button(IconCell::full());
        let window = Size::new(400.0, 300.0);
        let sent = crate::test_helpers::Hand::new(&renderer, menu, window).down(None);
        let sent = sent.join(" ");
        assert!(sent.contains("Push None Pull None"), "{sent}");
    }

    /// The song counts end at the header's edge however long they are: the name
    /// gives way. A name of a fixed width left them 38 px, and "17,652" ran 9 px
    /// past "684" and the header's "2 / 2".
    #[tokio::test]
    async fn the_libraries_counts_end_at_one_edge() {
        use crate::{
            test_helpers::{mount, software_renderer},
            widgets::text_measure::{TextFace, text_width},
        };
        /// The last text of a row: where it ends and how wide it is.
        fn last_text(tree: &iced::advanced::widget::Tree, at: f32) -> (f32, f32) {
            let at = at + tree.translation.x;
            tree.children
                .last()
                .map_or((at + tree.size.width, tree.size.width), |last| {
                    last_text(last, at)
                })
        }
        let renderer = software_renderer().await;
        let _guard = theme::THEME_MODE_LOCK.lock();
        let max = Size::new(LIBRARY_SELECTOR_WIDTH - 2.0 * MENU_PADDING, 40.0);
        let mut rows = vec![("2 / 2", dropdown_header_row("Active Libraries", "2 / 2"))];
        for count in ["684", "17,652", "1,234,567"] {
            for name in [
                "Lossless",
                "A library with a name longer than the menu has room for",
            ] {
                let row = dropdown_item_two_column(name, count, true, TestMessage::Toggle(1));
                rows.push((count, row));
            }
        }
        let face = TextFace::new(MENU_TEXT_SIZE, theme::ui_font());
        for (count, mut row) in rows {
            let (end, width) = last_text(&mount(&renderer, &mut row, max), 0.0);
            assert!(
                (end - (max.width - 16.0)).abs() < 1.01,
                "{count} ends at {end}"
            );
            let needs = text_width(count, face);
            assert!(width + 1.01 > needs, "{count} has {width} of {needs}");
        }
    }

    /// Every library with its song count, how many are on, and a tick at those.
    #[tokio::test]
    async fn the_library_menu_names_counts_and_ticks_the_libraries() {
        use crate::{
            test_helpers::{Hand, software_renderer},
            views::header_row::shown::texts,
        };

        let mut renderer = software_renderer().await;
        let libraries = [
            (1, "Music Library", "13,627", true),
            (2, "Longmont Potion Castle", "412", false),
            (3, "Field Recordings", "58", true),
        ];
        let items = libraries.map(|(key, name, songs, on)| (key, name.into(), songs.into(), on));
        let popover = library_selector_popover(
            items.to_vec(),
            2,
            3,
            TestMessage::Toggle,
            TestMessage::OpenChange,
            true,
            Some(Rectangle::with_size(Size::new(40.0, 40.0))),
        );
        let menu = || {
            let (items, header) = (&popover.items, popover.header.as_ref());
            build_menu_element(items, header, popover.menu_width, &*popover.on_item_toggle)
        };
        let size = Size::new(LIBRARY_SELECTOR_WIDTH, 200.0);
        let shown = texts(menu(), size.width, size.height, &renderer);
        let said: Vec<_> = shown.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(said[..2], ["Active Libraries", "2 / 3"]);
        let rows = libraries
            .iter()
            .flat_map(|(_, name, songs, _)| [*name, *songs]);
        assert_eq!(said[2..], rows.collect::<Vec<_>>());

        let names = libraries.map(|(_, name, ..)| name);
        let on = libraries.map(|(.., on)| on);
        assert_eq!(ticked(&mut renderer, &popover, &names), on);
        let sent = Hand::new(&renderer, menu(), size).down(None);
        let toggled = matches!(
            sent[..],
            [
                TestMessage::Toggle(1),
                TestMessage::Toggle(2),
                TestMessage::Toggle(3)
            ]
        );
        assert!(toggled, "{sent:?}");
    }
}
