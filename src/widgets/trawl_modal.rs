//! Trawl mix-builder modal — state, messages, and the row model.
//!
//! The modal is the *editor* for the persistent [`TrawlCrate`] on `Nokkvi`
//! (`trawl.mix`): a whole-library seed search on top (Harbour's search
//! machinery: immediate fire, [`SEARCH_MIN_CHARS`] gate, generation
//! stale-drop) and the crate tray below (chips, blend, min-length, CTAs).
//! Opened from the Harbour "Trawl" row; `Some` on `Nokkvi.trawl.modal` =
//! open. The view lives in this module too (mounted by
//! `wrap_with_global_overlays`, modeled on `default_playlist_picker`).
//!
//! Like Harbour, render and activation both derive rows from ONE builder —
//! [`build_trawl_rows`] — so a centered index always resolves to the row the
//! user sees.

use iced::Widget as _;
use nokkvi_data::{
    types::{
        genre::GenreRef,
        library_search::LibrarySearchResults,
        trawl::{TrawlCrate, TrawlSeed},
    },
    utils::noun::Noun,
};

use crate::{views::harbour::SEARCH_MIN_CHARS, widgets::slot_list_view::SlotListView};

/// `text_input` id for the modal's search field (focused on open).
pub(crate) const TRAWL_SEARCH_INPUT_ID: &str = "trawl_modal_search";

/// Scrollable id for the horizontal chip strip — the tray's wheel
/// `mouse_area` routes deltas here via the `scroll_by` widget operation.
pub(crate) fn chips_scrollable_id() -> iced::advanced::widget::Id {
    iced::advanced::widget::Id::new("trawl_chips_strip")
}

/// Keyboard focus targets in the crate tray's controls row.
///
/// `ALL`'s order MUST match the controls row in [`render_tray`] (blend pills,
/// then the four filter pick_lists) — Shift+Tab walks this array, so a
/// reordered row needs a matching reorder here. The tray's Clear / Add to
/// Queue / Play Mix buttons (in the actions row below the controls) are
/// deliberately NOT in the ring: Enter and Ctrl+Enter already cover the
/// CTAs, and Clear stays mouse-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrawlTrayControl {
    Blend,
    MinLength,
    MaxLength,
    Rating,
    MaxTracks,
}

impl TrawlTrayControl {
    /// Render order of the controls row (see the type-level doc).
    pub const ALL: [TrawlTrayControl; 5] = [
        TrawlTrayControl::Blend,
        TrawlTrayControl::MinLength,
        TrawlTrayControl::MaxLength,
        TrawlTrayControl::Rating,
        TrawlTrayControl::MaxTracks,
    ];
}

/// One Shift+Tab / Shift+Backspace step around the tray-focus ring.
///
/// The ring has six positions — `None` at index 0 followed by the five
/// controls — and wraps in both directions: `None → Blend → … → MaxTracks →
/// None`. Including the off position matters because Escape is pinned to
/// close-the-modal, so the ring itself must contain the non-destructive
/// exit. Expressed as one wrapping index step so there is no second
/// hand-rolled stepper to keep aligned with `cycle_wrapping`.
pub(crate) fn cycle_tray_cursor(
    current: Option<TrawlTrayControl>,
    forward: bool,
) -> Option<TrawlTrayControl> {
    let all = &TrawlTrayControl::ALL;
    let ring_len = all.len() + 1;
    let idx = current.map_or(0, |c| all.iter().position(|x| *x == c).unwrap_or(0) + 1);
    let next = if forward {
        (idx + 1) % ring_len
    } else {
        (idx + ring_len - 1) % ring_len
    };
    if next == 0 { None } else { Some(all[next - 1]) }
}

/// Modal editor state. The crate itself lives on `Nokkvi.trawl.mix` and
/// survives closing the modal; only search + viewport state lives here. The
/// search stale-drop generation lives on `Nokkvi.trawl.search_generation`
/// (root-owned so it survives close/reopen — a fresh modal must not re-mint
/// a generation an in-flight fan-out already captured).
#[derive(Debug, Default)]
pub struct TrawlModalState {
    pub search_query: String,
    /// Whether the search `text_input` holds keyboard focus. Set on open and
    /// on typing; cleared when Tab (SlotListDown) exits the field — the
    /// regular views' "Tab doubles as exit-search" rule.
    pub search_input_focused: bool,
    /// `None` = nothing fetched yet (idle or in flight); `Some` = last landed
    /// fan-out for the current generation.
    pub search_results: Option<LibrarySearchResults>,
    pub search_loading: bool,
    pub slot_list: SlotListView,
    /// Keyboard cursor over the tray's controls row (`None` = no tray focus).
    /// Stepped by Shift+Tab / Shift+Backspace (`handle_trawl_tray_focus_move`),
    /// read by Left/Right value cycling and by `render_tray`'s focus ring.
    /// Cleared by `/` (FocusSearch) and by typing (SearchChanged) — the ring
    /// must never show while the search field owns the arrow keys — and reset
    /// on every reopen (Open rebuilds this state). Known limitation: a mouse
    /// click INTO the search field reaches no handler (iced sends no focus
    /// events), so a lit ring can linger with the arrows captured until the
    /// next keystroke — `/` or typing heals it.
    pub tray_cursor: Option<TrawlTrayControl>,
}

#[derive(Debug, Clone)]
pub enum TrawlModalMessage {
    Open,
    Close,
    SearchChanged(String),
    /// The whole-library search fan-out completed for a keystroke.
    SearchLoaded {
        generation: u64,
        result: Result<Box<LibrarySearchResults>, String>,
    },
    SlotListUp,
    SlotListDown,
    SlotListSetOffset(usize),
    /// Click on a result row (index into [`build_trawl_rows`] output).
    ClickRow(usize),
    /// Enter — toggle the centered result in/out of the crate.
    ActivateCenter,
    /// Remove the chip at this crate index.
    RemoveSeed(usize),
    IncWeight(usize),
    DecWeight(usize),
    SetBlend(nokkvi_data::types::trawl::TrawlBlend),
    SetMinLength(nokkvi_data::types::trawl::TrawlMinLength),
    SetMaxLength(nokkvi_data::types::trawl::TrawlMaxLength),
    SetRating(nokkvi_data::types::trawl::TrawlRatingFilter),
    SetMaxTracks(nokkvi_data::types::trawl::TrawlMaxTracks),
    ClearCrate,
    /// Ctrl+Enter / the Play Mix CTA.
    PlayMix,
    /// The mix is playing (the play's failure toasts through the builder).
    PlayMixPlayed,
    AddMixToQueue,
    AddMixCompleted(Result<usize, String>),
    /// Shift+P / the Save as Playlist CTA — resolve the mix, then hand the
    /// song ids to the name dialog (M7).
    SaveAsPlaylist,
    /// The save-flow resolve settled: close the modal and open the name
    /// dialog on Ok, keep the modal (with a toast) on Err.
    SaveResolveCompleted(Result<Vec<String>, String>),
    /// Wheel over the chips tray — scrolls the horizontal chip strip.
    ChipsScrolled(f32),
}

/// One row of the modal's results list.
///
/// Headers are passive dividers (no caret, no count, no toggle — deliberately
/// NOT Harbour's interactive section-header vocabulary, so a lookalike header
/// that no-ops doesn't read as broken).
#[derive(Debug)]
pub(crate) enum TrawlRow {
    /// Passive group divider ("Artists", "Albums", …).
    Header(&'static str),
    /// A search hit, carrying the ready-made seed (labels captured here) and
    /// whether its identity is already in the crate.
    Result {
        seed: TrawlSeed,
        /// 80px-mini cache key: album id for albums/songs, artist id for
        /// artists (the artist-mini path), `None` for genres/playlists
        /// (type-glyph thumb in the modal — no quad fan-out here).
        art_album_id: Option<String>,
        in_crate: bool,
    },
    /// Centered helper text (keep typing / searching / no matches / idle).
    Hint(String),
}

/// Single source of the modal's row order — both `view()` and the update
/// handler derive rows through here, so a centered index resolves to the row
/// the user sees (the Harbour row-order lesson).
pub(crate) fn build_trawl_rows(state: &TrawlModalState, mix: &TrawlCrate) -> Vec<TrawlRow> {
    let mut rows = Vec::new();
    let query = state.search_query.trim();

    if query.is_empty() {
        rows.push(TrawlRow::Hint(
            "Search your library to fill the crate — artists, albums, songs, genres and \
             playlists all work as seeds."
                .to_string(),
        ));
        return rows;
    }
    if query.chars().count() < SEARCH_MIN_CHARS {
        rows.push(TrawlRow::Hint(
            "Keep typing to search your library…".to_string(),
        ));
        return rows;
    }
    let Some(results) = &state.search_results else {
        rows.push(TrawlRow::Hint(if state.search_loading {
            "Searching…".to_string()
        } else {
            "Search failed — edit the query to retry.".to_string()
        }));
        return rows;
    };
    if results.is_empty() {
        rows.push(TrawlRow::Hint("No matches.".to_string()));
        return rows;
    }

    let push_result = |rows: &mut Vec<TrawlRow>, seed: TrawlSeed, art_album_id: Option<String>| {
        let in_crate = mix.contains(&seed.item);
        rows.push(TrawlRow::Result {
            seed,
            art_album_id,
            in_crate,
        });
    };

    if !results.artists.is_empty() {
        rows.push(TrawlRow::Header("Artists"));
        for a in &results.artists {
            push_result(
                &mut rows,
                TrawlSeed::from_artist(a.id.clone(), a.name.clone()),
                // Artist images live in `album_art` keyed by the artist id —
                // the same single-mini path Harbour's search rows use.
                Some(a.id.clone()),
            );
        }
    }
    if !results.albums.is_empty() {
        rows.push(TrawlRow::Header("Albums"));
        for a in &results.albums {
            let sublabel = a
                .artist
                .clone()
                .or_else(|| a.album_artist.clone())
                .unwrap_or_default();
            push_result(
                &mut rows,
                TrawlSeed::from_album(a.id.clone(), a.name.clone(), sublabel),
                Some(a.id.clone()),
            );
        }
    }
    if !results.songs.is_empty() {
        rows.push(TrawlRow::Header("Songs"));
        for s in &results.songs {
            // The song's album cover, or its own under Track Artwork.
            let art = crate::views::song_cover_key(s).map(str::to_owned);
            push_result(&mut rows, TrawlSeed::from_song(s.clone()), art);
        }
    }
    if !results.genres.is_empty() {
        rows.push(TrawlRow::Header("Genres"));
        for g in &results.genres {
            push_result(
                &mut rows,
                TrawlSeed::from_genre(GenreRef::from(g), g.album_count),
                None,
            );
        }
    }
    if !results.playlists.is_empty() {
        rows.push(TrawlRow::Header("Playlists"));
        for p in &results.playlists {
            push_result(
                &mut rows,
                TrawlSeed::from_playlist(p.id.clone(), p.name.clone(), p.song_count),
                None,
            );
        }
    }

    rows
}

// ─────────────────────────────────────────────────────────────────────────────
// View
// ─────────────────────────────────────────────────────────────────────────────

use std::collections::HashMap;

use iced::{
    Alignment, Border, Length, Padding,
    font::Weight,
    widget::{Space, button, column, container, image, mouse_area, pick_list, row, svg, text},
};
use nokkvi_data::types::trawl::{
    TRAWL_WEIGHT_MAX, TRAWL_WEIGHT_MIN, TrawlBlend, TrawlMaxLength, TrawlMaxTracks, TrawlMinLength,
    TrawlRatingFilter,
};

use crate::{
    embedded_svg, theme,
    widgets::{
        pill_segmented_button, slot_list,
        text_measure::{TextFace, text_width},
    },
};

/// Modal chrome heights (local, like the picker's — not sizes.rs constants).
const TITLE_BAR_HEIGHT: f32 = 38.0;
const SEARCH_BAR_HEIGHT: f32 = 40.0;
/// The crate tray is a FIXED-height band so `with_dynamic_slots` sees a
/// stable chrome height — the visible slot count must not jump when the
/// first seed lands (empty-crate hint swaps CONTENT, never height).
///
/// This is its height with one line of controls and one of actions. A panel
/// too narrow for those gets a taller band ([`TrayLines`]), which follows the
/// panel's width and never the crate.
const TRAY_HEIGHT: f32 = 142.0;
/// What each further line of pickers or buttons adds to the tray.
const TRAY_EXTRA_LINE: f32 = 36.0;
/// What the blend hint adds on a line of its own.
const TRAY_HINT_LINE: f32 = 21.0;
/// Between two lines of the tray.
const TRAY_LINE_GAP: f32 = 6.0;
/// Between two controls, and between two buttons, on a line.
const TRAY_GAP: f32 = 8.0;
/// The tray's inset from the panel, each side.
const TRAY_INSET: f32 = 12.0;
/// The constant ring lane around the blend pills ([`render_tray`]).
const PILL_RING_LANE: f32 = 3.0;
const TRAY_PICKER_TEXT: f32 = 12.0;
const TRAY_PICKER_PAD_X: f32 = 8.0;
/// Least room between the panel and the window's edge, each side.
const PANEL_MARGIN: f32 = 12.0;
/// Chip band inside the tray (chips scroll horizontally within it).
const CHIP_BAND_HEIGHT: f32 = 46.0;

/// The tray's items, measured in the fonts they are drawn in.
struct TrayWidths {
    /// The blend pills, then the four pickers, in the order of
    /// [`TrawlTrayControl::ALL`]. The pills' ring lane counts on the right
    /// only: on the left it hangs into the inset.
    controls: [f32; 5],
    /// The widest blend hint, so that picking another blend moves nothing.
    hint: f32,
    /// Clear, Save as Playlist, Add to Queue, Play Mix.
    buttons: [f32; 4],
}

impl TrayWidths {
    fn measure() -> Self {
        let ui = |size| TextFace::new(size, theme::ui_font());
        let picker = |labels: &mut dyn Iterator<Item = &'static str>| {
            // A `pick_list` is its widest option, its arrow (one text size)
            // and its padding, once more on the left.
            labels
                .map(|label| text_width(label, ui(TRAY_PICKER_TEXT)))
                .fold(0.0, f32::max)
                + TRAY_PICKER_TEXT
                + 3.0 * TRAY_PICKER_PAD_X
        };
        let (chip_pad, chip_gap) = if theme::is_rounded_mode() {
            (28.0, 4.0)
        } else {
            (24.0, 0.0)
        };
        let chip_face = TextFace::new(12.0, theme::weighted_ui_font(Weight::Medium));
        let pills = TrawlBlend::ALL
            .iter()
            .map(|blend| text_width(&blend.label().to_uppercase(), chip_face) + chip_pad)
            .sum::<f32>()
            + chip_gap * (TrawlBlend::ALL.len() - 1) as f32
            + PILL_RING_LANE;
        Self {
            controls: [
                pills,
                picker(&mut TrawlMinLength::ALL.iter().map(|m| m.label())),
                picker(&mut TrawlMaxLength::ALL.iter().map(|m| m.label())),
                picker(&mut TrawlRatingFilter::ALL.iter().map(|m| m.label())),
                picker(&mut TrawlMaxTracks::ALL.iter().map(|m| m.label())),
            ],
            hint: TrawlBlend::ALL
                .iter()
                .map(|blend| text_width(blend.hint(), ui(11.0)))
                .fold(0.0, f32::max),
            buttons: [
                text_width("Clear", ui(12.0)) + 16.0,
                text_width("Save as Playlist", ui(13.0)) + 28.0,
                text_width("Add to Queue", ui(13.0)) + 28.0,
                text_width(
                    "Play Mix",
                    TextFace::new(13.0, theme::weighted_ui_font(Weight::Bold)),
                ) + 32.0,
            ],
        }
    }

    /// The tray's width with everything on one line of controls and one of
    /// actions.
    fn one_line_each(&self) -> f32 {
        let line = |widths: &[f32]| {
            widths.iter().sum::<f32>() + TRAY_GAP * widths.len().saturating_sub(1) as f32
        };
        let controls = line(&self.controls);
        let actions = self.hint + TRAY_GAP + line(&self.buttons);
        controls.max(actions) + 2.0 * TRAY_INSET
    }

    /// The panel's width: its share of the window, or more of it where the
    /// tray's lines need that.
    fn panel_width(&self, window_width: f32) -> f32 {
        let needs = self.one_line_each() + 2.0 * theme::MODAL_PANEL_PADDING;
        (window_width * 5.0 / 7.0)
            .max(needs.min(window_width - 2.0 * PANEL_MARGIN))
            .max(0.0)
    }

    /// The tray's lines in a panel `panel_width` wide.
    fn lines(&self, panel_width: f32) -> TrayLines {
        let room = panel_width - 2.0 * (theme::MODAL_PANEL_PADDING + TRAY_INSET);
        let buttons = lines_of(&self.buttons, room);
        TrayLines {
            controls: lines_of(&self.controls, room),
            hint_alone: buttons.len() > 1
                || self.hint
                    + self
                        .buttons
                        .iter()
                        .map(|width| TRAY_GAP + width)
                        .sum::<f32>()
                    > room,
            buttons,
        }
    }
}

/// How the tray's controls and actions break into lines: a number of items for
/// each line, in order.
#[derive(Debug, PartialEq, Eq)]
struct TrayLines {
    controls: Vec<usize>,
    /// The blend hint has a line of its own above the buttons.
    hint_alone: bool,
    buttons: Vec<usize>,
}

impl TrayLines {
    /// What these lines add to [`TRAY_HEIGHT`].
    fn extra_height(&self) -> f32 {
        let further = (self.controls.len() - 1) + (self.buttons.len() - 1);
        let hint = if self.hint_alone { TRAY_HINT_LINE } else { 0.0 };
        TRAY_EXTRA_LINE * further as f32 + hint
    }
}

/// `widths` laid in order into lines `room` wide, each holding all it can and
/// at least one.
fn lines_of(widths: &[f32], room: f32) -> Vec<usize> {
    let mut lines = vec![0];
    let mut used = 0.0;
    for &width in widths {
        let last = lines.len() - 1;
        if lines[last] > 0 && used + TRAY_GAP + width > room {
            lines.push(1);
            used = width;
        } else {
            used += width + if lines[last] > 0 { TRAY_GAP } else { 0.0 };
            lines[last] += 1;
        }
    }
    lines
}

/// Entity glyph stems — the nav bar's own vocabulary, reused per seed type.
fn seed_type_icon(item: &nokkvi_data::types::batch::BatchItem) -> &'static str {
    use nokkvi_data::types::batch::BatchItem;
    match item {
        BatchItem::Song(_) => "assets/icons/music-2.svg",
        BatchItem::Album(_) => "assets/icons/disc-3.svg",
        BatchItem::Artist(_) => "assets/icons/mic.svg",
        BatchItem::Genre(_) => "assets/icons/tags.svg",
        BatchItem::Playlist(_) => "assets/icons/list-music.svg",
    }
}

/// Per-type chip tint (theme-role colors, readable in every palette).
fn seed_type_tint(item: &nokkvi_data::types::batch::BatchItem) -> iced::Color {
    use nokkvi_data::types::batch::BatchItem;
    match item {
        BatchItem::Song(_) => theme::fg1(),
        BatchItem::Album(_) => theme::warning(),
        BatchItem::Artist(_) => theme::accent_bright(),
        BatchItem::Genre(_) => theme::danger(),
        BatchItem::Playlist(_) => theme::success(),
    }
}

/// The full Trawl modal overlay. Mounted by `wrap_with_global_overlays`;
/// chrome mirrors the picker shell (`picker_modal::picker_modal`: shared
/// `modal_frame_style` + `modal_scaffold`, wheel → list nav) with the crate
/// tray as an extra fixed band above the panel's bottom edge.
pub(crate) fn trawl_modal_overlay<'a>(
    state: &'a TrawlModalState,
    mix: &'a TrawlCrate,
    window: iced::Size,
    album_art: &'a HashMap<String, image::Handle>,
) -> iced::Element<'a, TrawlModalMessage> {
    let widths = TrayWidths::measure();
    let panel_width = widths.panel_width(window.width);
    let lines = widths.lines(panel_width);
    // The tray's further lines come on top, so the results keep their room.
    let tray_extra = lines.extra_height();
    let tray_height = TRAY_HEIGHT + tray_extra;
    let modal_height = ((window.height * 0.70).max(320.0) + tray_extra)
        .min((window.height - 2.0 * PANEL_MARGIN).max(320.0));
    // Chrome = fixed bands + the panel's own padding top and bottom, so the
    // slot budget matches the Fill area main_area really gets.
    let modal_chrome =
        TITLE_BAR_HEIGHT + SEARCH_BAR_HEIGHT + tray_height + 2.0 * theme::MODAL_PANEL_PADDING;

    // ── Title bar ──
    let dim_color = theme::fg4();
    let label_size = 13.0;

    let close_btn = button(
        embedded_svg::svg_widget("assets/icons/x.svg")
            .width(Length::Fixed(label_size))
            .height(Length::Fixed(label_size))
            .style(move |_theme, _status| svg::Style {
                color: Some(dim_color),
            }),
    )
    .on_press(TrawlModalMessage::Close)
    .style(theme::transparent_button_style)
    .padding(Padding::new(2.0));

    let seed_count: iced::Element<'a, TrawlModalMessage> = if mix.is_empty() {
        Space::new().width(Length::Shrink).boxed()
    } else {
        let n = mix.len();
        text(Noun::SEED.count(n))
            .size(11.0)
            .font(theme::ui_font())
            .color(theme::fg3())
            .boxed()
    };

    let title_row = row![
        Space::new().width(Length::Fixed(12.0)),
        embedded_svg::svg_widget("assets/icons/anchor.svg")
            .width(Length::Fixed(14.0))
            .height(Length::Fixed(14.0))
            .style(|_theme, _status| svg::Style {
                color: Some(theme::accent()),
            }),
        Space::new().width(Length::Fixed(6.0)),
        text("Trawl")
            .size(label_size)
            .font(theme::weighted_ui_font(Weight::Bold))
            .color(theme::fg0()),
        Space::new().width(Length::Fixed(8.0)),
        seed_count,
        Space::new().width(Length::Fill),
        close_btn,
        Space::new().width(Length::Fixed(12.0)),
    ]
    .align_y(Alignment::Center)
    .height(Length::Fixed(TITLE_BAR_HEIGHT));
    let title_bar = container(title_row).width(Length::Fill);

    // ── Search bar ──
    let search_input = crate::widgets::search_bar::search_bar(
        &state.search_query,
        "Search the whole library...",
        TRAWL_SEARCH_INPUT_ID,
        TrawlModalMessage::SearchChanged,
        Some(theme::settings_search_input_style),
    );
    let search_bar = container(search_input)
        .width(Length::Fill)
        .height(Length::Fixed(SEARCH_BAR_HEIGHT))
        .padding(Padding::new(4.0).left(12.0).right(12.0));

    // ── Results (slot list) or centered hint ──
    let rows = build_trawl_rows(state, mix);
    let hint_only = matches!(rows.as_slice(), [TrawlRow::Hint(_)]);
    let main_area: iced::Element<'a, TrawlModalMessage> = if hint_only {
        let TrawlRow::Hint(msg) = &rows[0] else {
            unreachable!("hint_only guarantees a Hint row");
        };
        container(
            text(msg.clone())
                .size(14)
                .font(theme::ui_font())
                .color(theme::fg4())
                .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .center(Length::Fill)
        .padding(Padding::new(0.0).left(32.0).right(32.0))
        .boxed()
    } else {
        let config = slot_list::SlotListConfig::with_dynamic_slots(modal_height, modal_chrome)
            .without_cards();
        let total = rows.len();
        slot_list::slot_list_view_with_scroll(
            &state.slot_list,
            &rows,
            &config,
            TrawlModalMessage::SlotListUp,
            TrawlModalMessage::SlotListDown,
            move |f| TrawlModalMessage::SlotListSetOffset((f * total as f32) as usize),
            None,
            move |row, ctx| {
                render_trawl_slot(
                    row,
                    ctx.item_index,
                    ctx.is_center,
                    ctx.row_height,
                    album_art,
                )
            },
        )
    };

    // ── Crate tray ──
    let tray = render_tray(mix, state.tray_cursor, &lines);

    let modal_panel = container(
        column![title_bar, search_bar, main_area, tray]
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fixed(panel_width))
    .height(Length::Fixed(modal_height))
    .clip(true)
    .padding(Padding::new(theme::MODAL_PANEL_PADDING))
    .style(theme::modal_frame_style);

    // The panel alone: with spacers in a row beside it, the scaffold's
    // `opaque` covered them too and a click there did not close Trawl.
    let scaffold = theme::modal_scaffold(
        modal_panel.boxed(),
        TrawlModalMessage::Close,
        theme::MODAL_BACKDROP_ALPHA,
    );

    // Wheel over the backdrop / results = list nav. The chips band mounts its
    // own inner mouse_area which captures first, so wheel-over-tray scrolls
    // the chip strip instead (`opaque` captures presses, not scrolls).
    mouse_area(scaffold)
        .on_scroll(|delta| {
            let (iced::mouse::ScrollDelta::Lines { y, .. }
            | iced::mouse::ScrollDelta::Pixels { y, .. }) = delta;
            if y > 0.0 {
                TrawlModalMessage::SlotListUp
            } else {
                TrawlModalMessage::SlotListDown
            }
        })
        .boxed()
}

/// One results row: passive group divider, seed hit, or centered hint.
fn render_trawl_slot<'a>(
    row_model: &TrawlRow,
    item_index: usize,
    is_center: bool,
    row_height: f32,
    album_art: &HashMap<String, image::Handle>,
) -> iced::Element<'a, TrawlModalMessage> {
    match row_model {
        TrawlRow::Header(title) => {
            // Passive divider — dim uppercase label, no caret, no count, no
            // fill: deliberately NOT Harbour's interactive header vocabulary.
            container(
                text(title.to_uppercase())
                    .size(11.0)
                    .color(theme::fg3())
                    .font(theme::weighted_ui_font(Weight::Bold)),
            )
            .width(Length::Fill)
            .height(Length::Fixed(row_height))
            .align_y(Alignment::End)
            .padding(Padding::new(0.0).left(12.0).bottom(6.0))
            .boxed()
        }
        TrawlRow::Hint(msg) => container(
            text(msg.clone())
                .size(14)
                .font(theme::ui_font())
                .color(theme::fg4()),
        )
        .width(Length::Fill)
        .height(Length::Fixed(row_height))
        .center(Length::Fill)
        .boxed(),
        TrawlRow::Result {
            seed,
            art_album_id,
            in_crate,
        } => {
            let label_color = if is_center {
                theme::fg0()
            } else {
                theme::fg2()
            };
            let subtitle_color = if is_center {
                theme::fg2()
            } else {
                theme::fg3()
            };
            let weight = if is_center {
                Weight::Bold
            } else {
                Weight::Medium
            };
            let art_size = (row_height - 16.0).max(32.0);

            let art_handle = art_album_id.as_ref().and_then(|id| album_art.get(id));
            let thumbnail: iced::Element<'a, TrawlModalMessage> = match art_handle {
                Some(handle) => container(
                    image(handle.clone())
                        .content_fit(iced::ContentFit::Cover)
                        .width(Length::Fill)
                        .height(Length::Fill),
                )
                .width(Length::Fixed(art_size))
                .height(Length::Fixed(art_size))
                .clip(true)
                .style(move |_theme: &iced::Theme| container::Style {
                    background: Some(theme::bg2().into()),
                    border: Border {
                        radius: theme::ui_border_radius(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .boxed(),
                None => {
                    let tint = seed_type_tint(&seed.item);
                    container(
                        embedded_svg::svg_widget(seed_type_icon(&seed.item))
                            .width(Length::Fixed(art_size * 0.5))
                            .height(Length::Fixed(art_size * 0.5))
                            .style(move |_theme, _status| svg::Style { color: Some(tint) }),
                    )
                    .width(Length::Fixed(art_size))
                    .height(Length::Fixed(art_size))
                    .center(Length::Fixed(art_size))
                    .style(move |_theme: &iced::Theme| container::Style {
                        background: Some(theme::bg2().into()),
                        border: Border {
                            radius: theme::ui_border_radius(),
                            ..Default::default()
                        },
                        ..Default::default()
                    })
                    .boxed()
                }
            };

            // Trailing affordance: plus (add) / check (already in the crate).
            let (affordance_icon, affordance_color) = if *in_crate {
                ("assets/icons/check.svg", theme::accent_bright())
            } else {
                ("assets/icons/plus.svg", theme::fg4())
            };
            let affordance = container(
                embedded_svg::svg_widget(affordance_icon)
                    .width(Length::Fixed(15.0))
                    .height(Length::Fixed(15.0))
                    .style(move |_theme, _status| svg::Style {
                        color: Some(affordance_color),
                    }),
            )
            .width(Length::Fixed(26.0))
            .center(Length::Fixed(26.0));

            let text_col = column![
                text(seed.label.clone())
                    .size(14.0)
                    .font(theme::weighted_ui_font(weight))
                    .color(label_color)
                    .wrapping(text::Wrapping::None),
                text(seed.sublabel.clone())
                    .size(11.0)
                    .font(theme::ui_font())
                    .color(subtitle_color)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(2.0);

            let content = row![
                Space::new().width(Length::Fixed(12.0)),
                thumbnail,
                Space::new().width(Length::Fixed(12.0)),
                container(text_col).width(Length::Fill).clip(true),
                affordance,
                Space::new().width(Length::Fixed(12.0)),
            ]
            .align_y(Alignment::Center)
            .height(Length::Fill);

            // Keyboard cursor = the app's border-only selection ring; the
            // mouse hover keeps the shared HoverOverlay wash. Categorically
            // distinct cues, like every main slot list.
            let body = container(content)
                .width(Length::Fill)
                .height(Length::Fixed(row_height))
                .style(move |_theme: &iced::Theme| container::Style {
                    background: None,
                    border: if is_center {
                        Border {
                            color: theme::selection_ring_on(theme::bg0_hard()),
                            width: 2.0,
                            radius: theme::ui_border_radius(),
                        }
                    } else {
                        Border::default()
                    },
                    ..Default::default()
                });

            mouse_area(body)
                .on_press(TrawlModalMessage::ClickRow(item_index))
                .interaction(iced::mouse::Interaction::Pointer)
                .boxed()
        }
    }
}

/// Shared style for the tray's pick_lists (min length, max tracks) — the EQ
/// modal recipe: bg0_hard field, accent_bright border on hover/open. When the
/// tray's keyboard cursor sits on this control, the border swaps to the app's
/// 2px selection ring and WINS over hover/open — the keyboard state must stay
/// legible with the mouse parked on the control. Borders draw inside widget
/// bounds, so the width change costs zero layout.
fn tray_pick_list_style(status: pick_list::Status, focused: bool) -> pick_list::Style {
    let border = if focused {
        tray_focus_ring(theme::ui_border_radius())
    } else {
        iced::Border {
            color: match status {
                pick_list::Status::Active | pick_list::Status::Disabled => theme::bg3(),
                pick_list::Status::Hovered | pick_list::Status::Opened { .. } => {
                    theme::accent_bright()
                }
            },
            width: 1.0,
            radius: theme::ui_border_radius(),
        }
    };
    pick_list::Style {
        text_color: theme::fg1(),
        background: theme::bg0_hard().into(),
        border,
        placeholder_color: theme::fg3(),
        handle_color: theme::fg3(),
    }
}

fn tray_pick_list_menu_style() -> iced::widget::overlay::menu::Style {
    iced::widget::overlay::menu::Style {
        text_color: theme::fg0(),
        background: theme::bg1().into(),
        border: iced::Border {
            color: theme::accent_bright(),
            width: 1.0,
            radius: theme::ui_border_radius(),
        },
        selected_text_color: theme::on_accent_fill(),
        selected_background: theme::accent_fill().into(),
        shadow: iced::Shadow::default(),
    }
}

/// The tray's keyboard-focus ring — ONE definition shared by the pick_list
/// chassis and the pill-row wrapper (only the radius follows the control's
/// own corner shape).
fn tray_focus_ring(radius: iced::border::Radius) -> Border {
    Border {
        color: theme::selection_ring_on(theme::bg0_hard()),
        width: 2.0,
        radius,
    }
}

/// One tray filter pick_list — the shared chrome (font, size, padding, menu,
/// keyboard-focus ring) for the four filters, so the ring wiring cannot
/// silently drift per control (a missed `focused` hookup would be invisible
/// to compile, clippy, and tests alike).
fn tray_picker<'a, T: PartialEq + Clone + 'a>(
    selected: T,
    options: &'a [T],
    label: fn(&T) -> String,
    on_select: fn(T) -> TrawlModalMessage,
    focused: bool,
) -> iced::Element<'a, TrawlModalMessage> {
    let picker = pick_list(Some(selected), options, label)
        .on_select(on_select)
        .font(theme::ui_font())
        .text_size(TRAY_PICKER_TEXT)
        .padding([4.0, TRAY_PICKER_PAD_X])
        .style(move |_theme, status| tray_pick_list_style(status, focused))
        .menu_style(|_theme| tray_pick_list_menu_style());
    crate::widgets::dropdown::Dropdown::new(picker).boxed()
}

/// The fixed-height crate tray: chip band, controls row, hint line.
///
/// `tray_cursor` is the keyboard focus ring over the controls row; every
/// cursor state renders the SAME widget tree with style-closure-only variance
/// (the tray's height feeds the slot-count math — nothing here may change
/// size but with `lines`, which follow the panel's width).
fn render_tray<'a>(
    mix: &'a TrawlCrate,
    tray_cursor: Option<TrawlTrayControl>,
    lines: &TrayLines,
) -> iced::Element<'a, TrawlModalMessage> {
    let empty = mix.is_empty();

    // ── Chip band (fixed height; content swaps, height never does) ──
    let chip_band: iced::Element<'a, TrawlModalMessage> = if empty {
        container(
            text(
                "The crate is empty — add seeds from the search above. Enter adds a seed, \
                 Ctrl+Enter plays the mix, Shift+A queues it, Shift+P saves it as a \
                 playlist. Shift+Tab picks a control below, Left/Right change it.",
            )
            .size(12.0)
            .font(theme::ui_font())
            .color(theme::fg4()),
        )
        .width(Length::Fill)
        .height(Length::Fixed(CHIP_BAND_HEIGHT))
        .align_y(Alignment::Center)
        .padding(Padding::new(0.0).left(4.0))
        .boxed()
    } else {
        let weighted = mix.blend == TrawlBlend::Weighted;
        let mut chips = row![].spacing(6.0).align_y(Alignment::Center);
        for (i, seed) in mix.seeds.iter().enumerate() {
            chips = chips.push(render_chip(i, seed, weighted));
        }
        // Bottom padding gives the 3px rail its own lane under the pills.
        let chips = container(chips).padding(Padding::new(0.0).bottom(5.0));
        let strip = iced::widget::scrollable(chips)
            .direction(iced::widget::scrollable::Direction::Horizontal(
                iced::widget::scrollable::Scrollbar::new()
                    .width(3)
                    .scroller_width(3),
            ))
            .id(chips_scrollable_id())
            .width(Length::Fill)
            .style(theme::settings_scrollable_style);
        // Inner mouse_area: wheel over the tray drives the chip strip, not
        // the results list (inner widgets see the scroll first).
        mouse_area(
            container(strip)
                .width(Length::Fill)
                .height(Length::Fixed(CHIP_BAND_HEIGHT))
                .align_y(Alignment::Center),
        )
        .on_scroll(|delta| {
            let y = match delta {
                iced::mouse::ScrollDelta::Lines { y, .. } => y * 60.0,
                iced::mouse::ScrollDelta::Pixels { y, .. } => y,
            };
            TrawlModalMessage::ChipsScrolled(-y)
        })
        .boxed()
    };

    // ── Controls row ──
    let blend_options: Vec<pill_segmented_button::PillOption> = TrawlBlend::ALL
        .iter()
        .map(|b| pill_segmented_button::PillOption {
            display: b.label().to_string(),
            key: b.label().to_string(),
            on: *b == mix.blend,
        })
        .collect();
    let blend_pills = pill_segmented_button::pill_segmented_button(
        &blend_options,
        pill_segmented_button::PillVariant::Single,
        pill_segmented_button::PillRowParams {
            font_size: 12.0,
            opacity: 1.0,
        },
        |key: String| {
            let blend = TrawlBlend::ALL
                .iter()
                .find(|b| b.label() == key)
                .copied()
                .unwrap_or_default();
            TrawlModalMessage::SetBlend(blend)
        },
    );
    // Keyboard focus ring for the pill row: an ALWAYS-present wrapper whose
    // style alone varies — the widget tree must stay shape-stable across
    // cursor states. The padding is CONSTANT in both states and load-bearing:
    // a container's border paints under its children, and with zero padding
    // the opaque chips would cover the ring entirely (the pick_lists don't
    // have this problem — their ring is the widget's own border).
    let blend_focused = tray_cursor == Some(TrawlTrayControl::Blend);
    let blend_pills = container(blend_pills)
        .padding(Padding::new(PILL_RING_LANE))
        .style(move |_theme: &iced::Theme| container::Style {
            background: None,
            border: if blend_focused {
                tray_focus_ring(theme::ui_radius_pill())
            } else {
                Border::default()
            },
            ..Default::default()
        });

    let min_length_picker = tray_picker(
        mix.min_length,
        &TrawlMinLength::ALL,
        |m| m.label().to_string(),
        TrawlModalMessage::SetMinLength,
        tray_cursor == Some(TrawlTrayControl::MinLength),
    );

    let max_length_picker = tray_picker(
        mix.max_length,
        &TrawlMaxLength::ALL,
        |m| m.label().to_string(),
        TrawlModalMessage::SetMaxLength,
        tray_cursor == Some(TrawlTrayControl::MaxLength),
    );

    let rating_picker = tray_picker(
        mix.rating,
        &TrawlRatingFilter::ALL,
        |m| m.label().to_string(),
        TrawlModalMessage::SetRating,
        tray_cursor == Some(TrawlTrayControl::Rating),
    );

    let max_tracks_picker = tray_picker(
        mix.max_tracks,
        &TrawlMaxTracks::ALL,
        |m| m.label().to_string(),
        TrawlModalMessage::SetMaxTracks,
        tray_cursor == Some(TrawlTrayControl::MaxTracks),
    );

    let clear_btn = {
        let label = text("Clear")
            .size(12.0)
            .font(theme::ui_font())
            .color(theme::fg2());
        let mut btn = button(label)
            .style(theme::transparent_button_style)
            .padding([4, 8]);
        if !empty {
            btn = btn.on_press(TrawlModalMessage::ClearCrate);
        }
        btn
    };

    let save_btn = {
        let mut btn = button(
            text("Save as Playlist")
                .size(13.0)
                .font(theme::ui_font())
                .wrapping(text::Wrapping::None)
                .color(if empty { theme::fg4() } else { theme::fg0() }),
        )
        .padding([5, 14])
        .style(move |_theme: &iced::Theme, _status| button::Style {
            background: Some(theme::bg3().into()),
            text_color: theme::fg0(),
            border: Border {
                color: if empty {
                    theme::bg3()
                } else {
                    theme::accent_bright()
                },
                width: 1.0,
                radius: theme::ui_border_radius(),
            },
            ..Default::default()
        });
        if !empty {
            btn = btn.on_press(TrawlModalMessage::SaveAsPlaylist);
        }
        btn
    };

    let queue_btn = {
        let mut btn = button(
            text("Add to Queue")
                .size(13.0)
                .font(theme::ui_font())
                .wrapping(text::Wrapping::None)
                .color(if empty { theme::fg4() } else { theme::fg0() }),
        )
        .padding([5, 14])
        .style(move |_theme: &iced::Theme, _status| button::Style {
            background: Some(theme::bg3().into()),
            text_color: theme::fg0(),
            border: Border {
                color: if empty {
                    theme::bg3()
                } else {
                    theme::accent_bright()
                },
                width: 1.0,
                radius: theme::ui_border_radius(),
            },
            ..Default::default()
        });
        if !empty {
            btn = btn.on_press(TrawlModalMessage::AddMixToQueue);
        }
        btn
    };

    let play_btn = {
        let mut btn = button(
            text("Play Mix")
                .size(13.0)
                .font(theme::weighted_ui_font(Weight::Bold))
                .wrapping(text::Wrapping::None)
                .color(theme::on_accent_fill()),
        )
        .padding([5, 16])
        .style(move |_theme: &iced::Theme, _status| button::Style {
            background: Some(if empty {
                theme::bg3().into()
            } else {
                theme::accent_fill_calm().into()
            }),
            text_color: if empty {
                theme::fg4()
            } else {
                theme::on_accent_fill()
            },
            border: Border {
                color: if empty {
                    theme::bg3()
                } else {
                    theme::accent_fill()
                },
                width: 1.0,
                radius: theme::ui_radius_sm(),
            },
            ..Default::default()
        });
        if !empty {
            btn = btn.on_press(TrawlModalMessage::PlayMix);
        }
        btn
    };

    // ── Controls: blend + the four filters, on as many lines as the panel
    // needs (buttons live below) ──
    let controls = tray_lines(
        [
            blend_pills.boxed(),
            min_length_picker,
            max_length_picker,
            rating_picker,
            max_tracks_picker,
        ],
        &lines.controls,
        Alignment::Start,
        PILL_RING_LANE,
    );

    // ── Actions: blend hint left, CTAs right (always rendered — height
    // stability; the keyboard facts live in the empty-crate hint) ──
    let hint = text(mix.blend.hint())
        .size(11.0)
        .font(theme::ui_font())
        .wrapping(text::Wrapping::None)
        .color(theme::fg4());
    let buttons = tray_lines(
        [
            clear_btn.boxed(),
            save_btn.boxed(),
            queue_btn.boxed(),
            play_btn.boxed(),
        ],
        &lines.buttons,
        Alignment::End,
        0.0,
    );
    let hint_line: iced::Element<'a, TrawlModalMessage> = if lines.hint_alone {
        column![hint, container(buttons).align_right(Length::Fill)]
            .spacing(TRAY_LINE_GAP)
            .boxed()
    } else {
        row![hint, Space::new().width(Length::Fill), buttons]
            .align_y(Alignment::Center)
            .boxed()
    };

    let rule = container(Space::new().width(Length::Fill).height(Length::Fixed(1.0)))
        .width(Length::Fill)
        .style(move |_theme: &iced::Theme| container::Style {
            background: Some(theme::border().into()),
            ..Default::default()
        });

    // Per-band horizontal insets instead of one shared 12px pad: the pill
    // wrapper's constant 3px ring lane would push the pills off the tray's
    // 12px rail, so the controls row gets a 9px inset (9 + 3 = 12 — the
    // pills stay on the rail and a lit ring draws in the 9..12 lane) while
    // the chip band and actions row keep the full 12px.
    let chip_band = container(chip_band)
        .width(Length::Fill)
        .padding(Padding::new(0.0).left(12.0).right(12.0));
    let controls = container(controls).width(Length::Fill).padding(
        Padding::new(0.0)
            .left(TRAY_INSET - PILL_RING_LANE)
            .right(TRAY_INSET),
    );
    let hint_line = container(hint_line)
        .width(Length::Fill)
        .padding(Padding::new(0.0).left(12.0).right(12.0));

    container(
        column![
            rule,
            container(
                column![chip_band, controls, hint_line]
                    .spacing(6.0)
                    .width(Length::Fill),
            )
            .padding(Padding::new(0.0).top(8.0).bottom(8.0))
        ]
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(TRAY_HEIGHT + lines.extra_height()))
    .boxed()
}

/// `items` in rows of `counts`, in order ([`lines_of`]). Each row after the
/// first starts `indent` further right.
fn tray_lines<'a, const N: usize>(
    items: [iced::Element<'a, TrawlModalMessage>; N],
    counts: &[usize],
    align: Alignment,
    indent: f32,
) -> iced::widget::Column<iced::Element<'a, TrawlModalMessage>> {
    let mut items = items.into_iter();
    let mut lines = iced::widget::Column::new()
        .spacing(TRAY_LINE_GAP)
        .align_x(align);
    for (index, &count) in counts.iter().enumerate() {
        let lead = if index == 0 { 0.0 } else { indent };
        let mut line = iced::widget::Row::new()
            .padding(Padding::ZERO.left(lead))
            .spacing(TRAY_GAP)
            .align_y(Alignment::Center);
        for item in items.by_ref().take(count) {
            line = line.push(item);
        }
        lines = lines.push(line.boxed());
    }
    lines
}

/// One crate chip: type glyph, 2-line label (sublabel disambiguates duplicate
/// names), weight steppers (Weighted blend only), remove button.
fn render_chip<'a>(
    index: usize,
    seed: &'a TrawlSeed,
    weighted: bool,
) -> iced::Element<'a, TrawlModalMessage> {
    let tint = seed_type_tint(&seed.item);
    let glyph = embedded_svg::svg_widget(seed_type_icon(&seed.item))
        .width(Length::Fixed(12.0))
        .height(Length::Fixed(12.0))
        .style(move |_theme, _status| svg::Style { color: Some(tint) });

    let labels = column![
        text(truncate_label(&seed.label, 28))
            .size(12.0)
            .font(theme::weighted_ui_font(Weight::Bold))
            .color(theme::fg0())
            .wrapping(text::Wrapping::None),
        text(truncate_label(&seed.sublabel, 32))
            .size(10.0)
            .font(theme::ui_font())
            .color(theme::fg3())
            .wrapping(text::Wrapping::None),
    ]
    .spacing(1.0);

    let mut chip = row![glyph, labels].spacing(7.0).align_y(Alignment::Center);

    if weighted {
        chip = chip.push(Space::new().width(Length::Fixed(2.0)).boxed());
        chip = chip.push(stepper_button(
            "assets/icons/chevron-left.svg",
            seed.weight > TRAWL_WEIGHT_MIN,
            TrawlModalMessage::DecWeight(index),
        ));
        chip = chip.push(
            text(seed.weight.to_string())
                .size(12.0)
                .font(theme::weighted_ui_font(Weight::Bold))
                .color(theme::fg0())
                .boxed(),
        );
        chip = chip.push(stepper_button(
            "assets/icons/chevron-right.svg",
            seed.weight < TRAWL_WEIGHT_MAX,
            TrawlModalMessage::IncWeight(index),
        ));
    }

    let remove = button(
        embedded_svg::svg_widget("assets/icons/x.svg")
            .width(Length::Fixed(11.0))
            .height(Length::Fixed(11.0))
            .style(move |_theme, _status| svg::Style {
                color: Some(theme::fg4()),
            }),
    )
    .on_press(TrawlModalMessage::RemoveSeed(index))
    .style(theme::transparent_button_style)
    .padding(2.0);
    chip = chip.push(remove.boxed());

    container(chip)
        .padding(Padding::new(5.0).left(10.0).right(6.0))
        .style(move |_theme: &iced::Theme| container::Style {
            background: Some(theme::bg1().into()),
            border: Border {
                color: theme::border(),
                width: 1.0,
                radius: theme::ui_radius_pill(),
            },
            ..Default::default()
        })
        .boxed()
}

/// `‹ n ›` stepper chevron — the settings numeric-row `arrow_button` recipe.
fn stepper_button<'a>(
    icon_path: &'static str,
    enabled: bool,
    on_press: TrawlModalMessage,
) -> iced::Element<'a, TrawlModalMessage> {
    let icon_color = if enabled { theme::fg2() } else { theme::fg4() };
    let icon = embedded_svg::svg_widget(icon_path)
        .width(Length::Fixed(11.0))
        .height(Length::Fixed(11.0))
        .style(move |_theme, _status| svg::Style {
            color: Some(icon_color),
        });

    let body = container(icon)
        .width(Length::Fixed(18.0))
        .height(Length::Fixed(18.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_theme: &iced::Theme| container::Style {
            background: Some(theme::bg0().into()),
            border: Border {
                color: theme::border(),
                width: 1.0,
                radius: theme::ui_radius_pill(),
            },
            ..Default::default()
        });

    let mut btn = button(body)
        .style(theme::transparent_button_style)
        .padding(0);
    if enabled {
        btn = btn.on_press(on_press);
    }
    btn.boxed()
}

/// Character-capped label with an ellipsis: chips and menu rows have no width
/// to spare.
pub(crate) fn truncate_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let head: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

#[cfg(test)]
mod tests {
    use nokkvi_data::types::{
        batch::BatchItem, genre::Genre, library_search::LibrarySearchResults, song::Song,
    };

    use super::*;

    fn data_song(id: &str, title: &str, artist: &str) -> Song {
        Song {
            id: id.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            artist_id: None,
            album: "Album".to_string(),
            album_id: Some(format!("al_{id}")),
            cover_art: None,
            duration: 180,
            track: None,
            disc: None,
            year: None,
            genre: None,
            path: String::new(),
            size: 0,
            bitrate: None,
            starred: false,
            play_count: None,
            bpm: None,
            channels: None,
            comment: None,
            rating: None,
            album_artist: None,
            suffix: None,
            sample_rate: None,
            created_at: None,
            play_date: None,
            compilation: None,
            bit_depth: None,
            updated_at: None,
            replay_gain: None,
            tags: None,
            participants: None,
            original_position: None,
        }
    }

    fn genre(name: &str, albums: u32) -> Genre {
        Genre {
            id: name.to_lowercase(),
            name: name.to_string(),
            album_count: albums,
            song_count: 0,
        }
    }

    fn state_with(query: &str, results: Option<LibrarySearchResults>) -> TrawlModalState {
        TrawlModalState {
            search_query: query.to_string(),
            search_input_focused: false,
            search_results: results,
            search_loading: false,
            slot_list: SlotListView::new(),
            tray_cursor: None,
        }
    }

    fn data_artist(id: &str, name: &str) -> nokkvi_data::types::artist::Artist {
        nokkvi_data::types::artist::Artist {
            stats: Default::default(),
            id: id.to_string(),
            name: name.to_string(),
            album_count: Some(3),
            song_count: Some(30),
            starred: None,
            starred_at: None,
            large_image_url: None,
            medium_image_url: None,
            small_image_url: None,
            play_count: None,
            play_date: None,
            size: None,
            mbz_artist_id: None,
            biography: None,
            similar_artists: None,
            external_url: None,
            external_info_updated_at: None,
            rating: None,
            image: Default::default(),
        }
    }

    fn full_results() -> LibrarySearchResults {
        LibrarySearchResults {
            artists: vec![data_artist("ar1", "Burial")],
            songs: vec![data_song("s1", "Archangel", "Burial")],
            genres: vec![genre("Phonk", 12)],
            ..Default::default()
        }
    }

    fn header_titles(rows: &[TrawlRow]) -> Vec<&'static str> {
        rows.iter()
            .filter_map(|r| match r {
                TrawlRow::Header(t) => Some(*t),
                TrawlRow::Result { .. } | TrawlRow::Hint(_) => None,
            })
            .collect()
    }

    #[test]
    fn empty_query_shows_onboarding_hint() {
        let rows = build_trawl_rows(&state_with("", None), &TrawlCrate::default());
        assert_eq!(rows.len(), 1);
        assert!(matches!(&rows[0], TrawlRow::Hint(t) if t.contains("Search your library")));
    }

    #[test]
    fn one_char_query_shows_keep_typing_hint() {
        let rows = build_trawl_rows(&state_with("a", None), &TrawlCrate::default());
        assert!(matches!(&rows[0], TrawlRow::Hint(t) if t.contains("Keep typing")));
    }

    #[test]
    fn loading_and_no_match_hints() {
        let mut state = state_with("bu", None);
        state.search_loading = true;
        let rows = build_trawl_rows(&state, &TrawlCrate::default());
        assert!(matches!(&rows[0], TrawlRow::Hint(t) if t == "Searching…"));

        let empty = state_with("bu", Some(LibrarySearchResults::default()));
        let rows = build_trawl_rows(&empty, &TrawlCrate::default());
        assert!(matches!(&rows[0], TrawlRow::Hint(t) if t == "No matches."));
    }

    #[test]
    fn groups_render_in_fixed_order_and_empty_groups_are_omitted() {
        let state = state_with("bu", Some(full_results()));
        let rows = build_trawl_rows(&state, &TrawlCrate::default());
        // Albums + Playlists empty → omitted entirely.
        assert_eq!(header_titles(&rows), vec!["Artists", "Songs", "Genres"]);
    }

    #[test]
    fn result_rows_carry_ready_made_seeds_with_labels() {
        let state = state_with("bu", Some(full_results()));
        let rows = build_trawl_rows(&state, &TrawlCrate::default());
        let seeds: Vec<&TrawlSeed> = rows
            .iter()
            .filter_map(|r| match r {
                TrawlRow::Result { seed, .. } => Some(seed),
                TrawlRow::Header(_) | TrawlRow::Hint(_) => None,
            })
            .collect();
        assert_eq!(seeds.len(), 3);
        assert_eq!(seeds[0].label, "Burial");
        assert_eq!(seeds[0].sublabel, "Artist");
        assert_eq!(seeds[1].label, "Archangel");
        assert_eq!(seeds[1].sublabel, "Burial");
        assert_eq!(seeds[2].label, "Phonk");
        assert_eq!(seeds[2].sublabel, "12 albums");
        assert!(matches!(
            seeds[2].item,
            BatchItem::Genre(ref g) if g.id == "phonk" && g.name == "Phonk"
        ));
    }

    #[test]
    fn in_crate_flag_derives_live_from_the_crate() {
        let state = state_with("bu", Some(full_results()));
        let mut mix = TrawlCrate::default();

        let rows = build_trawl_rows(&state, &mix);
        let flags: Vec<bool> = rows
            .iter()
            .filter_map(|r| match r {
                TrawlRow::Result { in_crate, .. } => Some(*in_crate),
                TrawlRow::Header(_) | TrawlRow::Hint(_) => None,
            })
            .collect();
        assert_eq!(flags, vec![false, false, false]);

        // Toggle the genre in; the SAME state re-derives with the flag set —
        // this is the property the crate-as-param design exists for.
        mix.add(TrawlSeed::new(
            BatchItem::Genre(GenreRef::new("phonk", "Phonk")),
            "Phonk",
            "12 albums",
        ));
        let rows = build_trawl_rows(&state, &mix);
        let flags: Vec<bool> = rows
            .iter()
            .filter_map(|r| match r {
                TrawlRow::Result { in_crate, .. } => Some(*in_crate),
                TrawlRow::Header(_) | TrawlRow::Hint(_) => None,
            })
            .collect();
        assert_eq!(flags, vec![false, false, true]);
    }

    #[test]
    fn tray_cursor_ring_walks_all_six_positions_forward_and_back() {
        // Forward: None enters at the first control, exits past the last.
        let mut cursor = None;
        let mut forward_walk = Vec::new();
        for _ in 0..6 {
            cursor = cycle_tray_cursor(cursor, true);
            forward_walk.push(cursor);
        }
        assert_eq!(
            forward_walk,
            vec![
                Some(TrawlTrayControl::Blend),
                Some(TrawlTrayControl::MinLength),
                Some(TrawlTrayControl::MaxLength),
                Some(TrawlTrayControl::Rating),
                Some(TrawlTrayControl::MaxTracks),
                None,
            ],
            "forward ring must visit every control then wrap to None"
        );

        // Backward: None enters at the LAST control, exits past the first.
        assert_eq!(
            cycle_tray_cursor(None, false),
            Some(TrawlTrayControl::MaxTracks)
        );
        assert_eq!(
            cycle_tray_cursor(Some(TrawlTrayControl::Blend), false),
            None,
            "backward from the first control exits the ring"
        );
    }

    #[test]
    fn artist_and_song_rows_carry_art_keys_genres_do_not() {
        let state = state_with("bu", Some(full_results()));
        let rows = build_trawl_rows(&state, &TrawlCrate::default());
        let arts: Vec<Option<String>> = rows
            .iter()
            .filter_map(|r| match r {
                TrawlRow::Result { art_album_id, .. } => Some(art_album_id.clone()),
                TrawlRow::Header(_) | TrawlRow::Hint(_) => None,
            })
            .collect();
        assert_eq!(
            arts[0].as_deref(),
            Some("ar1"),
            "artist mini keyed on artist id"
        );
        assert_eq!(arts[1].as_deref(), Some("al_s1"), "song thumb via album id");
        assert_eq!(arts[2], None, "genre gets the type glyph");
    }

    // ── The tray in a narrow window ──

    #[test]
    fn items_break_into_lines_that_fit() {
        assert_eq!(lines_of(&[100.0, 100.0, 100.0], 316.0), [3]);
        assert_eq!(lines_of(&[100.0, 100.0, 100.0], 315.0), [2, 1]);
        assert_eq!(lines_of(&[100.0, 100.0, 100.0], 207.0), [1, 1, 1]);
        // One too wide for any line still gets its own.
        assert_eq!(lines_of(&[300.0, 50.0], 120.0), [1, 1]);
    }

    #[test]
    fn the_tray_keeps_every_control_inside_the_panel_at_any_width() {
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let widths = TrayWidths::measure();
        for window in (420..=2400).step_by(20) {
            let window = window as f32;
            let panel = widths.panel_width(window);
            assert!(panel <= window, "{window}");
            let room = panel - 2.0 * (theme::MODAL_PANEL_PADDING + TRAY_INSET);
            let lines = widths.lines(panel);
            let fits = |items: &[f32], counts: &[usize], room: f32| {
                let mut items = items.iter();
                counts.iter().all(|&count| {
                    let line = items.by_ref().take(count).sum::<f32>();
                    line + TRAY_GAP * (count - 1) as f32 <= room
                })
            };
            assert!(
                fits(&widths.controls, &lines.controls, room),
                "{window}: {lines:?}"
            );
            assert!(
                fits(&widths.buttons, &lines.buttons, room),
                "{window}: {lines:?}"
            );
            assert!(widths.hint <= room, "{window}");
        }
    }

    #[test]
    fn a_wide_window_keeps_one_line_each_and_the_old_panel() {
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let widths = TrayWidths::measure();
        assert_eq!(widths.panel_width(1400.0), 1000.0);
        assert_eq!(
            widths.lines(1000.0),
            TrayLines {
                controls: vec![5],
                hint_alone: false,
                buttons: vec![4],
            }
        );
        assert_eq!(widths.lines(1000.0).extra_height(), 0.0);
    }

    /// The measured widths are the drawn ones, and the band's height holds
    /// its lines: both are sums made here, away from the widgets.
    #[tokio::test]
    async fn the_tray_is_as_wide_and_as_tall_as_it_is_planned() {
        let renderer = crate::test_helpers::software_renderer().await;
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let widths = TrayWidths::measure();
        let endless = iced::Size::new(4000.0, 4000.0);
        let size = |mut element: iced::Element<'_, TrawlModalMessage>| {
            crate::test_helpers::mount(&renderer, &mut element, endless).size
        };
        let picker = size(tray_picker(
            TrawlRatingFilter::default(),
            &TrawlRatingFilter::ALL,
            |m| m.label().to_string(),
            TrawlModalMessage::SetRating,
            false,
        ));
        assert!(
            (picker.width - widths.controls[3]).abs() <= 1.0,
            "{} drawn, {} planned",
            picker.width,
            widths.controls[3]
        );
        let line = picker.height.max(13.0 * 1.4 + 10.0) + TRAY_LINE_GAP;
        assert!(line <= TRAY_EXTRA_LINE, "a line takes {line}");
    }

    /// A press beside the panel closes Trawl, one on the panel does not.
    #[tokio::test]
    async fn a_press_beside_the_panel_closes_it() {
        let renderer = crate::test_helpers::software_renderer().await;
        let state = state_with("", None);
        let (mix, art) = (TrawlCrate::default(), HashMap::new());
        let window = iced::Size::new(1400.0, 900.0);
        let modal = trawl_modal_overlay(&state, &mix, window, &art);
        let mut hand =
            crate::test_helpers::Hand::new(&renderer, modal, (window.width, window.height));
        let press = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
        for (x, y) in [(20.0, 450.0), (1380.0, 450.0), (700.0, 10.0)] {
            let sent = hand.gesture(&[(press, iced::Point::new(x, y))]);
            assert_eq!(format!("{sent:?}"), "[Close]", "at {x}, {y}");
        }
        assert!(hand.click_on("Trawl").is_empty(), "on the title bar");
    }
}
