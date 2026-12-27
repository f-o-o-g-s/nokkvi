//! Player Bar Component
//!
//! Self-contained player controls bar with message bubbling pattern.
//! Receives pure view data and emits actions for root to process.

use iced::{
    Alignment, Color, Element, Length, Theme, Widget as _,
    advanced::svg::Handle,
    font::Weight,
    mouse::ScrollDelta,
    widget::{Svg, button, column, container, mouse_area, row, svg, text, tooltip},
};
use nokkvi_data::types::player_settings::CoverCardKeys;

use crate::{
    theme, widgets,
    widgets::{
        hover_overlay::HoverOverlay,
        progress_bar::{CapLabel, Playhead},
    },
};

// Player bar dimensions (flat redesign). 72 px in both modes — the design
// CSS specified 64 in flat mode and 72 in rounded, but the 8 px difference
// makes the 44 px mode buttons feel cramped (10 px gap each side) in flat
// vs. floating (14 px gap each side) in rounded. Using 72 in both modes
// gives the transport + mode buttons the same airy breathing room across
// the two visual languages.
const BASE_PLAYER_BAR_HEIGHT: f32 = 72.0;
/// 1 px separator line (theme `border()`) framing the MiniPlayer capsule scrub
/// on its top and bottom edges, matching the app's divider language.
const SCRUB_SEPARATOR_HEIGHT: f32 = 1.0;
/// MiniPlayer bar height — a full-width seek scrub (with elapsed / duration
/// end-caps) rides the top as its own row, framed by a 1 px separator above and
/// below, directly over the content row (sized to the artwork). The scrub is a
/// real layout row, so the bar is taller than the base.
/// `sep + scrub + sep + artwork`.
const MINI_PLAYER_BAR_HEIGHT: f32 =
    2.0 * SCRUB_SEPARATOR_HEIGHT + MINI_SCRUB_HEIGHT + MINI_PLAYER_ARTWORK_SIZE;
/// What the MiniPlayer bar loses while a pane of the layout draws the seek
/// bar (`theme::seek_in_pane`): the scrub row and one of its two separators.
/// The other stays as the bar's top line.
pub(crate) const MINI_SCRUB_EXTENT: f32 = MINI_SCRUB_HEIGHT + SCRUB_SEPARATOR_HEIGHT;
const CONTROL_ROW_HEIGHT: f32 = 44.0;
/// Transport button (prev/play/pause/stop/next) — 40×40, borderless flat icon.
const TRANSPORT_SIZE: f32 = 40.0;
/// Mode toggle button (repeat/shuffle/consume/EQ/SFX/crossfade/visualizer).
/// Flat: 38×44; rounded: 40×44.
const MODE_BUTTON_HEIGHT: f32 = 44.0;
/// Height of the track info strip below the player bar in PlayerBar display mode.
/// Re-uses the canonical constant from `track_info_strip.rs` to avoid drift.
use super::track_info_strip::STRIP_HEIGHT_WITH_SEPARATOR as INFO_STRIP_WITH_SEPARATOR;

/// Height of the MiniPlayer seek scrub row — a full-width progress bar across
/// the top of the bar, its elapsed / duration end-caps inside a Capsule and
/// beside the track for the other styles.
const MINI_SCRUB_HEIGHT: f32 = 20.0;
/// Height of a Capsule seek bar in the other strip modes' control row, where
/// it takes the place of the track and its two outside time labels.
const CAPSULE_SEEK_HEIGHT: f32 = 22.0;
/// Height of the vertical divider between the volume utility and the transports
/// in the MiniPlayer right cluster.
const MINI_DIVIDER_HEIGHT: f32 = 24.0;

#[inline]
fn mode_button_width() -> f32 {
    if theme::is_rounded_for_player() {
        40.0
    } else {
        38.0
    }
}

/// Intra-section button gap (between transport buttons, between mode buttons,
/// between the two vertical volume bars).
const SECTION_BUTTON_GAP: f32 = 4.0;

/// Inter-section gap inside the player bar's main row (between transport and
/// progress, progress and modes, modes and volume).
const MAIN_ROW_INNER_GAP: f32 = 6.0;

/// Width of the transport-controls section — always the 3-button modern set
/// (prev / play-or-pause toggle / next). The section sizes to fit exactly those,
/// so the progress track can claim the rest of the row.
#[inline]
pub(crate) fn transport_section_width() -> f32 {
    const N: f32 = 3.0;
    N * TRANSPORT_SIZE + (N - 1.0) * SECTION_BUTTON_GAP
}

/// Width of the mode-toggles section for the currently-rendered layout —
/// its inline mode buttons (`PlayerBarLayout::inline_mode_count`) plus a kebab
/// when any mode is in it, plus the hamburger button in `NavLayout::None`.
/// Returns 0 when no modes are inline and no kebab/hamburger renders.
#[inline]
pub(crate) fn mode_section_width(layout: PlayerBarLayout, has_hamburger: bool) -> f32 {
    let mode_btn_w = mode_button_width();
    let chrome_btn_w = super::sizes::TOOLBAR_BUTTON_SIZE;

    let inline_count = layout.inline_mode_count();
    let has_kebab = layout.has_kebab();

    let mut widgets = inline_count as f32 * mode_btn_w;
    let mut count = inline_count as u32;
    if has_kebab {
        widgets += chrome_btn_w;
        count += 1;
    }
    if has_hamburger {
        widgets += chrome_btn_w;
        count += 1;
    }
    if count == 0 {
        return 0.0;
    }
    widgets + (count - 1) as f32 * SECTION_BUTTON_GAP
}

/// Width of the volume-control section for the currently-rendered widgets.
/// Vertical layout sizes for one bar (music only) or two bars (music + SFX
/// when `show_sfx_slider` is true); horizontal layout always uses the
/// horizontal track length since stacking SFX above music doesn't widen it.
#[inline]
pub(crate) fn volume_section_width(show_sfx_slider: bool) -> f32 {
    if crate::theme::is_horizontal_volume() {
        super::volume_slider::HORIZONTAL_LENGTH
    } else if show_sfx_slider {
        2.0 * super::volume_slider::BAR_WIDTH + SECTION_BUTTON_GAP
    } else {
        super::volume_slider::BAR_WIDTH
    }
}

/// Side length of the artwork thumbnail at the left of the `MiniPlayer`
/// content row. The capsule seek scrub is its own row above the content row
/// (framed by 1 px separators), so the content row is sized to this artwork and
/// the bar height is `sep + capsule + sep + artwork` ([`MINI_PLAYER_BAR_HEIGHT`]).
pub(crate) const MINI_PLAYER_ARTWORK_SIZE: f32 = 56.0;
/// Gap between the artwork and the flexible text column inside the section.
const MINI_PLAYER_INNER_GAP: f32 = 8.0;
/// Minimum horizontal room the metadata section needs (artwork + gap + a small
/// legible text slice) before it hides entirely in the COMPACT regime. The text
/// column is `Length::Fill` and each line ellipsizes (no marquee), so above this
/// width it simply fills the available room — see [`show_mini_player_section`].
const MINI_PLAYER_MIN_METADATA_WIDTH: f32 = MINI_PLAYER_ARTWORK_SIZE + MINI_PLAYER_INNER_GAP + 50.0;
/// The same floor with the cover hidden (Visible Controls → Artwork off): the
/// text inset plus the legible slice.
const MINI_PLAYER_MIN_TEXT_ONLY_WIDTH: f32 = MINI_PLAYER_TEXT_INSET + 50.0;
/// Left inset of the metadata text when the cover is hidden, matching the
/// scrub's left time label above it so the two columns line up.
const MINI_PLAYER_TEXT_INSET: f32 = super::progress_bar::CAP_PAD;

/// What the mini player shows of the mode row (inline buttons, kebab, and the
/// app menu in the None nav layout).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MiniModesRow {
    All,
    /// The app menu alone: the modes are hidden, but nothing else on screen
    /// would show that private mode is on.
    MenuOnly,
    Hidden,
}

/// The mode row's part the mini player shows: all or none of it, by its
/// Visible Controls setting, except that private mode keeps the app menu
/// (which wears its icon) where the bar is the menu's only place.
fn mini_modes_row(private_mode: bool, app_menu: bool) -> MiniModesRow {
    if theme::mini_player_show_modes() {
        MiniModesRow::All
    } else if private_mode && app_menu {
        MiniModesRow::MenuOnly
    } else {
        MiniModesRow::Hidden
    }
}

/// Minimum width the metadata section + right cluster need to coexist in the
/// COMPACT MiniPlayer regime, for the given layout. The capsule seek scrub is a
/// separate row above, so this concerns only the content row
/// `[metadata (flexible) | transports | divider | volume | kebab]`. The metadata
/// text is `Length::Fill` and ellipsizes; below this width even a minimal slice
/// can no longer sit beside the cluster, so the whole section hides (replaced by
/// a Fill spacer). Computed from the ACTUAL current cluster (kebab + optional
/// hamburger, the live volume orientation, current transport collapse) rather
/// than a fixed worst-case constant, so metadata stays visible as long as it
/// genuinely fits. Used ONLY by the compact regime; the three-section regime
/// renders metadata unconditionally (its Fill half is always far wider).
fn mini_player_min_width(width: f32, layout: PlayerBarLayout, private_mode: bool) -> f32 {
    let has_hamburger = layout.app_menu;
    let show_sfx = width >= BREAKPOINT_HIDE_SFX_SLIDER;
    // Only reserve room for the controls actually rendered.
    let show_volume = theme::mini_player_show_volume();
    let mode_w = match mini_modes_row(private_mode, has_hamburger) {
        MiniModesRow::All => mode_section_width(layout, has_hamburger),
        MiniModesRow::MenuOnly => super::sizes::TOOLBAR_BUTTON_SIZE,
        MiniModesRow::Hidden => 0.0,
    };
    let volume_w = if show_volume {
        volume_section_width(show_sfx)
    } else {
        0.0
    };
    let cluster = mode_w + volume_w + transport_section_width();
    // Approx inter-section gaps for the compact content row
    // [metadata | transports | (divider) | volume | kebab]; a heuristic kept at 3
    // to match the original threshold tuning (not a per-element exact count).
    let gaps = 3.0 * MAIN_ROW_INNER_GAP;
    // Heuristic edge inset — a proxy for the conventional padding, NOT the real
    // mini outer_padding ({ right: SECTION_BUTTON_GAP, ..ZERO }); kept at the
    // original 12/6 values so the tuned hide threshold doesn't shift.
    let horizontal_padding = if theme::is_rounded_for_player() {
        2.0 * 12.0
    } else {
        2.0 * 6.0
    };
    let metadata_w = if theme::mini_player_show_artwork() {
        MINI_PLAYER_MIN_METADATA_WIDTH
    } else {
        MINI_PLAYER_MIN_TEXT_ONLY_WIDTH
    };
    metadata_w + cluster + gaps + horizontal_padding
}

/// Whether the mini-player left-of-cluster section should render for the active
/// `TrackInfoDisplay`, window width, and layout. Hidden when the metadata + the
/// current right cluster no longer fit (see [`mini_player_min_width`]).
#[inline]
pub(crate) fn show_mini_player_section(
    width: f32,
    layout: PlayerBarLayout,
    private_mode: bool,
) -> bool {
    theme::is_mini_player() && width >= mini_player_min_width(width, layout, private_mode)
}

/// Whether previous and next are lit: there is a queue or a station to skip
/// through. Dimmed, they still send their message: with nothing queued, Next
/// toasts "No next track" and Previous does nothing. The Now Playing card
/// dims its own by the same rule.
pub(crate) fn skip_buttons_lit(data: &PlayerBarViewData) -> bool {
    data.has_queue || data.is_radio
}

/// The wheel anywhere on the player bar sets the volume, by the volume
/// slider's own step ([`super::volume_slider::wheel_step`]). The Now Playing
/// card wraps itself in the same message, so the wheel acts there exactly as
/// on the bar.
pub(crate) fn wheel_volume(delta: ScrollDelta) -> PlayerBarMessage {
    PlayerBarMessage::ScrollVolume(super::volume_slider::wheel_step(delta))
}

/// The wheel over the Now Playing card's UI Sounds key sets the sounds' own
/// volume, by the same step: the docked bar has a second slider for it, the
/// card has no room for one.
fn wheel_sfx_volume(delta: ScrollDelta) -> PlayerBarMessage {
    PlayerBarMessage::ScrollSfxVolume(super::volume_slider::wheel_step(delta))
}

/// Base player-bar height: 72 px in both modes (see
/// `BASE_PLAYER_BAR_HEIGHT` rationale). Kept as a function so future
/// mode-conditional changes don't need to chase call sites.
#[inline]
fn base_player_bar_height() -> f32 {
    BASE_PLAYER_BAR_HEIGHT
}

/// Height the metadata strip adds to the player bar in the strip modes that
/// dock it there: the strip, the separator between it and the controls, and
/// the bar's own top separator.
pub(crate) const PLAYER_BAR_STRIP_EXTENT: f32 = 1.0 + INFO_STRIP_WITH_SEPARATOR;

/// Dynamic player bar height. The `PlayerBar` / `PlayerBarAbove` strip modes
/// add the strip chrome below / above the base row. `MiniPlayer` mode is
/// TALLER than the base bar ([`MINI_PLAYER_BAR_HEIGHT`] = 78) — the capsule
/// seek scrub is its own row (framed by 1 px separators) above the
/// artwork-sized content row. This is regime-independent: both the wide
/// three-section and the compact layouts are horizontal-only variations of
/// the same 78 px bar. Every other mode uses the base 72 px. While a pane
/// of the layout draws the seek bar the mini player has no scrub row
/// ([`MINI_SCRUB_EXTENT`] shorter); the other modes carry their seek bar in
/// the control row, so their height holds.
///
/// When the strip is on, the rendered widget tree is
/// `column![top_separator(1), main_row(base), separator(1), strip]` below the
/// controls, or `column![top_separator(1), strip, separator(1), main_row(base)]`
/// above them. `STRIP_HEIGHT_WITH_SEPARATOR` already accounts for the
/// separator between the strip and the controls, so the chrome math here must
/// add 1 more px for the player-bar's own top separator.
pub(crate) fn player_bar_height() -> f32 {
    bar_height_with_strip(crate::theme::show_player_bar_strip())
}

/// The height [`player_bar_height`] answers for the bar docked, whether or
/// not that is what is drawn right now (a lifted Standard bar carries the
/// strip: `theme::player_bar_strip_edge`). The pane grid measures a docked
/// bar with this one, so whether the panes fit never depends on where the
/// bar is drawn.
pub(crate) fn docked_player_bar_height() -> f32 {
    bar_height_with_strip(crate::theme::docked_player_bar_strip_edge().is_some())
}

/// The height [`player_bar_height`] answers for the bar lifted over a cover,
/// whether or not it is: whether a cover has room for it never depends on where
/// it is drawn.
pub(crate) fn lifted_player_bar_height() -> f32 {
    bar_height_with_strip(crate::theme::lifted_player_bar_strip_edge().is_some())
}

/// The room the player takes from the content area right now
/// (`theme::player_dock`): the bar's height docked, the band of the Now
/// Playing card docked in its place, none while it is lifted over a cover
/// (Over the Cover). Everything that keeps room for the player (the slot
/// counts, the docked chrome a pane adds back, `chrome_rect`) reads this;
/// what draws the bar reads [`player_bar_height`].
pub(crate) fn player_bar_reserve() -> f32 {
    match theme::player_dock() {
        theme::PlayerDock::Bar => player_bar_height(),
        theme::PlayerDock::Card => super::cover_card::DOCK_BAND,
        theme::PlayerDock::ShortCard => super::cover_card::SHORT_DOCK_BAND,
        theme::PlayerDock::Lifted => 0.0,
    }
}

/// The bar's height with or without the metadata strip on it.
fn bar_height_with_strip(strip: bool) -> f32 {
    let base = base_player_bar_height();
    if strip {
        base + PLAYER_BAR_STRIP_EXTENT
    } else if theme::is_mini_player() {
        if theme::seek_in_pane() {
            MINI_PLAYER_BAR_HEIGHT - MINI_SCRUB_EXTENT
        } else {
            MINI_PLAYER_BAR_HEIGHT
        }
    } else {
        base
    }
}

/// Room kept between the transport and the modes of a bar whose seek bar is
/// in a pane, at the stage where the fold credit leaves the least.
const SEEKLESS_GAP: f32 = 48.0;

/// How much wider a bar whose seek bar is in a pane is folded as
/// (`compute_layout(width + credit, ..)`): the least room the fold
/// thresholds keep for the seek bar at any stage, less [`SEEKLESS_GAP`].
/// The thresholds exist to leave the seek bar that room; with the seek bar
/// gone they would fold modes into the kebab beside an empty stretch.
///
/// Stage `k` (`k` modes in the kebab) is at its tightest at
/// `CULL_ENTER_WIDTHS[k]`, so a bar folded `credit` wider still fits its
/// transport, modes and volume with the gap to spare at every stage. The
/// MiniPlayer keeps no seek bar in its row and takes no credit.
pub(crate) fn seekless_fold_credit(has_hamburger: bool) -> f32 {
    if theme::is_mini_player() {
        return 0.0;
    }
    let padding = if theme::is_rounded_for_player() {
        24.0
    } else {
        12.0
    };
    CULL_ENTER_WIDTHS
        .iter()
        .enumerate()
        .map(|(culled, &width)| {
            let layout = PlayerBarLayout {
                kebab_mode_count: culled as u8,
                ..PlayerBarLayout::default()
            };
            let fixed = transport_section_width()
                + mode_section_width(layout, has_hamburger)
                + volume_section_width(width >= BREAKPOINT_HIDE_SFX_SLIDER)
                + 3.0 * MAIN_ROW_INNER_GAP
                + padding;
            width - fixed
        })
        .fold(f32::INFINITY, f32::min)
        .max(SEEKLESS_GAP)
        - SEEKLESS_GAP
}

/// A time on the seek bar's clock: `m:ss`.
pub(crate) fn clock(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The elapsed time and the duration as the seek bar's labels show them. A
/// station has no length.
pub(crate) fn seek_times(position: u32, duration: u32, is_radio: bool) -> (String, String) {
    let duration = if is_radio {
        "--:--".to_string()
    } else {
        clock(duration)
    };
    (clock(position), duration)
}

/// What the pane layout's Seek Bar panel draws from.
pub(crate) struct SeekPanelData {
    pub position: u32,
    /// See [`PlayerBarViewData::playhead`].
    pub playhead: Playhead,
    pub duration: u32,
    pub is_radio: bool,
    /// See [`PlayerBarViewData::seekable`].
    pub seekable: bool,
    /// See [`PlayerBarViewData::waveform`].
    pub waveform: Option<std::sync::Arc<nokkvi_data::types::waveform::Waveform>>,
}

/// The seek bar as a pane's panel, `height` tall: the bar the player bar
/// carries (the Seekbar Style in force, the same seek message), with the
/// elapsed time and the duration as its labels, inside a Capsule and beside
/// the track otherwise. The mini player's codec and bitrate caps stay with
/// the mini player's own scrub.
pub(crate) fn seek_bar_panel<'a>(
    data: &SeekPanelData,
    height: f32,
) -> Element<'a, PlayerBarMessage> {
    let (elapsed, length) = seek_times(data.position, data.duration, data.is_radio);
    widgets::progress_bar::progress_bar(data.playhead, data.duration as f32, PlayerBarMessage::Seek)
        .style(theme::active_seekbar_style())
        .waveform(data.waveform.clone())
        .time_labels(CapLabel::time_only(elapsed), CapLabel::time_only(length))
        .hide_handle(!data.seekable)
        .interactive(data.seekable)
        .width(Length::Fill)
        .height(height)
        .boxed()
}

/// The narrowest the player bar is ever laid out because it was scaled up
/// ([`pane_scale`]): room for the transport, a seek bar worth using, the
/// modes' kebab, the app menu and the volume. Under the mode-cull range
/// (`CULL_ENTER_WIDTHS`), so a bar scaled this far keeps its modes in the
/// kebab, as any bar this narrow does.
pub(crate) const PANE_SCALE_MIN_WIDTH: f32 = 560.0;

/// The most a pane scales the player bar. The bar's menus are drawn at the
/// bar's scale, and the modes' kebab holds every mode exactly when the scale
/// is at its largest (the width ran out): at 2 that menu is about 620 px
/// tall, which a window wide enough to get there still fits.
pub(crate) const PANE_SCALE_MAX: f32 = 2.0;

/// How many times its own size the player bar is drawn in a pane of its own
/// whose body is `width` by `height`: as tall as the pane, while that still
/// leaves the bar [`PANE_SCALE_MIN_WIDTH`] of its own pixels to lay out in.
/// Never under 1: a pane smaller than the bar clips it, as before.
///
/// Every size in the bar is a constant, so in a tall pane it was a thin row
/// in the middle. The bar is laid out `width / scale` wide and drawn through
/// `widgets::scaled::Scaled`, which is why the width gates (the mode cull,
/// the SFX slider, the mini player's sections) read that width.
pub(crate) fn pane_scale(width: f32, height: f32) -> f32 {
    let by_height = height / player_bar_height();
    let by_width = width / PANE_SCALE_MIN_WIDTH;
    let scale = by_height.min(by_width);
    if scale.is_finite() {
        scale.clamp(1.0, PANE_SCALE_MAX)
    } else {
        1.0
    }
}

// SFX volume slider has its own breakpoint (independent of mode-toggle tier
// because the slider is wider than a button).
const BREAKPOINT_HIDE_SFX_SLIDER: f32 = 840.0;

/// One of the mode toggles the player bar exposes. Used to tag a mode
/// for cull-priority and in-kebab queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeId {
    Lyrics,
    Visualizer,
    Crossfade,
    BitPerfect,
    Sfx,
    Eq,
    Autoplay,
    Consume,
    Shuffle,
    Repeat,
}

impl ModeId {
    /// The key the mode is saved under (`player_bar_menu_modes` in
    /// config.toml).
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Lyrics => "lyrics",
            Self::Visualizer => "visualizer",
            Self::Crossfade => "crossfade",
            Self::BitPerfect => "bit_perfect",
            Self::Sfx => "sfx",
            Self::Eq => "eq",
            Self::Autoplay => "autoplay",
            Self::Consume => "consume",
            Self::Shuffle => "shuffle",
            Self::Repeat => "repeat",
        }
    }

    /// The mode a saved key names; `None` for a key that names none.
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        CULL_ORDER.into_iter().find(|mode| mode.key() == key)
    }

    /// The mode's name on its Settings badge.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Lyrics => "Lyrics",
            Self::Visualizer => "Visualizer",
            Self::Crossfade => "Crossfade",
            Self::BitPerfect => "Bit-Perfect",
            Self::Sfx => "SFX",
            Self::Eq => "EQ",
            Self::Autoplay => "Autoplay",
            Self::Consume => "Consume",
            Self::Shuffle => "Shuffle",
            Self::Repeat => "Repeat",
        }
    }

    /// The key of the mode's Settings badge (on = the bar shows its button).
    pub(crate) const fn setting_key(self) -> &'static str {
        match self {
            Self::Lyrics => "general.bar_mode_lyrics",
            Self::Visualizer => "general.bar_mode_visualizer",
            Self::Crossfade => "general.bar_mode_crossfade",
            Self::BitPerfect => "general.bar_mode_bit_perfect",
            Self::Sfx => "general.bar_mode_sfx",
            Self::Eq => "general.bar_mode_eq",
            Self::Autoplay => "general.bar_mode_autoplay",
            Self::Consume => "general.bar_mode_consume",
            Self::Shuffle => "general.bar_mode_shuffle",
            Self::Repeat => "general.bar_mode_repeat",
        }
    }

    /// The mode a Settings badge's key names.
    pub(crate) fn from_setting_key(key: &str) -> Option<Self> {
        CULL_ORDER
            .into_iter()
            .find(|mode| mode.setting_key() == key)
    }
}

/// The modes whose buttons the user keeps in the bar's overflow menu only
/// (`settings.player_bar_menu_modes`): there they still show their state
/// and toggle. Empty by default; with all ten in it the bar carries the
/// menu button alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct MenuModes(u16);

impl MenuModes {
    const fn bit(mode: ModeId) -> u16 {
        1 << mode as u16
    }

    /// From saved keys; a key that names no mode is dropped.
    pub(crate) fn from_keys(keys: &[String]) -> Self {
        keys.iter()
            .filter_map(|key| ModeId::from_key(key))
            .fold(Self::default(), |set, mode| set.with(mode, true))
    }

    /// The keys to save, in the menu's own order.
    pub(crate) fn keys(self) -> Vec<String> {
        KEBAB_GROUPS
            .iter()
            .flat_map(|group| group.iter())
            .filter(|mode| self.contains(**mode))
            .map(|mode| mode.key().to_string())
            .collect()
    }

    pub(crate) const fn contains(self, mode: ModeId) -> bool {
        self.0 & Self::bit(mode) != 0
    }

    #[must_use]
    pub(crate) const fn with(self, mode: ModeId, in_menu: bool) -> Self {
        if in_menu {
            Self(self.0 | Self::bit(mode))
        } else {
            Self(self.0 & !Self::bit(mode))
        }
    }

    pub(crate) const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// The modes kept in the menu for the bar `data` describes: the user's own
/// (`menu`), less, with Show Active Mode Buttons on (`show_active`), the
/// ones whose mode is on right now. Such a button comes back to the bar
/// while its mode is on and leaves when it is turned off, as the SFX button
/// always has. "On" is the descriptor's `active`, the one the button's fill
/// and the menu's check box read, so the three cannot disagree.
pub(crate) fn menu_modes_in_force(
    data: &PlayerBarViewData,
    menu: MenuModes,
    show_active: bool,
) -> MenuModes {
    if !show_active {
        return menu;
    }
    CULL_ORDER
        .into_iter()
        .filter(|mode| menu.contains(*mode) && mode_descriptor(*mode, data).active)
        .fold(menu, |menu, mode| menu.with(mode, false))
}

/// How a mode's inline button looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModeFace {
    /// SVG icon button ([`mode_toggle_button`]).
    Icon(&'static str),
    /// Short text-label button ([`mode_text_toggle`]): EQ and SFX. `icon`
    /// stands for the word on the Now Playing card's keys, too small for it.
    Text {
        label: &'static str,
        icon: &'static str,
    },
}

impl ModeFace {
    /// The mode's icon: its button's own, or the one that stands for a word.
    const fn icon(self) -> &'static str {
        match self {
            Self::Icon(icon) | Self::Text { icon, .. } => icon,
        }
    }
}

/// Per-render presentation of one mode toggle, the single source for both
/// the inline button and the kebab row: face, the two label strings (full
/// tooltip, terse kebab label), the message its press emits, and its
/// active / enabled / inline-visibility state. Only the two orderings
/// ([`CULL_ORDER`] for the inline row, [`KEBAB_GROUPS`] for the kebab) live
/// outside it.
struct ModeDescriptor {
    face: ModeFace,
    tooltip: &'static str,
    kebab_label: &'static str,
    message: PlayerBarMessage,
    /// Whether the mode is on: accent fill inline, checked in the kebab.
    active: bool,
    /// Whether presses act. The queue-flow modes (Repeat / Shuffle /
    /// Consume / Autoplay) and Lyrics go inert during radio, in the row and the kebab
    /// alike: there is no queue for them to act on, so a press would only
    /// mutate the dormant library queue.
    enabled: bool,
    /// Whether the inline row shows the mode while it isn't folded into the
    /// kebab. Only SFX hides: its inline button renders only while SFX is on
    /// (the kebab still lists it, flipping On/Off).
    shown_inline: bool,
}

/// Build the per-render descriptor for one mode from the current view state.
/// Labels/icons are runtime-derived and message ctors are unit variants, so
/// the descriptor is constructed fresh per render rather than from a const
/// table.
fn mode_descriptor(mode: ModeId, data: &PlayerBarViewData) -> ModeDescriptor {
    use nokkvi_data::types::player_settings::VisualizationMode;
    // Queue-flow modes have no queue to act on during radio.
    let queue_modes_enabled = !data.is_radio;
    match mode {
        ModeId::Repeat => {
            let queue = data.is_repeat_queue_mode;
            let track = data.is_repeat_mode;
            ModeDescriptor {
                face: ModeFace::Icon(if queue {
                    "assets/icons/repeat-2.svg"
                } else {
                    "assets/icons/repeat-1.svg"
                }),
                tooltip: if queue {
                    "Repeat Queue: Restart queue when it ends"
                } else if track {
                    "Repeat Track: Loop the current track"
                } else {
                    "Repeat: Off"
                },
                kebab_label: if queue {
                    "Repeat: Queue"
                } else if track {
                    "Repeat: Track"
                } else {
                    "Repeat: Off"
                },
                message: PlayerBarMessage::ToggleRepeat,
                active: queue || track,
                enabled: queue_modes_enabled,
                shown_inline: true,
            }
        }
        ModeId::Shuffle => ModeDescriptor {
            face: ModeFace::Icon("assets/icons/shuffle.svg"),
            tooltip: if data.is_random_mode {
                "Shuffle: Playing in random order"
            } else {
                "Shuffle: Off"
            },
            kebab_label: if data.is_random_mode {
                "Shuffle: On"
            } else {
                "Shuffle: Off"
            },
            message: PlayerBarMessage::ToggleRandom,
            active: data.is_random_mode,
            enabled: queue_modes_enabled,
            shown_inline: true,
        },
        ModeId::Consume => ModeDescriptor {
            face: ModeFace::Icon("assets/icons/cookie.svg"),
            tooltip: if data.is_consume_mode {
                "Consume: Tracks removed from queue after playing"
            } else {
                "Consume: Off"
            },
            kebab_label: if data.is_consume_mode {
                "Consume: On"
            } else {
                "Consume: Off"
            },
            message: PlayerBarMessage::ToggleConsume,
            active: data.is_consume_mode,
            enabled: queue_modes_enabled,
            shown_inline: true,
        },
        ModeId::Autoplay => ModeDescriptor {
            face: ModeFace::Icon("assets/icons/infinity.svg"),
            // Autoplay never adds while Repeat (track or queue) acts: the
            // queue loops and never runs out then. Say so rather than look
            // broken. Consume overrides Repeat, and Autoplay adds.
            tooltip: if !data.autoplay_enabled {
                "Autoplay: Off"
            } else if crate::state::repeat_mode_of(data.is_repeat_mode, data.is_repeat_queue_mode)
                .in_effect(data.is_consume_mode)
                != nokkvi_data::types::queue::RepeatMode::None
            {
                "Autoplay: On, waiting while Repeat is on"
            } else {
                "Autoplay: Adds similar songs when the queue runs low"
            },
            kebab_label: if data.autoplay_enabled {
                "Autoplay: On"
            } else {
                "Autoplay: Off"
            },
            message: PlayerBarMessage::ToggleAutoplay,
            active: data.autoplay_enabled,
            enabled: queue_modes_enabled,
            shown_inline: true,
        },
        ModeId::Eq => ModeDescriptor {
            face: ModeFace::Text {
                label: "EQ",
                icon: "assets/icons/sliders-vertical.svg",
            },
            tooltip: if data.eq_enabled {
                "Equalizer: Active"
            } else {
                "Equalizer: Disabled"
            },
            kebab_label: if data.eq_enabled {
                "Equalizer: On"
            } else {
                "Equalizer: Off"
            },
            message: PlayerBarMessage::ToggleEq,
            active: data.eq_enabled,
            enabled: true,
            shown_inline: true,
        },
        ModeId::Sfx => ModeDescriptor {
            face: ModeFace::Text {
                label: "SFX",
                // The sounds answer a click; a bell is Notifications in Settings.
                icon: "assets/icons/mouse-pointer-click.svg",
            },
            // The inline SFX button only renders when SFX is on, so its
            // tooltip is a static "enabled" string — intentionally asymmetric
            // with the kebab label (which flips On/Off). A test pins this so a
            // future agent doesn't silently unify the two.
            tooltip: "Sound Effects: UI sounds enabled",
            kebab_label: if data.sound_effects_enabled {
                "UI Sound Effects: On"
            } else {
                "UI Sound Effects: Off"
            },
            message: PlayerBarMessage::ToggleSoundEffects,
            active: data.sound_effects_enabled,
            enabled: true,
            shown_inline: data.sound_effects_enabled,
        },
        ModeId::Crossfade => ModeDescriptor {
            face: ModeFace::Icon("assets/icons/blend.svg"),
            tooltip: if data.crossfade_enabled {
                "Crossfade: Active — overlaps every track (turns off Bit-Perfect)"
            } else {
                "Crossfade: Off — turning it on switches off Bit-Perfect"
            },
            kebab_label: if data.crossfade_enabled {
                "Crossfade: On"
            } else {
                "Crossfade: Off"
            },
            message: PlayerBarMessage::ToggleCrossfade,
            active: data.crossfade_enabled,
            enabled: true,
            shown_inline: true,
        },
        ModeId::BitPerfect => {
            use nokkvi_data::types::player_settings::BitPerfectMode;
            ModeDescriptor {
                // Relaxed gets its own icon; Off/Strict share `binary` (Off is
                // dimmed via the inactive flag, like Repeat).
                face: ModeFace::Icon(match data.bit_perfect_mode {
                    BitPerfectMode::Relaxed => "assets/icons/combine.svg",
                    BitPerfectMode::Strict | BitPerfectMode::Off => "assets/icons/binary.svg",
                }),
                tooltip: match data.bit_perfect_mode {
                    BitPerfectMode::Off => "Bit-Perfect: Off",
                    BitPerfectMode::Strict => {
                        "Bit-Perfect: Strict — untouched, hard-cut between tracks (turns off Crossfade)"
                    }
                    BitPerfectMode::Relaxed => {
                        "Bit-Perfect: Relaxed — untouched, crossfades same-rate tracks (turns off Crossfade)"
                    }
                },
                kebab_label: match data.bit_perfect_mode {
                    BitPerfectMode::Off => "Bit-Perfect: Off",
                    BitPerfectMode::Strict => "Bit-Perfect: Strict",
                    BitPerfectMode::Relaxed => "Bit-Perfect: Relaxed",
                },
                message: PlayerBarMessage::ToggleBitPerfect,
                active: data.bit_perfect_mode != BitPerfectMode::Off,
                enabled: true,
                shown_inline: true,
            }
        }
        ModeId::Lyrics => {
            use nokkvi_data::types::player_settings::LyricsMode;
            let label = match data.lyrics_mode {
                LyricsMode::Off => "Lyrics: Off",
                LyricsMode::On => "Lyrics: On",
                LyricsMode::Auto if data.lyrics_shown => "Lyrics: Auto (shown)",
                LyricsMode::Auto => "Lyrics: Auto (hidden)",
            };
            ModeDescriptor {
                face: ModeFace::Icon("assets/icons/captions.svg"),
                tooltip: label,
                kebab_label: label,
                message: PlayerBarMessage::ToggleLyrics,
                active: data.lyrics_shown,
                // Lyrics follow the queue's now-playing track.
                enabled: queue_modes_enabled,
                shown_inline: true,
            }
        }
        ModeId::Visualizer => ModeDescriptor {
            face: ModeFace::Icon(match data.visualization_mode {
                VisualizationMode::Lines => "assets/icons/audio-waveform.svg",
                VisualizationMode::Scope => "assets/icons/radar.svg",
                VisualizationMode::Milkdrop => "assets/icons/droplet.svg",
                VisualizationMode::Bars | VisualizationMode::Off => "assets/icons/audio-lines.svg",
            }),
            tooltip: match data.visualization_mode {
                VisualizationMode::Off => "Visualizer: Off",
                VisualizationMode::Lines => "Visualizer: Waveform",
                VisualizationMode::Bars => "Visualizer: Bars",
                VisualizationMode::Scope => "Visualizer: Scope",
                VisualizationMode::Milkdrop => "Visualizer: MilkDrop",
            },
            // Equals the tooltip verbatim today, but kept as a separate field
            // so a future divergence has a home — do not collapse to one.
            kebab_label: match data.visualization_mode {
                VisualizationMode::Off => "Visualizer: Off",
                VisualizationMode::Lines => "Visualizer: Waveform",
                VisualizationMode::Bars => "Visualizer: Bars",
                VisualizationMode::Scope => "Visualizer: Scope",
                VisualizationMode::Milkdrop => "Visualizer: MilkDrop",
            },
            message: PlayerBarMessage::CycleVisualization,
            active: data.visualization_mode != VisualizationMode::Off,
            enabled: true,
            shown_inline: true,
        },
    }
}

/// Kebab display order: the queue-flow group, then the audio-output group
/// (Lyrics trails it). A separator sits between the groups only when both
/// hold folded-in modes, so it doesn't dangle while the kebab fills up.
pub(crate) const KEBAB_GROUPS: [&[ModeId]; 2] = [
    &[
        ModeId::Shuffle,
        ModeId::Repeat,
        ModeId::Consume,
        ModeId::Autoplay,
    ],
    &[
        ModeId::Crossfade,
        ModeId::BitPerfect,
        ModeId::Eq,
        ModeId::Visualizer,
        ModeId::Sfx,
        ModeId::Lyrics,
    ],
];

/// The inline row's modes, left to right: [`CULL_ORDER`] reversed, so the
/// row loses modes from its right edge as the window narrows. Skips modes
/// folded into the kebab and the SFX button while SFX is off.
fn inline_modes(data: &PlayerBarViewData) -> impl Iterator<Item = ModeDescriptor> + '_ {
    CULL_ORDER
        .iter()
        .rev()
        .copied()
        .filter(|&mode| !data.layout.is_in_kebab(mode))
        .map(|mode| mode_descriptor(mode, data))
        .filter(|d| d.shown_inline)
}

/// The kebab's rows for every mode folded into it, in [`KEBAB_GROUPS`]
/// order. Empty when no mode is folded in.
fn kebab_rows(
    data: &PlayerBarViewData,
) -> Vec<crate::widgets::player_modes_menu::ModeMenuRow<PlayerBarMessage>> {
    use crate::widgets::player_modes_menu::{mode_menu_item, mode_menu_separator};
    let mut rows = Vec::with_capacity(data.layout.kebab_mode_count as usize + 1);
    for group in KEBAB_GROUPS {
        let mut items = group
            .iter()
            .copied()
            .filter(|&mode| data.layout.is_in_kebab(mode))
            .map(|mode| {
                let d = mode_descriptor(mode, data);
                mode_menu_item(d.kebab_label, d.active, d.message, d.enabled)
            })
            .peekable();
        if items.peek().is_some() && !rows.is_empty() {
            rows.push(mode_menu_separator());
        }
        rows.extend(items);
    }
    rows
}

/// What a row of the app menu sends from the player bar, or from the Now
/// Playing card that stands in for it (Over the Cover).
pub(crate) fn app_menu_message(
    action: crate::widgets::hamburger_menu::MenuAction,
) -> PlayerBarMessage {
    use crate::widgets::hamburger_menu::MenuAction;
    match action {
        MenuAction::ToggleLightMode => PlayerBarMessage::ToggleLightMode,
        MenuAction::SwitchAccount => PlayerBarMessage::SwitchAccount,
        MenuAction::TogglePrivateMode => PlayerBarMessage::TogglePrivateMode,
        MenuAction::OpenSettings => PlayerBarMessage::OpenSettings,
        MenuAction::EditLayout => PlayerBarMessage::EditLayout,
        MenuAction::About => PlayerBarMessage::About,
        MenuAction::CloseToTray => PlayerBarMessage::CloseToTray,
        MenuAction::Quit => PlayerBarMessage::Quit,
    }
}

/// The modes a key of the card can stand for, in the order they take their
/// seats: the menu's own ([`KEBAB_GROUPS`]) less shuffle and repeat, which
/// the card has its toggles for.
fn card_modes() -> impl Iterator<Item = ModeId> {
    KEBAB_GROUPS
        .iter()
        .flat_map(|group| group.iter().copied())
        .filter(|mode| !matches!(mode, ModeId::Shuffle | ModeId::Repeat))
}

/// Whether the card's menu lists `mode`: all of them unless every one has a
/// key ([`CoverCardKeys::in_the_menu`]), and shuffle and repeat only
/// `with_shuffle_repeat`, on a card too narrow for their toggles.
const fn card_menu_lists(keys: CoverCardKeys, mode: ModeId, with_shuffle_repeat: bool) -> bool {
    match mode {
        ModeId::Shuffle | ModeId::Repeat => with_shuffle_repeat,
        ModeId::Lyrics
        | ModeId::Visualizer
        | ModeId::Crossfade
        | ModeId::BitPerfect
        | ModeId::Sfx
        | ModeId::Eq
        | ModeId::Autoplay
        | ModeId::Consume => keys.in_the_menu(),
    }
}

/// One mode as a key of the Now Playing card draws it, from the same
/// [`mode_descriptor`] as the bar's button and the menu's row.
#[derive(Debug, Clone)]
pub(crate) struct ModeKey {
    pub icon: &'static str,
    /// The mode and its state in a few words.
    pub tip: &'static str,
    /// What the sound card makes of the mode (Bit-Perfect alone, while that
    /// is known).
    pub output: Option<OutputStatus>,
    /// The mode is on.
    pub on: bool,
    /// A press acts (not on a station, for a mode that needs the queue).
    pub enabled: bool,
    pub message: PlayerBarMessage,
    /// What the wheel over the key sets: the card's volume, or the UI
    /// sounds' over their own key while they are on, as the docked bar has
    /// their slider only then.
    pub wheel: fn(ScrollDelta) -> PlayerBarMessage,
}

/// Whether Bit-Perfect is that right now, in the metadata strip's own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OutputStatus {
    /// The strip's badge, with the app that holds the output device.
    pub badge: String,
    /// The sentence that badge opens on hover: why, and what to do.
    pub words: String,
    /// The mode is on and the sound is being resampled all the same.
    pub resampled: bool,
}

impl OutputStatus {
    /// `None` while the mode is off, or the device's rate is not read yet.
    pub(crate) fn of(data: &PlayerBarViewData) -> Option<Self> {
        use super::track_info_strip::{bit_perfect_badge, bit_perfect_status_tooltip};
        let status = data.bit_perfect_status;
        let holder = data.bit_perfect_holder.as_deref();
        let (badge, _) = bit_perfect_badge(status, holder)?;
        Some(Self {
            badge,
            words: bit_perfect_status_tooltip(status, holder)?,
            resampled: matches!(status, crate::state::BitPerfectStatus::Resampled { .. }),
        })
    }
}

/// The keys standing on the card now.
#[derive(Debug, Clone, Default)]
pub(crate) struct CardKeys {
    /// In the menu's order, or as they stood when the pointer came.
    pub standing: Vec<ModeKey>,
    /// The ones turned on since the pointer came, in that order: they open at
    /// the end no other key moves for.
    pub arrived: Vec<ModeKey>,
    /// The most keys the setting can put on the card, whatever is on now.
    pub most: usize,
}

impl CardKeys {
    pub(crate) fn len(&self) -> usize {
        self.standing.len() + self.arrived.len()
    }

    /// One of them knows what the output device makes of Bit-Perfect.
    pub(crate) fn says_output_status(&self) -> bool {
        self.standing
            .iter()
            .chain(&self.arrived)
            .any(|key| key.output.is_some())
    }
}

/// The keys of a card with only the modes that are on (Only Active), held
/// where they are while the pointer rests on it: one going would bring the
/// next under a second press, and one coming would push them all along.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HeldKeys {
    /// Those standing when the pointer came. One whose mode went off since
    /// stays, unlit.
    standing: Vec<ModeId>,
    /// Those whose mode came on since.
    arrived: Vec<ModeId>,
}

impl HeldKeys {
    /// The keys of the modes that are `on` as the pointer comes.
    pub(crate) const fn new(on: Vec<ModeId>) -> Self {
        Self {
            standing: on,
            arrived: Vec::new(),
        }
    }

    /// Add a key for each mode of `on` that has none.
    pub(crate) fn admit(&mut self, on: Vec<ModeId>) {
        for mode in on {
            if !self.standing.contains(&mode) && !self.arrived.contains(&mode) {
                self.arrived.push(mode);
            }
        }
    }
}

/// The modes that are on, of those a key can stand for: the ones Only Active
/// gives one. A mode that does nothing on a station has none there.
pub(crate) fn lit_card_modes(data: &PlayerBarViewData) -> Vec<ModeId> {
    card_modes()
        .filter(|mode| {
            let d = mode_descriptor(*mode, data);
            d.active && d.enabled
        })
        .collect()
}

/// The keys standing on the card now: the ones the setting gives it, or with
/// Only Active the ones `held` under the pointer.
pub(crate) fn card_mode_keys(
    data: &PlayerBarViewData,
    keys: CoverCardKeys,
    held: Option<&HeldKeys>,
) -> CardKeys {
    let key = |mode: ModeId| {
        let d = mode_descriptor(mode, data);
        ModeKey {
            icon: d.face.icon(),
            tip: match (mode, d.active) {
                // The menu's words are wider than the small cover the key's
                // are read over (14 letters fill it in a wide font).
                // Nothing else says what the wheel does here.
                (ModeId::Sfx, true) => "UI Sounds: On\nScroll: volume",
                (ModeId::Sfx, false) => "UI Sounds: Off",
                _ => d.kebab_label,
            },
            output: (mode == ModeId::BitPerfect && d.active)
                .then(|| OutputStatus::of(data))
                .flatten(),
            on: d.active,
            enabled: d.enabled,
            message: d.message,
            wheel: if mode == ModeId::Sfx && d.active {
                wheel_sfx_volume
            } else {
                wheel_volume
            },
        }
    };
    let HeldKeys { standing, arrived } = match (keys, held) {
        (CoverCardKeys::All, _) => HeldKeys::new(card_modes().collect()),
        (CoverCardKeys::OnlyActive, Some(held)) => held.clone(),
        (CoverCardKeys::OnlyActive, None) => HeldKeys::new(lit_card_modes(data)),
        (CoverCardKeys::None, _) => HeldKeys::default(),
    };
    CardKeys {
        standing: standing.into_iter().map(key).collect(),
        arrived: arrived.into_iter().map(key).collect(),
        most: if keys.can_stand() {
            card_modes().count()
        } else {
            0
        },
    }
}

/// Whether a mode in the card's menu is on with nothing on the card to say
/// so: the dot on its button, as the bar's menu button carries.
pub(crate) fn card_menu_hides_a_lit_mode(
    data: &PlayerBarViewData,
    keys: CoverCardKeys,
    with_shuffle_repeat: bool,
) -> bool {
    CULL_ORDER.into_iter().any(|mode| {
        // Every mode that is on has a key, where a key can stand.
        let has_key = keys.can_stand() && !matches!(mode, ModeId::Shuffle | ModeId::Repeat);
        let d = mode_descriptor(mode, data);
        card_menu_lists(keys, mode, with_shuffle_repeat) && !has_key && d.active && d.enabled
    })
}

/// The Now Playing card's ellipsis menu: every mode it lists
/// ([`card_menu_lists`]), in [`KEBAB_GROUPS`] order, from the same
/// [`mode_descriptor`] as the bar's kebab. The card draws shuffle and
/// repeat itself unless `with_shuffle_repeat` (a narrow card folds them in
/// here).
pub(crate) fn card_mode_rows(
    data: &PlayerBarViewData,
    keys: CoverCardKeys,
    with_shuffle_repeat: bool,
) -> Vec<crate::widgets::player_modes_menu::ModeMenuRow<PlayerBarMessage>> {
    use crate::widgets::player_modes_menu::{mode_menu_item, mode_menu_separator};
    let mut rows = Vec::new();
    for group in KEBAB_GROUPS {
        let mut items = group
            .iter()
            .copied()
            .filter(|&mode| card_menu_lists(keys, mode, with_shuffle_repeat))
            .map(|mode| {
                let d = mode_descriptor(mode, data);
                mode_menu_item(d.kebab_label, d.active, d.message, d.enabled)
            })
            .peekable();
        if items.peek().is_some() && !rows.is_empty() {
            rows.push(mode_menu_separator());
        }
        rows.extend(items);
    }
    rows
}

/// What the card's own shuffle and repeat toggles say on hover: the bar's
/// words for the same modes.
pub(crate) fn card_toggle_tips(data: &PlayerBarViewData) -> [&'static str; 2] {
    [ModeId::Shuffle, ModeId::Repeat].map(|mode| mode_descriptor(mode, data).tooltip)
}

/// The inline button for one mode, by its face.
fn inline_mode_button(d: ModeDescriptor) -> Element<'static, PlayerBarMessage> {
    match d.face {
        ModeFace::Icon(icon_path) => {
            mode_toggle_button(icon_path, d.message, d.active, d.tooltip, d.enabled)
        }
        ModeFace::Text { label, .. } => {
            mode_text_toggle(label, d.message, d.active, d.tooltip, d.enabled)
        }
    }
}

/// Cull priority — index `i` is the i-th mode to fold into the kebab as the
/// window narrows. Ordered to match the inline row's right-to-left disappear
/// (rightmost-first) so gaps close cleanly from the right edge.
pub(crate) const CULL_ORDER: [ModeId; 10] = [
    ModeId::Lyrics,
    ModeId::Visualizer,
    ModeId::Crossfade,
    ModeId::BitPerfect,
    ModeId::Sfx,
    ModeId::Eq,
    ModeId::Autoplay,
    ModeId::Consume,
    ModeId::Shuffle,
    ModeId::Repeat,
];

/// Width below which the mode at `CULL_ORDER[i]` folds into the kebab.
/// Hysteresis on the way back out: a culled mode pops back inline only once
/// width ≥ this threshold + `CULL_HYSTERESIS_PX`, preventing drag-resize
/// flicker at the boundary.
///
/// Hand-tuned per stage (the steps are not uniform). A mode added to the row
/// shifts every mode that folds BEFORE it up by one button slot (44 px: a
/// rounded-mode 40 px button plus the 4 px [`SECTION_BUTTON_GAP`]; flat
/// buttons are 2 px narrower), because one more button rides inline at each
/// of those stages, and leaves the modes that fold after it alone; the new
/// mode folds one slot above the next mode's threshold. So each stage keeps
/// the room it left the seek bar before. Autoplay arrived that way: Lyrics
/// through EQ moved up 44 px, Autoplay folds at Consume's 830 + 44.
pub(crate) const CULL_ENTER_WIDTHS: [f32; 10] = [
    1174.0, // Lyrics
    1114.0, // Visualizer
    1054.0, // Crossfade
    1024.0, // Bit-Perfect
    994.0,  // SFX
    934.0,  // EQ
    874.0,  // Autoplay
    830.0,  // Consume
    750.0,  // Shuffle
    670.0,  // Repeat
];

// Interlock: `CULL_ORDER` and `CULL_ENTER_WIDTHS` are coupled purely by index
// (CULL_ORDER[i] culls at CULL_ENTER_WIDTHS[i]). Adding a mode to one array but
// not the other would silently desync the wide-regime cull (caps at the shorter
// len) from the compact force-fold — fail the build instead.
const _: () = assert!(CULL_ORDER.len() == CULL_ENTER_WIDTHS.len());

pub(crate) const CULL_HYSTERESIS_PX: f32 = 40.0;

/// Width thresholds for the MiniPlayer three-section content row — a roomier
/// layout (metadata left, transports CENTERED, modes + volume right) where the
/// mode toggles are EXPANDED and width-cull into the kebab one-by-one exactly
/// like the normal bar (the wide regime passes the width-driven `kebab_mode_count`
/// straight through — see [`effective_player_bar_layout`]). Below the band the bar
/// falls back to the compact single-cluster row (every mode in one permanent
/// kebab — the original MiniPlayer look) only when the window is genuinely tight.
///
/// The band sits BELOW the mode-cull range (`CULL_ENTER_WIDTHS`, 670..1174) on
/// purpose: that way the whole one-mode-at-a-time cull sequence happens WHILE the
/// transports stay centered, instead of the regime only existing above the cull
/// band (which would defeat the point of expanding the modes). The compact flip
/// is the floor where centered transports + a metadata slice + the (by now mostly
/// culled) right cluster stop sitting comfortably.
///
/// Hysteretic: flip to three-section only once width clears the higher `EXIT`,
/// fall back to compact once width drops below the lower `ENTER`, holding the
/// regime across the band so drag-resize doesn't thrash the whole layout.
pub(crate) const MINI_THREE_SECTION_ENTER: f32 = 720.0;
pub(crate) const MINI_THREE_SECTION_EXIT: f32 = 770.0;

// Interlocks (compile-time desync guards): the band is a sane enter/exit pair,
// and sits below the first cull threshold so the mode toggles cull one-by-one
// WITHIN the centered three-section regime rather than the regime only existing
// above the cull range.
const _: () = assert!(MINI_THREE_SECTION_ENTER < MINI_THREE_SECTION_EXIT);
const _: () = assert!(MINI_THREE_SECTION_EXIT < CULL_ENTER_WIDTHS[0]);

/// Snapshot of how the player bar should currently lay out, derived from the
/// window width with hysteresis applied per-mode. Replaces the previous
/// 3-stage tier enum so that mode toggles cull one at a time as the window
/// shrinks instead of in 2–3-mode batches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlayerBarLayout {
    /// Number of modes folded into the kebab menu. The first `kebab_mode_count`
    /// entries of [`CULL_ORDER`] are inside the menu; the rest render inline.
    /// `0` means the kebab itself is hidden.
    pub kebab_mode_count: u8,
    /// `true` when the window is wide enough for the MiniPlayer three-section
    /// content row (metadata | centered transports | modes + volume). Width-only
    /// and hysteretic (see [`update_three_section`]); mode-agnostic, so
    /// [`compute_layout`] never reads `track_info_display`. Consumed only by the
    /// MiniPlayer render path: [`effective_player_bar_layout`] reads it to decide
    /// whether to pass the width-driven `kebab_mode_count` through (wide, modes
    /// expand/cull like the normal bar) or force every mode into one kebab
    /// (compact), and the render arm reads it to pick the three-section vs compact
    /// subtree. NOT an input to `player_bar_height()` — the bar is 78 px in both
    /// regimes (a horizontal-only change), so chrome math stays regime-blind.
    pub wide_for_three_section: bool,
    /// The modes the user keeps in the kebab only, whatever the width
    /// ([`MenuModes`]). Not width-driven: the view-data site sets it from
    /// the setting ([`Self::with_menu_modes`]) and [`compute_layout`]
    /// carries it through.
    pub(crate) menu_modes: MenuModes,
    /// Whether the bar draws the app menu's button: only where no
    /// navigation does. The top bar and the sidebar each carry it, and so
    /// does a Navigation pane, so the bar has it under the None nav layout
    /// while no such pane is on screen (`Nokkvi::bar_has_app_menu`, set at
    /// the view-data site through [`Self::with_app_menu`]). Every "does the
    /// bar hold the menu" question reads this (the button, the width the
    /// mode section takes, the mini player's private-mode fallback), never
    /// `theme::is_none_nav()`: a None layout with a Navigation pane once
    /// drew the menu twice, a few pixels apart.
    pub(crate) app_menu: bool,
}

impl PlayerBarLayout {
    /// The layout with or without the app menu's button on the bar.
    #[must_use]
    pub(crate) const fn with_app_menu(mut self, app_menu: bool) -> Self {
        self.app_menu = app_menu;
        self
    }

    /// The layout with the user's menu-only modes.
    #[must_use]
    pub(crate) const fn with_menu_modes(mut self, menu_modes: MenuModes) -> Self {
        self.menu_modes = menu_modes;
        self
    }

    /// How many of the modes the user shows the width folds into the kebab.
    /// `kebab_mode_count` says how many of the ten buttons the width has no
    /// room for; a mode the user keeps in the menu takes no room, so the
    /// ones left fold only once THEY outnumber the room.
    fn width_folded(self) -> usize {
        let room = CULL_ORDER
            .len()
            .saturating_sub(self.kebab_mode_count as usize);
        self.shown_mode_count().saturating_sub(room)
    }

    /// How many modes the user has not sent to the menu.
    fn shown_mode_count(self) -> usize {
        CULL_ORDER
            .iter()
            .filter(|mode| !self.menu_modes.contains(**mode))
            .count()
    }

    /// How many mode buttons the bar keeps a place for in its row.
    pub(crate) fn inline_mode_count(self) -> usize {
        self.shown_mode_count() - self.width_folded()
    }

    /// Whether the bar carries the kebab: a mode is in it, by the user's
    /// choice or for want of room.
    pub(crate) fn has_kebab(self) -> bool {
        !self.menu_modes.is_empty() || self.width_folded() > 0
    }

    /// Whether the given mode is in the kebab menu: the user keeps it
    /// there, or the width folded it (the shown modes fold in
    /// [`CULL_ORDER`]).
    pub(crate) fn is_in_kebab(self, mode: ModeId) -> bool {
        self.menu_modes.contains(mode)
            || CULL_ORDER
                .iter()
                .filter(|m| !self.menu_modes.contains(**m))
                .take(self.width_folded())
                .any(|m| *m == mode)
    }
}

/// Recompute the layout for a new window width given the previous layout
/// (for hysteresis). Each mode has its own enter/exit threshold pair, and the
/// three-section regime has its own threshold pair, all width-driven.
pub(crate) fn compute_layout(width: f32, prev: PlayerBarLayout) -> PlayerBarLayout {
    PlayerBarLayout {
        kebab_mode_count: update_kebab_count(width, prev.kebab_mode_count),
        wide_for_three_section: update_three_section(width, prev.wide_for_three_section),
        menu_modes: prev.menu_modes,
        app_menu: prev.app_menu,
    }
}

fn update_kebab_count(width: f32, prev_count: u8) -> u8 {
    let mut count = prev_count.min(CULL_ORDER.len() as u8);

    // Pop modes back inline (width going up) — only when width clears the
    // hysteresis-shifted exit threshold for the most recently culled mode.
    while count > 0 {
        let idx = (count - 1) as usize;
        if width >= CULL_ENTER_WIDTHS[idx] + CULL_HYSTERESIS_PX {
            count -= 1;
        } else {
            break;
        }
    }

    // Push modes into kebab (width going down) — when width drops below the
    // next-to-cull mode's enter threshold.
    while (count as usize) < CULL_ENTER_WIDTHS.len() {
        let idx = count as usize;
        if width < CULL_ENTER_WIDTHS[idx] {
            count += 1;
        } else {
            break;
        }
    }

    count
}

/// Hysteretic width gate for the MiniPlayer three-section content row: flip ON
/// (three-section) only once width clears the higher `EXIT`, and hold until width
/// drops below the lower `ENTER`, so the layout doesn't thrash across the band
/// during drag-resize.
fn update_three_section(width: f32, prev: bool) -> bool {
    if prev {
        // Already three-section — stay until width drops below the drop point.
        width >= MINI_THREE_SECTION_ENTER
    } else {
        // Compact — flip to three-section only once width clears the entry point.
        width >= MINI_THREE_SECTION_EXIT
    }
}

/// Resolve the layout actually used for rendering from the width-driven base
/// layout produced by [`compute_layout`]. Width culling owns
/// `Nokkvi.player_bar_layout` for every mode. `MiniPlayer` keys off the
/// width-driven `wide_for_three_section` regime flag: in the WIDE regime the
/// mode toggles expand and cull individually (pass the width-driven
/// `kebab_mode_count` through, exactly like the normal bar); in the COMPACT
/// regime every mode is folded into one permanent kebab (the Gelly compact bar).
/// The regime flag itself is width-driven + hysteretic and is passed through
/// untouched — the render arm depends on its true value to pick the subtree.
/// Applied at the view-data construction site so `compute_layout` stays
/// width-only and mode-agnostic (and is not clobbered every resize).
pub(crate) fn effective_player_bar_layout(base: PlayerBarLayout) -> PlayerBarLayout {
    if theme::is_mini_player() {
        PlayerBarLayout {
            kebab_mode_count: if base.wide_for_three_section {
                base.kebab_mode_count
            } else {
                CULL_ORDER.len() as u8
            },
            wide_for_three_section: base.wide_for_three_section,
            menu_modes: base.menu_modes,
            app_menu: base.app_menu,
        }
    } else {
        base
    }
}

/// Pure view data passed from root (no direct VM access)
#[derive(Debug, Clone)]
pub(crate) struct PlayerBarViewData {
    /// The clock the times read, in whole seconds.
    pub playback_position: u32,
    /// The clock the seek bar draws: the same place, with a seek's part of a
    /// second, and whether it moves (`Nokkvi::playhead`).
    pub playhead: Playhead,
    pub playback_duration: u32,
    pub playback_playing: bool,
    pub playback_paused: bool, // Distinguish paused from stopped
    pub volume: f32,
    pub has_queue: bool,
    pub is_radio: bool,
    /// Whether the progress bar can seek: false on a station and on a song
    /// the server transcodes on the fly (`Nokkvi::seek_available`).
    pub seekable: bool,
    // Mode states
    pub is_random_mode: bool,
    pub is_repeat_mode: bool,
    pub is_repeat_queue_mode: bool,
    pub is_consume_mode: bool,
    /// The Autoplay setting (`general.autoplay_enabled`).
    pub autoplay_enabled: bool,
    pub eq_enabled: bool,
    pub sound_effects_enabled: bool,
    pub sfx_volume: f32, // 0.0-1.0 for sound effects volume
    pub crossfade_enabled: bool,
    /// The Lyrics setting (`general.lyrics_mode`). Drives the Lyrics mode
    /// button's label.
    pub lyrics_mode: nokkvi_data::types::player_settings::LyricsMode,
    /// Whether the lyrics layer is up for the playing song: the Lyrics
    /// button's lit state (in Auto it differs from song to song).
    pub lyrics_shown: bool,
    /// Bit-perfect output mode (the setting: Off / Strict / Relaxed). Drives the
    /// Bit-Perfect mode toggle's icon + active state. Distinct from
    /// `bit_perfect_status` (the honest device-rate badge).
    pub bit_perfect_mode: nokkvi_data::types::player_settings::BitPerfectMode,
    pub visualization_mode: nokkvi_data::types::player_settings::VisualizationMode,
    pub window_width: f32,
    /// Whether the bar draws the 1 px divider along its top: on an edge,
    /// where it parts the bar from the content above. In a pane of its own
    /// the bar is centred in the pane's height, and the divider floated
    /// over the controls with nothing to part; its row stays, so the bar's
    /// height is the same either way.
    pub top_separator: bool,
    pub layout: PlayerBarLayout,
    pub is_light_mode: bool,
    /// Whether the hamburger lists Close to Tray (the tray icon is on).
    pub show_close_to_tray: bool,
    /// Whether private mode is on (the app menu shows it).
    pub private_mode: bool,
    // Track metadata — consumed by the `MiniPlayer` left-of-transport
    // column. `track_title` / `track_artist` / `track_album` carry the
    // current queue song; `radio_name` is `Some` when a radio stream is
    // active (artist/title then carry the ICY values).
    pub track_title: String,
    pub track_artist: String,
    pub track_album: String,
    /// Codec / sample-rate / bitrate for the current song, threaded from
    /// playback state (same source as the track info strip). The `MiniPlayer`
    /// capsule scrub tucks these into its time end-caps —
    /// `3:40 · FLAC 44.1kHz` (left) and `1411kbps · 8:00` (right) — for parity
    /// with the other strip modes. Gated on `strip_show_format_info()`.
    pub format_suffix: String,
    pub sample_rate: u32,
    pub bitrate: u32,
    /// Honest bit-perfect status — tucked into the MiniPlayer scrub cap after
    /// the codec (`… · BIT-PERFECT`).
    pub bit_perfect_status: crate::state::BitPerfectStatus,
    /// When resampled, the app holding the device (`… · RESAMPLED→96k · Zen`).
    pub bit_perfect_holder: Option<String>,
    pub radio_name: Option<String>,
    /// Album artwork for the currently playing song. Populated by
    /// `app_view.rs` from the artwork LRU (large preferred, falls back
    /// to mini). Rendered as the leading thumbnail in `MiniPlayer`
    /// mode; ignored in other modes.
    pub artwork_handle: Option<iced::widget::image::Handle>,
    /// The playing song's envelope for the Waveform seek bar style. `None`
    /// until it has been worked out, and always for radio; the bar draws the
    /// Line look meanwhile.
    pub waveform: Option<std::sync::Arc<nokkvi_data::types::waveform::Waveform>>,
    /// Whether the player-bar hamburger menu is currently open (controlled state).
    pub hamburger_open: bool,
    /// Whether the player-bar kebab "modes" menu is currently open
    /// (controlled state).
    pub player_modes_open: bool,
}

/// Messages emitted by player bar interactions
#[derive(Debug, Clone)]
pub enum PlayerBarMessage {
    /// The pointer came onto the Now Playing card, or left it.
    CardHovered(bool),
    Play,
    Pause,
    NextTrack,
    PrevTrack,
    Seek(f32),
    VolumeChanged(f32),
    /// Discrete user-committed volume value from the music slider — drag
    /// release or wheel notch. Routed to `PlaybackMessage::VolumeCommitted`
    /// so the playback handler can force-persist past the `VolumeChanged`
    /// throttle.
    VolumeCommitted(f32),
    ToggleRandom,
    ToggleRepeat,
    ToggleConsume,
    ToggleAutoplay,
    ToggleEq,
    ToggleSoundEffects,
    SfxVolumeChanged(f32),
    CycleVisualization,
    ToggleCrossfade,
    ToggleBitPerfect,
    ToggleLyrics,
    ScrollVolume(f32),
    /// Wheel-scroll delta over the SFX slider — handler reads the
    /// current SFX volume from app state and clamps, avoiding the
    /// stale-base bug that drove the wheel-scroll fallback deletion.
    ScrollSfxVolume(f32),
    OpenSettings,
    /// The song menu's "Player Style…" on the card: open that row in Settings.
    OpenPlayerStyle,
    ToggleLightMode,
    GoToQueue,
    /// Track info strip was clicked — dispatch depends on strip_click_action setting
    StripClicked,
    StripContextAction(super::context_menu::StripContextEntry),
    /// The Now Playing card's stars: rate the song the card drew (its id)
    /// with the star pressed, or one less where its rating ends there.
    RateSong(String, u8),
    /// Hamburger / kebab menu open/close request — bubbled to root
    /// `Message::SetOpenMenu`.
    SetOpenMenu(Option<crate::app_message::OpenMenu>),
    /// The hamburger's "Switch Account…": open the account switcher.
    SwitchAccount,
    /// Turn private mode on or off (the app menu in the None layout).
    TogglePrivateMode,
    /// The hamburger's "Edit Layout…": open the layout editor.
    EditLayout,
    About,
    /// The hamburger's "Close to Tray": close the window to the tray.
    CloseToTray,
    Quit,
}

/// Style for a flat borderless transport button: no border, an optional accent
/// fill when the button is in its active state (play/pause toggled on), and no
/// background otherwise. Hover/press feedback is owned by the wrapping
/// `HoverOverlay` (the accent-wash helpers), matching the nav-bar convention —
/// this style encodes only active-vs-idle.
fn transport_button_style(
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style + 'static {
    move |_theme, _status| {
        // `ui_radius_pill()` returns `0.0.into()` in flat mode.
        let radius = theme::ui_radius_pill_player();
        let background = if active {
            Some(theme::accent_fill().into())
        } else {
            None
        };
        button::Style {
            background,
            text_color: if active {
                theme::on_accent_fill()
            } else {
                theme::fg0()
            },
            border: iced::Border {
                radius,
                ..Default::default()
            },
            ..Default::default()
        }
    }
}

/// Style for a 1px-bordered mode toggle (idle = `bg0()` fill with `border()`
/// outline; active = `accent_fill()` fill + `on_accent_fill()` text). Hover/press
/// feedback is owned by the wrapping `HoverOverlay` (the accent-wash helpers),
/// matching the nav-bar convention — this style encodes only active-vs-idle.
/// Rounded mode applies `ui_radius_sm()`.
fn mode_toggle_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style + 'static {
    move |_theme, _status| {
        // `ui_radius_sm()` returns `0.0.into()` in flat mode.
        let radius = theme::ui_radius_sm_player();
        let (bg, fg, border_color) = if active {
            (
                theme::accent_fill(),
                theme::on_accent_fill(),
                theme::accent_fill(),
            )
        } else {
            // Idle `bg0()` fill in every state; hover is the overlay's job.
            (theme::bg0(), theme::fg0(), theme::border())
        };
        button::Style {
            background: Some(bg.into()),
            text_color: fg,
            border: iced::Border {
                color: border_color,
                width: 1.0,
                radius,
            },
            ..Default::default()
        }
    }
}

/// Build a tinted SVG element sized for an inline icon button.
pub(crate) fn svg_icon(icon_path: &'static str, size: f32, color: Color) -> Svg<'static, Theme> {
    let svg_content = crate::embedded_svg::get_svg(icon_path);
    let handle = Handle::from_memory(svg_content.as_bytes());
    svg(handle)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_: &Theme, _| svg::Style { color: Some(color) })
}

/// Centers a child element inside a fixed-size container with no padding/border.
///
/// Uses `align_x`/`align_y` rather than `center_x`/`center_y` because the
/// latter pair set the container's width/height to the passed `Length`,
/// silently overriding the `Length::Fixed(width)`/`Length::Fixed(height)` set
/// just above. We want a truly fixed-size container so the wrapping button
/// reports `Shrink` and doesn't stretch when placed inside a non-Shrink
/// (e.g. fixed-width section) parent.
pub(crate) fn fixed_centered<'a, M: 'a>(
    child: Element<'a, M>,
    width: f32,
    height: f32,
) -> Element<'a, M> {
    container(child)
        .width(Length::Fixed(width))
        .height(Length::Fixed(height))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .boxed()
}

/// Wrap a section child in a fixed-width, full-height, vertically-centered
/// container with the given horizontal alignment. The non-mini strip / normal
/// arms each build their `[transports | modes | volume]` triplet from this, so
/// the width-flex pattern lives in one place. A free fn (not a closure) so each
/// arm can call it with its own moved widgets without unifying borrow lifetimes.
fn fixed_section<'a>(
    child: impl iced::Widget<PlayerBarMessage> + 'a,
    width: f32,
    align_x: Alignment,
) -> Element<'a, PlayerBarMessage> {
    container(child)
        .width(Length::Fixed(width))
        .height(Length::Fill)
        .align_x(align_x)
        .center_y(Length::Fill)
        .boxed()
}

/// A 1 px `theme::border()`-colored hairline (used for the player-bar top
/// separator, the MiniPlayer capsule scrub separators, and the compact-cluster
/// vertical divider). Single home for the shared fill style.
fn hairline(width: Length, height: Length) -> Element<'static, PlayerBarMessage> {
    container(iced::widget::Space::new())
        .width(width)
        .height(height)
        .style(|_: &Theme| container::Style {
            background: Some(theme::border().into()),
            ..Default::default()
        })
        .boxed()
}

/// Active transport-button side length — a constant 40 px in every display
/// mode (MiniPlayer keeps native sizes in its single-row right cluster).
#[inline]
pub(crate) fn transport_button_size() -> f32 {
    TRANSPORT_SIZE
}

#[inline]
fn transport_icon_size() -> f32 {
    20.0
}

/// Helper function to create a flat transport icon button (prev / play / pause
/// / stop / next), wrapped in `HoverOverlay` for the press scale feedback.
fn player_control_button(
    icon_path: &'static str,
    message: PlayerBarMessage,
    icon_color: Color,
    active: bool,
) -> Element<'static, PlayerBarMessage> {
    let size = transport_button_size();
    let icon = svg_icon(icon_path, transport_icon_size(), icon_color);
    let inner = fixed_centered(icon.boxed(), size, size);
    let btn = button(inner)
        .padding(0)
        .style(transport_button_style(active))
        .on_press(message);
    HoverOverlay::new(btn)
        .border_radius(theme::ui_radius_pill_player())
        .on_accent_surface(active)
        .boxed()
}

/// Build a flat text-labeled mode toggle (used by EQ / SFX inline buttons).
/// `enabled: false` renders it inert like [`mode_toggle_button`]: dimmed
/// label, no accent fill, no `on_press`.
fn mode_text_toggle(
    label: &'static str,
    on_press: PlayerBarMessage,
    active: bool,
    tooltip_text: &str,
    enabled: bool,
) -> Element<'static, PlayerBarMessage> {
    let mut label_widget = text(label)
        .size(10.0)
        .font(theme::weighted_ui_font(Weight::Bold));
    if !enabled {
        label_widget = label_widget.color(theme::fg4());
    }
    let inner = fixed_centered(
        label_widget.boxed(),
        mode_button_width(),
        MODE_BUTTON_HEIGHT,
    );
    let mut btn = button(inner)
        .padding(0)
        .style(mode_toggle_style(active && enabled));
    if enabled {
        btn = btn.on_press(on_press);
    }
    HoverOverlay::new(
        tooltip(
            btn,
            container(
                text(tooltip_text.to_owned())
                    .size(11.0)
                    .font(theme::ui_font()),
            )
            .padding(4),
            tooltip::Position::Top,
        )
        .gap(4)
        .style(theme::container_tooltip),
    )
    .border_radius(theme::ui_radius_sm_player())
    .on_accent_surface(active)
    .boxed()
}

/// Build a flat icon-based mode toggle (repeat / shuffle / consume / crossfade
/// / visualizer). 38×44 in flat mode, 40×44 in rounded mode.
///
/// When `enabled` is false the button renders inert: the icon dims to the
/// disabled foreground and no `on_press` is attached, so the control is
/// honestly non-interactive. Used to gate the queue-flow trio (Shuffle /
/// Repeat / Consume) during radio playback, where they would otherwise mutate
/// the dormant library queue with no audible effect.
fn mode_toggle_button<'a>(
    icon_path: &'static str,
    message: PlayerBarMessage,
    active: bool,
    label: &'a str,
    enabled: bool,
) -> Element<'a, PlayerBarMessage> {
    let icon_color = if !enabled {
        theme::fg4()
    } else if active {
        theme::on_accent_fill()
    } else {
        theme::fg0()
    };
    let icon = svg_icon(icon_path, 18.0, icon_color);
    let inner = fixed_centered(icon.boxed(), mode_button_width(), MODE_BUTTON_HEIGHT);
    let mut btn = button(inner)
        .padding(0)
        .style(mode_toggle_style(active && enabled));
    if enabled {
        btn = btn.on_press(message);
    }
    HoverOverlay::new(
        tooltip(
            btn,
            container(text(label).size(11.0).font(theme::ui_font())).padding(4),
            tooltip::Position::Top,
        )
        .gap(4)
        .style(theme::container_tooltip),
    )
    .border_radius(theme::ui_radius_sm_player())
    .on_accent_surface(active)
    .boxed()
}

/// Compose the `MiniPlayer` capsule scrub's two end-cap labels, tucking the
/// codec / sample-rate / bitrate inside the elapsed / duration for parity with
/// the other strip modes. With `show_format` on and codec metadata present:
///   left  = `"{elapsed} · {CODEC kHz}"`  e.g. `"3:40 · FLAC 44.1kHz"`
///   right = `"{kbps} · {duration}"`       e.g. `"1411kbps · 8:00"`
/// Each [`CapLabel`] keeps the bare time separate from the full string so the
/// renderer can draw the codec / bitrate dimmer than the time. When format
/// display is off, the suffix is empty, or there's no bitrate, the affected cap
/// falls back to time-only (fully opaque). Pure (takes `show_format` as an
/// argument rather than reading the theme atomic) so it stays unit-testable.
#[expect(
    clippy::too_many_arguments,
    reason = "one strip's display inputs from a single caller; pure, so the tests pass each one directly, and a crossed &str only mislabels the capsule end-caps"
)]
fn capsule_scrub_labels(
    elapsed: &str,
    duration: &str,
    format_suffix: &str,
    sample_rate_khz: f32,
    bitrate_kbps: u32,
    show_format: bool,
    bit_perfect_status: crate::state::BitPerfectStatus,
    bit_perfect_holder: Option<&str>,
) -> (CapLabel, CapLabel) {
    let bare = || (CapLabel::time_only(elapsed), CapLabel::time_only(duration));
    if !show_format {
        return bare();
    }
    // Tuck the honest bit-perfect badge in after the codec, sharing the codec's
    // dim cap styling (the cap is plain text — it can't carry the accent color
    // the wider strips use). Reuses the single-sourced `bit_perfect_badge` label,
    // which already folds the holder in as "RESAMPLED→96k · Zen".
    let badge_suffix =
        match super::track_info_strip::bit_perfect_badge(bit_perfect_status, bit_perfect_holder) {
            Some((label, _color)) => format!(" · {label}"),
            None => String::new(),
        };
    match super::format_info::format_audio_info_split(format_suffix, sample_rate_khz, bitrate_kbps)
    {
        Some((codec, Some(kbps))) => (
            CapLabel::new(format!("{elapsed} · {codec}{badge_suffix}"), elapsed),
            CapLabel::new(format!("{kbps} · {duration}"), duration),
        ),
        Some((codec, None)) => (
            CapLabel::new(format!("{elapsed} · {codec}{badge_suffix}"), elapsed),
            CapLabel::time_only(duration),
        ),
        None => bare(),
    }
}

/// Build the left-of-transport artwork + 3-line metadata column rendered
/// in `TrackInfoDisplay::MiniPlayer` mode.
///
/// Layout: [56 px artwork] [8 px gap] [flexible text column with
/// `title` / `artist` / `album` stacked vertically]. The text column is
/// `Length::Fill`, so it expands into the available width and each line
/// ellipsizes (trailing ellipsis, `Wrapping::None` — no marquee scroll) when
/// its content overflows that width.
///
/// In radio mode the three slots carry `station name` / `ICY title` / `ICY artist`
/// (mapped by `app_view.rs`); the artwork slot falls back to a tinted
/// `radio-tower` glyph on `theme::bg1()` when no per-station artwork is
/// available.
///
/// The whole section is wrapped in a `mouse_area` that emits
/// `StripClicked` so the user's configured `strip_click_action` (go to
/// queue / album / artist / copy info) routes the same as a click on the
/// regular player-bar strip.
fn mini_player_section(data: &PlayerBarViewData) -> Element<'static, PlayerBarMessage> {
    let radius = theme::ui_border_radius_player();

    let artwork: Element<'static, PlayerBarMessage> =
        if let Some(handle) = data.artwork_handle.clone() {
            container(
                iced::widget::image(handle)
                    .content_fit(iced::ContentFit::Cover)
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .width(Length::Fixed(MINI_PLAYER_ARTWORK_SIZE))
            .height(Length::Fixed(MINI_PLAYER_ARTWORK_SIZE))
            .clip(true)
            .style(move |_| container::Style {
                background: Some(theme::bg2().into()),
                border: iced::Border {
                    radius,
                    ..Default::default()
                },
                ..Default::default()
            })
            .boxed()
        } else if data.is_radio {
            container(svg_icon(
                super::track_info_strip::RADIO_TOWER_ICON_PATH,
                MINI_PLAYER_ARTWORK_SIZE * 0.55,
                theme::fg2(),
            ))
            .width(Length::Fixed(MINI_PLAYER_ARTWORK_SIZE))
            .height(Length::Fixed(MINI_PLAYER_ARTWORK_SIZE))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_| container::Style {
                background: Some(theme::bg1().into()),
                border: iced::Border {
                    radius,
                    ..Default::default()
                },
                ..Default::default()
            })
            .boxed()
        } else {
            container(iced::widget::Space::new())
                .width(Length::Fixed(MINI_PLAYER_ARTWORK_SIZE))
                .height(Length::Fixed(MINI_PLAYER_ARTWORK_SIZE))
                .style(move |_| container::Style {
                    background: Some(theme::bg1().into()),
                    border: iced::Border {
                        radius,
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .boxed()
        };

    // MiniPlayer metadata lines truncate with a trailing ellipsis (no marquee
    // scroll) — each line fills the column width and ellipsizes when it
    // overflows.
    let make_line =
        |value: String, color: Color, bold: bool| -> Element<'static, PlayerBarMessage> {
            let weight = if bold { Weight::Bold } else { Weight::Medium };
            text(value)
                .size(12.0)
                .font(theme::weighted_ui_font(weight))
                .color(color)
                .width(Length::Fill)
                .wrapping(iced::widget::text::Wrapping::None)
                .ellipsis(iced::widget::text::Ellipsis::End)
                .boxed()
        };

    // Slot mapping
    //   queue:  title / artist / album
    //   radio:  station / ICY title / ICY artist
    // app_view already routes ICY values through track_title / track_artist
    // for radio playback, so the only swap here is the leading station name
    // taking the title slot.
    let (line1, line2, line3) = if let Some(station) = data.radio_name.clone() {
        (station, data.track_title.clone(), data.track_artist.clone())
    } else {
        (
            data.track_title.clone(),
            data.track_artist.clone(),
            data.track_album.clone(),
        )
    };

    // Mini-player text sits on the player bar's `bg0_hard()` chrome (the bar's
    // `main_content` uses `container_bg0_hard`), so each line is made legible
    // against it. Title is the brighter fg tier, artist/album the secondary.
    let title_line = make_line(
        line1,
        theme::legible_strip_text(theme::fg2(), theme::bg0_hard()),
        true,
    );
    let artist_line = make_line(
        line2,
        theme::legible_strip_text(theme::fg3(), theme::bg0_hard()),
        false,
    );
    let album_line = make_line(
        line3,
        theme::legible_strip_text(theme::fg2(), theme::bg0_hard()),
        false,
    );

    // Elapsed / duration is shown in the capsule scrub's time end-caps (not in
    // the metadata), so the text column is just title / artist / album.
    let text_column = container(
        column![title_line, artist_line, album_line]
            .spacing(2)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(MINI_PLAYER_ARTWORK_SIZE))
    .align_y(Alignment::Center);

    // Visible Controls → Artwork off drops the cover; the text then starts at
    // the scrub's left time label instead of the bar's hard left edge.
    let inner = if theme::mini_player_show_artwork() {
        row![artwork, text_column].spacing(MINI_PLAYER_INNER_GAP)
    } else {
        row![text_column].padding(iced::Padding {
            left: MINI_PLAYER_TEXT_INSET,
            ..iced::Padding::ZERO
        })
    }
    .width(Length::Fill)
    .align_y(Alignment::Center);

    mouse_area(inner)
        .on_press(PlayerBarMessage::StripClicked)
        .boxed()
}

/// The metadata strip a player-bar strip mode docks in the bar, and the edge
/// of the control row it docks on (`theme::player_bar_strip_edge`).
pub(crate) struct PlayerBarStrip<'a> {
    pub(crate) edge: theme::PlayerBarStripEdge,
    /// The bare strip: the bar draws the separator between it and the
    /// controls.
    pub(crate) strip: Element<'a, PlayerBarMessage>,
}

/// Build the player bar view.
///
/// If `info_strip` is `Some`, the player bar renders in "track display" mode:
/// controls + progress in one row, the info strip on the edge it names, with
/// a separator between them.
/// If `None`, the player bar renders in normal single-row mode.
///
/// The caller (`app_view.rs`) is responsible for building the strip element
/// from `TrackInfoStripData` — the player bar doesn't know about track metadata.
pub(crate) fn player_bar<'a>(
    data: &PlayerBarViewData,
    info_strip: Option<PlayerBarStrip<'a>>,
) -> Element<'a, PlayerBarMessage> {
    // Player controls with SVG icons
    let controls_active = skip_buttons_lit(data);
    let playback_playing = data.playback_playing;
    let playback_paused = data.playback_paused;

    let prev_icon_color = if controls_active {
        theme::fg0()
    } else {
        theme::fg4()
    };
    let next_icon_color = prev_icon_color;
    let prev_button = player_control_button(
        "assets/icons/skip-back.svg",
        PlayerBarMessage::PrevTrack,
        prev_icon_color,
        false,
    );
    let next_button = player_control_button(
        "assets/icons/skip-forward.svg",
        PlayerBarMessage::NextTrack,
        next_icon_color,
        false,
    );

    // Modern 3-button transport in every layout: prev / play-or-pause toggle /
    // next. The middle button is a fixed 40 px so its hit target stays put when
    // the glyph swaps between play and pause. (Stop has no inline button — it
    // stays reachable via MPRIS media keys and the `nokkvi stop` CLI/IPC verb.)
    let player_controls: Element<'_, PlayerBarMessage> = {
        let middle_active = playback_playing || playback_paused;
        let (middle_icon, middle_message) = if playback_playing {
            ("assets/icons/pause.svg", PlayerBarMessage::Pause)
        } else {
            ("assets/icons/play.svg", PlayerBarMessage::Play)
        };
        let middle_icon_color = if middle_active {
            theme::on_accent_fill()
        } else {
            theme::fg0()
        };
        row![
            prev_button,
            player_control_button(
                middle_icon,
                middle_message,
                middle_icon_color,
                middle_active
            ),
            next_button,
        ]
        .spacing(4)
        .boxed()
    };

    // Progress bar section
    let duration = data.playback_duration as f32;

    let (pos_str, dur_str) = seek_times(
        data.playback_position,
        data.playback_duration,
        data.is_radio,
    );
    // A pane of the layout draws the seek bar: this bar carries none.
    let seek_on_bar = !theme::seek_in_pane();

    // The inline progress row used by every mode EXCEPT MiniPlayer, in the
    // normal bar's Seekbar Style. MiniPlayer instead runs a full-width scrub
    // row across the top (built in the assembly below). Radio and a live
    // transcode are non-seekable, so they hide the handle and disable
    // interaction.
    let is_mini_player_mode = theme::is_mini_player();

    let bar_style = theme::seekbar_style();
    let seek_bar =
        widgets::progress_bar::progress_bar(data.playhead, duration, PlayerBarMessage::Seek)
            .style(bar_style)
            .waveform(data.waveform.clone())
            .hide_handle(!data.seekable)
            .interactive(data.seekable)
            .width(Length::Fill);

    let progress_row: Element<'_, PlayerBarMessage> = if !seek_on_bar {
        // The stretch the seek bar had, so the modes and the volume keep
        // the row's far end.
        iced::widget::Space::new()
            .width(Length::Fill)
            .height(Length::Fixed(CONTROL_ROW_HEIGHT))
            .boxed()
    } else if bar_style.times_inside() {
        // Capsule: the times ride inside the block, so it takes the whole row.
        container(
            seek_bar
                .time_labels(
                    CapLabel::time_only(pos_str.clone()),
                    CapLabel::time_only(dur_str.clone()),
                )
                .height(CAPSULE_SEEK_HEIGHT),
        )
        .width(Length::Fill)
        .height(Length::Fixed(CONTROL_ROW_HEIGHT))
        .center_y(Length::Fill)
        .boxed()
    } else {
        row![
            text(pos_str.clone())
                .size(11.0)
                .font(theme::ui_font())
                .color(theme::fg4())
                .width(Length::Fixed(40.0))
                .align_x(Alignment::End)
                .align_y(Alignment::Center),
            seek_bar.height(24.0),
            text(dur_str.clone())
                .size(11.0)
                .font(theme::ui_font())
                .color(theme::fg4())
                .width(Length::Fixed(40.0))
                .align_y(Alignment::Center),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .height(Length::Fixed(CONTROL_ROW_HEIGHT))
        .width(Length::Fill)
        .boxed()
    };

    let sound_effects_enabled = data.sound_effects_enabled;
    let sfx_volume = data.sfx_volume;
    let window_width = data.window_width;

    // SFX volume slider keeps its own width-based gate (independent of the
    // mode-toggle tier — the slider is genuinely wider than a button so it
    // deserves a separate threshold).
    let show_sfx_slider = window_width >= BREAKPOINT_HIDE_SFX_SLIDER;

    // Inline mode toggles, then the kebab with every mode folded into it.
    // Both come from `mode_descriptor`, so a mode's label, message and
    // active / enabled state can't differ between the two.
    let layout = data.layout;
    let menu_only = is_mini_player_mode
        && mini_modes_row(data.private_mode, data.layout.app_menu) == MiniModesRow::MenuOnly;
    let mut mode_toggles_row = iced::widget::Row::new().spacing(4);
    if !menu_only {
        for mode in inline_modes(data) {
            mode_toggles_row = mode_toggles_row.push(inline_mode_button(mode));
        }
    }

    if layout.has_kebab() && !menu_only {
        use crate::widgets::player_modes_menu::PlayerModesMenu;
        let kebab_rows = kebab_rows(data);
        mode_toggles_row = mode_toggles_row.push(Element::from(
            HoverOverlay::new(PlayerModesMenu::new(
                kebab_rows,
                |open| {
                    PlayerBarMessage::SetOpenMenu(
                        open.then_some(crate::app_message::OpenMenu::PlayerModes),
                    )
                },
                data.player_modes_open,
            ))
            .border_radius(theme::ui_radius_sm_player())
            .boxed(),
        ));
    }

    // Application menu: only where no navigation draws it
    // (`PlayerBarLayout::app_menu`). Top has the hamburger in the top nav bar,
    // Side has it in the side nav column, and a Navigation pane has it among
    // its items.
    if data.layout.app_menu {
        use crate::widgets::hamburger_menu::HamburgerMenu;
        let is_light = data.is_light_mode;
        let hamburger_open = data.hamburger_open;
        let hamburger = HamburgerMenu::new(
            app_menu_message,
            |open| {
                PlayerBarMessage::SetOpenMenu(
                    open.then_some(crate::app_message::OpenMenu::Hamburger),
                )
            },
            hamburger_open,
            is_light,
        )
        .close_to_tray(data.show_close_to_tray)
        .private_mode(data.private_mode)
        .player_bar_style();
        mode_toggles_row = mode_toggles_row.push(crate::widgets::menu_chrome::tooltip_unless_open(
            HoverOverlay::new(hamburger)
                .border_radius(theme::ui_radius_sm_player())
                .boxed(),
            "Menu",
            tooltip::Position::Top,
            hamburger_open,
        ));
    }

    let mode_toggles = mode_toggles_row;

    // Volume control - horizontal layout with conditional sfx visibility
    // SFX slider is also hidden at narrow widths (show_sfx_slider flag).
    // Hover percentage was removed: every volume change now emits a unified
    // toast (see handle_volume_changed / handle_sfx_volume_changed).
    let volume = data.volume;

    let is_horizontal = crate::theme::is_horizontal_volume();
    let stacked = is_horizontal && sound_effects_enabled && show_sfx_slider;
    // When both horizontal sliders stack, size each so combined height matches buttons.
    let stacked_spacing = 4.0;
    let stacked_thickness = 19.0;

    let mut vol = widgets::volume_slider(volume, PlayerBarMessage::VolumeChanged)
        .on_release(PlayerBarMessage::VolumeCommitted)
        .on_scroll(PlayerBarMessage::ScrollVolume)
        .horizontal(is_horizontal);
    if is_horizontal {
        vol = vol.thickness(stacked_thickness);
    }
    let vol_slider: Element<'_, PlayerBarMessage> = vol.boxed();

    let mut sfx = widgets::volume_slider(sfx_volume, PlayerBarMessage::SfxVolumeChanged)
        .variant(widgets::SliderVariant::Sfx)
        .on_scroll(PlayerBarMessage::ScrollSfxVolume)
        .horizontal(is_horizontal);
    if stacked {
        sfx = sfx.thickness(stacked_thickness);
    }
    let sfx_slider: Element<'_, PlayerBarMessage> = sfx.boxed();

    let volume_control: Element<'_, PlayerBarMessage> = if is_horizontal {
        // Horizontal mode: stack sliders vertically (SFX on top, volume below),
        // wrapped in a centering container so they sit mid-height in the bar.
        let stacked_el: Element<'_, PlayerBarMessage> = if stacked {
            column![sfx_slider, vol_slider]
                .spacing(stacked_spacing)
                .align_x(Alignment::Center)
                .boxed()
        } else {
            column![vol_slider].align_x(Alignment::Center).boxed()
        };
        container(stacked_el)
            .height(Length::Fill)
            .center_y(Length::Fill)
            .boxed()
    } else {
        // Vertical mode (default): side-by-side in a row
        if sound_effects_enabled && show_sfx_slider {
            row![vol_slider, sfx_slider]
                .spacing(4)
                .align_y(Alignment::Center)
                .boxed()
        } else {
            row![vol_slider]
                .spacing(4)
                .align_y(Alignment::Center)
                .boxed()
        }
    };

    // =========================================================================
    // Layout: choose between normal and track-display mode
    // =========================================================================

    let base_height = base_player_bar_height();
    // MiniPlayer runs its CONTENT ROW nearly flush to the window edges (the
    // capsule scrub + separators live outside this padding, in the outer column,
    // so they stay full-width edge-to-edge). The artwork sits hard against the
    // left edge; a small right gap (= the inter-button gap) keeps the rightmost
    // control (volume) off the window edge. The other display modes keep their
    // conventional symmetric inset (rounded floats content inward to clear the
    // corners; flat keeps a small margin).
    let outer_padding: iced::Padding = if is_mini_player_mode {
        iced::Padding {
            right: SECTION_BUTTON_GAP,
            ..iced::Padding::ZERO
        }
    } else if theme::is_rounded_for_player() {
        iced::Padding::from([10u16, 12u16])
    } else {
        iced::Padding::from([0u16, 6u16])
    };

    // The non-mini single-row arms wrap each section in a Length::Fixed
    // container so the progress track flexes into the remainder; those wrappers
    // are built inside each arm below. MiniPlayer instead consumes the raw
    // `mode_toggles`, `player_controls`, and `volume_control` widgets directly —
    // the is_mini_player_mode arm below builds either the three-section row
    // [metadata | centered transports | modes+volume] or the compact
    // single-cluster row from them (no Length::Fixed section wrappers).
    let has_hamburger = data.layout.app_menu;

    let mut main_row = iced::widget::Row::<Element<'_, _>>::new()
        .spacing(MAIN_ROW_INNER_GAP)
        .padding(outer_padding)
        .align_y(Alignment::Center);

    // Pre-compute the non-mini section widths; the wrappers themselves are
    // built inside the strip / normal arms (a shared closure can't unify the
    // borrowed widget lifetimes, and the MiniPlayer arm needs the raw widgets).
    let transport_section_w = transport_section_width();
    let mode_section_w = mode_section_width(data.layout, has_hamburger);
    let volume_section_w = volume_section_width(show_sfx_slider);

    let main_content: Element<'_, PlayerBarMessage> = if is_mini_player_mode {
        // --- MINIPLAYER MODE ---
        // A full-width seek scrub rides the top in the mini player's Seekbar
        // Style (the Capsule by default: a filled block with color-aware
        // elapsed/duration + dimmed codec/bitrate end-caps inside; the other
        // styles put those end-caps beside the track), framed by 1 px
        // separators, directly above a content row whose SHAPE depends on the
        // width-driven regime flag `data.layout.wide_for_three_section`:
        //   WIDE    — three-section [ metadata (Fill, Start) | transports
        //             (CENTER) | modes + volume (Fill, End) ] with the modes
        //             EXPANDED and width-culling individually like the normal bar.
        //   COMPACT — the single trailing cluster [ metadata (or Space) |
        //             transports | divider | volume | kebab ] with every mode
        //             folded into one kebab (the Gelly compact bar).
        // Both subtrees feed the SAME outer column so the scrub's drag state +
        // seek tooltip survive a mid-drag regime flip. The end-caps tuck the
        // codec + bitrate in beside the times (e.g. `3:40 · FLAC 44.1kHz` /
        // `1411kbps · 8:00`) for parity with the other strip modes — see
        // `capsule_scrub_labels`.
        // No scrub row while a pane of the layout draws the seek bar.
        let scrub = seek_on_bar.then(|| {
            let (cap_left, cap_right) = capsule_scrub_labels(
                &pos_str,
                &dur_str,
                &data.format_suffix,
                data.sample_rate as f32 / 1000.0,
                data.bitrate,
                theme::strip_show_format_info(),
                data.bit_perfect_status,
                data.bit_perfect_holder.as_deref(),
            );
            widgets::progress_bar::progress_bar(data.playhead, duration, PlayerBarMessage::Seek)
                .style(theme::mini_player_seekbar_style())
                .waveform(data.waveform.clone())
                .time_labels(cap_left, cap_right)
                // Radio and a live transcode are non-seekable.
                .hide_handle(!data.seekable)
                .interactive(data.seekable)
                .width(Length::Fill)
                .height(MINI_SCRUB_HEIGHT)
        });

        // Transports are shared by both regimes: a raw container with NO width
        // wrapper so it sizes to its content. In the WIDE regime the two equal
        // Fill siblings on either side center it; in COMPACT it leads the cluster.
        let transports_section = container(player_controls)
            .height(Length::Fill)
            .center_y(Length::Fill);

        if data.layout.wide_for_three_section {
            // --- WIDE three-section row ---
            // Metadata always renders here: even at the >= 770 px entry width its
            // Fill half (~315 px) dwarfs MINI_PLAYER_MIN_METADATA_WIDTH (114), so
            // it never needs the compact regime's `show_mini_player_section` gate
            // (which would risk a Fill-half collapse that lurches the centered
            // transports).
            main_row = main_row.push(
                container(mini_player_section(data))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Start)
                    .center_y(Length::Fill)
                    .boxed(),
            );
            main_row = main_row.push(transports_section.boxed());
            let show_modes =
                mini_modes_row(data.private_mode, data.layout.app_menu) != MiniModesRow::Hidden;
            let show_volume = theme::mini_player_show_volume();
            if show_modes || show_volume {
                // Right cluster: modes then volume (volume pinned far right,
                // mirroring normal mode), each shown per its own setting. The
                // wrapper MUST be Length::Fill, NOT Length::Fixed — the two equal
                // Fill siblings are what center the transports; a Fixed wrapper
                // would shift the center as modes cull. No divider here (the
                // centered Fill gaps are the seam).
                let mut cluster = iced::widget::Row::<Element<'_, _>>::new()
                    .spacing(MAIN_ROW_INNER_GAP)
                    .align_y(Alignment::Center);
                if show_modes {
                    cluster = cluster.push(mode_toggles.boxed());
                }
                if show_volume {
                    cluster = cluster.push(volume_control);
                }
                main_row = main_row.push(
                    container(cluster)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_x(Alignment::End)
                        .center_y(Length::Fill)
                        .boxed(),
                );
            } else {
                // Both controls hidden: a Fill placeholder holds the right half so
                // the lone metadata Fill doesn't shove the transports off-center.
                main_row = main_row.push(iced::widget::Space::new().width(Length::Fill).boxed());
            }
        } else {
            // --- COMPACT single-cluster row (the current MiniPlayer look) ---
            let divider = container(hairline(
                Length::Fixed(1.0),
                Length::Fixed(MINI_DIVIDER_HEIGHT),
            ))
            .height(Length::Fill)
            .center_y(Length::Fill);
            let volume_section = container(volume_control)
                .height(Length::Fill)
                .center_y(Length::Fill);

            // Metadata shows only when it + the right cluster fit (each line
            // ellipsizes; below this it's replaced by a Fill spacer). Computed
            // here in the compact branch only — the wide regime renders metadata
            // unconditionally.
            let mini_player_visible =
                show_mini_player_section(data.window_width, data.layout, data.private_mode);
            if mini_player_visible {
                main_row = main_row.push(
                    container(mini_player_section(data))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_x(Alignment::Start)
                        .center_y(Length::Fill)
                        .boxed(),
                );
            } else {
                main_row = main_row.push(iced::widget::Space::new().width(Length::Fill).boxed());
            }
            main_row = main_row.push(transports_section.boxed());
            // The mode menu and volume each show per their own setting. Order is
            // [divider | kebab | volume] so the volume control is the rightmost
            // control in BOTH regimes (matches the wide [modes | volume] cluster),
            // instead of swapping past the kebab when the layout collapses. The
            // divider shows only when at least one trailing control is visible.
            let show_modes =
                mini_modes_row(data.private_mode, data.layout.app_menu) != MiniModesRow::Hidden;
            let show_volume = theme::mini_player_show_volume();
            if show_modes || show_volume {
                main_row = main_row.push(divider.boxed());
                if show_modes {
                    main_row = main_row.push(mode_toggles.boxed());
                }
                if show_volume {
                    main_row = main_row.push(volume_section.boxed());
                }
            }
        }
        main_row = main_row.height(Length::Fill);

        // 1 px separator lines framing the scrub top and bottom, in the app's
        // divider color — matching the separator language elsewhere.
        let scrub_separator = || hairline(Length::Fill, Length::Fixed(SCRUB_SEPARATOR_HEIGHT));

        let mut rows =
            iced::widget::Column::<Element<'_, PlayerBarMessage>>::new().push(scrub_separator());
        if let Some(scrub) = scrub {
            rows = rows.push(scrub.boxed()).push(scrub_separator());
        }
        rows.push(main_row.boxed())
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    } else if let Some(PlayerBarStrip { edge, strip }) = info_strip {
        // --- TRACK DISPLAY (PlayerBar / PlayerBarAbove strip) MODE ---
        // Main row and info strip with a 1 px separator between them, the
        // strip on the edge it names. `player_bar_height()` reserves
        // `base + 1 + STRIP_HEIGHT_WITH_SEPARATOR`, the outer column
        // consumes the leading 1 px for `top_separator`, and the separator
        // here is the strip's own — so this row gets the bare `base_height`.
        let transports_section =
            fixed_section(player_controls, transport_section_w, Alignment::Start);
        let mode_toggles = fixed_section(mode_toggles, mode_section_w, Alignment::End);
        let volume_control = fixed_section(volume_control, volume_section_w, Alignment::End);
        main_row = main_row
            .push(transports_section)
            .push(progress_row)
            .push(mode_toggles)
            .push(volume_control);
        let controls = container(main_row)
            .width(Length::Fill)
            .height(Length::Fixed(base_height))
            .center_y(Length::Fill)
            .boxed();
        let separator = hairline(Length::Fill, Length::Fixed(1.0));
        match edge {
            theme::PlayerBarStripEdge::Above => column![strip, separator, controls],
            theme::PlayerBarStripEdge::Below => column![controls, separator, strip],
        }
        .boxed()
    } else {
        // --- NORMAL MODE ---
        let transports_section =
            fixed_section(player_controls, transport_section_w, Alignment::Start);
        let mode_toggles = fixed_section(mode_toggles, mode_section_w, Alignment::End);
        let volume_control = fixed_section(volume_control, volume_section_w, Alignment::End);
        main_row
            .push(transports_section)
            .push(progress_row)
            .push(mode_toggles)
            .push(volume_control)
            .boxed()
    };

    // Bar body. Non-mini modes draw a 1 px top separator (the chrome divider
    // between the page content and the bar) over the centered content row.
    // MiniPlayer drops the separator — its seek scrub already caps the top
    // edge — and lets its `column![scrub, content_row]` fill the bar.
    let bar_body: Element<'_, PlayerBarMessage> = if is_mini_player_mode {
        container(main_content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::container_bg0_hard)
            .boxed()
    } else {
        let top_separator: Element<'_, PlayerBarMessage> = if data.top_separator {
            hairline(Length::Fill, Length::Fixed(1.0))
        } else {
            iced::widget::Space::new()
                .width(Length::Fill)
                .height(Length::Fixed(1.0))
                .boxed()
        };
        column![
            top_separator,
            container(main_content)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_y(Length::Fill)
                .style(theme::container_bg0_hard),
        ]
        .boxed()
    };

    // Wrapped in a mouse_area so scrolling anywhere on the bar adjusts volume.
    let bar = container(bar_body).height(Length::Fixed(player_bar_height()));

    mouse_area(bar).on_scroll(wheel_volume).boxed()
}

#[cfg(test)]
mod player_bar_height_tests {
    use nokkvi_data::types::player_settings::TrackInfoDisplay;

    use super::{
        super::track_info_strip::STRIP_HEIGHT_WITH_SEPARATOR, BASE_PLAYER_BAR_HEIGHT,
        player_bar_height,
    };
    use crate::theme::{THEME_MODE_LOCK, set_strip_or_mini, track_info_display};

    /// A bar in a pane of its own grows to the pane's height while it keeps
    /// room to lay out in, and never shrinks.
    #[test]
    fn a_pane_scales_the_bar_by_its_height_until_the_width_runs_out() {
        use super::{PANE_SCALE_MAX, PANE_SCALE_MIN_WIDTH, pane_scale};
        let _guard = THEME_MODE_LOCK.lock();
        let saved = track_info_display();
        set_strip_or_mini(TrackInfoDisplay::Off);
        let bar = player_bar_height();
        // The pane's height decides while the width has room.
        let wide = pane_scale(2000.0, bar * 1.5);
        // The width decides in a tall, narrower pane: the bar keeps
        // `PANE_SCALE_MIN_WIDTH` of its own pixels.
        let narrow = pane_scale(PANE_SCALE_MIN_WIDTH * 1.25, bar * 4.0);
        // A pane smaller than the bar, either way, leaves it at its size.
        let short = pane_scale(2000.0, bar * 0.5);
        let thin = pane_scale(PANE_SCALE_MIN_WIDTH * 0.5, bar * 4.0);
        let huge = pane_scale(10_000.0, 10_000.0);
        let none = pane_scale(0.0, 0.0);
        set_strip_or_mini(saved);
        assert!((wide - 1.5).abs() < 1e-4, "{wide}");
        assert!((narrow - 1.25).abs() < 1e-4, "{narrow}");
        assert_eq!(short, 1.0);
        assert_eq!(thin, 1.0);
        assert_eq!(huge, PANE_SCALE_MAX);
        assert_eq!(none, 1.0);
    }

    /// A taller bar (the strip docked in it) scales less in the same pane.
    #[test]
    fn a_bar_with_the_strip_scales_by_its_own_height() {
        use super::pane_scale;
        let _guard = THEME_MODE_LOCK.lock();
        let saved = track_info_display();
        set_strip_or_mini(TrackInfoDisplay::Off);
        let plain = pane_scale(4000.0, 120.0);
        set_strip_or_mini(TrackInfoDisplay::PlayerBar);
        let with_strip = pane_scale(4000.0, 120.0);
        let height = player_bar_height();
        set_strip_or_mini(saved);
        assert!(with_strip < plain, "{with_strip} < {plain}");
        assert!((with_strip - 120.0 / height).abs() < 1e-4);
    }

    /// Player bar with no strip reports just the base 72 px footprint.
    #[test]
    fn player_bar_height_without_strip_is_base() {
        let _guard = THEME_MODE_LOCK.lock();
        let saved = track_info_display();
        set_strip_or_mini(TrackInfoDisplay::Off);
        let got = player_bar_height();
        set_strip_or_mini(saved);
        assert!(
            (got - BASE_PLAYER_BAR_HEIGHT).abs() < f32::EPSILON,
            "strip-off height drifted: got {got}, expected {BASE_PLAYER_BAR_HEIGHT}",
        );
    }

    /// When the PlayerBar strip is active, the rendered widget is
    /// `column![top_separator(1), main_row(base), separator(1), strip]`.
    /// `player_bar_height()` must account for every row so the
    /// `chrome_height_with_header()` math (and the iced layout) lines up.
    #[test]
    fn player_bar_height_with_strip_includes_top_separator_and_strip_separator() {
        let _guard = THEME_MODE_LOCK.lock();
        let saved = track_info_display();
        set_strip_or_mini(TrackInfoDisplay::PlayerBar);
        let got = player_bar_height();
        set_strip_or_mini(saved);
        let expected = BASE_PLAYER_BAR_HEIGHT + 1.0 + STRIP_HEIGHT_WITH_SEPARATOR;
        assert!(
            (got - expected).abs() < f32::EPSILON,
            "strip-on height drifted: got {got}, expected {expected}",
        );
    }
}

#[cfg(test)]
mod mini_player_layout_tests {
    use nokkvi_data::types::player_settings::TrackInfoDisplay;

    use super::{
        CULL_ORDER, MINI_PLAYER_BAR_HEIGHT, MiniModesRow, PlayerBarLayout,
        effective_player_bar_layout, mini_modes_row, mini_player_min_width, player_bar_height,
        show_mini_player_section,
    };
    use crate::theme::{THEME_MODE_LOCK, set_strip_or_mini, track_info_display};

    fn layout(kebab: u8) -> PlayerBarLayout {
        layout_w(kebab, false)
    }

    fn layout_w(kebab: u8, wide: bool) -> PlayerBarLayout {
        PlayerBarLayout {
            kebab_mode_count: kebab,
            wide_for_three_section: wide,
            ..PlayerBarLayout::default()
        }
    }

    /// `player_bar_height()` returns the MiniPlayer capsule bar height in
    /// MiniPlayer mode and the base height otherwise. The capsule scrub is a
    /// real layout row, so MiniPlayer is TALLER than the base bar — the chrome /
    /// slot-list / visualizer math keys off this, so the difference must hold.
    /// The mini player is the bar's own style now, so the strip can have a
    /// place of its own beside it: a place on the bar is not drawn (the mini
    /// player names the song itself, and its height holds), and a place in
    /// the top chrome is.
    #[test]
    fn the_mini_player_carries_no_strip_and_leaves_the_top_strip_alone() {
        use nokkvi_data::types::player_settings::PlayerBarStyle;

        use crate::theme::{
            set_player_bar_style, set_track_info_display, show_player_bar_strip, top_strip_row_mode,
        };
        let _guard = THEME_MODE_LOCK.lock();
        let saved = track_info_display();

        set_strip_or_mini(TrackInfoDisplay::MiniPlayer);
        let mini_h = player_bar_height();
        set_player_bar_style(PlayerBarStyle::MiniPlayer);
        set_track_info_display(TrackInfoDisplay::PlayerBarAbove);
        let (on_bar, with_bar_place) = (show_player_bar_strip(), player_bar_height());
        set_track_info_display(TrackInfoDisplay::TopBarUnder);
        let (in_top_chrome, with_top_place, still_mini) = (
            top_strip_row_mode(crate::theme::is_top_nav()),
            player_bar_height(),
            crate::theme::is_mini_player(),
        );

        set_strip_or_mini(saved);

        assert!(!on_bar, "the mini player carries no strip");
        assert!((with_bar_place - mini_h).abs() < f32::EPSILON);
        assert!(in_top_chrome, "the strip keeps its place in the top chrome");
        assert!(still_mini);
        assert!((with_top_place - mini_h).abs() < f32::EPSILON);
    }

    #[test]
    fn player_bar_height_is_capsule_height_in_mini_player() {
        let _guard = THEME_MODE_LOCK.lock();
        let saved = track_info_display();

        set_strip_or_mini(TrackInfoDisplay::MiniPlayer);
        let mini_h = player_bar_height();
        set_strip_or_mini(TrackInfoDisplay::Off);
        let base_h = player_bar_height();

        set_strip_or_mini(saved);

        assert_eq!(mini_h, MINI_PLAYER_BAR_HEIGHT);
        assert!(
            mini_h > base_h,
            "MiniPlayer capsule bar {mini_h} should be taller than base {base_h}",
        );
    }

    /// COMPACT MiniPlayer regime (wide_for_three_section = false): every mode is
    /// folded into one permanent kebab. Non-MiniPlayer modes pass through.
    #[test]
    fn effective_forces_all_modes_into_kebab_in_compact_mini() {
        let _guard = THEME_MODE_LOCK.lock();
        let saved = track_info_display();

        set_strip_or_mini(TrackInfoDisplay::MiniPlayer);
        let compact = effective_player_bar_layout(layout_w(0, false));

        set_strip_or_mini(TrackInfoDisplay::PlayerBar);
        let other = effective_player_bar_layout(layout_w(3, false));

        set_strip_or_mini(saved);

        assert_eq!(
            compact.kebab_mode_count,
            CULL_ORDER.len() as u8,
            "compact MiniPlayer must fold every mode into the kebab",
        );
        assert_eq!(
            other,
            layout_w(3, false),
            "non-MiniPlayer modes pass the layout through unchanged",
        );
    }

    /// WIDE MiniPlayer regime (wide_for_three_section = true): the width-driven
    /// kebab_mode_count passes THROUGH (modes expand / cull like the normal bar),
    /// NOT force-folded into one kebab.
    #[test]
    fn effective_passes_kebab_through_in_wide_mini() {
        let _guard = THEME_MODE_LOCK.lock();
        let saved = track_info_display();

        set_strip_or_mini(TrackInfoDisplay::MiniPlayer);
        let all_inline = effective_player_bar_layout(layout_w(0, true));
        let some_culled = effective_player_bar_layout(layout_w(2, true));

        set_strip_or_mini(saved);

        assert_eq!(
            all_inline.kebab_mode_count, 0,
            "wide MiniPlayer keeps all modes inline when width-culling says 0",
        );
        assert_eq!(
            some_culled.kebab_mode_count, 2,
            "wide MiniPlayer passes the width-driven kebab count through, not force-7",
        );
    }

    /// `effective_player_bar_layout` passes the regime flag through unchanged in
    /// BOTH regimes — the render arm depends on its true value to pick the
    /// subtree, so clobbering it would desync the layout from the modes.
    #[test]
    fn effective_preserves_wide_flag() {
        let _guard = THEME_MODE_LOCK.lock();
        let saved = track_info_display();

        set_strip_or_mini(TrackInfoDisplay::MiniPlayer);
        let wide = effective_player_bar_layout(layout_w(0, true));
        let compact = effective_player_bar_layout(layout_w(0, false));

        set_strip_or_mini(saved);

        assert!(wide.wide_for_three_section);
        assert!(!compact.wide_for_three_section);
    }

    /// Non-MiniPlayer modes ignore the regime flag entirely — they pass the base
    /// layout through verbatim regardless of `wide_for_three_section`.
    #[test]
    fn non_mini_modes_ignore_wide_flag() {
        let _guard = THEME_MODE_LOCK.lock();
        let saved = track_info_display();

        for mode in [
            TrackInfoDisplay::Off,
            TrackInfoDisplay::PlayerBar,
            TrackInfoDisplay::TopBar,
        ] {
            set_strip_or_mini(mode);
            assert_eq!(
                effective_player_bar_layout(layout_w(3, true)),
                layout_w(3, true),
                "{mode:?} must pass the layout through unchanged (wide)",
            );
            assert_eq!(
                effective_player_bar_layout(layout_w(3, false)),
                layout_w(3, false),
                "{mode:?} must pass the layout through unchanged (compact)",
            );
        }

        set_strip_or_mini(saved);
    }

    /// The metadata section shows at generous widths and hides only when it can
    /// no longer fit beside the cluster; it never renders outside MiniPlayer.
    #[test]
    fn show_section_tracks_mode_and_width() {
        let _guard = THEME_MODE_LOCK.lock();
        let saved = track_info_display();

        set_strip_or_mini(TrackInfoDisplay::MiniPlayer);
        let wide = show_mini_player_section(4000.0, layout(7), false);
        let narrow = show_mini_player_section(120.0, layout(7), false);

        set_strip_or_mini(TrackInfoDisplay::Off);
        let off = show_mini_player_section(4000.0, layout(7), false);

        set_strip_or_mini(saved);

        assert!(wide, "metadata should show when there is ample width");
        assert!(
            !narrow,
            "metadata should hide when too narrow for the cluster",
        );
        assert!(!off, "metadata only renders in MiniPlayer mode");
    }

    /// With the modes hidden, a bar that holds the app menu (no navigation
    /// draws it) loses the menu with them, and with it the only sign that
    /// private mode is on, so it stays while it is.
    #[test]
    fn private_mode_keeps_the_app_menu_in_a_bare_mini_player() {
        let _guard = THEME_MODE_LOCK.lock();
        let saved_m = crate::theme::mini_player_show_modes();
        let with_menu_button = layout(0).with_app_menu(true);

        crate::theme::set_mini_player_show_modes(true);
        let shown = (mini_modes_row(false, true), mini_modes_row(true, true));
        crate::theme::set_mini_player_show_modes(false);
        let hidden = (mini_modes_row(false, true), mini_modes_row(true, true));
        let bare = mini_player_min_width(500.0, with_menu_button, false);
        let with_menu = mini_player_min_width(500.0, with_menu_button, true);
        // A navigation that draws the menu (a bar, a Navigation pane).
        let elsewhere = mini_modes_row(true, false);

        crate::theme::set_mini_player_show_modes(saved_m);

        assert_eq!(shown, (MiniModesRow::All, MiniModesRow::All));
        assert_eq!(hidden, (MiniModesRow::Hidden, MiniModesRow::MenuOnly));
        assert_eq!(
            elsewhere,
            MiniModesRow::Hidden,
            "the navigation has the menu"
        );
        assert_eq!(with_menu - bare, crate::widgets::sizes::TOOLBAR_BUTTON_SIZE);
    }

    /// Hiding the volume / mode controls shrinks the compact-regime metadata-hide
    /// threshold, so metadata stays visible at narrower widths when the cluster
    /// it has to coexist with is smaller.
    #[test]
    fn min_width_shrinks_when_controls_hidden() {
        let _guard = THEME_MODE_LOCK.lock();
        let saved_v = crate::theme::mini_player_show_volume();
        let saved_m = crate::theme::mini_player_show_modes();

        crate::theme::set_mini_player_show_volume(true);
        crate::theme::set_mini_player_show_modes(true);
        let both = mini_player_min_width(500.0, layout(0), false);

        crate::theme::set_mini_player_show_volume(false);
        crate::theme::set_mini_player_show_modes(false);
        let neither = mini_player_min_width(500.0, layout(0), false);

        crate::theme::set_mini_player_show_volume(saved_v);
        crate::theme::set_mini_player_show_modes(saved_m);

        assert!(
            neither < both,
            "hiding controls should lower the metadata-hide threshold ({neither} !< {both})",
        );
    }
}

#[cfg(test)]
mod transport_hover_convention_tests {
    use iced::widget::button;

    use super::{mode_toggle_style, transport_button_style};
    use crate::theme::THEME_MODE_LOCK;

    /// Hover/press feedback on the transport buttons is owned entirely by the
    /// wrapping `HoverOverlay` (the accent-wash helpers), matching the nav-bar
    /// convention spelled out at `nav_bar::flat_tab_container_style`: the
    /// `button::Style` closure encodes only active-vs-idle, so an INACTIVE
    /// button keeps the same background across `Active` (idle), `Hovered`, and
    /// `Pressed`. Guards against re-introducing the pre-redesign neutral
    /// `bg1()` hover fill underneath the overlay.
    #[test]
    fn inactive_transport_button_background_is_hover_invariant() {
        let _guard = THEME_MODE_LOCK.lock();
        let style = transport_button_style(false);
        let idle = style(&iced::Theme::Dark, button::Status::Active).background;
        let hovered = style(&iced::Theme::Dark, button::Status::Hovered).background;
        let pressed = style(&iced::Theme::Dark, button::Status::Pressed).background;
        assert_eq!(
            idle, hovered,
            "inactive transport button changed background on hover; hover must \
             be delegated to HoverOverlay, not painted by the button style",
        );
        assert_eq!(
            idle, pressed,
            "inactive transport button changed background on press; press must \
             be delegated to HoverOverlay, not painted by the button style",
        );
    }

    /// Same convention for the bordered mode toggles (repeat / shuffle /
    /// consume / EQ / SFX): the inactive background is hover-invariant and the
    /// overlay owns the hover affordance.
    #[test]
    fn inactive_mode_toggle_background_is_hover_invariant() {
        let _guard = THEME_MODE_LOCK.lock();
        let style = mode_toggle_style(false);
        let idle = style(&iced::Theme::Dark, button::Status::Active).background;
        let hovered = style(&iced::Theme::Dark, button::Status::Hovered).background;
        let pressed = style(&iced::Theme::Dark, button::Status::Pressed).background;
        assert_eq!(
            idle, hovered,
            "inactive mode toggle changed background on hover; hover must be \
             delegated to HoverOverlay, not painted by the button style",
        );
        assert_eq!(
            idle, pressed,
            "inactive mode toggle changed background on press; press must be \
             delegated to HoverOverlay, not painted by the button style",
        );
    }
}

#[cfg(test)]
mod section_width_tests {
    use super::{
        CULL_ORDER, PlayerBarLayout, SECTION_BUTTON_GAP, TRANSPORT_SIZE, mode_button_width,
        mode_section_width, transport_section_width, volume_section_width,
    };

    fn layout(kebab: u8) -> PlayerBarLayout {
        PlayerBarLayout {
            kebab_mode_count: kebab,
            wide_for_three_section: false,
            ..PlayerBarLayout::default()
        }
    }

    #[test]
    fn transport_width_is_the_three_button_set() {
        // Always the modern 3-button set: 3 × 40 + 2 gaps × 4 = 128.
        assert_eq!(
            transport_section_width(),
            3.0 * TRANSPORT_SIZE + 2.0 * SECTION_BUTTON_GAP
        );
        assert_eq!(transport_section_width(), 128.0);
    }

    /// The widths the fold sums count are the ones the buttons are drawn at.
    #[tokio::test]
    async fn the_buttons_are_drawn_as_wide_as_the_sums_count() {
        use iced::{Element, Size};

        use super::{
            PlayerBarMessage, inline_mode_button, inline_modes, mode_descriptor_tests::sample_data,
            player_control_button,
        };
        use crate::theme;

        let renderer = crate::test_helpers::software_renderer().await;
        let _guard = theme::THEME_MODE_LOCK.lock();
        let width = |button: Element<'_, PlayerBarMessage>| {
            crate::test_helpers::laid_out(&renderer, button, Size::new(200.0, 72.0)).width
        };
        let play = player_control_button(
            "assets/icons/play.svg",
            PlayerBarMessage::Play,
            theme::fg0(),
            false,
        );
        assert_eq!(width(play), TRANSPORT_SIZE);
        let mut data = sample_data();
        data.sound_effects_enabled = true;
        let modes: Vec<_> = inline_modes(&data)
            .map(|mode| width(inline_mode_button(mode)))
            .collect();
        assert_eq!(modes, [mode_button_width(); 10]);
    }

    #[test]
    fn mode_width_tracks_inline_count_and_kebab() {
        let mode_btn_w = mode_button_width();
        let chrome_w = crate::widgets::sizes::TOOLBAR_BUTTON_SIZE;
        let total_modes = CULL_ORDER.len() as f32;

        // All inline (kebab_count=0): every button + one gap fewer, no kebab.
        let all_inline = mode_section_width(layout(0), false);
        assert_eq!(
            all_inline,
            total_modes * mode_btn_w + (total_modes - 1.0) * SECTION_BUTTON_GAP
        );

        // Some culled (kebab_count=5): the rest inline + kebab, one gap each.
        let inline = total_modes - 5.0;
        let some_culled = mode_section_width(layout(5), false);
        assert_eq!(
            some_culled,
            inline * mode_btn_w + chrome_w + inline * SECTION_BUTTON_GAP
        );

        // Hamburger adds one more button + gap.
        let with_hamburger = mode_section_width(layout(5), true);
        assert_eq!(with_hamburger, some_culled + chrome_w + SECTION_BUTTON_GAP);
    }

    /// The room the bar keeps for the volume is what its sliders are drawn
    /// at: one or two upright bars, or lying ones on top of each other.
    #[tokio::test]
    async fn the_volume_section_is_as_wide_as_its_sliders() {
        use iced::Widget as _;

        use crate::{test_helpers, theme, widgets};

        let renderer = test_helpers::software_renderer().await;
        let _guard = theme::THEME_MODE_LOCK.lock();
        let was = theme::is_horizontal_volume();
        let widths = [false, true].map(|lying| {
            theme::set_horizontal_volume(lying);
            let slider = widgets::volume_slider(0.5, |_| ()).horizontal(lying);
            let room = iced::Size::new(400.0, 72.0);
            let one = test_helpers::laid_out(&renderer, slider.boxed(), room).width;
            let kept = [volume_section_width(false), volume_section_width(true)];
            (one, kept)
        });
        theme::set_horizontal_volume(was);
        let [(upright, side_by_side), (lying, stacked)] = widths;
        assert_eq!(side_by_side, [upright, 2.0 * upright + SECTION_BUTTON_GAP]);
        assert_eq!(stacked, [lying, lying]);
        assert!(lying > upright);
    }
}

#[cfg(test)]
mod layout_tests {
    use super::{
        BREAKPOINT_HIDE_SFX_SLIDER, CULL_ENTER_WIDTHS, CULL_HYSTERESIS_PX, CULL_ORDER,
        MAIN_ROW_INNER_GAP, MINI_THREE_SECTION_ENTER, MINI_THREE_SECTION_EXIT, ModeId,
        PlayerBarLayout, compute_layout, mode_section_width, seek_times, seekless_fold_credit,
        transport_section_width, volume_section_width,
    };

    fn empty() -> PlayerBarLayout {
        PlayerBarLayout::default()
    }

    fn layout(count: u8) -> PlayerBarLayout {
        layout3(count, false)
    }

    fn layout3(count: u8, wide: bool) -> PlayerBarLayout {
        PlayerBarLayout {
            kebab_mode_count: count,
            wide_for_three_section: wide,
            ..PlayerBarLayout::default()
        }
    }

    // ---- mode culling ----

    #[test]
    fn wide_width_keeps_all_modes_inline() {
        // Above every threshold: no culling.
        let result = compute_layout(CULL_ENTER_WIDTHS[0] + 1.0, empty());
        assert_eq!(result.kebab_mode_count, 0);
    }

    #[test]
    fn a_bar_folded_with_the_seekless_credit_still_fits_its_sections() {
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let padding = if crate::theme::is_rounded_for_player() {
            24.0
        } else {
            12.0
        };
        // With the app menu's button on the bar and without it.
        for app_menu in [false, true] {
            let credit = seekless_fold_credit(app_menu);
            assert!(credit > 100.0, "the thresholds keep the seek bar real room");
            // Every width down to where all ten modes are in the kebab.
            let mut width = CULL_ENTER_WIDTHS[0] + 200.0;
            let floor = CULL_ENTER_WIDTHS[CULL_ENTER_WIDTHS.len() - 1] - credit;
            while width >= floor {
                let layout = compute_layout(width + credit, empty());
                let fixed = transport_section_width()
                    + mode_section_width(layout, app_menu)
                    + volume_section_width(width >= BREAKPOINT_HIDE_SFX_SLIDER)
                    + 3.0 * MAIN_ROW_INNER_GAP
                    + padding;
                assert!(
                    fixed <= width,
                    "at {width} px the sections need {fixed} px with {} modes folded",
                    layout.kebab_mode_count
                );
                width -= 1.0;
            }
        }
    }

    #[test]
    fn the_seek_times_read_as_minutes_and_seconds() {
        assert_eq!(
            seek_times(65, 3725, false),
            ("1:05".to_string(), "62:05".to_string())
        );
        // A station has no length.
        assert_eq!(seek_times(5, 0, true).1, "--:--");
    }

    #[test]
    fn at_exact_first_threshold_no_culling() {
        // Visualizer enters when width *strictly* < threshold[0], so a width
        // sitting exactly on the threshold leaves it inline.
        let result = compute_layout(CULL_ENTER_WIDTHS[0], empty());
        assert_eq!(result.kebab_mode_count, 0);
    }

    /// The mode buttons from left to right. They fold into the menu from the
    /// right end, and the row is drawn from this same list
    /// (`inline_row_runs_in_reverse_cull_order`).
    #[test]
    fn the_mode_buttons_keep_their_order() {
        let mut left_to_right = CULL_ORDER;
        left_to_right.reverse();
        assert_eq!(
            left_to_right,
            [
                ModeId::Repeat,
                ModeId::Shuffle,
                ModeId::Consume,
                ModeId::Autoplay,
                ModeId::Eq,
                ModeId::Sfx,
                ModeId::BitPerfect,
                ModeId::Crossfade,
                ModeId::Visualizer,
                ModeId::Lyrics,
            ]
        );
    }

    #[test]
    fn one_pixel_below_first_threshold_culls_visualizer() {
        let result = compute_layout(CULL_ENTER_WIDTHS[0] - 1.0, empty());
        assert_eq!(result.kebab_mode_count, 1);
    }

    #[test]
    fn each_threshold_culls_exactly_one_more_mode() {
        // Walk down past every cull threshold; each step adds exactly one
        // mode to the kebab — the bug the granular cull is fixing.
        for (i, &threshold) in CULL_ENTER_WIDTHS.iter().enumerate() {
            let just_below = threshold - 1.0;
            let result = compute_layout(just_below, empty());
            assert_eq!(
                result.kebab_mode_count,
                (i + 1) as u8,
                "width {just_below} should cull exactly {} modes",
                i + 1
            );
        }
    }

    #[test]
    fn extremely_narrow_width_culls_all_modes() {
        let result = compute_layout(100.0, empty());
        assert_eq!(result.kebab_mode_count, CULL_ENTER_WIDTHS.len() as u8);
    }

    // ---- mode hysteresis ----

    #[test]
    fn culled_mode_stays_culled_inside_hysteresis_band() {
        // Visualizer was culled at < threshold[0]; pops out only once width
        // reaches threshold[0] + hysteresis. One pixel inside the band, the
        // count stays at 1.
        let prev = layout(1);
        let inside_band = CULL_ENTER_WIDTHS[0] + CULL_HYSTERESIS_PX - 1.0;
        assert_eq!(compute_layout(inside_band, prev).kebab_mode_count, 1);
    }

    #[test]
    fn culled_mode_pops_inline_at_exit_threshold() {
        // Width hits threshold[0] + hysteresis exactly → visualizer pops back
        // inline.
        let prev = layout(1);
        let exit = CULL_ENTER_WIDTHS[0] + CULL_HYSTERESIS_PX;
        assert_eq!(compute_layout(exit, prev).kebab_mode_count, 0);
    }

    #[test]
    fn hysteresis_applies_to_each_cull_index_independently() {
        // For every cull index, verify the hysteresis band keeps it inside
        // the kebab and clearing the band pops it out.
        for (i, &threshold) in CULL_ENTER_WIDTHS.iter().enumerate() {
            let count_before = (i + 1) as u8;
            let exit = threshold + CULL_HYSTERESIS_PX;

            // Inside the band — count stays.
            let prev = layout(count_before);
            assert_eq!(
                compute_layout(exit - 1.0, prev).kebab_mode_count,
                count_before,
                "cull idx {i}: width {} should keep count at {count_before}",
                exit - 1.0,
            );

            // At/above exit — count drops by one.
            assert_eq!(
                compute_layout(exit, prev).kebab_mode_count,
                count_before - 1,
                "cull idx {i}: width {exit} should drop count to {}",
                count_before - 1,
            );
        }
    }

    // ---- multi-step jumps from rapid resize ----

    #[test]
    fn jump_from_wide_to_very_narrow_culls_all_modes_at_once() {
        let result = compute_layout(100.0, empty());
        assert_eq!(result.kebab_mode_count, CULL_ENTER_WIDTHS.len() as u8);
    }

    #[test]
    fn jump_from_narrow_to_wide_pops_all_modes_back_inline() {
        let prev = layout(7);
        // Past the first mode's exit threshold (its enter width plus the
        // hysteresis), so every mode comes back.
        let result = compute_layout(CULL_ENTER_WIDTHS[0] + CULL_HYSTERESIS_PX, prev);
        assert_eq!(result.kebab_mode_count, 0);
    }

    // ---- three-section regime (MiniPlayer wide vs compact) ----

    #[test]
    fn three_section_enters_only_at_exit_threshold() {
        // From compact (wide=false): flip ON only once width clears the higher
        // EXIT entry point; one pixel below stays compact.
        assert!(
            compute_layout(MINI_THREE_SECTION_EXIT, empty()).wide_for_three_section,
            "should enter three-section at >= EXIT",
        );
        assert!(
            !compute_layout(MINI_THREE_SECTION_EXIT - 1.0, empty()).wide_for_three_section,
            "must NOT enter three-section just below EXIT",
        );
    }

    #[test]
    fn three_section_holds_inside_hysteresis_band() {
        // From three-section (wide=true): hold across the band, fall back only
        // below the lower ENTER drop point. Asymmetric, mirroring transport
        // collapse — flip ON at the higher EXIT, OFF at the lower ENTER.
        let wide_prev = layout3(0, true);
        assert!(
            compute_layout(MINI_THREE_SECTION_ENTER, wide_prev).wide_for_three_section,
            "should stay three-section at the ENTER drop point",
        );
        let mid = (MINI_THREE_SECTION_ENTER + MINI_THREE_SECTION_EXIT) / 2.0;
        assert!(
            compute_layout(mid, wide_prev).wide_for_three_section,
            "should hold three-section inside the hysteresis band",
        );
        assert!(
            !compute_layout(MINI_THREE_SECTION_ENTER - 1.0, wide_prev).wide_for_three_section,
            "should fall back to compact below ENTER",
        );
    }

    #[test]
    fn three_section_culls_modes_within_the_regime() {
        // The whole point: the three-section band sits below the cull range, so
        // modes fold into the kebab one-by-one WHILE the transports stay centered
        // (rather than the regime only existing above the cull band). A mid-band
        // width is still three-section AND has a partial kebab.
        let mid = compute_layout(900.0, empty());
        assert!(
            mid.wide_for_three_section,
            "900px is inside the three-section regime",
        );
        assert!(
            mid.kebab_mode_count > 0 && mid.kebab_mode_count < CULL_ORDER.len() as u8,
            "modes cull one-by-one within the centered three-section layout",
        );
    }

    #[test]
    fn three_section_flag_independent_of_kebab() {
        // Far above the cull range: three-section with every mode inline (the
        // roomy look).
        let wide = compute_layout(1300.0, empty());
        assert!(wide.wide_for_three_section);
        assert_eq!(wide.kebab_mode_count, 0);

        // Below the band: compact (the floor where centered stops fitting).
        let narrow = compute_layout(MINI_THREE_SECTION_ENTER - 1.0, empty());
        assert!(!narrow.wide_for_three_section);
    }

    // ---- cull-table drift guards ----

    #[test]
    fn cull_order_contains_every_mode_exactly_once() {
        // Complements the CULL_ORDER.len() == CULL_ENTER_WIDTHS.len() const-assert:
        // catches a mode being dropped/duplicated within CULL_ORDER (which keeps
        // the length but leaves some mode inline-only, never culling).
        let all = [
            ModeId::Lyrics,
            ModeId::Visualizer,
            ModeId::Crossfade,
            ModeId::BitPerfect,
            ModeId::Sfx,
            ModeId::Eq,
            ModeId::Autoplay,
            ModeId::Consume,
            ModeId::Shuffle,
            ModeId::Repeat,
        ];
        for m in all {
            assert_eq!(
                CULL_ORDER.iter().filter(|&&x| x == m).count(),
                1,
                "{m:?} must appear in CULL_ORDER exactly once",
            );
        }
        assert_eq!(CULL_ORDER.len(), all.len(), "CULL_ORDER length drifted");
    }

    #[test]
    fn cull_enter_widths_strictly_decreasing() {
        // The one-mode-at-a-time cull (update_kebab_count) relies on the
        // thresholds decreasing monotonically.
        for w in CULL_ENTER_WIDTHS.windows(2) {
            assert!(
                w[0] > w[1],
                "CULL_ENTER_WIDTHS must strictly decrease: {} !> {}",
                w[0],
                w[1],
            );
        }
    }

    // ---- is_in_kebab ----

    #[test]
    fn is_in_kebab_false_when_count_is_zero() {
        let l = empty();
        for mode in [
            ModeId::Visualizer,
            ModeId::Crossfade,
            ModeId::Sfx,
            ModeId::Eq,
            ModeId::Consume,
            ModeId::Shuffle,
            ModeId::Repeat,
        ] {
            assert!(!l.is_in_kebab(mode));
        }
    }

    #[test]
    fn is_in_kebab_first_culled_is_lyrics() {
        // Lyrics heads CULL_ORDER (it folds away first as the bar narrows).
        let l = layout(1);
        assert!(l.is_in_kebab(ModeId::Lyrics));
        assert!(!l.is_in_kebab(ModeId::Visualizer));
        assert!(!l.is_in_kebab(ModeId::Repeat));
    }

    #[test]
    fn is_in_kebab_all_modes_at_full_count() {
        let l = layout(10);
        for mode in [
            ModeId::Lyrics,
            ModeId::Visualizer,
            ModeId::Crossfade,
            ModeId::BitPerfect,
            ModeId::Sfx,
            ModeId::Eq,
            ModeId::Autoplay,
            ModeId::Consume,
            ModeId::Shuffle,
            ModeId::Repeat,
        ] {
            assert!(l.is_in_kebab(mode));
        }
    }
}

#[cfg(test)]
pub(crate) mod mode_descriptor_tests {
    use nokkvi_data::types::player_settings::{CoverCardKeys, VisualizationMode};

    use super::{
        CULL_ORDER, KEBAB_GROUPS, ModeFace, ModeId, PlayerBarLayout, PlayerBarMessage,
        PlayerBarViewData, capsule_scrub_labels, inline_modes, kebab_rows, mode_descriptor,
    };
    use crate::widgets::progress_bar::{Motion, PlayId, Playhead};

    const BP_OFF: crate::state::BitPerfectStatus = crate::state::BitPerfectStatus::Off;

    /// Baseline view data with every mode toggled off / neutral. Individual
    /// tests flip just the fields they exercise (the Now Playing card's
    /// tests draw the card from it too).
    pub(crate) fn sample_data() -> PlayerBarViewData {
        PlayerBarViewData {
            playback_position: 0,
            playhead: Playhead {
                secs: 0.0,
                motion: Motion::Resting,
                play: PlayId::default(),
            },
            playback_duration: 0,
            playback_playing: false,
            playback_paused: false,
            volume: 1.0,
            has_queue: false,
            is_radio: false,
            seekable: true,
            is_random_mode: false,
            is_repeat_mode: false,
            is_repeat_queue_mode: false,
            is_consume_mode: false,
            autoplay_enabled: false,
            eq_enabled: false,
            sound_effects_enabled: false,
            sfx_volume: 1.0,
            crossfade_enabled: false,
            lyrics_mode: nokkvi_data::types::player_settings::LyricsMode::Off,
            lyrics_shown: false,
            bit_perfect_mode: nokkvi_data::types::player_settings::BitPerfectMode::Off,
            visualization_mode: VisualizationMode::Off,
            window_width: 1200.0,
            top_separator: true,
            layout: PlayerBarLayout::default(),
            is_light_mode: false,
            show_close_to_tray: false,
            private_mode: false,
            track_title: String::new(),
            track_artist: String::new(),
            track_album: String::new(),
            format_suffix: String::new(),
            sample_rate: 0,
            bitrate: 0,
            bit_perfect_status: crate::state::BitPerfectStatus::Off,
            bit_perfect_holder: None,
            radio_name: None,
            artwork_handle: None,
            waveform: None,
            hamburger_open: false,
            player_modes_open: false,
        }
    }

    /// Capsule end-caps tuck codec + bitrate around the time for strip-mode
    /// parity: `3:40 · FLAC 44.1kHz` (left) and `1411kbps · 8:00` (right). The
    /// bare time is kept separate so it can render brighter than the metadata.
    #[test]
    fn capsule_labels_full_codec_and_bitrate() {
        let (left, right) =
            capsule_scrub_labels("3:40", "8:00", "flac", 44.1, 1411, true, BP_OFF, None);
        assert_eq!(left.full, "3:40 · FLAC 44.1kHz");
        assert_eq!(left.time, "3:40");
        assert_eq!(right.full, "1411kbps · 8:00");
        assert_eq!(right.time, "8:00");
    }

    /// No bitrate → the right cap is time-only (`full == time`); the left cap
    /// still carries the codec + sample rate over a separate bare time.
    #[test]
    fn capsule_labels_no_bitrate_keeps_bare_duration() {
        let (left, right) =
            capsule_scrub_labels("0:05", "5:00", "flac", 96.0, 0, true, BP_OFF, None);
        assert_eq!(left.full, "0:05 · FLAC 96.0kHz");
        assert_eq!(left.time, "0:05");
        assert_eq!(right.full, "5:00");
        assert_eq!(right.time, "5:00");
    }

    /// Radio-style stream (no sample rate, `--:--` duration) — the codec drops
    /// its kHz and the bitrate still tucks against the placeholder duration.
    #[test]
    fn capsule_labels_no_sample_rate_radio_duration() {
        let (left, right) =
            capsule_scrub_labels("0:30", "--:--", "mp3", 0.0, 320, true, BP_OFF, None);
        assert_eq!(left.full, "0:30 · MP3");
        assert_eq!(left.time, "0:30");
        assert_eq!(right.full, "320kbps · --:--");
        assert_eq!(right.time, "--:--");
    }

    /// Empty codec suffix → both caps fall back to time-only (no stray ` · `).
    #[test]
    fn capsule_labels_empty_suffix_falls_back_to_time() {
        let (left, right) =
            capsule_scrub_labels("3:40", "8:00", "", 44.1, 1411, true, BP_OFF, None);
        assert_eq!(left.full, "3:40");
        assert_eq!(left.time, "3:40");
        assert_eq!(right.full, "8:00");
        assert_eq!(right.time, "8:00");
    }

    /// Format display off → time-only caps even when full metadata is present
    /// (honors the shared `strip_show_format_info()` toggle).
    #[test]
    fn capsule_labels_format_off_is_bare_time() {
        let (left, right) =
            capsule_scrub_labels("3:40", "8:00", "flac", 44.1, 1411, false, BP_OFF, None);
        assert_eq!(left.full, "3:40");
        assert_eq!(left.time, "3:40");
        assert_eq!(right.full, "8:00");
        assert_eq!(right.time, "8:00");
    }

    /// Bit-perfect Verified tucks a "· BIT-PERFECT" badge in after the codec on
    /// the left cap (the MiniPlayer's honest indicator); the bare time and the
    /// right cap are untouched. Resampled tucks "· RESAMPLED" the same way.
    #[test]
    fn capsule_labels_tuck_bit_perfect_badge_after_codec() {
        let verified = crate::state::BitPerfectStatus::Verified;
        let (left, right) =
            capsule_scrub_labels("0:05", "5:00", "flac", 96.0, 0, true, verified, None);
        assert_eq!(left.full, "0:05 · FLAC 96.0kHz · BIT-PERFECT");
        assert_eq!(left.time, "0:05");
        assert_eq!(
            right.full, "5:00",
            "the badge only tucks into the left/codec cap"
        );

        // Resampled tucks the device rate AND the holder in inline (track 96k,
        // device latched at 48k by "Zen" → "RESAMPLED→48k · Zen"), so the
        // tooltip-less capsule names the culprit at a glance.
        let resampled = crate::state::BitPerfectStatus::Resampled {
            device_rate: 48_000,
        };
        let (left, _) = capsule_scrub_labels(
            "0:05",
            "5:00",
            "flac",
            96.0,
            0,
            true,
            resampled,
            Some("Zen"),
        );
        assert_eq!(left.full, "0:05 · FLAC 96.0kHz · RESAMPLED→48k · Zen");
    }

    /// Repeat is the most state-rich icon mode: its icon, tooltip, and kebab
    /// label all key off the queue/track/off tri-state. Pins all three plus
    /// the message ctor.
    #[test]
    fn repeat_descriptor_strings_track_queue_track_off_state() {
        // Queue repeat.
        let mut data = sample_data();
        data.is_repeat_queue_mode = true;
        let d = mode_descriptor(ModeId::Repeat, &data);
        assert_eq!(d.face, ModeFace::Icon("assets/icons/repeat-2.svg"));
        assert_eq!(d.tooltip, "Repeat Queue: Restart queue when it ends");
        assert_eq!(d.kebab_label, "Repeat: Queue");
        assert!(matches!(d.message, PlayerBarMessage::ToggleRepeat));

        // Track repeat (queue off).
        let mut data = sample_data();
        data.is_repeat_mode = true;
        let d = mode_descriptor(ModeId::Repeat, &data);
        assert_eq!(d.face, ModeFace::Icon("assets/icons/repeat-1.svg"));
        assert_eq!(d.tooltip, "Repeat Track: Loop the current track");
        assert_eq!(d.kebab_label, "Repeat: Track");

        // Off.
        let d = mode_descriptor(ModeId::Repeat, &sample_data());
        assert_eq!(d.face, ModeFace::Icon("assets/icons/repeat-1.svg"));
        assert_eq!(d.tooltip, "Repeat: Off");
        assert_eq!(d.kebab_label, "Repeat: Off");
    }

    /// Autoplay's tooltip names the one state where it is on and idle on
    /// purpose (Repeat, track or queue, is on); the kebab label is a plain
    /// On / Off. Active is the setting.
    #[test]
    fn autoplay_descriptor_strings_track_setting_and_repeat() {
        let off = mode_descriptor(ModeId::Autoplay, &sample_data());
        assert_eq!(off.face, ModeFace::Icon("assets/icons/infinity.svg"));
        assert_eq!(off.tooltip, "Autoplay: Off");
        assert_eq!(off.kebab_label, "Autoplay: Off");
        assert!(!off.active);
        assert!(matches!(off.message, PlayerBarMessage::ToggleAutoplay));

        let mut data = sample_data();
        data.autoplay_enabled = true;
        let on = mode_descriptor(ModeId::Autoplay, &data);
        assert_eq!(
            on.tooltip,
            "Autoplay: Adds similar songs when the queue runs low"
        );
        assert_eq!(on.kebab_label, "Autoplay: On");
        assert!(on.active);

        for (track, queue) in [(true, false), (false, true)] {
            let mut data = sample_data();
            data.autoplay_enabled = true;
            data.is_repeat_mode = track;
            data.is_repeat_queue_mode = queue;
            let waiting = mode_descriptor(ModeId::Autoplay, &data);
            assert_eq!(waiting.tooltip, "Autoplay: On, waiting while Repeat is on");
            assert_eq!(waiting.kebab_label, "Autoplay: On");
            assert!(waiting.active);
        }

        // Consume wins over Repeat: the queue drains, and Autoplay adds.
        for (track, queue) in [(true, false), (false, true)] {
            let mut data = sample_data();
            data.autoplay_enabled = true;
            data.is_repeat_mode = track;
            data.is_repeat_queue_mode = queue;
            data.is_consume_mode = true;
            assert_eq!(
                mode_descriptor(ModeId::Autoplay, &data).tooltip,
                "Autoplay: Adds similar songs when the queue runs low"
            );
        }

        // Repeat alone never lights it.
        let mut data = sample_data();
        data.is_repeat_queue_mode = true;
        assert_eq!(
            mode_descriptor(ModeId::Autoplay, &data).tooltip,
            "Autoplay: Off"
        );
    }

    /// Autoplay folds in the queue-flow group right after Consume in the
    /// kebab, and sits right after Consume in the inline row, so it folds
    /// just before Consume does.
    #[test]
    fn autoplay_sits_after_consume_inline_and_in_the_kebab() {
        assert_eq!(
            KEBAB_GROUPS[0],
            &[
                ModeId::Shuffle,
                ModeId::Repeat,
                ModeId::Consume,
                ModeId::Autoplay
            ]
        );
        let at = |m: ModeId| CULL_ORDER.iter().position(|&x| x == m);
        assert_eq!(at(ModeId::Autoplay).map(|i| i + 1), at(ModeId::Consume));
    }

    /// Visualizer couples a dynamic icon to a five-way mode. Pins the
    /// icon + dual-label pair for every `VisualizationMode`.
    #[test]
    fn visualizer_descriptor_matches_visualization_mode() {
        let cases = [
            (
                VisualizationMode::Off,
                "assets/icons/audio-lines.svg",
                "Visualizer: Off",
            ),
            (
                VisualizationMode::Lines,
                "assets/icons/audio-waveform.svg",
                "Visualizer: Waveform",
            ),
            (
                VisualizationMode::Bars,
                "assets/icons/audio-lines.svg",
                "Visualizer: Bars",
            ),
            (
                VisualizationMode::Scope,
                "assets/icons/radar.svg",
                "Visualizer: Scope",
            ),
            (
                VisualizationMode::Milkdrop,
                "assets/icons/droplet.svg",
                "Visualizer: MilkDrop",
            ),
        ];
        for (mode, icon, label) in cases {
            let mut data = sample_data();
            data.visualization_mode = mode;
            let d = mode_descriptor(ModeId::Visualizer, &data);
            assert_eq!(d.face, ModeFace::Icon(icon), "icon for {mode:?}");
            assert_eq!(d.tooltip, label, "tooltip for {mode:?}");
            assert_eq!(d.kebab_label, label, "kebab_label for {mode:?}");
            // The Visualizer pane's menu lists the modes under the same names.
            assert_eq!(label, format!("Visualizer: {}", mode.label()));
            assert!(matches!(d.message, PlayerBarMessage::CycleVisualization));
        }
    }

    /// EQ and SFX are the two text-toggle modes (`ModeFace::Text`). SFX has an
    /// intentional inline-vs-kebab string asymmetry: a STATIC tooltip
    /// ("...enabled", since the inline button only renders when on) versus a
    /// kebab label that flips On/Off. EQ has its own Active/Disabled vs On/Off
    /// asymmetry. Pinning both stops a future agent from silently unifying them.
    #[test]
    fn text_toggle_modes_have_text_faces_and_distinct_sfx_strings() {
        // EQ off.
        let eq_off = mode_descriptor(ModeId::Eq, &sample_data());
        assert!(matches!(eq_off.face, ModeFace::Text { label: "EQ", .. }));
        assert_eq!(eq_off.tooltip, "Equalizer: Disabled");
        assert_eq!(eq_off.kebab_label, "Equalizer: Off");
        // EQ on.
        let mut data = sample_data();
        data.eq_enabled = true;
        let eq_on = mode_descriptor(ModeId::Eq, &data);
        assert_eq!(eq_on.tooltip, "Equalizer: Active");
        assert_eq!(eq_on.kebab_label, "Equalizer: On");

        // SFX off — tooltip stays the static "enabled" string by design.
        let sfx_off = mode_descriptor(ModeId::Sfx, &sample_data());
        assert!(matches!(sfx_off.face, ModeFace::Text { label: "SFX", .. }));
        assert_eq!(sfx_off.tooltip, "Sound Effects: UI sounds enabled");
        assert_eq!(sfx_off.kebab_label, "UI Sound Effects: Off");
        // SFX on — tooltip unchanged; only the kebab label flips.
        let mut data = sample_data();
        data.sound_effects_enabled = true;
        let sfx_on = mode_descriptor(ModeId::Sfx, &data);
        assert_eq!(sfx_on.tooltip, "Sound Effects: UI sounds enabled");
        assert_eq!(sfx_on.kebab_label, "UI Sound Effects: On");
        assert_eq!(
            sfx_off.tooltip, sfx_on.tooltip,
            "SFX inline tooltip must stay static across the on/off flip",
        );
    }

    /// Guards the message-routing half of the spec against a copy-paste swap:
    /// every `ModeId` must map to its own toggle message ctor.
    #[test]
    fn every_mode_id_yields_its_own_toggle_message() {
        let data = sample_data();
        for mode in CULL_ORDER {
            let d = mode_descriptor(mode, &data);
            let ok = match mode {
                ModeId::Repeat => matches!(d.message, PlayerBarMessage::ToggleRepeat),
                ModeId::Shuffle => matches!(d.message, PlayerBarMessage::ToggleRandom),
                ModeId::Consume => matches!(d.message, PlayerBarMessage::ToggleConsume),
                ModeId::Autoplay => matches!(d.message, PlayerBarMessage::ToggleAutoplay),
                ModeId::Eq => matches!(d.message, PlayerBarMessage::ToggleEq),
                ModeId::Sfx => matches!(d.message, PlayerBarMessage::ToggleSoundEffects),
                ModeId::Crossfade => matches!(d.message, PlayerBarMessage::ToggleCrossfade),
                ModeId::BitPerfect => matches!(d.message, PlayerBarMessage::ToggleBitPerfect),
                ModeId::Visualizer => matches!(d.message, PlayerBarMessage::CycleVisualization),
                ModeId::Lyrics => matches!(d.message, PlayerBarMessage::ToggleLyrics),
            };
            assert!(ok, "wrong message ctor for {mode:?}: {:?}", d.message);
        }
    }

    /// In Auto the Lyrics button lights for what is on screen, song by song;
    /// in Off and On it shows the setting.
    #[test]
    fn lyrics_button_lights_what_auto_shows() {
        use nokkvi_data::types::player_settings::LyricsMode;
        let mut data = sample_data();
        for (mode, shown, label, active) in [
            (LyricsMode::Off, false, "Lyrics: Off", false),
            (LyricsMode::On, true, "Lyrics: On", true),
            (LyricsMode::Auto, false, "Lyrics: Auto (hidden)", false),
            (LyricsMode::Auto, true, "Lyrics: Auto (shown)", true),
        ] {
            data.lyrics_mode = mode;
            data.lyrics_shown = shown;
            let d = mode_descriptor(ModeId::Lyrics, &data);
            assert_eq!((d.tooltip, d.kebab_label, d.active), (label, label, active));
        }
    }

    fn layout_with_kebab(kebab_mode_count: u8) -> PlayerBarLayout {
        PlayerBarLayout {
            kebab_mode_count,
            ..PlayerBarLayout::default()
        }
    }

    /// `(label, enabled)` of every item row, separators as `None`.
    fn kebab_items(data: &PlayerBarViewData) -> Vec<Option<(String, bool)>> {
        use crate::widgets::player_modes_menu::ModeMenuRow;
        kebab_rows(data)
            .into_iter()
            .map(|row| match row {
                ModeMenuRow::Item(item) => Some((item.label, item.enabled)),
                ModeMenuRow::Separator => None,
            })
            .collect()
    }

    /// The card's menu rows as their labels, separators as `None`.
    fn card_rows(
        data: &PlayerBarViewData,
        keys: CoverCardKeys,
        narrow: bool,
    ) -> Vec<Option<String>> {
        use crate::widgets::player_modes_menu::ModeMenuRow;
        super::card_mode_rows(data, keys, narrow)
            .into_iter()
            .map(|row| match row {
                ModeMenuRow::Item(item) => Some(item.label),
                ModeMenuRow::Separator => None,
            })
            .collect()
    }

    /// The card's keys as their tooltips.
    fn card_keys(data: &PlayerBarViewData, keys: CoverCardKeys) -> Vec<&'static str> {
        super::card_mode_keys(data, keys, None)
            .standing
            .into_iter()
            .map(|key| key.tip)
            .collect()
    }

    /// None: the card's ellipsis lists the eight it has no toggle for,
    /// whatever the bar keeps in its own: shuffle and repeat too on a narrow
    /// card.
    #[test]
    fn the_cards_menu_lists_every_mode_without_keys() {
        let keys = CoverCardKeys::None;
        // A wide bar with no mode in its own kebab.
        let mut data = sample_data();
        data.layout = layout_with_kebab(0);
        let wide = card_rows(&data, keys, false);
        assert_eq!(
            wide,
            [
                Some("Consume: Off".to_string()),
                Some("Autoplay: Off".into()),
                None,
                Some("Crossfade: Off".into()),
                Some("Bit-Perfect: Off".into()),
                Some("Equalizer: Off".into()),
                Some("Visualizer: Off".into()),
                Some("UI Sound Effects: Off".into()),
                Some("Lyrics: Off".into()),
            ]
        );
        let narrow = card_rows(&data, keys, true);
        assert_eq!(narrow.len(), wide.len() + 2);
        assert_eq!(narrow[0].as_deref(), Some("Shuffle: Off"));
        assert_eq!(narrow[1].as_deref(), Some("Repeat: Off"));
        data.is_consume_mode = true;
        assert!(card_keys(&data, keys).is_empty() && !keys.can_stand());
        assert_eq!(super::card_mode_keys(&data, keys, None).most, 0);
    }

    /// All: the eight, in the menu's order, on or off, whatever the bar's own
    /// two settings and its width say. Nothing is left for the menu but a
    /// narrow card's shuffle and repeat.
    #[test]
    fn all_gives_every_mode_a_key_and_leaves_no_menu() {
        use CoverCardKeys::All;
        let mut data = sample_data();
        data.layout = layout_with_kebab(10).with_menu_modes(menu_modes(&CULL_ORDER));
        data.is_consume_mode = true;
        data.sound_effects_enabled = true;
        assert_eq!(
            card_keys(&data, All),
            [
                "Consume: On",
                "Autoplay: Off",
                "Crossfade: Off",
                "Bit-Perfect: Off",
                "Equalizer: Off",
                "Visualizer: Off",
                "UI Sounds: On\nScroll: volume",
                "Lyrics: Off",
            ]
        );
        assert!(card_rows(&data, All, false).is_empty());
        assert_eq!(
            card_rows(&data, All, true),
            [Some("Shuffle: Off".to_string()), Some("Repeat: Off".into())]
        );
    }

    /// Only Active: a key for each mode that is on, in the menu's order,
    /// whatever the bar's own settings say. The menu lists every mode, on or
    /// off, and the room kept for the keys doesn't follow what is on.
    #[test]
    fn only_active_gives_the_modes_that_are_on_a_key() {
        use CoverCardKeys::OnlyActive;
        let mut data = sample_data();
        assert!(card_keys(&data, OnlyActive).is_empty());
        let rows = card_rows(&data, OnlyActive, false);
        assert_eq!(rows, card_rows(&data, CoverCardKeys::None, false));
        for bars_own in [menu_modes(&[]), menu_modes(&CULL_ORDER)] {
            data.layout = layout_with_kebab(0).with_menu_modes(bars_own);
            data.eq_enabled = true;
            data.is_consume_mode = true;
            data.is_random_mode = true;
            assert_eq!(
                card_keys(&data, OnlyActive),
                ["Consume: On", "Equalizer: On"],
                "shuffle has its toggle"
            );
            assert_eq!(card_rows(&data, OnlyActive, false).len(), rows.len());
            assert_eq!(super::card_mode_keys(&data, OnlyActive, None).most, 8);
        }
    }

    /// The dot on the card's menu button: a mode in the menu is on and
    /// nothing on the card says so.
    #[test]
    fn the_cards_menu_button_has_a_dot_while_it_hides_a_lit_mode() {
        use CoverCardKeys::{All, None, OnlyActive};
        let dot = super::card_menu_hides_a_lit_mode;
        let mut data = sample_data();
        assert!(!dot(&data, None, false), "nothing is on");
        data.is_consume_mode = true;
        assert!(dot(&data, None, false));
        assert!(!dot(&data, OnlyActive, false), "its key says so");
        data.is_radio = true;
        assert!(!dot(&data, None, false), "it does nothing on a station");
        data = sample_data();
        data.is_random_mode = true;
        assert!(!dot(&data, None, false), "shuffle has its toggle");
        assert!(
            dot(&data, All, true) && dot(&data, OnlyActive, true),
            "narrow"
        );
    }

    /// On a station the queue's modes and Lyrics have their key, dimmed (a
    /// press does nothing), and none of them has one with Only Active.
    #[test]
    fn a_stations_card_dims_the_modes_that_do_nothing_there() {
        let mut data = sample_data();
        data.is_radio = true;
        data.is_consume_mode = true;
        data.eq_enabled = true;
        let inert: Vec<_> = super::card_mode_keys(&data, CoverCardKeys::All, None)
            .standing
            .into_iter()
            .filter(|key| !key.enabled)
            .map(|key| key.tip)
            .collect();
        assert_eq!(inert, ["Consume: On", "Autoplay: Off", "Lyrics: Off"]);
        assert_eq!(
            card_keys(&data, CoverCardKeys::OnlyActive),
            ["Equalizer: On"]
        );
    }

    /// The kebab's display order is a second hand-kept list beside
    /// `CULL_ORDER`; a mode missing from it would vanish once folded in.
    #[test]
    fn kebab_groups_list_every_mode_exactly_once() {
        let listed: Vec<ModeId> = KEBAB_GROUPS
            .iter()
            .flat_map(|g| g.iter().copied())
            .collect();
        assert_eq!(listed.len(), CULL_ORDER.len());
        for mode in CULL_ORDER {
            assert_eq!(
                listed.iter().filter(|&&m| m == mode).count(),
                1,
                "{mode:?} must sit in exactly one kebab group",
            );
        }
    }

    fn menu_modes(modes: &[ModeId]) -> super::MenuModes {
        modes.iter().fold(super::MenuModes::default(), |set, mode| {
            set.with(*mode, true)
        })
    }

    #[test]
    fn a_mode_kept_in_the_menu_is_in_the_kebab_at_any_width() {
        // A bar with room for all ten, two of them sent to the menu.
        let layout =
            layout_with_kebab(0).with_menu_modes(menu_modes(&[ModeId::Lyrics, ModeId::Eq]));
        assert!(layout.has_kebab());
        assert!(layout.is_in_kebab(ModeId::Lyrics));
        assert!(layout.is_in_kebab(ModeId::Eq));
        assert_eq!(layout.inline_mode_count(), 8);
        for mode in CULL_ORDER {
            if !matches!(mode, ModeId::Lyrics | ModeId::Eq) {
                assert!(!layout.is_in_kebab(mode), "{mode:?} has room and is shown");
            }
        }
        // With none sent there, nothing changes: no kebab at full width.
        assert!(!layout_with_kebab(0).has_kebab());
    }

    #[test]
    fn the_modes_left_in_the_bar_fold_later_once_some_are_in_the_menu() {
        // The width has room for seven buttons. With all ten shown the
        // first three in the fold order go; with Lyrics and Visualizer (the
        // first two) kept in the menu, only one more has to.
        let narrow = layout_with_kebab(3);
        assert!(narrow.is_in_kebab(ModeId::Crossfade));
        let trimmed = narrow.with_menu_modes(menu_modes(&[ModeId::Lyrics, ModeId::Visualizer]));
        assert_eq!(trimmed.inline_mode_count(), 7);
        assert!(trimmed.is_in_kebab(ModeId::Crossfade));
        assert!(!trimmed.is_in_kebab(ModeId::BitPerfect));
        // Room for eight: the eight left all fit.
        let roomier =
            layout_with_kebab(2).with_menu_modes(menu_modes(&[ModeId::Lyrics, ModeId::Visualizer]));
        assert_eq!(roomier.inline_mode_count(), 8);
        assert!(!roomier.is_in_kebab(ModeId::Crossfade));
        // A mode kept in the menu that the width would have left inline
        // makes room for one it would have folded.
        let swapped = layout_with_kebab(1).with_menu_modes(menu_modes(&[ModeId::Repeat]));
        assert!(!swapped.is_in_kebab(ModeId::Lyrics));
        assert_eq!(swapped.inline_mode_count(), 9);
    }

    #[test]
    fn with_every_mode_in_the_menu_the_bar_keeps_the_menu_alone() {
        let all = menu_modes(&CULL_ORDER);
        for count in [0, 4, CULL_ORDER.len() as u8] {
            let mut data = sample_data();
            data.sound_effects_enabled = true;
            data.layout = layout_with_kebab(count).with_menu_modes(all);
            assert_eq!(data.layout.inline_mode_count(), 0);
            assert!(data.layout.has_kebab());
            assert_eq!(inline_modes(&data).count(), 0);
            // Every mode is a row of the menu, where it still toggles.
            let rows = kebab_items(&data).into_iter().flatten().count();
            assert_eq!(rows, CULL_ORDER.len());
        }
    }

    #[test]
    fn a_mode_kept_in_the_menu_comes_back_while_it_is_on_when_asked_to() {
        use super::menu_modes_in_force;
        let menu = menu_modes(&[ModeId::Shuffle, ModeId::Consume, ModeId::Lyrics]);
        let mut data = sample_data();
        data.is_random_mode = true;

        // Off (the default): the menu keeps what the user sent there.
        assert_eq!(menu_modes_in_force(&data, menu, false), menu);

        // On: Shuffle is on, so its button is back; the two that are off
        // stay in the menu.
        let in_force = menu_modes_in_force(&data, menu, true);
        assert!(!in_force.contains(ModeId::Shuffle));
        assert!(in_force.contains(ModeId::Consume) && in_force.contains(ModeId::Lyrics));
        data.layout = layout_with_kebab(0).with_menu_modes(in_force);
        let shown = inline_modes(&data).count();
        assert_eq!(
            shown,
            CULL_ORDER.len() - 3,
            "seven it never hid (SFX is off) plus Shuffle"
        );
        assert!(data.layout.has_kebab());

        // Turned off again, it leaves again.
        data.is_random_mode = false;
        assert_eq!(menu_modes_in_force(&data, menu, true), menu);

        // With every mode in the menu and none on, the bar keeps the menu
        // alone; each one turned on brings its own button back.
        let all = menu_modes(&CULL_ORDER);
        assert_eq!(menu_modes_in_force(&data, all, true), all);
        data.is_consume_mode = true;
        assert_eq!(
            menu_modes_in_force(&data, all, true),
            all.with(ModeId::Consume, false)
        );
    }

    #[test]
    fn the_saved_menu_modes_read_back_and_drop_what_names_no_mode() {
        let keys = |list: &[&str]| list.iter().map(|k| (*k).to_string()).collect::<Vec<_>>();
        let set = super::MenuModes::from_keys(&keys(&["lyrics", "bogus", "shuffle", "sfx"]));
        assert!(set.contains(ModeId::Lyrics) && set.contains(ModeId::Shuffle));
        assert!(!set.contains(ModeId::Repeat));
        // Saved in the menu's own order, each once.
        assert_eq!(set.keys(), keys(&["shuffle", "sfx", "lyrics"]));
        assert!(super::MenuModes::from_keys(&[]).is_empty());
        // Every mode has a key and a Settings badge of its own.
        for mode in CULL_ORDER {
            assert_eq!(ModeId::from_key(mode.key()), Some(mode));
            assert_eq!(ModeId::from_setting_key(mode.setting_key()), Some(mode));
        }
    }

    /// At every fold depth the kebab holds exactly the folded modes, the
    /// inline row holds the rest, and the group separator appears only when
    /// both groups have items.
    #[test]
    fn inline_row_and_kebab_split_the_modes_at_every_width() {
        for count in 0..=CULL_ORDER.len() as u8 {
            let mut data = sample_data();
            data.sound_effects_enabled = true; // SFX shows inline too
            data.layout = layout_with_kebab(count);

            let items = kebab_items(&data);
            let item_count = items.iter().flatten().count();
            assert_eq!(item_count, count as usize, "kebab items at count {count}");
            assert_eq!(
                inline_modes(&data).count() + item_count,
                CULL_ORDER.len(),
                "inline + kebab at count {count}",
            );

            let queue_group_folded = KEBAB_GROUPS[0].iter().any(|&m| data.layout.is_in_kebab(m));
            let audio_group_folded = KEBAB_GROUPS[1].iter().any(|&m| data.layout.is_in_kebab(m));
            assert_eq!(
                items.contains(&None),
                queue_group_folded && audio_group_folded,
                "separator at count {count}",
            );
        }
    }

    /// The inline row runs left to right in reverse cull order, so it loses
    /// modes from its right edge as the window narrows.
    #[test]
    fn inline_row_runs_in_reverse_cull_order() {
        let mut data = sample_data();
        data.sound_effects_enabled = true;
        let messages: Vec<String> = inline_modes(&data)
            .map(|d| format!("{:?}", d.message))
            .collect();
        let expected: Vec<String> = CULL_ORDER
            .iter()
            .rev()
            .map(|&m| format!("{:?}", mode_descriptor(m, &data).message))
            .collect();
        assert_eq!(messages, expected);
    }

    /// SFX's inline button renders only while SFX is on; the kebab lists it
    /// either way.
    #[test]
    fn sfx_hides_inline_while_off_but_stays_in_the_kebab() {
        let data = sample_data();
        assert!(
            !inline_modes(&data).any(|d| matches!(d.message, PlayerBarMessage::ToggleSoundEffects))
        );

        let mut data = sample_data();
        data.layout = layout_with_kebab(CULL_ORDER.len() as u8);
        assert!(
            kebab_items(&data)
                .iter()
                .flatten()
                .any(|(label, _)| label == "UI Sound Effects: Off")
        );
    }

    /// During radio the queue-flow modes and Lyrics are inert in the kebab
    /// exactly as in the inline row; the audio-output modes stay live.
    #[test]
    fn radio_makes_queue_modes_inert_in_row_and_kebab() {
        let queue_only = |mode: ModeId| {
            matches!(
                mode,
                ModeId::Repeat
                    | ModeId::Shuffle
                    | ModeId::Consume
                    | ModeId::Autoplay
                    | ModeId::Lyrics
            )
        };
        let mut data = sample_data();
        data.is_radio = true;
        data.is_random_mode = true;
        data.sound_effects_enabled = true;

        for mode in CULL_ORDER {
            let d = mode_descriptor(mode, &data);
            assert_eq!(d.enabled, !queue_only(mode), "{mode:?} during radio");
        }
        for d in inline_modes(&data) {
            assert_eq!(
                d.enabled,
                !matches!(
                    d.message,
                    PlayerBarMessage::ToggleRepeat
                        | PlayerBarMessage::ToggleRandom
                        | PlayerBarMessage::ToggleConsume
                        | PlayerBarMessage::ToggleAutoplay
                        | PlayerBarMessage::ToggleLyrics
                )
            );
        }

        data.layout = layout_with_kebab(CULL_ORDER.len() as u8);
        let items = kebab_items(&data);
        let enabled_of = |label: &str| {
            items
                .iter()
                .flatten()
                .find(|(l, _)| l == label)
                .map(|(_, enabled)| *enabled)
        };
        assert_eq!(enabled_of("Shuffle: On"), Some(false));
        assert_eq!(enabled_of("Repeat: Off"), Some(false));
        assert_eq!(enabled_of("Consume: Off"), Some(false));
        assert_eq!(enabled_of("Autoplay: Off"), Some(false));
        assert_eq!(enabled_of("Lyrics: Off"), Some(false));
        assert_eq!(enabled_of("Crossfade: Off"), Some(true));
        assert_eq!(enabled_of("Equalizer: Off"), Some(true));

        // Off radio, the same rows act again.
        data.is_radio = false;
        assert!(
            kebab_items(&data)
                .iter()
                .flatten()
                .all(|(_, enabled)| *enabled)
        );
    }
}

/// What the docked bar's buttons and sliders send, pressed from left to right.
#[cfg(test)]
mod clicks {
    use super::{
        PlayerBarMessage, PlayerBarViewData, mode_descriptor_tests::sample_data, player_bar,
    };
    use crate::{
        test_helpers::{Hand, software_renderer},
        theme::THEME_MODE_LOCK,
    };

    /// Everything a click somewhere along the bar's middle sends.
    async fn sent(data: &PlayerBarViewData) -> Vec<PlayerBarMessage> {
        let renderer = software_renderer().await;
        let _guard = THEME_MODE_LOCK.lock();
        Hand::new(&renderer, player_bar(data, None), (1200.0, 72.0)).across(None)
    }

    fn song() -> PlayerBarViewData {
        PlayerBarViewData {
            has_queue: true,
            playback_duration: 200,
            ..sample_data()
        }
    }

    #[tokio::test]
    async fn the_transport_sends_previous_play_or_pause_and_next() {
        for (playing, middle) in [(false, "Play"), (true, "Pause")] {
            let mut data = song();
            data.playback_playing = playing;
            let sent = sent(&data).await;
            let names = sent.iter().map(|message| format!("{message:?}"));
            let transport: Vec<_> = names
                .filter(|name| ["PrevTrack", "Play", "Pause", "NextTrack"].contains(&name.as_str()))
                .collect();
            assert_eq!(transport, ["PrevTrack", middle, "NextTrack"]);
        }
    }

    #[tokio::test]
    async fn each_volume_slider_sets_its_own_and_the_music_is_saved() {
        for (sounds, sets) in [
            (false, &["music", "music saved"][..]),
            (true, &["music", "music saved", "sounds"]),
        ] {
            let mut data = song();
            data.sound_effects_enabled = sounds;
            let sent = sent(&data).await;
            let set = sent.iter().filter_map(|message| match message {
                PlayerBarMessage::VolumeChanged(_) => Some("music"),
                PlayerBarMessage::VolumeCommitted(_) => Some("music saved"),
                PlayerBarMessage::SfxVolumeChanged(_) => Some("sounds"),
                _ => None,
            });
            assert_eq!(set.collect::<Vec<_>>(), sets);
        }
    }

    /// A station, or a stream the server can't seek.
    #[tokio::test]
    async fn the_seek_bar_answers_only_where_there_is_something_to_seek() {
        for seekable in [true, false] {
            let mut data = song();
            data.seekable = seekable;
            let sent = sent(&data).await;
            let seeks = |message: &PlayerBarMessage| matches!(message, PlayerBarMessage::Seek(_));
            assert_eq!(sent.iter().any(seeks), seekable);
        }
    }
}
