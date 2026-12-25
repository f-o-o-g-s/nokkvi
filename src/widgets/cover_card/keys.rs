//! The card's mode keys: the modes the docked bar has buttons for, less
//! shuffle and repeat, which have toggles in the transport row. Two columns
//! between the rows and the small cover, or small ones on the artist's line
//! ([`KeySpot`]; their sizes are `geometry.rs`'s). Which modes have one is
//! the Card Mode Keys setting's ([`CoverCardKeys`]).

use iced::widget::tooltip::Position;

use super::*;
use crate::widgets::player_bar::ModeKey;

/// An unlit key's ground: black, so it is a darker shade of whatever the
/// card is drawn on, a picture too. Light cards take less of it.
const UNLIT_ON_DARK: f32 = 0.16;
const UNLIT_ON_LIGHT: f32 = 0.05;
/// Its edge: white on a dark card, black on a light one.
const EDGE_ON_DARK: f32 = 0.07;
const EDGE_ON_LIGHT: f32 = 0.085;
/// What is left of a key that does nothing right now (a station plays): its
/// ground and edge, and its icon.
const INERT_GROUND: f32 = 0.45;
const INERT_ICON: f32 = 0.35;

/// How big a key is, and its icon and corners.
#[derive(Clone, Copy)]
struct KeyFace {
    size: Size,
    icon: f32,
    radius: iced::border::Radius,
}

/// A lit key's fill and icon: the accent's own two, or black or white where
/// the theme's ink is too faint on its accent for an icon this small.
fn lit_colors() -> (Color, Color) {
    let fill = theme::accent_fill();
    (fill, icon_on(fill, theme::on_accent_fill()))
}

/// `own` where it reads on `fill`, else the stronger of black and white.
pub(super) fn icon_on(fill: Color, own: Color) -> Color {
    if theme::contrast_ratio(fill, own) >= LIT_CONTRAST {
        own
    } else {
        theme::legible_text_on(fill)
    }
}

/// The least contrast of a lit key's icon on its fill.
const LIT_CONTRAST: f32 = 4.5;

/// Where a key's tooltip opens, how far off, and how much it can say: over the
/// small cover the strip's badge ("RESAMPLED→96k"), elsewhere the sentence that
/// explains it.
#[derive(Clone, Copy)]
struct Tip {
    position: Position,
    gap: f32,
    sentence: bool,
}

/// The dot on a key whose mode is on and does not do what it says: Bit-Perfect
/// while the sound is resampled all the same. In the lit icon's ink, on the
/// accent, with a ring of the accent that cuts it out of the icon beside it.
fn fault_dot(key: Size, ink: Color, fill: Color) -> Element<'static, PlayerBarMessage> {
    // Tight in the corner of a small key, whose icon leaves no more room.
    let (dot, ring, inset) = if key.height >= KEY_WIDTH {
        (5.0, 1.5, 1.0)
    } else {
        (3.0, 1.0, 0.5)
    };
    let side = dot + 2.0 * ring;
    container(
        container(Space::new().width(side).height(side)).style(move |_: &Theme| container::Style {
            background: Some(ink.into()),
            border: Border {
                radius: (side / 2.0).into(),
                width: ring,
                color: fill,
            },
            ..Default::default()
        }),
    )
    .padding(inset)
    .width(Length::Fixed(key.width))
    .height(Length::Fixed(key.height))
    .align_x(Alignment::End)
    .boxed()
}

/// What `key` says on hover.
fn said(key: &ModeKey, sentence: bool) -> String {
    match &key.output {
        Some(status) if sentence => format!("{}\n{}", key.tip, status.words),
        Some(status) => format!("{}\n{}", key.tip, status.badge),
        None => key.tip.to_owned(),
    }
}

/// One key.
fn mode_key(key: ModeKey, face: KeyFace, ink: Ink, tip: Tip) -> Element<'static, PlayerBarMessage> {
    let KeyFace { size, icon, radius } = face;
    let words = said(&key, tip.sentence);
    let lit = key.on && key.enabled;
    let (fill, on_fill) = lit_colors();
    let glyph = svg_icon(key.icon, icon, if lit { on_fill } else { ink.small })
        .opacity(if key.enabled { 1.0 } else { INERT_ICON });
    let (ground, edge) = if lit {
        (fill, theme::highlight_border(fill, 0.45))
    } else {
        let whole = if key.enabled { 1.0 } else { INERT_GROUND };
        let (ground, edge) = if cover_frost::ink_is_light(theme::fg0()) {
            (UNLIT_ON_DARK, faded(Color::WHITE, EDGE_ON_DARK))
        } else {
            (UNLIT_ON_LIGHT, faded(Color::BLACK, EDGE_ON_LIGHT))
        };
        (faded(Color::BLACK, ground * whole), faded(edge, whole))
    };
    let glyph = fixed_centered(glyph.boxed(), size.width, size.height).boxed();
    let resampled = lit && key.output.as_ref().is_some_and(|output| output.resampled);
    let dot = if resampled {
        fault_dot(size, on_fill, fill)
    } else {
        Space::new().boxed()
    };
    let button = button(Stack::with_children([glyph, dot]))
        .padding(0)
        .style(move |_: &Theme, _| button::Style {
            background: Some(ground.into()),
            border: Border {
                color: edge,
                width: 1.0,
                radius,
            },
            ..Default::default()
        })
        .on_press_maybe(key.enabled.then_some(key.message));
    let face = HoverOverlay::new(button)
        .border_radius(radius)
        .on_accent_surface(lit)
        .wash_enabled(key.enabled);
    // Every key takes its own wheel, though only UI Sounds sets something
    // else with it than the card: one kind of widget whatever the mode and
    // its state.
    widgets::menu_chrome::tooltip_wrapped(
        mouse_area(face).on_scroll(key.wheel).boxed(),
        words,
        tip.position,
        tip.gap,
        TIP_WIDTH,
    )
}

/// The keys between the rows and the small cover, [`COLUMN_KEYS`] to a
/// column, the first column next to the cover: the ones that came under the
/// pointer last, so the others keep their seats when a second one opens. Every
/// tooltip opens over the cover, past the keys at its right: nowhere else
/// would it hide no star, heart or key.
pub(super) fn side_keys(
    keys: CardKeys,
    m: Metrics,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    let size = key_size(m);
    let face = KeyFace {
        size,
        icon: if size.height > SMALL_BUTTON {
            SMALL_ICON
        } else {
            14.0
        },
        radius: theme::ui_radius_sm_player(),
    };
    let over_the_cover = KEYS_TO_COVER + BUTTON_INSET;
    let over_cover = |gap| Tip {
        position: Position::Right,
        gap,
        sentence: false,
    };
    let column = |keys: Vec<ModeKey>, gap: f32| {
        iced::widget::Column::with_children(
            keys.into_iter()
                .map(|key| mode_key(key, face, ink, over_cover(gap))),
        )
        .spacing(KEY_GAP)
        .boxed()
    };
    let mut near = keys.standing;
    near.extend(keys.arrived);
    let far = near.split_off(near.len().min(COLUMN_KEYS));
    if far.is_empty() {
        column(near, over_the_cover)
    } else {
        row![
            column(far, over_the_cover + KEY_WIDTH + KEY_GAP),
            column(near, over_the_cover),
        ]
        .spacing(KEY_GAP)
        .boxed()
    }
}

/// The wide card's keys in one row, `side` px square, in the menu's order: a
/// new one opens at the left, so the others and the three dots after them stay
/// where they are. Their tooltips open over the card's top edge, clear of the
/// volume under them.
pub(super) fn key_row(keys: CardKeys, side: f32, ink: Ink) -> Element<'static, PlayerBarMessage> {
    let face = KeyFace {
        size: Size::new(side, side),
        icon: if side >= SMALL_BUTTON {
            SMALL_ICON
        } else {
            14.0
        },
        radius: theme::ui_radius_sm_player(),
    };
    let tip = Tip {
        position: Position::Top,
        gap: 4.0,
        sentence: true,
    };
    let keys = in_a_row(keys).map(|key| mode_key(key, face, ink, tip));
    iced::widget::Row::with_children(keys)
        .spacing(KEY_GAP)
        .boxed()
}

/// `keys` from left to right in a row that ends where it is: the ones that
/// came under the pointer open left of the others, the last one leftmost, so
/// none moves.
fn in_a_row(keys: CardKeys) -> impl Iterator<Item = ModeKey> {
    keys.arrived.into_iter().rev().chain(keys.standing)
}

/// The small keys on the artist's line, each `width` wide, ending on the
/// text's inset.
pub(super) fn small_keys_line(
    keys: CardKeys,
    width: f32,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    let face = KeyFace {
        size: Size::new(width, SMALL_KEY.height),
        icon: SMALL_KEY_ICON.min(width - 3.0),
        radius: theme::ui_radius_xs_player(),
    };
    let tip = Tip {
        position: Position::Bottom,
        gap: 4.0,
        sentence: true,
    };
    let keys = in_a_row(keys).map(|key| mode_key(key, face, ink, tip));
    container(iced::widget::Row::with_children(keys).spacing(SMALL_KEY_GAP))
        .padding(iced::Padding::default().right(BUTTON_INSET))
        .boxed()
}
