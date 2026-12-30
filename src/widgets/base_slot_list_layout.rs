//! Base slot list layout component
//!
//! Provides standard page shell layout: ViewHeader + Slot List + Optional Artwork Column
//! Matches QML's BaseSlotListView architecture

use iced::{
    Alignment, Color, ContentFit, Element, Length, Widget as _,
    widget::{column, container, row},
};
use nokkvi_data::types::player_settings::{ArtworkColumnMode, ArtworkStretchFit, CoverPaneFit};

use crate::theme;

/// Wrap an artwork panel element with a 1 px `border()` hairline on its left
/// edge, visually separating it from the slot list column in Horizontal mode.
fn with_left_stripe<'a, Message: 'a>(artwork: Element<'a, Message>) -> Element<'a, Message> {
    let stripe = container(iced::widget::Space::new())
        .width(Length::Fixed(HORIZONTAL_ARTWORK_STRIPE))
        .height(Length::Fill)
        .style(|_| container::Style {
            background: Some(theme::border().into()),
            ..Default::default()
        });
    row![stripe, artwork]
        .spacing(0)
        .height(Length::Fill)
        .boxed()
}

/// Lay the Always modes' resize handle over the artwork it resizes. The
/// handle takes no room of its own: it fills the artwork's `Stack` layer and
/// grabs only the edge facing the list, so the list meets the artwork
/// directly and only the resize cursor marks the grab zone. Topmost in the
/// `Stack`, it takes the press before the panel.
fn with_resize_handle<'a, Message: 'a>(
    artwork: Element<'a, Message>,
    handle: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    match handle {
        Some(handle) => iced::widget::Stack::new()
            .push(artwork)
            .push(handle)
            .boxed(),
        None => artwork,
    }
}

/// Artwork column styling - functions for dynamic theme support
#[inline]
pub(crate) fn artwork_outer_bg() -> Color {
    theme::bg0_soft()
}

/// The hidden-cover backdrop (the Cover Art setting): pure black in dark
/// mode, so the visualizer stands out; the theme's hard background in light
/// mode, because the lyric text, its glyph halo, the lyrics scrim and the
/// light visualizer palette are all tuned for a light surface (over black the
/// scrim washed to grey and the dark lyrics sank into it).
pub(crate) fn cover_backdrop() -> Color {
    if theme::is_light_mode() {
        theme::bg0_hard()
    } else {
        Color::BLACK
    }
}

/// Minimum slot list width before artwork column hides (Auto mode only)
pub(crate) const MIN_SLOT_LIST_WIDTH: f32 = 800.0;

/// Minimum slot list height before the vertical Auto-mode fallback hides the
/// stacked artwork. Mirrors `MIN_SLOT_LIST_WIDTH` on the vertical axis but
/// uses a smaller floor — the player bar + view header already eat ~150 px of
/// chrome, so requiring 400 px below the artwork keeps room for a handful of
/// slot rows at the comfortable target row height.
pub(crate) const MIN_SLOT_LIST_HEIGHT: f32 = 400.0;

/// Maximum artwork panel size as percentage of window width (for square windows)
pub(crate) const ARTWORK_SQUARE_WINDOW_PERCENT: f32 = 0.60;

/// Maximum artwork panel size in pixels
pub(crate) const ARTWORK_MAX_SIZE: f32 = 1000.0;

/// Thickness of the `border()` hairline on the left edge of the artwork column
/// in Horizontal orientation. Vertical orientation runs flush to whatever
/// chrome sits above it, with no extra inset.
pub(crate) const HORIZONTAL_ARTWORK_STRIPE: f32 = 1.0;

/// Configuration for base slot list layout
#[derive(Debug, Clone)]
pub(crate) struct BaseSlotListLayoutConfig {
    /// Content-pane width — the horizontal extent the view's widgets
    /// actually get to fill. In Top / None nav layouts this equals the
    /// window width; in Side nav it's already had the sidebar footprint
    /// (33 px flat / 41 px rounded) subtracted upstream
    /// (`Nokkvi::content_pane_width` in `app_view.rs`).
    /// Split-view callers multiply the pane width by their split fraction
    /// before passing it in. The resolver, `always_column_width`, and the
    /// drag handle all treat this as the available horizontal budget — if
    /// a caller passes the raw window width, the Auto-mode vertical
    /// fallback over-sizes the artwork square and the panel letterboxes
    /// inside the pane.
    pub window_width: f32,
    /// Content-pane height — the vertical extent the view's widgets get.
    /// Top nav steals height (subtracted upstream); Side / None do not.
    pub window_height: f32,
    pub show_artwork_column: bool,
    /// Slot-list chrome the view passes to `SlotListConfig::with_dynamic_slots`
    /// (`SlotListChrome::height`, `queue_chrome_height`). The vertical
    /// orientation uses this to pin the slot-list rect to a Fixed height that
    /// exactly matches the slot-count math — without it, iced's flex layout
    /// can give the slot list a few pixels more than `with_dynamic_slots`
    /// expected, producing a partial slot at the bottom. Horizontal /
    /// Always-mode layouts ignore this field.
    pub slot_list_chrome: f32,
    /// Where the artwork column runs past the surrounding chrome this frame.
    /// Set by `home_view` (the only caller that resolves it) and threaded
    /// through every `*ViewData` so each view forwards it into the config it
    /// builds; `horizontal_layout` is the only reader. `NONE` in split-view
    /// and in the probe configs `home_view` resolves it from.
    pub bleed: ArtworkBleed,
    /// Whether the page is drawn in a pane of a custom layout, beside other
    /// panes (`PaneBox::in_pane`), and so lays out against that pane's box.
    /// Auto mode then keeps its Horizontal column, where the pane is wide
    /// enough for one, and never takes the Vertical fallback: that fallback
    /// is for one view filling a tall, narrow window, and in a narrow pane
    /// it stacked a pane-wide cover over the list, a cover the user never
    /// placed. The Always modes, the two Vertical ones included, are the
    /// user's own choice and ignore this. `false` wherever the page fills
    /// the content area: the default layout (its open editor too), a window
    /// too small for the panes, the zoomed split view, the playlist editor.
    pub in_pane: bool,
}

/// How far the Horizontal artwork column runs past the chrome around the
/// view. Each edge's chrome (the top nav bar and the metadata strip row, the
/// player bar) is then drawn by `home_view` over the slot-list column only,
/// on a band the column keeps empty for it. `Nokkvi::artwork_bleed` resolves
/// both edges together.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ArtworkBleed {
    /// `Some(band)`: the artwork column reaches past the chrome above the
    /// view, up to the window's top edge, and the slot-list column starts
    /// `band` lower, where `home_view` docks that chrome over it: the top
    /// nav bar and the metadata strip row, whichever the layout shows
    /// (`slot_list::top_chrome_height()`, `0.0` when neither does).
    pub top: Option<f32>,
    /// Lowered player bar: `Some(list_width)` pins the slot-list column to
    /// `list_width` and ends it with a band as tall as the bar's reserve
    /// (`player_bar_reserve()`: 0 while Over the Cover lifts the bar), while
    /// the artwork column takes the rest of the row down to the bottom edge.
    /// `home_view` draws the player bar over that band at the same width.
    pub bottom: Option<f32>,
}

impl ArtworkBleed {
    /// No bleed: the artwork column sits between the chrome like the list.
    pub(crate) const NONE: Self = Self {
        top: None,
        bottom: None,
    };
}

/// Width of the Horizontal artwork column — stripe and panel — when the
/// column is `column_height` tall. Mirrors what `horizontal_layout` renders:
/// Auto's panel is a `min(w, h)` square beside a 1 px stripe; the Always
/// modes' panel has a fixed width (their drag handle overlays the column and
/// adds none).
pub(crate) fn horizontal_artwork_side_width(
    layout: &ArtworkLayout,
    pane_width: f32,
    column_height: f32,
) -> f32 {
    if theme::artwork_column_mode().is_always_horizontal() {
        HORIZONTAL_ARTWORK_STRIPE + layout.extent
    } else {
        HORIZONTAL_ARTWORK_STRIPE
            + (pane_width - HORIZONTAL_ARTWORK_STRIPE)
                .min(column_height)
                .max(0.0)
    }
}

/// How the image renders inside the artwork column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PanelKind {
    /// Image is rendered square inside the column (centered, letterboxed
    /// vertically when the column is taller than wide). Used for Auto and
    /// AlwaysNative modes, and for collage panels in every mode.
    Square,
    /// Image fills the column non-square via `iced::ContentFit`. Used for
    /// AlwaysStretched mode on single-image panels.
    Stretched { fit: ContentFit },
}

/// Where the artwork panel sits relative to the slot list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArtworkOrientation {
    /// Artwork in a column to the right of the slot list (default). Used by
    /// every mode except the Auto-mode portrait fallback.
    Horizontal,
    /// Artwork stacked above the slot list: the Always Vertical modes, and
    /// Auto's fallback when the horizontal candidate would leave
    /// < `MIN_SLOT_LIST_WIDTH` for the list and the window is taller than it
    /// is wide. A page in a pane of a custom layout never takes that
    /// fallback (`BaseSlotListLayoutConfig::in_pane`).
    Vertical,
}

/// Resolved layout for the artwork panel.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ArtworkLayout {
    /// Size of the artwork panel in the constraining direction:
    /// column width in `Horizontal`, row height in `Vertical`.
    pub extent: f32,
    /// How the panel image renders inside its allotted rect.
    pub panel_kind: PanelKind,
    /// Side of the slot list the artwork occupies.
    pub orientation: ArtworkOrientation,
}

/// Width of the list's own column, and of the header over it: the pane less an
/// artwork column beside the list. A cover stacked above the list, or none,
/// leaves it the whole width.
pub(crate) fn list_column_width(config: &BaseSlotListLayoutConfig) -> f32 {
    match resolve_artwork_layout(config) {
        Some(layout) if matches!(layout.orientation, ArtworkOrientation::Horizontal) => {
            (config.window_width - layout.extent).max(120.0)
        }
        _ => config.window_width,
    }
}

/// Resolve the artwork-panel layout from window size, view config, and the
/// user's display-mode atomic. Returns `None` when the panel should not be
/// shown (Never mode, Auto with neither horizontal nor vertical fit, Auto
/// in a pane of a custom layout without the horizontal fit, or
/// `show_artwork_column = false`).
pub(crate) fn resolve_artwork_layout(config: &BaseSlotListLayoutConfig) -> Option<ArtworkLayout> {
    if !config.show_artwork_column {
        return None;
    }

    match theme::artwork_column_mode() {
        ArtworkColumnMode::Never => None,
        ArtworkColumnMode::Auto => {
            // Horizontal candidate — original QML BaseSlotListView formula,
            // with the max-percent factor lifted to a user-tunable atomic.
            let auto_max_pct = theme::artwork_auto_max_pct();
            let width_based_size = (config.window_width * auto_max_pct).min(ARTWORK_MAX_SIZE);
            let height_based_size = config.window_height;
            let is_square_window = height_based_size >= width_based_size;

            let h_square = if is_square_window {
                height_based_size.min(config.window_width * ARTWORK_SQUARE_WINDOW_PERCENT)
            } else {
                width_based_size.min(height_based_size)
            };

            if config.window_width - h_square >= MIN_SLOT_LIST_WIDTH {
                return Some(ArtworkLayout {
                    extent: h_square,
                    panel_kind: PanelKind::Square,
                    orientation: ArtworkOrientation::Horizontal,
                });
            }

            // Horizontal doesn't fit. Try the vertical fallback on portrait
            // windows: mirror the formula on the other axis. The artwork
            // runs edge-to-edge (matching the new slot-row geometry), so
            // the available width is just `window_width`. Only triggers
            // when the height-based square is at least that wide —
            // otherwise the panel would show `bg0_soft` letterbox bars,
            // which looks awkward; hide instead. Never in a pane of a
            // custom layout (`in_pane`): the fallback is for one view
            // filling a tall, narrow window.
            if !config.in_pane && config.window_height > config.window_width {
                let inset_width = config.window_width.max(0.0);
                let v_square_uncapped = (config.window_height * auto_max_pct).min(ARTWORK_MAX_SIZE);

                if v_square_uncapped >= inset_width {
                    let v_square = inset_width.min(ARTWORK_MAX_SIZE);

                    if config.window_height - v_square >= MIN_SLOT_LIST_HEIGHT {
                        return Some(ArtworkLayout {
                            extent: v_square,
                            panel_kind: PanelKind::Square,
                            orientation: ArtworkOrientation::Vertical,
                        });
                    }
                }
            }

            None
        }
        ArtworkColumnMode::AlwaysNative => Some(ArtworkLayout {
            extent: always_column_width(config.window_width),
            panel_kind: PanelKind::Square,
            orientation: ArtworkOrientation::Horizontal,
        }),
        ArtworkColumnMode::AlwaysStretched => {
            let fit = match theme::artwork_column_stretch_fit() {
                ArtworkStretchFit::Cover => ContentFit::Cover,
                ArtworkStretchFit::Fill => ContentFit::Fill,
            };
            Some(ArtworkLayout {
                extent: always_column_width(config.window_width),
                panel_kind: PanelKind::Stretched { fit },
                orientation: ArtworkOrientation::Horizontal,
            })
        }
        ArtworkColumnMode::AlwaysVerticalNative => Some(ArtworkLayout {
            extent: always_vertical_extent(config.window_height),
            panel_kind: PanelKind::Square,
            orientation: ArtworkOrientation::Vertical,
        }),
        ArtworkColumnMode::AlwaysVerticalStretched => {
            let fit = match theme::artwork_column_stretch_fit() {
                ArtworkStretchFit::Cover => ContentFit::Cover,
                ArtworkStretchFit::Fill => ContentFit::Fill,
            };
            Some(ArtworkLayout {
                extent: always_vertical_extent(config.window_height),
                panel_kind: PanelKind::Stretched { fit },
                orientation: ArtworkOrientation::Vertical,
            })
        }
    }
}

/// Resolve the artwork-row extent for the Always-Vertical* modes from the
/// window height and the user's `artwork_vertical_height_pct` atomic.
///
/// Clamps into `[1.0, min(ARTWORK_MAX_SIZE, window_height - bottom_pad - MIN_SLOT_LIST_HEIGHT)]`
/// so the slot list always retains at least `MIN_SLOT_LIST_HEIGHT` pixels
/// beneath the artwork — the user opted into vertical, but the slot list
/// can never disappear entirely. Letterboxing of the panel itself (when
/// `extent > inset_width` or `< inset_width`) is intentional in always
/// vertical modes; the user gave up the no-letterbox guarantee in
/// exchange for a fixed-height artwork.
fn always_vertical_extent(window_height: f32) -> f32 {
    let raw = window_height * theme::artwork_vertical_height_pct();
    let upper = ARTWORK_MAX_SIZE.min((window_height - MIN_SLOT_LIST_HEIGHT).max(1.0));
    raw.clamp(1.0, upper)
}

/// Extra slot-list chrome consumed when the artwork is vertically stacked
/// above the list. Slot-list row math (`SlotListConfig::with_dynamic_slots`)
/// works in absolute pixels — without this adjustment, slot rows would render
/// too tall and overflow behind the vertical artwork. Returns 0 in every
/// other configuration (Horizontal, hidden, `show_artwork_column = false`).
///
/// The Always-Vertical modes' drag handle overlays the artwork's bottom edge
/// and adds no height, so the chrome is the artwork's `extent` in every mode.
pub(crate) fn vertical_artwork_chrome(config: &BaseSlotListLayoutConfig) -> f32 {
    // Spell every arm out so a future `ArtworkOrientation` variant forces a
    // compile error here — matches the workspace's
    // `match_wildcard_for_single_variants = "deny"` discipline.
    match resolve_artwork_layout(config) {
        None
        | Some(ArtworkLayout {
            orientation: ArtworkOrientation::Horizontal,
            ..
        }) => 0.0,
        Some(
            layout @ ArtworkLayout {
                orientation: ArtworkOrientation::Vertical,
                ..
            },
        ) => layout.extent,
    }
}

/// Compute the artwork column width for AlwaysNative/AlwaysStretched modes.
/// Reads the user-tuned width fraction from the theme atomic.
fn always_column_width(window_width: f32) -> f32 {
    let pct = theme::artwork_column_width_pct();
    (window_width * pct)
        .max(1.0)
        .min(ARTWORK_MAX_SIZE.min(window_width))
}

/// Create an empty placeholder artwork element that preserves the widget tree structure.
/// Used by base_slot_list_empty_state so the root widget type (row vs column) stays consistent
/// when transitioning between results and no-results states.
pub(crate) fn base_slot_list_empty_artwork<'a, Message: 'a>(
    config: &BaseSlotListLayoutConfig,
) -> Option<Element<'a, Message>> {
    let layout = resolve_artwork_layout(config)?;

    // Stretched: fill the column rect.
    if matches!(layout.panel_kind, PanelKind::Stretched { .. }) {
        return Some(
            iced::widget::responsive(move |size| {
                iced::widget::container(iced::widget::text(""))
                    .width(Length::Fixed(size.width))
                    .height(Length::Fixed(size.height))
                    .style(|_theme| iced::widget::container::Style {
                        background: Some(artwork_outer_bg().into()),
                        ..Default::default()
                    })
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed(),
        );
    }

    // Square: shrink to a min(w, h) square — matches the live panel.
    Some(
        iced::widget::responsive(move |size| {
            let s = size.width.min(size.height).max(0.0);
            iced::widget::container(iced::widget::text(""))
                .width(Length::Fixed(s))
                .height(Length::Fixed(s))
                .style(|_theme| iced::widget::container::Style {
                    background: Some(artwork_outer_bg().into()),
                    ..Default::default()
                })
        })
        .width(Length::Shrink)
        .height(Length::Shrink)
        .boxed(),
    )
}

/// What an artwork panel draws when it has no image handle. Lets the panel keep
/// its mode-aware sizing (and any over-cover visualizer) while customizing the
/// art-less fill, so views don't hand-roll a parallel placeholder panel.
#[derive(Clone, Copy, Default)]
pub(crate) enum ArtworkPlaceholder {
    /// Empty `artwork_outer_bg` square — the default for albums/songs/etc.
    #[default]
    Blank,
    /// Centered radio-tower glyph on the artwork background — Radios stations
    /// with no logo / not-yet-loaded now-playing art.
    RadioTower,
    /// [`cover_backdrop`], no glyph: the Cover Art setting's hidden-cover
    /// backdrop, so the over-cover visualizer stands out.
    Backdrop,
    /// The ship on a plain tile: a playing song with no cover, beside its
    /// words in Theater Mode's split, where an empty square would look broken.
    Ship,
}

/// How an artwork panel sizes itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PanelShape {
    /// The artwork column mode decides: a `min(w, h)` square, or the whole
    /// rect in the stretched modes.
    #[default]
    FollowColumnMode,
    /// Always the whole rect, as in the stretched modes — Theater Mode with
    /// the cover hidden, so Bars and Lines span the window and Scope stays a
    /// centred circle sized by the shorter side.
    Fill,
    /// A surface that shows the playing cover in a space of its own (a
    /// Now Playing or Browsing Art pane, Theater Mode): its fit setting
    /// decides (Cover Pane Fit, Theater Cover Fit), whatever the artwork
    /// column's mode is (the surface is not that column).
    CoverPane(CoverPaneFit),
    /// A cover pane at Native Shape whose backdrop stays plain whatever
    /// Extend Cover Edges says: while a pane is held in the layout editor
    /// (`Nokkvi::cover_pane_shape`). `pane_grid` paints its drop region
    /// under every layer a pane opens, so with the gaps filled only the
    /// title bar showed which side a drop would split.
    PlainNative,
}

impl PanelShape {
    /// Whether the panel takes its whole rect (the stretched column modes,
    /// a cover pane cropped or stretched to fit) and not a centred
    /// `min(w, h)` square. A panel that is no single picture (Harbour's
    /// Trawl scene) sizes itself by this.
    pub(crate) fn fills(self) -> bool {
        self.fill_fit().is_some()
    }

    /// How the cover fills the panel's whole rect; `None` for the centred
    /// `min(w, h)` square.
    fn fill_fit(self) -> Option<ContentFit> {
        let column_fit = || match theme::artwork_column_stretch_fit() {
            ArtworkStretchFit::Cover => ContentFit::Cover,
            ArtworkStretchFit::Fill => ContentFit::Fill,
        };
        match self {
            Self::FollowColumnMode => theme::artwork_column_mode().is_stretched().then(column_fit),
            Self::Fill => Some(column_fit()),
            Self::CoverPane(CoverPaneFit::Native) | Self::PlainNative => None,
            Self::CoverPane(CoverPaneFit::Crop) => Some(ContentFit::Cover),
            Self::CoverPane(CoverPaneFit::Stretch) => Some(ContentFit::Fill),
        }
    }

    /// Whether the cover's edges are stretched across the backdrop beside
    /// it: a cover pane (or Theater Mode) at Native Shape with Extend Cover
    /// Edges on (`widgets::cover_edge_fill`). The views' own columns shrink
    /// to the square, so they have no backdrop beside it to fill, and
    /// [`Self::PlainNative`] is the Native square drawn plain on purpose.
    pub(crate) fn extends_edges(self) -> bool {
        self == Self::CoverPane(CoverPaneFit::Native) && theme::cover_extend_edges()
    }

    /// Whether the panel fills the gaps beside its cover right now: it
    /// [extends its edges](Self::extends_edges) and the square shows the
    /// cover. MilkDrop over the cover replaces it, so its edges would
    /// frame a preset with a picture nobody sees.
    pub(crate) fn fills_beside_cover(self, milkdrop_over_art: bool) -> bool {
        self.extends_edges() && !milkdrop_over_art
    }
}

impl ArtworkPlaceholder {
    /// The art-less cover content at the given panel size. `Blank` is an empty
    /// styled square; `RadioTower` centers the tower glyph on it.
    fn content<'a, Message: 'a>(self, width: Length, height: Length) -> Element<'a, Message> {
        use iced::widget::{container, text};
        let background = match self {
            ArtworkPlaceholder::Backdrop => cover_backdrop(),
            ArtworkPlaceholder::Blank | ArtworkPlaceholder::RadioTower => artwork_outer_bg(),
            ArtworkPlaceholder::Ship => theme::bg1(),
        };
        let base = container(match self {
            ArtworkPlaceholder::Blank | ArtworkPlaceholder::Backdrop => text("").boxed(),
            ArtworkPlaceholder::RadioTower => crate::embedded_svg::svg_widget(
                crate::widgets::track_info_strip::RADIO_TOWER_ICON_PATH,
            )
            .width(Length::Fixed(96.0))
            .height(Length::Fixed(96.0))
            .style(|_, _| iced::widget::svg::Style {
                color: Some(theme::fg2()),
            })
            .boxed(),
            ArtworkPlaceholder::Ship => {
                let side = if let Length::Fixed(side) = height {
                    side * 0.4
                } else {
                    96.0
                };
                crate::widgets::app_logo::app_logo(side).boxed()
            }
        })
        .width(width)
        .height(height)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_theme| container::Style {
            background: Some(background.into()),
            ..Default::default()
        });
        base.boxed()
    }
}

/// Create a single-image artwork panel (used by albums, songs, queue, artists).
///
/// Mode-aware:
/// - `Auto` / `AlwaysNative` / `AlwaysVerticalNative` → responsive
///   `Length::Shrink` resolving to a `min(w, h)` square (preserves the
///   original layout exactly: column shrinks to the square's natural size,
///   no horizontal letterbox gap).
/// - `AlwaysStretched` / `AlwaysVerticalStretched` → responsive `Length::Fill`
///   with image filling the parent rect via the configured `ContentFit`.
///
/// `shape` is the column's own ([`PanelShape::FollowColumnMode`]) in a
/// view's artwork column, and the pane's where the panel is drawn in the
/// pane layout's Browsing Art pane.
pub(crate) fn single_artwork_panel<'a, Message: 'a + 'static>(
    artwork_handle: Option<&'a iced::widget::image::Handle>,
    shape: PanelShape,
) -> Element<'a, Message> {
    single_artwork_panel_inner(
        artwork_handle,
        None,
        None,
        None,
        None,
        ArtworkPlaceholder::Blank,
        shape,
    )
}

/// Surfing-boat overlay for the over-cover Lines visualizer. Carries a borrow of
/// the live [`BoatState`](crate::widgets::boat::BoatState) plus the visual params
/// the boat needs (global visualizer `opacity` + the Lines wave geometry).
/// `Some` only when Lines is drawn over the cover and the boat is visible; the
/// physics ticks in `update::boat` regardless of placement, so the position is
/// already live. The boat is inert (emits no messages, event-transparent), so it
/// composes under the artwork context menu exactly like the visualizer ring.
#[derive(Clone, Copy)]
pub(crate) struct OverCoverBoat<'a> {
    pub state: &'a crate::widgets::boat::BoatState,
    pub opacity: f32,
    /// The Lines wave's geometry (mirror, Reflection).
    pub line: crate::widgets::boat::LineGeometry,
}

/// Like [`single_artwork_panel`], but stacks the active visualizer over the
/// cover when `over_art` is `Some`. The tuple carries the cloned [`Visualizer`]
/// plus which widget mode to draw (`Scope` ring, `Bars`, or `Lines`) — the
/// over-cover placement option for Bars/Lines reuses this same slot the Scope
/// ring uses. The visualizer is event-transparent (its `shader::Program::update`
/// only requests redraws), so a wrapping context menu still receives the
/// artwork right-click.
///
/// In the square (Auto / Native) layouts the visualizer fills the square cover.
/// In the stretched (non-square) layouts the cover fills the column edge to
/// edge and the visualizer fills the whole panel too. The Scope ring sizes off
/// `min(w, h)` so it stays a true centered circle regardless of aspect, while
/// the particle dust fades out at the real panel edges instead of being clipped
/// at a sub-square boundary. Bars/Lines are bottom-anchored (they map to the
/// full rectangle); Bars additionally recompute their bar layout against the
/// panel width so they fit the column rather than the window.
///
/// When `boat` is `Some` (Lines over the cover, boat visible) the surfing boat
/// is stacked above the ring, riding the over-cover wave just as it rides the
/// bottom band.
///
/// The `f32` in `over_art` is the Visualizer Height fraction: Bars/Lines occupy
/// that fraction of the cover height, bottom-anchored (so cover art stays visible
/// above), matching the bottom-band height knob. Scope ignores it — its ring is
/// centered and sized by `scope.radius`, filling the panel.
///
/// [`Visualizer`]: crate::widgets::visualizer::Visualizer
fn single_artwork_panel_inner<'a, Message: 'a + 'static>(
    artwork_handle: Option<&'a iced::widget::image::Handle>,
    over_art: Option<(
        crate::widgets::visualizer::Visualizer,
        crate::widgets::visualizer::VisualizationMode,
        f32,
    )>,
    boat: Option<OverCoverBoat<'a>>,
    lyrics: Option<crate::widgets::lyrics_viewport::LyricsPanelData<'a>>,
    lyrics_on_wheel: Option<fn(f32) -> Message>,
    placeholder: ArtworkPlaceholder,
    shape: PanelShape,
) -> Element<'a, Message> {
    if let Some(fit) = shape.fill_fit() {
        // The cover fills the column edge to edge, and every layer above it
        // spans the same full (non-square) rect.
        return iced::widget::responsive(move |size| {
            let cover = cover_layer(artwork_handle, placeholder, fit, size.width, size.height);
            let panel = compose_cover_panel(
                cover,
                size.width,
                size.height,
                over_art.as_ref(),
                boat,
                lyrics,
                lyrics_on_wheel,
            );
            // Nothing beside a cover that fills the field (the shape fills no
            // gap), but the square branch's wrapper is here too, so a Cover
            // Fit change keeps the tree's shape (the lyrics' and the
            // visualizer's state).
            edge_fill(
                panel,
                artwork_handle,
                shape,
                over_art.as_ref(),
                lyrics.is_some(),
                size,
            )
            .boxed()
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed();
    }

    // Square (Auto / AlwaysNative, a Native cover pane): the cover and every
    // layer above it sit in
    // a centered `min(w, h)` square (so the lyric text matches the cover rect,
    // not the raw column). A Native cover pane centres it in a field of
    // `size` and, with Extend Cover Edges on, fills the backdrop beside it
    // from the cover's edges. The wrapper is there either way (and in the
    // filled branch above), with no picture when nothing is filled, so the
    // setting, a cover arriving or a fit change never changes the tree's
    // shape.
    iced::widget::responsive(move |size| {
        let square_size = size.width.min(size.height).max(0.0);
        let cover = cover_layer(
            artwork_handle,
            placeholder,
            ContentFit::Cover,
            square_size,
            square_size,
        );
        let panel = compose_cover_panel(
            cover,
            square_size,
            square_size,
            over_art.as_ref(),
            boat,
            lyrics,
            lyrics_on_wheel,
        );
        edge_fill(
            panel,
            artwork_handle,
            shape,
            over_art.as_ref(),
            lyrics.is_some(),
            size,
        )
        .boxed()
    })
    .width(Length::Shrink)
    .height(Length::Shrink)
    .boxed()
}

/// The cover image (or its placeholder) at `w` x `h` on the artwork backdrop:
/// the base layer [`compose_cover_panel`] stacks onto.
fn cover_layer<'a, Message: 'a>(
    artwork_handle: Option<&'a iced::widget::image::Handle>,
    placeholder: ArtworkPlaceholder,
    fit: ContentFit,
    w: f32,
    h: f32,
) -> Element<'a, Message> {
    let content: Element<'a, Message> = if let Some(handle) = artwork_handle {
        iced::widget::image(handle.clone())
            .content_fit(fit)
            .width(Length::Fixed(w))
            .height(Length::Fixed(h))
            .boxed()
    } else {
        placeholder.content(Length::Fixed(w), Length::Fixed(h))
    };

    container(content)
        .width(Length::Fixed(w))
        .height(Length::Fixed(h))
        .style(|_theme| container::Style {
            background: Some(artwork_outer_bg().into()),
            ..Default::default()
        })
        .boxed()
}

/// Stack the over-cover layers onto `cover`, which is already sized to
/// `w` x `h`. The one copy of the layer order, shared by the square and the
/// stretched panels. Bottom to top:
///
/// 1. The cover.
/// 2. The lyrics scrim, BELOW the visualizer: the art dims for legibility
///    while the visualizer keeps full strength. MilkDrop is the exception: it
///    replaces the cover, so the scrim moves ABOVE it (dimming the preset, not
///    the hidden cover).
/// 3. The visualizer. Scope and MilkDrop fill the rect: the shader sizes the
///    Scope ring off `min(w, h)` in pixel space, so it stays a true centered
///    circle whatever the aspect, and its particle dust fades out at the real
///    panel edges instead of being scissored at a sub-square. Bars and Lines
///    honor the Visualizer Height setting instead: they occupy `height_percent`
///    of the height, bottom-anchored (cover art shows above), the same knob the
///    bottom band uses. With the Horizon on, the layer reaches higher by
///    `Visualizer::horizon_headroom` so its far rows crest over the cover;
///    the bars / line keep the band. With the Reflection on, the water may
///    hang below the panel (`Visualizer::spill_floor`): this layer draws the
///    part on the cover, and the view's root draws the rest over the UI
///    below it (`visualizer::reflection_spill`).
/// 4. The surfing boat, confined to the Lines band so it rides the rendered
///    waveform.
/// 5. The haloed lyric text, topmost.
///
/// Every piece is inert and event-transparent, so a wrapping context menu
/// still receives the artwork right-click. The stack takes its size from the
/// cover and lays each layer above out against that same rect.
fn compose_cover_panel<'a, Message: 'a + 'static>(
    cover: Element<'a, Message>,
    w: f32,
    h: f32,
    over_art: Option<&(
        crate::widgets::visualizer::Visualizer,
        crate::widgets::visualizer::VisualizationMode,
        f32,
    )>,
    boat: Option<OverCoverBoat<'a>>,
    lyrics: Option<crate::widgets::lyrics_viewport::LyricsPanelData<'a>>,
    lyrics_on_wheel: Option<fn(f32) -> Message>,
) -> Element<'a, Message> {
    use iced::widget::{Space, stack};

    use crate::widgets::{lyrics_viewport, visualizer::VisualizationMode};

    let milkdrop_over_art = milkdrop_over_art(over_art);
    let scrim = || lyrics_viewport::lyrics_scrim::<Message>(w, h);
    let mut layers = stack![cover];
    if lyrics.is_some() && !milkdrop_over_art {
        layers = layers.push(scrim());
    }
    if let Some((viz, mode, height_percent)) = over_art {
        let mode = *mode;
        let fills_panel = mode.fills_panel();
        let band_h = if fills_panel {
            h
        } else {
            (h * *height_percent).clamp(0.0, h)
        };
        let top_pad = (h - band_h).max(0.0);
        // A layer resting on the panel's bottom edge: the `band_h` band plus
        // `lift` px above it.
        let bottom_band = |content: Element<'a, Message>, lift: f32| -> Element<'a, Message> {
            column![
                container(Space::new()).height(Length::Fixed(top_pad - lift)),
                container(content)
                    .width(Length::Fixed(w))
                    .height(Length::Fixed(band_h + lift)),
            ]
            .width(Length::Fixed(w))
            .height(Length::Fixed(h))
            .boxed()
        };

        let mut configured = viz.clone().mode(mode);
        // Bars recompute their bar layout from the actual panel width (the
        // bottom-band path feeds the window width, which over a narrow column
        // overflows and scissor-clips). Lines/Scope use a fixed point count,
        // so no width hint is needed.
        if mode == VisualizationMode::Bars {
            configured = configured.width(w);
        }
        // The Horizon's far rows crest above the band, over the cover.
        let headroom = configured.horizon_headroom(band_h).min(top_pad);
        let ring = configured.headroom(headroom).view::<Message>();
        let ring_layer: Element<'a, Message> = if fills_panel {
            container(ring)
                .width(Length::Fixed(w))
                .height(Length::Fixed(h))
                .boxed()
        } else {
            bottom_band(ring, headroom)
        };
        layers = layers.push(ring_layer);
        if lyrics.is_some() && milkdrop_over_art {
            layers = layers.push(scrim());
        }
        if let Some(b) = boat
            && mode == VisualizationMode::Lines
        {
            // Size the boat off min(width, band) so its width can't exceed a
            // narrow band — keeps the over-cover wrap-margin constant valid;
            // the band's bottom is the boat's waterline.
            let boat_el = crate::widgets::boat::boat_overlay::<Message>(
                b.state,
                w,
                band_h,
                w.min(band_h),
                b.opacity,
                b.line,
                // Lines over-cover boat keeps the drop-anchor doodad.
                None,
            );
            layers = layers.push(bottom_band(boat_el, 0.0));
        }
    }
    let panel: Element<'a, Message> = layers.boxed();
    if let Some(ly) = lyrics {
        stack![
            panel,
            lyrics_viewport::lyrics_text_layer(ly, lyrics_on_wheel, w, h)
        ]
        .boxed()
    } else {
        panel
    }
}

/// One visualizer mode over a `w` x `h` rect of its own: MilkDrop behind
/// Theater Mode's split, where the cover is a picture on it.
pub(crate) fn visualizer_layer<'a, Message: 'a + 'static>(
    (viz, mode, _): &(
        crate::widgets::visualizer::Visualizer,
        crate::widgets::visualizer::VisualizationMode,
        f32,
    ),
    w: f32,
    h: f32,
) -> Element<'a, Message> {
    container(viz.clone().mode(*mode).view::<Message>())
        .width(Length::Fixed(w))
        .height(Length::Fixed(h))
        .boxed()
}

/// The cover in Theater Mode's split, `size` big, with what plays on it. It
/// stands off the light behind it by a soft shadow that comes with `lift` (0
/// to 1). `opacity` fades the picture itself.
#[expect(
    clippy::too_many_arguments,
    reason = "the picture's own look plus one argument per optional layer on it"
)]
pub(crate) fn split_cover<'a, Message: 'a + 'static>(
    artwork_handle: Option<&'a iced::widget::image::Handle>,
    placeholder: ArtworkPlaceholder,
    fit: ContentFit,
    size: iced::Size,
    opacity: f32,
    lift: f32,
    day: bool,
    over_art: Option<&(
        crate::widgets::visualizer::Visualizer,
        crate::widgets::visualizer::VisualizationMode,
        f32,
    )>,
    boat: Option<OverCoverBoat<'a>>,
) -> Element<'a, Message> {
    let (w, h) = (size.width, size.height);
    let picture: Element<'a, Message> = match artwork_handle {
        Some(handle) => iced::widget::image(handle.clone())
            .content_fit(fit)
            .width(Length::Fixed(w))
            .height(Length::Fixed(h))
            .opacity(opacity)
            .boxed(),
        None => placeholder.content(Length::Fixed(w), Length::Fixed(h)),
    };
    // Lighter and wider on a light theme, where a tight one reads as a frame.
    let (dark, reach) = if day { (0.25, 0.09) } else { (0.50, 0.06) };
    let base = container(picture)
        .width(Length::Fixed(w))
        .height(Length::Fixed(h))
        .style(move |_theme| container::Style {
            shadow: iced::Shadow {
                color: iced::Color::from_rgba(0.0, 0.0, 0.0, dark * lift * opacity),
                offset: iced::Vector::new(0.0, h * 0.015),
                blur_radius: h * reach,
            },
            ..Default::default()
        })
        .boxed();
    compose_cover_panel(base, w, h, over_art, boat, None, None)
}

/// The wrapper every panel [`single_artwork_panel_inner`] builds sits in
/// ([`CoverEdgeFill`](crate::widgets::cover_edge_fill::CoverEdgeFill)):
/// filling the gaps of a `size` field from the cover where `shape` asks for
/// it and the cover shows ([`PanelShape::fills_beside_cover`]), under the
/// lyrics scrim when `scrim` (the lyrics are drawn over the cover).
fn edge_fill<'a, Message: 'a>(
    panel: Element<'a, Message>,
    artwork_handle: Option<&iced::widget::image::Handle>,
    shape: PanelShape,
    over_art: Option<&(
        crate::widgets::visualizer::Visualizer,
        crate::widgets::visualizer::VisualizationMode,
        f32,
    )>,
    scrim: bool,
    size: iced::Size,
) -> crate::widgets::cover_edge_fill::CoverEdgeFill<Element<'a, Message>> {
    crate::widgets::cover_edge_fill::CoverEdgeFill::new(
        panel,
        artwork_handle
            .filter(|_| shape.fills_beside_cover(milkdrop_over_art(over_art)))
            .cloned(),
        size,
        artwork_outer_bg(),
    )
    .under_scrim(scrim)
}

/// Whether MilkDrop is drawn over the cover: it replaces the cover, so the
/// lyrics scrim moves above it and the gaps beside it take no edges.
fn milkdrop_over_art(
    over_art: Option<&(
        crate::widgets::visualizer::Visualizer,
        crate::widgets::visualizer::VisualizationMode,
        f32,
    )>,
) -> bool {
    over_art.is_some_and(|(_, mode, _)| {
        *mode == crate::widgets::visualizer::VisualizationMode::Milkdrop
    })
}

/// Wrap an artwork panel in its right-click menu when `entries` is non-empty;
/// return the bare panel otherwise (an empty list means "no menu on this
/// panel"). Shared implementation behind every
/// `*_artwork_panel_with_*` helper below — the menu is a controlled overlay
/// driven by the caller's `is_open` / `open_position` / `on_open_change` trio
/// (see `context_menu::artwork_panel_open_state`).
///
/// Each view's entries list is statically non-empty or statically empty per
/// render path, so the conditional wrap never flips the widget-tree shape
/// across renders (root-widget-stability rule); only the entry CONTENT varies
/// (e.g. a gated "Reset Artwork"), which is fine — the menu element is built
/// on open.
pub(crate) fn wrap_with_panel_menu<'a, Message: Clone + 'a>(
    panel: Element<'a, Message>,
    entries: Vec<crate::widgets::context_menu::PanelMenuEntry<Message>>,
    is_open: bool,
    open_position: Option<iced::Point>,
    on_open_change: impl Fn(Option<iced::Point>) -> Message + 'a,
) -> Element<'a, Message> {
    if entries.is_empty() {
        return panel;
    }
    crate::widgets::context_menu::context_menu(
        panel,
        entries,
        |entry, _length| entry.view(),
        is_open,
        open_position,
        on_open_change,
    )
    .boxed()
}

/// `panel` centred on a `field` that takes all the room there is, for a
/// surface that is a cover's alone (a pane, Theater Mode): at Native Shape the
/// panel is a square, and its host rarely is. The surface's menu goes around
/// this ([`wrap_with_panel_menu`]), not around the panel, so a right-click
/// beside the square opens it too.
pub(crate) fn centred_on_field<'a, Message: 'a>(
    panel: Element<'a, Message>,
    field: Color,
) -> Element<'a, Message> {
    iced::widget::container(panel)
        .center(Length::Fill)
        .style(move |_theme| iced::widget::container::Style {
            background: Some(field.into()),
            ..Default::default()
        })
        .boxed()
}

/// What a view hands its artwork column: the panel, and the panel's right-click
/// menu. The two stay apart until the layout has placed the panel: at Native
/// Shape the panel is a square, centred in a column that is rarely one, and
/// the menu goes around the whole column ([`Self::placed`]).
pub(crate) struct ColumnArtwork<'a, Message> {
    panel: Element<'a, Message>,
    menu: Option<WrapInMenu<'a, Message>>,
}

/// Puts a panel's menu around what it is given.
type WrapInMenu<'a, Message> = Box<dyn FnOnce(Element<'a, Message>) -> Element<'a, Message> + 'a>;

/// A panel that has no menu.
impl<'a, Message> From<Element<'a, Message>> for ColumnArtwork<'a, Message> {
    fn from(panel: Element<'a, Message>) -> Self {
        Self { panel, menu: None }
    }
}

impl<'a, Message> ColumnArtwork<'a, Message> {
    /// The panel where `place` puts it, under its menu.
    fn placed(
        self,
        place: impl FnOnce(Element<'a, Message>) -> Element<'a, Message>,
    ) -> Element<'a, Message> {
        let column = place(self.panel);
        match self.menu {
            Some(wrap) => wrap(column),
            None => column,
        }
    }
}

/// [`single_artwork_panel`] with the layers drawn over a playing cover: the
/// active visualizer (when `over_art` is `Some`; the tuple carries the cloned
/// visualizer and which widget mode to draw), the surfing boat when Lines rides
/// there, and the lyrics. `placeholder` is what an art-less cover shows (the
/// tower glyph on a station's). `lyrics_on_wheel` is the wheel's callback over a
/// PLAIN lyric sheet, a plain `fn` beside the panel data because
/// `LyricsPanelData` carries no message type and must stay `Copy`.
pub(crate) fn single_artwork_panel_with_visualizer<'a, Message: 'a + 'static>(
    artwork_handle: Option<&'a iced::widget::image::Handle>,
    over_art: Option<(
        crate::widgets::visualizer::Visualizer,
        crate::widgets::visualizer::VisualizationMode,
        f32,
    )>,
    boat: Option<OverCoverBoat<'a>>,
    lyrics: Option<crate::widgets::lyrics_viewport::LyricsPanelData<'a>>,
    lyrics_on_wheel: Option<fn(f32) -> Message>,
    placeholder: ArtworkPlaceholder,
    shape: PanelShape,
) -> Element<'a, Message> {
    single_artwork_panel_inner(
        artwork_handle,
        over_art,
        boat,
        lyrics,
        lyrics_on_wheel,
        placeholder,
        shape,
    )
}

/// Create a single-image artwork panel with an optional right-click context menu.
///
/// A non-empty `menu_entries` wraps the panel in a context menu; an empty
/// list is identical to [`single_artwork_panel`].
pub(crate) fn single_artwork_panel_with_menu<'a, Message: Clone + 'a + 'static>(
    artwork_handle: Option<&'a iced::widget::image::Handle>,
    shape: PanelShape,
    menu_entries: Vec<crate::widgets::context_menu::PanelMenuEntry<Message>>,
    is_open: bool,
    open_position: Option<iced::Point>,
    on_open_change: impl Fn(Option<iced::Point>) -> Message + 'a,
) -> Element<'a, Message> {
    let panel = single_artwork_panel(artwork_handle, shape);
    wrap_with_panel_menu(panel, menu_entries, is_open, open_position, on_open_change)
}

/// Wrap an existing artwork panel element with a bottom-anchored, full-width
/// bar overlay.
///
/// Shared implementation backing `single_artwork_panel_with_pill` and
/// `collage_artwork_panel_with_pill`. Builds the styled bar container with a
/// fixed `bg0_hard()` backdrop, sandwiches it between 1 px `theme::border()`
/// sibling rules (matching the view-header separator), and stacks the result
/// on top of `base_panel`. Corners are always flat — rounded mode is
/// intentionally ignored here so the overlay reads as a banded strip rather
/// than a floating pill.
pub(crate) fn wrap_with_pill_overlay<'a, Message: 'a>(
    base_panel: Element<'a, Message>,
    content: Element<'a, Message>,
) -> Element<'a, Message> {
    use iced::widget::{container, stack};

    let overlay = container(banded_pill(content))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(iced::Alignment::End);

    stack![base_panel, overlay].boxed()
}

/// The banded pill strip itself — `content` centered on a fixed `bg0_hard()`
/// bar sandwiched between 1 px `theme::border()` rules. Shared by
/// [`wrap_with_pill_overlay`] (which floats it over an artwork panel) and the
/// Harbour Trawl scene (which DOCKS it below the sea in a column, so the
/// seabed lands on the band's top rail instead of hiding behind it). One
/// builder, so the two placements can't drift.
pub(crate) fn banded_pill<'a, Message: 'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    let separator = || {
        container(iced::widget::Space::new())
            .width(Length::Fill)
            .height(Length::Fixed(1.0))
            .style(|_| container::Style {
                background: Some(theme::border().into()),
                ..Default::default()
            })
    };

    let bar = container(content)
        .width(Length::Fill)
        .padding(16)
        .align_x(iced::Alignment::Center)
        .style(|_theme| container::Style {
            background: Some(iced::Background::Color(crate::theme::bg0_hard())),
            ..Default::default()
        });

    column![separator(), bar, separator()].boxed()
}

/// Create a single-image artwork panel with a bottom-anchored, full-width bar overlay
pub(crate) fn single_artwork_panel_with_pill<'a, Message: Clone + 'a + 'static>(
    artwork_handle: Option<&'a iced::widget::image::Handle>,
    shape: PanelShape,
    pill_content: Option<Element<'a, Message>>,
    menu_entries: Vec<crate::widgets::context_menu::PanelMenuEntry<Message>>,
    is_open: bool,
    open_position: Option<iced::Point>,
    on_open_change: impl Fn(Option<iced::Point>) -> Message + 'a,
) -> Element<'a, Message> {
    let panel = single_artwork_panel_pilled(artwork_handle, shape, pill_content);
    wrap_with_panel_menu(panel, menu_entries, is_open, open_position, on_open_change)
}

/// A view's artwork panel in two parts: the panel, and the rows of its
/// right-click menu (none for a panel that has no menu). The view's own
/// artwork column takes the menu under the view's menu id
/// ([`Self::with_menu`]); the pane layout's Browsing Art pane lists the rows in
/// the pane's menu, ahead of the pane's settings, so the pane has one menu
/// whichever view it follows.
pub(crate) struct ArtworkPanelParts<'a, Message> {
    pub panel: Element<'a, Message>,
    pub menu: Vec<crate::widgets::context_menu::PanelMenuEntry<Message>>,
}

impl<'a, Message: Clone + 'a> ArtworkPanelParts<'a, Message> {
    /// A panel with no menu of its own.
    pub(crate) fn bare(panel: Element<'a, Message>) -> Self {
        Self {
            panel,
            menu: Vec::new(),
        }
    }

    /// The view's own artwork column: the panel, and its menu for the whole
    /// column (none when it has no rows).
    pub(crate) fn with_menu(
        self,
        is_open: bool,
        open_position: Option<iced::Point>,
        on_open_change: impl Fn(Option<iced::Point>) -> Message + 'a,
    ) -> ColumnArtwork<'a, Message> {
        let Self { panel, menu } = self;
        ColumnArtwork {
            panel,
            menu: Some(Box::new(move |column| {
                wrap_with_panel_menu(column, menu, is_open, open_position, on_open_change)
            })),
        }
    }
}

/// A single-image panel under its text pill, with no menu.
pub(crate) fn single_artwork_panel_pilled<'a, Message: 'a + 'static>(
    artwork_handle: Option<&'a iced::widget::image::Handle>,
    shape: PanelShape,
    pill_content: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let base_panel = single_artwork_panel(artwork_handle, shape);
    match pill_content {
        Some(content) => wrap_with_pill_overlay(base_panel, content),
        None => base_panel,
    }
}

/// A collage panel under its text pill, with no menu.
pub(crate) fn collage_artwork_panel_pilled<'a, Message: 'a>(
    collage_handles: &'a [iced::widget::image::Handle],
    pill_content: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let base_panel = collage_artwork_panel(collage_handles);
    match pill_content {
        Some(content) => wrap_with_pill_overlay(base_panel, content),
        None => base_panel,
    }
}

/// Create a 3x3 collage artwork panel with a bottom-anchored, full-width bar
/// overlay and an optional right-click menu (same `menu_entries` plumbing as
/// its single-panel sibling; an empty list leaves the panel bare).
pub(crate) fn collage_artwork_panel_with_pill<'a, Message: Clone + 'a>(
    collage_handles: &'a [iced::widget::image::Handle],
    pill_content: Option<Element<'a, Message>>,
    menu_entries: Vec<crate::widgets::context_menu::PanelMenuEntry<Message>>,
    is_open: bool,
    open_position: Option<iced::Point>,
    on_open_change: impl Fn(Option<iced::Point>) -> Message + 'a,
) -> Element<'a, Message> {
    let panel = collage_artwork_panel_pilled(collage_handles, pill_content);
    wrap_with_panel_menu(panel, menu_entries, is_open, open_position, on_open_change)
}

/// Create a 3×3 collage artwork panel (used by genres, playlists)
///
/// Always renders square — even in `AlwaysStretched` mode the 3×3 grid stays
/// square, centered inside the column, with `bg0_soft` fill on the sides.
/// Per-cell stretch is intentionally not supported (looks bad on real albums).
pub(crate) fn collage_artwork_panel<'a, Message: 'a>(
    collage_handles: &'a [iced::widget::image::Handle],
) -> Element<'a, Message> {
    iced::widget::responsive(move |size| {
        use iced::widget::{column as col, container, image, row as irow, text};

        let square_size = size.width.min(size.height).max(0.0);

        let content: Element<'_, Message> = if collage_handles.is_empty() {
            container(text(""))
                .width(Length::Fixed(square_size))
                .height(Length::Fixed(square_size))
                .style(|_theme| container::Style {
                    background: Some(artwork_outer_bg().into()),
                    ..Default::default()
                })
                .boxed()
        } else {
            let num = collage_handles.len();
            let cell_size = square_size / 3.0;

            let mut rows_vec: Vec<Element<'_, Message>> = Vec::new();
            for row_idx in 0..3 {
                let mut cells: Vec<Element<'_, Message>> = Vec::new();
                for col_idx in 0..3 {
                    let h = &collage_handles[(row_idx * 3 + col_idx) % num];
                    cells.push(
                        container(
                            image(h.clone())
                                .content_fit(ContentFit::Cover)
                                .width(Length::Fixed(cell_size))
                                .height(Length::Fixed(cell_size)),
                        )
                        .width(Length::Fixed(cell_size))
                        .height(Length::Fixed(cell_size))
                        .boxed(),
                    );
                }
                rows_vec.push(
                    irow(cells)
                        .spacing(0.0)
                        .height(Length::Fixed(cell_size))
                        .boxed(),
                );
            }

            col(rows_vec)
                .spacing(0.0)
                .width(Length::Fixed(square_size))
                .height(Length::Fixed(square_size))
                .boxed()
        };

        container(content)
            .width(Length::Fixed(square_size))
            .height(Length::Fixed(square_size))
            .style(|_theme| container::Style {
                background: Some(artwork_outer_bg().into()),
                ..Default::default()
            })
    })
    .width(Length::Shrink)
    .height(Length::Shrink)
    .boxed()
}

/// Create a 2×2 quad artwork grid at a fixed edge size.
///
/// Small-thumbnail sibling of [`collage_artwork_panel`] for playlist/genre
/// slot rows and the queue's "Playing From" strip cover: the same seamless
/// zero-spacing grid with the same modulo wrap when fewer than 4 distinct
/// tiles exist (2 tiles → AB/AB, 3 → ABC/A). Handles are cloned into the
/// tree eagerly (the edge is known, so no `responsive` indirection), which
/// also lets callers pass short-lived borrows of the `album_art` snapshot.
///
/// `opacity` is applied per tile — slot rows forward their non-center fade,
/// the strip passes 1.0. Callers resolve tiles via
/// `services::collage_artwork::resolve_quad_handles` (≥2 tiles); an empty
/// slice degrades to the same blank `artwork_outer_bg` square the collage
/// panel renders.
pub(crate) fn quad_artwork_grid<'a, Message: 'a>(
    tile_handles: &[&iced::widget::image::Handle],
    edge: f32,
    opacity: f32,
) -> Element<'a, Message> {
    use iced::widget::{column as col, container, image, row as irow, text};

    if tile_handles.is_empty() {
        return container(text(""))
            .width(Length::Fixed(edge))
            .height(Length::Fixed(edge))
            .style(|_theme| container::Style {
                background: Some(artwork_outer_bg().into()),
                ..Default::default()
            })
            .boxed();
    }

    let num = tile_handles.len();
    let cell_size = edge / 2.0;

    let mut rows_vec: Vec<Element<'a, Message>> = Vec::new();
    for row_idx in 0..2 {
        let mut cells: Vec<Element<'a, Message>> = Vec::new();
        for col_idx in 0..2 {
            let h = tile_handles[(row_idx * 2 + col_idx) % num];
            cells.push(
                container(
                    image(h.clone())
                        .content_fit(ContentFit::Cover)
                        .width(Length::Fixed(cell_size))
                        .height(Length::Fixed(cell_size))
                        .opacity(opacity),
                )
                .width(Length::Fixed(cell_size))
                .height(Length::Fixed(cell_size))
                .boxed(),
            );
        }
        rows_vec.push(
            irow(cells)
                .spacing(0.0)
                .height(Length::Fixed(cell_size))
                .boxed(),
        );
    }

    col(rows_vec)
        .spacing(0.0)
        .width(Length::Fixed(edge))
        .height(Length::Fixed(edge))
        .boxed()
}

/// Create standard base slot list layout with header, slot list content, and optional artwork
pub(crate) fn base_slot_list_layout<'a, Message: 'a>(
    config: &BaseSlotListLayoutConfig,
    header: Element<'a, Message>,
    slot_list_content: Element<'a, Message>,
    artwork_content: Option<impl Into<ColumnArtwork<'a, Message>>>,
) -> Element<'a, Message> {
    base_slot_list_layout_with_handle::<
        Message,
        fn(crate::widgets::artwork_split_handle::DragEvent) -> Message,
        fn(crate::widgets::artwork_split_handle::DragEvent) -> Message,
    >(
        config,
        header,
        slot_list_content,
        artwork_content,
        None,
        None,
    )
}

/// Variant of [`base_slot_list_layout`] that also lays invisible drag handles
/// over the artwork's edge. The horizontal handle (`on_drag`) is live in the
/// `AlwaysNative` / `AlwaysStretched` modes; the vertical handle
/// (`on_drag_vertical`) in the `AlwaysVerticalNative` /
/// `AlwaysVerticalStretched` modes. Auto modes — including the
/// portrait-fallback vertical layout — suppress both handles since the
/// resolver picks the extent itself.
pub(crate) fn base_slot_list_layout_with_handle<'a, Message, F, G>(
    config: &BaseSlotListLayoutConfig,
    header: Element<'a, Message>,
    slot_list_content: Element<'a, Message>,
    artwork_content: Option<impl Into<ColumnArtwork<'a, Message>>>,
    on_drag: Option<F>,
    on_drag_vertical: Option<G>,
) -> Element<'a, Message>
where
    Message: 'a,
    F: Fn(crate::widgets::artwork_split_handle::DragEvent) -> Message + Clone + 'a,
    G: Fn(crate::widgets::artwork_split_handle::DragEvent) -> Message + Clone + 'a,
{
    let layout = resolve_artwork_layout(config);

    if let (Some(layout), Some(artwork)) = (layout, artwork_content) {
        let artwork = artwork.into();
        match layout.orientation {
            ArtworkOrientation::Horizontal => {
                // Always-Vertical* modes never resolve to Horizontal; the
                // vertical drag callback is intentionally dropped.
                let _ = on_drag_vertical;
                horizontal_layout(config, layout, header, slot_list_content, artwork, on_drag)
            }
            ArtworkOrientation::Vertical => {
                // Auto-mode portrait fallback never opts into the horizontal
                // drag handle; it's a property of Always-Horizontal modes.
                let _ = on_drag;
                vertical_layout(
                    config,
                    layout,
                    header,
                    slot_list_content,
                    artwork,
                    on_drag_vertical,
                )
            }
        }
    } else {
        // Single column: just slot list. Wrap in an outer column so the root
        // widget type matches horizontal_layout / vertical_layout — switching
        // artwork-mode mid-session keeps text_input focus alive. See CLAUDE.md
        // "Render output" gotcha.
        let inner = column![header, slot_list_content]
            .width(Length::Fill)
            .height(Length::Fill)
            .spacing(0);

        column![inner]
            .width(Length::Fill)
            .height(Length::Fill)
            .spacing(0)
            .boxed()
    }
}

/// Original horizontal layout — artwork in a right-hand column, drag handle
/// available in Always modes.
fn horizontal_layout<'a, Message, F>(
    config: &BaseSlotListLayoutConfig,
    layout: ArtworkLayout,
    header: Element<'a, Message>,
    slot_list_content: Element<'a, Message>,
    artwork: ColumnArtwork<'a, Message>,
    on_drag: Option<F>,
) -> Element<'a, Message>
where
    Message: 'a,
    F: Fn(crate::widgets::artwork_split_handle::DragEvent) -> Message + Clone + 'a,
{
    let is_always = theme::artwork_column_mode().is_always_horizontal();
    let lowered_list_width = config.bleed.bottom;

    // In Auto mode, pass the artwork through directly so the row sizes
    // itself to the panel's natural square (the panel's responsive
    // returns a Fixed-size square via Length::Shrink). In always modes,
    // wrap with Length::Fixed(extent) so the user-tuned width is
    // authoritative — the panel inside will square or stretch to fit.
    //
    // With the player bar lowered, the slot-list column's width is pinned
    // instead (it must meet the bar `home_view` draws at that width), so the
    // panel fills whatever the row leaves, centered on the artwork backdrop
    // in both modes. The panel's menu is the whole side's.
    let artwork_side_inner = artwork.placed(|artwork| {
        if !is_always && lowered_list_width.is_none() {
            // As large as the panel, but a container still: where it comes and
            // goes under the menu, iced keeps the widget's node and with it
            // the offset the wider column centred the panel by.
            return container(artwork).boxed();
        }
        container(artwork)
            .width(if lowered_list_width.is_some() {
                Length::Fill
            } else {
                Length::Fixed(layout.extent)
            })
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(|_| container::Style {
                background: Some(artwork_outer_bg().into()),
                ..Default::default()
            })
            .boxed()
    });

    // Drag handle only in always modes — suppressed in Auto.
    let handle: Option<Element<'a, Message>> = if is_always {
        on_drag.map(|f| {
            crate::widgets::artwork_split_handle::artwork_split_handle_horizontal_element(
                config.window_width,
                f,
            )
        })
    } else {
        None
    };

    // The handle's grab strip covers the column's left edge: the stripe and
    // the panel's first pixels.
    let artwork_side = with_resize_handle(with_left_stripe(artwork_side_inner), handle);

    // Beside the lowered artwork the home view runs main_content up to the
    // window's top edge and docks the top chrome (the top nav bar, the
    // metadata strip row) back over the slot-list column. Stack a
    // transparent spacer matching that chrome's height (`bleed.top`) above
    // the header so the chrome lands on an unoccupied band rather than on
    // top of the view header. The artwork column intentionally has no top
    // padding so it fills the row all the way up.
    //
    // `home_view` passes `slot_list::top_chrome_height()`, which reads the
    // live `theme::nav_bar_height()` (32 flat / 44 rounded), not a fixed
    // 32 px (the removed `NAV_BAR_HEIGHT` const) — in rounded mode the
    // live nav is 44 px, so a 32 px spacer lets the nav eat the view-header
    // pill's 12 px top margin and pushes the pill flush against the bottom
    // of the nav bar.
    //
    // `config.bleed` is plumbed by `home_view` through each view's
    // `*ViewData` — the only frame-level signal authoritative enough to
    // gate this branch. Reading a theme-only predicate would also fire in
    // split-view, where home_view does *not* lower the bar, leaving the
    // slot list with a stranded top gap.
    //
    // The spacer is intentionally a sibling `Space` rather than a wrapping
    // container with `padding(top: …)` — a wrapping container ends up
    // painting the row's residual right-side allocation with an unintended
    // grey rect when the artwork column sits next to it. A plain `Space`
    // sibling has no draw surface at all, so the band stays transparent.
    let spacer_height = config.bleed.top.unwrap_or(0.0);
    // The lowered player bar's band: the same `Space` treatment at the
    // bottom, last in the column so the header and list keep their tree
    // positions when the bar moves. The slot-count chrome counts the same
    // reserve, so the list keeps its rows.
    let bottom_band_height = if lowered_list_width.is_some() {
        crate::widgets::player_bar::player_bar_reserve()
    } else {
        0.0
    };
    let slot_list_column: Element<'a, Message> = column![
        iced::widget::Space::new()
            .width(Length::Fill)
            .height(Length::Fixed(spacer_height)),
        header,
        slot_list_content,
        iced::widget::Space::new()
            .width(Length::Fill)
            .height(Length::Fixed(bottom_band_height)),
    ]
    .width(lowered_list_width.map_or(Length::Fill, Length::Fixed))
    .height(Length::Fill)
    .spacing(0)
    .boxed();

    // Wrap the inner row in an outer column so every base_slot_list_layout
    // branch (horizontal, vertical, no-artwork) returns the same root widget
    // type — switching artwork-mode mid-session keeps text_input focus alive.
    // See CLAUDE.md "Render output" gotcha.
    let inner = row![slot_list_column, artwork_side]
        .align_y(Alignment::Start)
        .spacing(0)
        .width(Length::Fill)
        .height(Length::Fill);

    column![inner]
        .width(Length::Fill)
        .height(Length::Fill)
        .spacing(0)
        .boxed()
}

/// Vertical layout — artwork stacked above the slot list, edge-to-edge L/R
/// (matching the slot rows' zero-inset geometry) and flush against whatever
/// chrome sits above it. The view header lives between the artwork and the
/// slot list so it stays adjacent to the list it controls; its own internal
/// top padding provides any gap below the artwork.
///
/// Used by both the Auto-mode portrait fallback (no drag handle) and the
/// `AlwaysVerticalNative` / `AlwaysVerticalStretched` modes (with an
/// invisible drag handle over the artwork's bottom edge).
fn vertical_layout<'a, Message, G>(
    config: &BaseSlotListLayoutConfig,
    layout: ArtworkLayout,
    header: Element<'a, Message>,
    slot_list_content: Element<'a, Message>,
    artwork: ColumnArtwork<'a, Message>,
    on_drag_vertical: Option<G>,
) -> Element<'a, Message>
where
    Message: 'a,
    G: Fn(crate::widgets::artwork_split_handle::DragEvent) -> Message + Clone + 'a,
{
    // Inner panel for the artwork. In `Square` panel kinds the responsive
    // widget inside resolves to a `min(w, h)` square; in `Stretched` it
    // fills the rect via ContentFit. The vertical Auto-mode resolver
    // guarantees `extent == inset_width` so Square fills without
    // letterboxing; Always-Vertical* modes accept letterboxing as the
    // user-opted-in tradeoff for a fixed-height artwork, and the panel's menu
    // is the whole row's.
    let artwork_panel = artwork.placed(|artwork| {
        container(artwork)
            .width(Length::Fill)
            .height(Length::Fixed(layout.extent))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(|_| container::Style {
                background: Some(artwork_outer_bg().into()),
                ..Default::default()
            })
            .boxed()
    });

    // Drag handle only in Always-Vertical* modes — Auto's vertical fallback
    // sizes the artwork itself and suppresses the handle.
    let is_always_vertical = theme::artwork_column_mode().is_vertical();
    let handle: Option<Element<'a, Message>> = if is_always_vertical {
        on_drag_vertical.map(|f| {
            crate::widgets::artwork_split_handle::artwork_split_handle_vertical_element(
                config.window_height,
                f,
            )
        })
    } else {
        None
    };

    // The artwork runs edge-to-edge horizontally (matches the slot rows'
    // zero-pad geometry) and flush against the chrome above; the handle's
    // grab strip covers its bottom edge.
    let artwork_side = with_resize_handle(artwork_panel, handle);

    // Pin the slot-list rect to a Fixed height that matches what
    // `SlotListConfig::with_dynamic_slots` budgeted for. The view passes
    // its slot-list chrome via `config.slot_list_chrome`; subtracting that
    // plus the artwork's `extent` from `window_height` yields the exact
    // slot-list rect the slot-count math expects. Using `Fill` here lets
    // iced's flex layout drift by a few pixels and produce a partial slot at
    // the bottom — Fixed locks the rect to the slot math.
    let slot_list_height =
        (config.window_height - config.slot_list_chrome - layout.extent).max(0.0);

    let slot_list_pinned = container(slot_list_content)
        .width(Length::Fill)
        .height(Length::Fixed(slot_list_height));

    // Wrap the inner column in an outer column so every base_slot_list_layout
    // branch returns the same root widget type — switching artwork-mode
    // mid-session keeps text_input focus alive. See CLAUDE.md "Render output"
    // gotcha.
    let inner = column![artwork_side, header, slot_list_pinned]
        .width(Length::Fill)
        .height(Length::Fill)
        .spacing(0);

    column![inner]
        .width(Length::Fill)
        .height(Length::Fill)
        .spacing(0)
        .boxed()
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn cover_backdrop_is_black_in_dark_mode_and_the_hard_background_in_light() {
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let prior = crate::theme::is_light_mode();
        crate::theme::set_light_mode(false);
        assert_eq!(cover_backdrop(), Color::BLACK);
        crate::theme::set_light_mode(true);
        assert_eq!(
            cover_backdrop(),
            theme::bg0_hard(),
            "light mode's lyrics, scrim and visualizer are tuned for a light surface"
        );
        crate::theme::set_light_mode(prior);
    }

    /// The theme's lock, which keeps no other test out: the artwork column's
    /// mode, fit and width are each test's own (`per_thread!`).
    fn lock_atomics() -> crate::theme::ThemeModeGuard {
        crate::theme::THEME_MODE_LOCK.lock()
    }

    fn cfg(w: f32, h: f32, show: bool) -> BaseSlotListLayoutConfig {
        BaseSlotListLayoutConfig {
            window_width: w,
            window_height: h,
            show_artwork_column: show,
            // Tests for `resolve_artwork_layout` / `vertical_artwork_chrome`
            // don't care about the slot-list rect — they exercise the
            // artwork-resolution math only.
            slot_list_chrome: 0.0,
            bleed: ArtworkBleed::NONE,
            in_pane: false,
        }
    }

    /// [`cfg`] for a page drawn in a pane of a custom layout.
    fn pane_cfg(w: f32, h: f32) -> BaseSlotListLayoutConfig {
        BaseSlotListLayoutConfig {
            in_pane: true,
            ..cfg(w, h, true)
        }
    }

    fn reset_atomics() {
        theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
        theme::set_artwork_column_stretch_fit(ArtworkStretchFit::Cover);
        theme::set_artwork_column_width_pct(0.40);
        theme::set_artwork_auto_max_pct(0.40);
        theme::set_artwork_vertical_height_pct(0.40);
    }

    #[test]
    fn a_cover_pane_takes_its_shape_from_its_own_setting() {
        let _g = lock_atomics();
        reset_atomics();
        // The artwork column hidden in the views, or shown square: a cover
        // pane still fills when its own setting says so.
        for mode in [ArtworkColumnMode::Never, ArtworkColumnMode::Auto] {
            theme::set_artwork_column_mode(mode);
            assert_eq!(PanelShape::FollowColumnMode.fill_fit(), None);
            assert_eq!(PanelShape::CoverPane(CoverPaneFit::Native).fill_fit(), None);
            assert_eq!(PanelShape::PlainNative.fill_fit(), None);
            assert_eq!(
                PanelShape::CoverPane(CoverPaneFit::Crop).fill_fit(),
                Some(ContentFit::Cover)
            );
            assert_eq!(
                PanelShape::CoverPane(CoverPaneFit::Stretch).fill_fit(),
                Some(ContentFit::Fill)
            );
        }
        // And stays square under a stretched column when it says Native.
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysStretched);
        theme::set_artwork_column_stretch_fit(ArtworkStretchFit::Fill);
        assert_eq!(
            PanelShape::FollowColumnMode.fill_fit(),
            Some(ContentFit::Fill)
        );
        assert_eq!(PanelShape::CoverPane(CoverPaneFit::Native).fill_fit(), None);
        reset_atomics();
    }

    /// Only a cover at Native Shape has backdrop beside it, and only a cover
    /// pane (or Theater Mode) has a field around its square: the views'
    /// columns shrink to the square.
    #[test]
    fn only_a_native_cover_pane_extends_its_edges() {
        let _g = lock_atomics();
        let shipped = theme::cover_extend_edges();
        theme::set_cover_extend_edges(true);
        assert!(PanelShape::CoverPane(CoverPaneFit::Native).extends_edges());
        for shape in [
            PanelShape::CoverPane(CoverPaneFit::Crop),
            PanelShape::CoverPane(CoverPaneFit::Stretch),
            PanelShape::FollowColumnMode,
            PanelShape::Fill,
            PanelShape::PlainNative,
        ] {
            assert!(!shape.extends_edges(), "{shape:?}");
        }
        theme::set_cover_extend_edges(false);
        assert!(!PanelShape::CoverPane(CoverPaneFit::Native).extends_edges());
        theme::set_cover_extend_edges(shipped);
    }

    /// The panel's wrapper fills from the cover exactly where the setting
    /// and the shape ask for it, and takes the scrim with the lyrics.
    #[test]
    fn the_panels_wrapper_fills_from_its_cover_only_where_asked() {
        let _g = lock_atomics();
        let shipped = theme::cover_extend_edges();
        let handle = iced::widget::image::Handle::from_bytes(Vec::<u8>::new());
        let size = iced::Size::new(300.0, 200.0);
        let fills = |shape: PanelShape| {
            edge_fill::<()>(
                iced::widget::Space::new().boxed(),
                Some(&handle),
                shape,
                None,
                false,
                size,
            )
            .picture()
            .is_some()
        };
        theme::set_cover_extend_edges(true);
        let native = fills(PanelShape::CoverPane(CoverPaneFit::Native));
        let others = [
            PanelShape::CoverPane(CoverPaneFit::Crop),
            PanelShape::CoverPane(CoverPaneFit::Stretch),
            PanelShape::FollowColumnMode,
            PanelShape::Fill,
            PanelShape::PlainNative,
        ]
        .map(fills);
        theme::set_cover_extend_edges(false);
        let off = fills(PanelShape::CoverPane(CoverPaneFit::Native));
        theme::set_cover_extend_edges(shipped);
        let no_cover = edge_fill::<()>(
            iced::widget::Space::new().boxed(),
            None,
            PanelShape::CoverPane(CoverPaneFit::Native),
            None,
            true,
            size,
        );

        assert!(native);
        assert_eq!(others, [false; 5]);
        assert!(!off);
        assert!(no_cover.picture().is_none());
        assert!(no_cover.is_under_scrim());
    }

    /// MilkDrop over the cover replaces it: the gaps beside it take no edges
    /// of a picture nobody sees. Every other layer leaves the cover showing.
    #[test]
    fn milkdrop_over_the_cover_leaves_the_gaps_plain() {
        let _g = lock_atomics();
        let shipped = theme::cover_extend_edges();
        theme::set_cover_extend_edges(true);
        let native = PanelShape::CoverPane(CoverPaneFit::Native);
        let fills = native.fills_beside_cover(false);
        let under_milkdrop = native.fills_beside_cover(true);
        theme::set_cover_extend_edges(shipped);
        assert!(fills);
        assert!(!under_milkdrop);
    }

    #[test]
    fn auto_landscape_window_shows_square() {
        let _g = lock_atomics();
        reset_atomics();
        // Wide landscape: 1920 wide → leftover = 1920 - min(768, 1080) = 1152 ≥ 800
        let l = resolve_artwork_layout(&cfg(1920.0, 1080.0, true)).expect("should show");
        assert!(matches!(l.panel_kind, PanelKind::Square));
        assert_eq!(l.orientation, ArtworkOrientation::Horizontal);
        assert!(l.extent > 0.0);
    }

    #[test]
    fn auto_narrow_landscape_window_hides() {
        let _g = lock_atomics();
        reset_atomics();
        // 1100 × 800 → leftover width too small AND not portrait → hide
        assert!(resolve_artwork_layout(&cfg(1100.0, 800.0, true)).is_none());
    }

    #[test]
    fn auto_tall_skinny_window_returns_vertical_inset_to_slot_list_padding() {
        let _g = lock_atomics();
        reset_atomics();
        // Very tall + skinny window: 530 × 1430. The artwork runs edge-to-edge
        // (zero L/R inset), so inset_width = 530. height × 0.40 = 572 ≥ 530 so
        // the artwork fills the window width with no letterbox. extent =
        // min(530, 1000) = 530. Leftover height 1430 - 530 - 10 = 890 ≥ 400.
        let l = resolve_artwork_layout(&cfg(530.0, 1430.0, true)).expect("should show");
        assert_eq!(l.orientation, ArtworkOrientation::Vertical);
        assert!(matches!(l.panel_kind, PanelKind::Square));
        assert!((l.extent - 530.0).abs() < 1e-3);
    }

    #[test]
    fn auto_in_a_pane_never_stacks_the_artwork() {
        let _g = lock_atomics();
        reset_atomics();
        // The tall, skinny box that stacks a 530 px cover when one view
        // fills the window: as a pane of a custom layout it shows none, and
        // budgets no chrome for one.
        assert!(resolve_artwork_layout(&pane_cfg(530.0, 1430.0)).is_none());
        assert_eq!(vertical_artwork_chrome(&pane_cfg(530.0, 1430.0)), 0.0);
        // Nor at a larger Auto size, which widens the boxes that stack.
        theme::set_artwork_auto_max_pct(0.70);
        assert!(resolve_artwork_layout(&cfg(766.0, 1370.0, true)).is_some());
        assert!(resolve_artwork_layout(&pane_cfg(766.0, 1370.0)).is_none());
        reset_atomics();
    }

    #[test]
    fn auto_in_a_wide_pane_keeps_the_horizontal_column() {
        let _g = lock_atomics();
        reset_atomics();
        let filling = resolve_artwork_layout(&cfg(1920.0, 1080.0, true)).expect("should show");
        let in_pane = resolve_artwork_layout(&pane_cfg(1920.0, 1080.0)).expect("should show");
        assert_eq!(in_pane.orientation, ArtworkOrientation::Horizontal);
        assert_eq!(in_pane.extent, filling.extent);
        assert_eq!(in_pane.panel_kind, filling.panel_kind);
        // And hides, as it does in a window, where the column has no room.
        assert!(resolve_artwork_layout(&pane_cfg(1100.0, 800.0)).is_none());
    }

    #[test]
    fn the_always_modes_ignore_the_pane() {
        let _g = lock_atomics();
        reset_atomics();
        // The user's own choice holds in a pane, the two Vertical modes
        // included: the same tall, skinny box as the Auto case above.
        for mode in [
            ArtworkColumnMode::AlwaysVerticalNative,
            ArtworkColumnMode::AlwaysVerticalStretched,
        ] {
            theme::set_artwork_column_mode(mode);
            let filling = resolve_artwork_layout(&cfg(530.0, 1430.0, true)).expect("should show");
            let in_pane = resolve_artwork_layout(&pane_cfg(530.0, 1430.0)).expect("should show");
            assert_eq!(in_pane.orientation, ArtworkOrientation::Vertical);
            assert_eq!(in_pane.extent, filling.extent);
            assert_eq!(in_pane.panel_kind, filling.panel_kind);
            assert_eq!(
                vertical_artwork_chrome(&pane_cfg(530.0, 1430.0)),
                filling.extent
            );
        }
        for mode in [
            ArtworkColumnMode::AlwaysNative,
            ArtworkColumnMode::AlwaysStretched,
        ] {
            theme::set_artwork_column_mode(mode);
            let filling = resolve_artwork_layout(&cfg(530.0, 1430.0, true)).expect("should show");
            let in_pane = resolve_artwork_layout(&pane_cfg(530.0, 1430.0)).expect("should show");
            assert_eq!(in_pane.orientation, ArtworkOrientation::Horizontal);
            assert_eq!(in_pane.extent, filling.extent);
        }
        reset_atomics();
    }

    #[test]
    fn auto_portrait_hides_when_artwork_would_letterbox() {
        let _g = lock_atomics();
        reset_atomics();
        // 766 × 1370 is portrait but height × 0.40 = 548 < inset width
        // (edge-to-edge L/R, so inset_width = 766), so the height-based
        // square wouldn't fill the window — the panel would show `bg0_soft`
        // bars on the sides. Hide instead of showing the letterboxed panel.
        assert!(resolve_artwork_layout(&cfg(766.0, 1370.0, true)).is_none());
    }

    #[test]
    fn auto_portrait_hides_when_list_too_short() {
        let _g = lock_atomics();
        reset_atomics();
        // 200 × 500: passes the letterbox check (500 × 0.40 = 200 ≥ inset
        // width 200, edge-to-edge L/R) but leftover height 500 - 200 - 10
        // = 290 < MIN_SLOT_LIST_HEIGHT (400) → hide.
        assert!(resolve_artwork_layout(&cfg(200.0, 500.0, true)).is_none());
    }

    #[test]
    fn auto_respects_show_artwork_false() {
        let _g = lock_atomics();
        reset_atomics();
        assert!(resolve_artwork_layout(&cfg(1920.0, 1080.0, false)).is_none());
    }

    #[test]
    fn never_mode_hides_even_on_wide_window() {
        let _g = lock_atomics();
        reset_atomics();
        theme::set_artwork_column_mode(ArtworkColumnMode::Never);
        assert!(resolve_artwork_layout(&cfg(1920.0, 1080.0, true)).is_none());
        reset_atomics();
    }

    #[test]
    fn always_native_uses_width_pct_and_square_kind() {
        let _g = lock_atomics();
        reset_atomics();
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysNative);
        theme::set_artwork_column_width_pct(0.30);
        let l = resolve_artwork_layout(&cfg(1000.0, 800.0, true)).expect("should show");
        assert!((l.extent - 300.0).abs() < 1e-3);
        assert!(matches!(l.panel_kind, PanelKind::Square));
        assert_eq!(l.orientation, ArtworkOrientation::Horizontal);
        reset_atomics();
    }

    #[test]
    fn always_stretched_uses_configured_fit() {
        let _g = lock_atomics();
        reset_atomics();
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysStretched);
        theme::set_artwork_column_stretch_fit(ArtworkStretchFit::Fill);
        let l = resolve_artwork_layout(&cfg(1000.0, 800.0, true)).expect("should show");
        assert!(matches!(
            l.panel_kind,
            PanelKind::Stretched {
                fit: ContentFit::Fill
            }
        ));
        assert_eq!(l.orientation, ArtworkOrientation::Horizontal);
        reset_atomics();
    }

    #[test]
    fn always_stretched_does_not_auto_hide() {
        let _g = lock_atomics();
        reset_atomics();
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysStretched);
        // Same narrow window that auto-hides — always modes still show.
        assert!(resolve_artwork_layout(&cfg(600.0, 800.0, true)).is_some());
        reset_atomics();
    }

    #[test]
    fn always_modes_stay_horizontal_on_portrait() {
        let _g = lock_atomics();
        reset_atomics();
        // Same portrait dims as the Auto vertical test — Always modes ignore
        // the orientation fallback and keep the right-hand column.
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysNative);
        let l = resolve_artwork_layout(&cfg(766.0, 1370.0, true)).expect("should show");
        assert_eq!(l.orientation, ArtworkOrientation::Horizontal);
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysStretched);
        let l = resolve_artwork_layout(&cfg(766.0, 1370.0, true)).expect("should show");
        assert_eq!(l.orientation, ArtworkOrientation::Horizontal);
        reset_atomics();
    }

    #[test]
    fn always_column_width_clamped_below_max_size() {
        let _g = lock_atomics();
        reset_atomics();
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysNative);
        theme::set_artwork_column_width_pct(0.80);
        // Width 4000 × 0.80 = 3200, clamped to ARTWORK_MAX_SIZE (1000)
        let l = resolve_artwork_layout(&cfg(4000.0, 1080.0, true)).expect("should show");
        assert!((l.extent - ARTWORK_MAX_SIZE).abs() < 1e-3);
        reset_atomics();
    }

    #[test]
    fn always_column_width_is_the_share_the_user_set() {
        let _g = lock_atomics();
        reset_atomics();
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysNative);
        theme::set_artwork_column_width_pct(0.80);
        // Window 600 × 0.80 = 480, below ARTWORK_MAX_SIZE so it stays.
        let l = resolve_artwork_layout(&cfg(600.0, 800.0, true)).expect("should show");
        assert!((l.extent - 480.0).abs() < 1e-3);
        reset_atomics();
    }

    #[test]
    fn vertical_artwork_chrome_returns_zero_on_landscape() {
        let _g = lock_atomics();
        reset_atomics();
        // Landscape Auto resolves to Horizontal — no extra slot-list chrome.
        assert_eq!(vertical_artwork_chrome(&cfg(1920.0, 1080.0, true)), 0.0);
    }

    #[test]
    fn vertical_artwork_chrome_returns_extent_on_tall_skinny() {
        let _g = lock_atomics();
        reset_atomics();
        // Tall-skinny Auto resolves to Vertical with extent = inset width.
        // Edge-to-edge L/R, so inset width = window width = 530. Chrome =
        // extent (no top pad — the artwork sits flush against chrome above).
        let chrome = vertical_artwork_chrome(&cfg(530.0, 1430.0, true));
        assert!((chrome - 530.0).abs() < 1e-3);
    }

    #[test]
    fn vertical_artwork_chrome_returns_zero_when_portrait_would_letterbox() {
        let _g = lock_atomics();
        reset_atomics();
        // 766 × 1370 is portrait but not tall-skinny enough to fill the
        // window width — the helper must return 0 so the slot list doesn't
        // budget chrome for an artwork that isn't going to render.
        assert_eq!(vertical_artwork_chrome(&cfg(766.0, 1370.0, true)), 0.0);
    }

    #[test]
    fn vertical_artwork_chrome_zero_when_hidden() {
        let _g = lock_atomics();
        reset_atomics();
        // show_artwork_column = false: no chrome regardless of dims.
        assert_eq!(vertical_artwork_chrome(&cfg(530.0, 1430.0, false)), 0.0);
    }

    #[test]
    fn theme_atomic_clamps_width_pct_into_safe_range() {
        let _g = lock_atomics();
        reset_atomics();
        // Out of range — atomic clamps to [0.05, 0.80].
        theme::set_artwork_column_width_pct(0.001);
        assert!((theme::artwork_column_width_pct() - 0.05).abs() < 1e-6);
        theme::set_artwork_column_width_pct(0.99);
        assert!((theme::artwork_column_width_pct() - 0.80).abs() < 1e-6);
        reset_atomics();
    }

    #[test]
    fn theme_atomic_clamps_auto_max_pct_into_safe_range() {
        let _g = lock_atomics();
        reset_atomics();
        // Out of range — atomic clamps to [0.30, 0.70].
        theme::set_artwork_auto_max_pct(0.001);
        assert!((theme::artwork_auto_max_pct() - 0.30).abs() < 1e-6);
        theme::set_artwork_auto_max_pct(0.99);
        assert!((theme::artwork_auto_max_pct() - 0.70).abs() < 1e-6);
        reset_atomics();
    }

    #[test]
    fn always_vertical_native_returns_vertical_square_on_landscape() {
        let _g = lock_atomics();
        reset_atomics();
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysVerticalNative);
        let l = resolve_artwork_layout(&cfg(1920.0, 1080.0, true)).expect("should show");
        assert_eq!(l.orientation, ArtworkOrientation::Vertical);
        assert!(matches!(l.panel_kind, PanelKind::Square));
        // 1080 × 0.40 = 432; upper = min(MAX_SIZE, 1080 - 400) = min(1000, 680) = 680.
        assert!((l.extent - 432.0).abs() < 1e-3);
        reset_atomics();
    }

    #[test]
    fn always_vertical_native_stays_vertical_on_portrait() {
        let _g = lock_atomics();
        reset_atomics();
        // Same portrait dims that Auto-mode would reject for letterbox —
        // Always-Vertical* accepts letterboxing as the opt-in tradeoff.
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysVerticalNative);
        let l = resolve_artwork_layout(&cfg(766.0, 1370.0, true)).expect("should show");
        assert_eq!(l.orientation, ArtworkOrientation::Vertical);
        // 1370 × 0.40 = 548; upper = min(1000, 1370 - 400) = min(1000, 970) = 970.
        assert!((l.extent - 548.0).abs() < 1e-3);
        reset_atomics();
    }

    #[test]
    fn always_vertical_stretched_returns_vertical_stretched_kind() {
        let _g = lock_atomics();
        reset_atomics();
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysVerticalStretched);
        theme::set_artwork_column_stretch_fit(ArtworkStretchFit::Fill);
        let l = resolve_artwork_layout(&cfg(1920.0, 1080.0, true)).expect("should show");
        assert_eq!(l.orientation, ArtworkOrientation::Vertical);
        assert!(matches!(
            l.panel_kind,
            PanelKind::Stretched {
                fit: ContentFit::Fill
            }
        ));
        reset_atomics();
    }

    #[test]
    fn always_vertical_extent_tracks_user_pct() {
        let _g = lock_atomics();
        reset_atomics();
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysVerticalNative);
        theme::set_artwork_vertical_height_pct(0.40);
        let l = resolve_artwork_layout(&cfg(1920.0, 1500.0, true)).expect("should show");
        assert!((l.extent - 600.0).abs() < 1e-3); // 1500 × 0.40
        theme::set_artwork_vertical_height_pct(0.60);
        let l = resolve_artwork_layout(&cfg(1920.0, 1500.0, true)).expect("should show");
        assert!((l.extent - 900.0).abs() < 1e-3); // 1500 × 0.60
        reset_atomics();
    }

    #[test]
    fn always_vertical_extent_clamped_to_preserve_slot_list_floor() {
        let _g = lock_atomics();
        reset_atomics();
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysVerticalNative);
        theme::set_artwork_vertical_height_pct(0.80);
        // 1000 × 0.80 = 800. Upper = min(1000, 1000 - 400) = 600.
        // Result clamps to 600 so the slot list keeps 400 px.
        let l = resolve_artwork_layout(&cfg(800.0, 1000.0, true)).expect("should show");
        assert!((l.extent - 600.0).abs() < 1e-3);
        reset_atomics();
    }

    #[test]
    fn always_vertical_chrome_is_the_artwork_extent_alone() {
        let _g = lock_atomics();
        reset_atomics();
        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysVerticalNative);
        theme::set_artwork_vertical_height_pct(0.40);
        // 1500 × 0.40 = 600; the drag handle overlays the artwork's bottom
        // edge and adds no height.
        let chrome = vertical_artwork_chrome(&cfg(1920.0, 1500.0, true));
        assert!((chrome - 600.0).abs() < 1e-3);
        reset_atomics();
    }

    #[test]
    fn theme_atomic_clamps_vertical_height_pct_into_safe_range() {
        let _g = lock_atomics();
        reset_atomics();
        theme::set_artwork_vertical_height_pct(0.001);
        assert!((theme::artwork_vertical_height_pct() - 0.10).abs() < 1e-6);
        theme::set_artwork_vertical_height_pct(0.99);
        assert!((theme::artwork_vertical_height_pct() - 0.80).abs() < 1e-6);
        reset_atomics();
    }

    #[test]
    fn auto_vertical_fallback_threshold_tracks_user_max_pct() {
        let _g = lock_atomics();
        reset_atomics();
        // 766 × 1370 at default 0.40 → height × pct = 548 < inset width
        // (edge-to-edge L/R, so inset_width = 766), so the resolver hides
        // (letterbox guard).
        assert!(resolve_artwork_layout(&cfg(766.0, 1370.0, true)).is_none());
        // Bumping the user pct to 0.70 → height × pct = 959 ≥ inset 766, so
        // the vertical candidate now fills the inset and the panel shows.
        theme::set_artwork_auto_max_pct(0.70);
        let l = resolve_artwork_layout(&cfg(766.0, 1370.0, true)).expect("should show");
        assert_eq!(l.orientation, ArtworkOrientation::Vertical);
        assert!((l.extent - 766.0).abs() < 1e-3);
        reset_atomics();
    }
}
