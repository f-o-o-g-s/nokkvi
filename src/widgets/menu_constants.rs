//! Shared sizing constants and shadow-halo helpers for menu-style widgets.
//!
//! Consolidates the `MENU_*` literals that were previously duplicated across
//! `context_menu.rs`, `checkbox_dropdown.rs`, `hamburger_menu.rs`, and
//! `player_modes_menu.rs`. Hamburger and player-modes menus deliberately use
//! distinct widths (180 vs 220 px) because the latter carries longer rows like
//! "Visualizer: On" — they are kept as separate named constants here so a
//! future agent does not collapse them by mistake.
//!
//! Also owns the [`MENU_SHADOW`] drop-shadow and [`menu_layer_bounds`], the
//! draw layer every menu overlay uses so its shadow halo isn't scissored —
//! see those items for the full mechanism.
//!
//! Module-level UPPER_SNAKE matches the longstanding flat-literal widget
//! constant pattern (`TAB_BAR_HEIGHT`, `MAX_BARS`, `HEADER_HEIGHT`, etc.).
//! These are intentionally not part of `theme.rs` because they are widget
//! geometry, not theme palette.

use iced::Rectangle;

/// Canonical minimum width for context-menu and checkbox-dropdown menus (px).
///
/// `hamburger_menu` and `player_modes_menu` use distinct values because they
/// are anchor-positioned (right-aligned in the nav bar / player bar) and need
/// known fixed widths, not minimums. See `MENU_HAMBURGER_WIDTH` and
/// `MENU_PLAYER_MODES_WIDTH` for those.
pub(crate) const MENU_MIN_WIDTH: f32 = 180.0;

/// Fixed width of the right-anchored hamburger menu dropdown (px).
///
/// Sized to fit "Switch to Light Mode" / "Switch to Dark Mode" plus the
/// 10-px left padding without truncation, matching the visual chrome the
/// human owner has already approved across builds.
pub(crate) const MENU_HAMBURGER_WIDTH: f32 = 180.0;

/// Fixed width of the player-modes (kebab) menu dropdown (px).
///
/// Wider than `MENU_HAMBURGER_WIDTH` because rows here embed live state
/// (e.g. "Crossfade: 8s", "Repeat: One") that runs longer than the
/// hamburger menu's static labels. The divergence is intentional —
/// do not collapse the two constants into one.
pub(crate) const MENU_PLAYER_MODES_WIDTH: f32 = 220.0;

/// Leading icon size inside menu rows (px). Matches the check / chevron / kebab
/// glyphs across `context_menu`, `checkbox_dropdown`, and `player_modes_menu`.
pub(crate) const MENU_ICON_SIZE: f32 = 14.0;

/// Body text size inside menu rows (px).
pub(crate) const MENU_TEXT_SIZE: f32 = 13.0;

/// Vertical height allocated to a single menu item (px).
pub(crate) const MENU_ITEM_HEIGHT: f32 = 28.0;

/// What each of a menu's `rows` rows gives up of its height where the menu is
/// `over` px too tall for its window: what is over, shared among them, up to
/// the `spare` px a row has beside its words (past that the menu scrolls or is
/// cut). A menu that fits gives up nothing.
pub(crate) fn row_gives_up(over: f32, rows: usize, spare: f32) -> f32 {
    /// Rows that fill the room to the last bit can round over it, and iced
    /// draws a scrollbar for that.
    const HAIR: f32 = 0.05;
    if over > 0.0 {
        ((over + HAIR) / rows.max(1) as f32).min(spare)
    } else {
        0.0
    }
}

/// Vertical padding applied above and below the menu's outermost border (px).
pub(crate) const MENU_PADDING: f32 = 4.0;

/// Thickness of the divider line between a menu's row groups (px).
pub(crate) const MENU_SEPARATOR_HEIGHT: f32 = 1.0;

/// Space kept above and below a divider line (px).
pub(crate) const MENU_SEPARATOR_VPAD: f32 = 4.0;

/// Total vertical space a divider takes: the line and the space around it.
/// The hand-drawn menus (`hamburger_menu`, `player_modes_menu`) share it; a
/// press there picks no row.
pub(crate) const MENU_SEPARATOR_ROW_HEIGHT: f32 = MENU_SEPARATOR_HEIGHT + MENU_SEPARATOR_VPAD * 2.0;

/// Drop-shadow elevation applied to every dropdown / kebab / right-click /
/// popover menu surface — `context_menu`, `checkbox_dropdown` (incl. the
/// library-selector popover), `hamburger_menu`, and `player_modes_menu`.
///
/// Style is inspired by the scrub-handle shadow at `progress_bar.rs:563`
/// (downward-only offset, semi-transparent black, soft blur), scaled up
/// for a panel-sized surface rather than a 14 px round slider handle.
/// Theme-agnostic black α reads correctly on both light and dark `bg1`
/// menu backgrounds, so the constant is `const`-evaluated rather than
/// theme-derived.
pub(crate) const MENU_SHADOW: iced::Shadow = iced::Shadow {
    color: iced::Color::from_rgba(0.0, 0.0, 0.0, 0.5),
    offset: iced::Vector::new(0.0, 4.0),
    blur_radius: 6.0,
};

/// Halo padding (px) a menu overlay's draw layer extends past the visible menu
/// on every side, so the [`MENU_SHADOW`] tail isn't scissored.
///
/// iced runs every `overlay::Overlay::draw` in the caller's layer; a menu draws
/// in a layer of its own (so it sits above the widgets under it), and that
/// layer's scissor is [`menu_layer_bounds`]: the visible menu rectangle grown
/// by this padding. Hit testing, background quads, items and hosted child
/// layouts all use the visible rectangle. Mirrors the `shadow_overflow = 6.0`
/// trick used for the scrub-handle shadow at `progress_bar.rs:537`.
///
/// Sized as `ceil(blur_radius + |offset.y|)` so the worst-case axis (the
/// downward offset + blur) fits cleanly; the same value is applied uniformly
/// to all sides for code simplicity — the over-inflated top / sides cost
/// only invisible scissor area, not extra drawing.
///
/// Kept module-private — call sites use [`menu_layer_bounds`] instead of
/// touching the raw constant.
const MENU_SHADOW_PADDING: f32 = 10.0;

// Compile-time invariants — these are pure constants so they live in
// `const { ... }` rather than runtime assertions (clippy enforces this via
// `assertions_on_constants = "deny"`).

/// Player-modes menu is intentionally wider than the hamburger menu because
/// its rows embed live state ("Crossfade: 8s", etc.) that overflows the
/// hamburger width. Pinning this with a const_assert prevents a future
/// agent from collapsing the two width constants.
const _: () = assert!(
    MENU_PLAYER_MODES_WIDTH > MENU_HAMBURGER_WIDTH,
    "MENU_PLAYER_MODES_WIDTH must stay larger than MENU_HAMBURGER_WIDTH",
);

/// `MENU_SHADOW_PADDING` must accommodate the shadow's full extent (offset
/// magnitude + blur radius) on the worst-case axis, otherwise the per-overlay
/// scissor will clip the shadow halo and the elevation effect disappears.
/// Pinned here so a future agent tuning the shadow values gets a compile-time
/// nudge to update the padding to match.
const _: () = assert!(
    MENU_SHADOW_PADDING >= MENU_SHADOW.blur_radius + MENU_SHADOW.offset.y,
    "MENU_SHADOW_PADDING must cover MENU_SHADOW.blur_radius + offset.y",
);

/// `MENU_SHADOW_PADDING`'s simple uniform-shrink derivation assumes the
/// shadow displaces along the +Y axis only. A non-zero horizontal offset
/// or a negative vertical offset would flip the worst-case axis and
/// require rederiving the padding (currently `blur_radius + offset.y`).
const _: () = assert!(
    MENU_SHADOW.offset.x == 0.0,
    "MENU_SHADOW offset is vertical-only by convention",
);
const _: () = assert!(
    MENU_SHADOW.offset.y >= 0.0,
    "MENU_SHADOW must displace downward — MENU_SHADOW_PADDING math assumes a non-negative offset.y",
);

/// The layer a menu overlay draws in: its `visible` rectangle grown by
/// `MENU_SHADOW_PADDING` on every side, so the [`MENU_SHADOW`] halo survives
/// the layer's scissor. Every menu overlay wraps its `draw` in
/// `renderer.with_layer(menu_layer_bounds(visible), ..)`.
pub(crate) fn menu_layer_bounds(visible: Rectangle) -> Rectangle {
    visible.expand(MENU_SHADOW_PADDING)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hamburger and player-modes menus must keep distinct widths so a
    /// future agent doesn't accidentally collapse them — the player-modes
    /// menu embeds live state labels that overflow the hamburger width.
    #[test]
    fn hamburger_and_player_modes_widths_diverge_intentionally() {
        assert_ne!(
            MENU_HAMBURGER_WIDTH, MENU_PLAYER_MODES_WIDTH,
            "menu widths must stay distinct — see module docs"
        );
    }

    /// `MENU_MIN_WIDTH` matches `MENU_HAMBURGER_WIDTH` today; that's not a
    /// hard requirement, but it's the historical convention — pinning so a
    /// future drift surfaces in CI rather than at visual inspection.
    #[test]
    fn min_width_aligns_with_hamburger_width() {
        assert_eq!(
            MENU_MIN_WIDTH, MENU_HAMBURGER_WIDTH,
            "context-menu / checkbox-dropdown min-width historically matches the hamburger width",
        );
    }
}
