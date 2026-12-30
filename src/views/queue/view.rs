//! Queue view — `impl QueuePage { fn view }`.
//!
//! Rendering for the queue page. The per-row song-list composition (columns,
//! drag, context menu) is delegated to the shared `views::song_list_pane`
//! renderer; the per-mode column-visibility helpers and the
//! `BREAKPOINT_HIDE_QUEUE_STARS` constant live there too. Update/state logic
//! lives in `update.rs`; types live in `mod.rs`.

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{Row, Space, column, container, mouse_area, row},
};
use nokkvi_data::{
    types::{
        list_columns::{ListColumn, QueueListColumn},
        name_set::Named as _,
        player_settings::QueueLayout,
    },
    utils::noun::Noun,
};

use super::{
    PlaylistStripZone, QueueContextEntry, QueueMessage, QueuePage, QueueSortMode, QueueToolbarData,
    QueueViewData,
    playlist_menu::{CommandPlaces, CommandState, PlaylistKind, QueueCommand, command_places},
};
use crate::{
    app_message::OpenMenu,
    views::song_list_pane::{SongListPaneParams, SongListRowEvent, SongRowLink, song_list_pane},
    widgets::{
        self,
        checkbox_dropdown::{HeaderMenu, MenuCheck, MenuRows},
        view_header::{HeaderButton, StripWidths, ToolbarRoom, ViewHeaderConfig},
    },
};

/// Edge of the merged toolbar's playlist cover (a 2×2 quad or single cover)
/// in the 24 px Count strip.
const PLAYLIST_COVER_AT_REST: f32 = 16.0;
/// The same on the line the toolbar shares with the navigation's tabs.
const PLAYLIST_COVER_ON_LINE: f32 = 20.0;
/// Edge of the cover in the revealed 50 px toolbar: the search field's height.
const PLAYLIST_COVER_REVEALED: f32 = 32.0;
/// Gap between the cover and the name in the Count strip.
const PLAYLIST_NAME_GAP_AT_REST: f32 = 8.0;
/// Text size of the name in the one-line strips.
const PLAYLIST_NAME_SIZE_AT_REST: f32 = 11.0;
/// Kept free when the name is fitted to the last pixel: the cells are measured
/// one by one and laid out on whole pixels.
const STRIP_FIT_SLACK: f32 = 2.0;
/// Gap between the cover and the name in the revealed toolbar.
const PLAYLIST_NAME_GAP_REVEALED: f32 = 10.0;
/// Widest the playlist name gets before it ellipsizes; a shorter name hugs
/// its text.
const PLAYLIST_NAME_MAX_W: f32 = 240.0;
/// Narrowest the name gets beside the revealed count cell; below it the count
/// cell goes.
const PLAYLIST_NAME_MIN_W: f32 = 120.0;
/// Narrowest the name gets at all; below it the identity shows the cover
/// alone, with the name in its tooltip.
const PLAYLIST_NAME_FLOOR_W: f32 = 96.0;
/// Width the revealed toolbar keeps for the search field when fitting the name.
const PLAYLIST_SEARCH_MIN_W: f32 = 180.0;
/// Side padding of the identity cell: the toolbar's cell padding.
const PLAYLIST_IDENTITY_PAD: f32 = 14.0;
/// Edge of the chevron after the name on the Compact toolbar: the name opens
/// a menu there.
const PLAYLIST_CHEVRON_SIZE: f32 = 10.0;
/// Gap between the name (or the cover alone) and the chevron.
const PLAYLIST_CHEVRON_GAP: f32 = 6.0;
/// Width of the smart-playlist mark and its gap after the name.
const PLAYLIST_SMART_MARK_W: f32 = 18.0;
/// Text size of the detail block's comment. Shared by its render and its
/// measurement in [`playlist_strip_detail`].
const PLAYLIST_COMMENT_SIZE: f32 = 12.0;
/// Right padding of the hover detail block.
const PLAYLIST_STRIP_PAD_X: f32 = 16.0;
/// Top padding of the hover detail block, below its hairline. Shared by its
/// render and its height in [`playlist_strip_detail`].
const PLAYLIST_STRIP_DETAIL_TOP_PAD: f32 = 10.0;
/// Bottom padding of the hover-expanded detail block. Shared by its render and
/// its height in [`playlist_strip_detail`].
const PLAYLIST_STRIP_DETAIL_BOTTOM_PAD: f32 = 12.0;

/// Left edge of the identity's cover: the queue rows' own left padding,
/// so the cover lines up with the row thumbnails' left edge.
const PLAYLIST_COVER_INSET: f32 = crate::widgets::slot_list::SLOT_LIST_SLOT_PADDING;
/// Indent of the identity's detail block: the cover's left edge, so the block
/// starts in line with the cover and the rows' artwork instead of leaving an
/// empty column under the cover.
const PLAYLIST_DETAIL_INDENT: f32 = PLAYLIST_COVER_INSET;

/// How the playlist identity fits the revealed toolbar.
#[derive(Debug, Clone, Copy, PartialEq)]
struct IdentityFit {
    /// The name's widest allowance; `None` shows the cover alone.
    name_w: Option<f32>,
    /// Whether the revealed toolbar keeps its count cell.
    show_count: bool,
}

/// The name's widest allowance in `room` px, capped at
/// [`PLAYLIST_NAME_MAX_W`]; `None` below [`PLAYLIST_NAME_FLOOR_W`].
fn name_allowance(room: f32) -> Option<f32> {
    (room >= PLAYLIST_NAME_FLOOR_W).then(|| room.min(PLAYLIST_NAME_MAX_W))
}

/// Fit the identity's name into `room` px of the revealed toolbar (what
/// its controls and [`PLAYLIST_SEARCH_MIN_W`] of search leave), beside a count
/// cell `count_w` wide: the name shrinks first, then the count cell goes, then
/// the name.
fn identity_fit(room: f32, count_w: f32) -> IdentityFit {
    if room - count_w >= PLAYLIST_NAME_MIN_W {
        IdentityFit {
            name_w: Some((room - count_w).min(PLAYLIST_NAME_MAX_W)),
            show_count: true,
        }
    } else {
        IdentityFit {
            name_w: name_allowance(room),
            show_count: false,
        }
    }
}

/// The name's widest allowance on the Compact toolbar, in the `room` px its
/// other cells leave the name and the count; `None` shows the cover alone.
/// The name shortens first, then the count gives up its duration, then the
/// count goes, then the name. `name` is the whole name's own width: one that
/// is shorter than [`PLAYLIST_NAME_FLOOR_W`] needs no more than that.
/// `open` is the stretch to leave free before the name, as
/// [`ToolbarRoom::open_stretch`] has it: the name gives way for the first, and
/// everything in that order for the second.
///
/// [`ToolbarRoom::open_stretch`]: crate::widgets::view_header::ToolbarRoom::open_stretch
fn compact_name_fit(
    room: f32,
    widths: &StripWidths,
    name: f32,
    (wanted, least): (f32, f32),
) -> Option<f32> {
    let floor = name.min(PLAYLIST_NAME_FLOOR_W);
    [Some(widths.count), widths.count_alone, Some(0.0)]
        .into_iter()
        .flatten()
        .map(|count| room - count - STRIP_FIT_SLACK - least)
        .find(|left| *left >= floor)
        .map(|left| {
            (left - (wanted - least))
                .max(floor)
                .min(PLAYLIST_NAME_MAX_W)
        })
}

/// The name's allowance while the search beside it is in use: the one it has
/// at rest (`at_rest`, from [`compact_name_fit`]), cut where the search would
/// otherwise be left less than it needs. `room` is what the other cells and
/// the search at that width leave the name and the count. The count is kept
/// whole, as the toolbar keeps it beside a search in use; below the floor the
/// cover stands alone.
fn searching_name_fit(
    at_rest: Option<f32>,
    room: f32,
    widths: &StripWidths,
    name: f32,
    (_, least): (f32, f32),
) -> Option<f32> {
    let floor = name.min(PLAYLIST_NAME_FLOOR_W);
    let left = room - widths.count - STRIP_FIT_SLACK - least;
    at_rest
        .filter(|_| left >= floor)
        .map(|allowance| allowance.min(left))
}

/// Width of the whole playlist name as the one-line strips draw it.
fn playlist_name_width(name: &str) -> f32 {
    use crate::widgets::text_measure::{TextFace, text_width};
    let face = TextFace::new(
        PLAYLIST_NAME_SIZE_AT_REST,
        crate::theme::weighted_ui_font(iced::font::Weight::Medium),
    );
    text_width(name, face)
}

/// Width of the revealed toolbar's count cell showing `label`: the label as
/// `view_header` draws it (12 px, Medium), the cell's 14 px side padding, and
/// its divider.
fn count_cell_width(label: &str) -> f32 {
    use crate::widgets::text_measure::{TextFace, text_width};
    let face = TextFace::new(
        12.0,
        crate::theme::weighted_ui_font(iced::font::Weight::Medium),
    );
    text_width(label, face) + 28.0 + 1.0
}

/// Width available to the queue's toolbar and the expanded playlist strip's
/// content — the song-list column. The comment wraps within this width, so
/// sizing the detail block to it (rather than to the full pane) is what keeps
/// the meta row from being clipped.
///
/// The layout reads only the window dimensions, the show-artwork flag, the
/// pane flag and the display-mode atomics, so `slot_list_chrome` / `bleed` are
/// irrelevant here and neutral values are fine.
pub(crate) fn playlist_strip_band_width(inputs: &QueueChromeInputs<'_>) -> f32 {
    use crate::widgets::base_slot_list_layout::{
        ArtworkBleed, BaseSlotListLayoutConfig, list_column_width,
    };
    list_column_width(&BaseSlotListLayoutConfig {
        window_width: inputs.pane_width,
        window_height: inputs.window_height,
        show_artwork_column: inputs.show_artwork,
        slot_list_chrome: 0.0,
        bleed: ArtworkBleed::NONE,
        in_pane: inputs.in_pane,
    })
}

/// Lay out the hover-expanded detail block: clamp the comment to at most
/// `MAX_LINES` rendered lines (appending an ellipsis when it would overflow)
/// and return the display string together with the block height, sized to the
/// (clamped) comment plus the meta row.
///
/// `content_width` is the comment's real rendered width (band width minus the
/// strip padding). Sizing the block to it — and truncating the comment to fit
/// — keeps a long description from pushing the meta row past the container's
/// `clip(true)` and vanishing. Short comments still reserve no dead space, and
/// a description-less playlist (empty or whitespace-only comment) collapses the
/// block to the meta row alone — no reserved comment line at all.
/// The comment is measured in the face it is drawn in
/// ([`PLAYLIST_COMMENT_SIZE`] in `ui_font()`, word-wrapped), so the cut and
/// the height follow the user's font.
fn playlist_strip_detail(comment: &str, content_width: f32) -> (String, f32) {
    use crate::widgets::text_measure::{TextFace, clamp_lines};
    const LINE_H: f32 = 16.0;
    const META_ROW_H: f32 = 20.0;
    const ROW_GAP: f32 = 8.0;
    const PADS: f32 = PLAYLIST_STRIP_DETAIL_TOP_PAD + PLAYLIST_STRIP_DETAIL_BOTTOM_PAD;
    const MAX_LINES: usize = 5;
    // No description (empty or whitespace-only): collapse the phantom comment
    // line + its 8px gap so the meta row rides up flush under the identity row.
    // Fulfils this fn's own "reserve no dead space" contract for the one case —
    // an absent comment — that previously broke it by reserving a blank line.
    // Only the emptiness *decision* is trimmed; a real comment still renders
    // verbatim below.
    if comment.trim().is_empty() {
        return (String::new(), META_ROW_H + PADS);
    }
    let face = TextFace::new(PLAYLIST_COMMENT_SIZE, crate::theme::ui_font());
    let (display, lines) = clamp_lines(comment, face, content_width, MAX_LINES);
    // Each line keeps `LINE_H`, a hair over the drawn line height, so the
    // block never clips the comment's last line.
    #[expect(clippy::cast_precision_loss, reason = "at most MAX_LINES lines")]
    let lines = lines as f32;
    (display, lines * LINE_H + ROW_GAP + META_ROW_H + PADS)
}

/// Width the detail block's comment wraps within: the band minus the block's
/// indent and right padding. Shared by the
/// detail block's render and its height in [`queue_chrome_height`].
pub(crate) fn playlist_strip_comment_width(inputs: &QueueChromeInputs<'_>) -> f32 {
    (playlist_strip_band_width(inputs) - PLAYLIST_DETAIL_INDENT - PLAYLIST_STRIP_PAD_X).max(120.0)
}

/// Every input the queue's slot-list chrome depends on, derived once per read
/// by `Nokkvi::queue_chrome_inputs` and handed to BOTH `QueuePage::view` (via
/// [`QueueViewData::chrome`](super::QueueViewData::chrome)) and
/// `resync_slot_counts`. Deriving any of these a second time is how the stored
/// `slot_count` drifted from the render before.
#[derive(Debug, Clone, Copy)]
pub struct QueueChromeInputs<'a> {
    /// Width the queue renders at: the full content pane, or the split view's
    /// queue pane (`Nokkvi::queue_pane_width`).
    pub pane_width: f32,
    pub window_height: f32,
    /// Auto-hide collapse state, with an open header menu (columns cog or
    /// server sync) holding the toolbar expanded.
    pub toolbar_collapsed: bool,
    /// The active playlist's comment; `None` = no playlist identity in the
    /// toolbar.
    pub playlist_comment: Option<&'a str>,
    /// Whether the identity's detail block shows: hovered past the dwell AND
    /// the toolbar revealed, since the block renders only under the revealed
    /// toolbar.
    pub strip_expanded: bool,
    /// Whether the queue leaves its header out because its toolbar is drawn on
    /// a line outside the page.
    pub header_on_line: bool,
    /// Whether the multi-select column's select-all bar is showing.
    pub select_visible: bool,
    /// Whether the queue draws its artwork panel at all
    /// (`Nokkvi::queue_has_artwork_panel`): only where it fills the content
    /// area. `false` in a pane beside other panes (`in_pane`), where it is
    /// the list alone and a Now Playing, Cover, Lyrics or Visualizer panel
    /// shows the rest.
    pub show_artwork: bool,
    /// Whether the queue's pane is one of a custom layout's
    /// (`PaneBox::in_pane`): Auto's artwork column then never stacks above
    /// the list (`BaseSlotListLayoutConfig::in_pane`).
    pub in_pane: bool,
}

impl QueueChromeInputs<'_> {
    /// The room of the queue's own header; `None` while the queue leaves it
    /// out.
    pub(crate) fn header_room(&self) -> Option<widgets::view_header::ToolbarRoom> {
        (!self.header_on_line).then(|| {
            widgets::view_header::ToolbarRoom::header(
                playlist_strip_band_width(self),
                self.toolbar_collapsed,
            )
        })
    }
}

/// Total slot-list chrome for the queue view, before the vertical artwork:
/// the view header (collapsed or expanded; a playing playlist's identity rides
/// inside it at no extra height) unless its toolbar is on a line outside the
/// page, the identity's detail block and its 1 px
/// hairline while the block shows, then the select-all bar when the
/// multi-select column is on. A new bar stacked above the queue's slot list is
/// counted here.
///
/// `QueuePage::view` feeds this to `BaseSlotListLayoutConfig.slot_list_chrome`.
pub(crate) fn queue_chrome_height(inputs: &QueueChromeInputs<'_>) -> f32 {
    use crate::widgets::{
        slot_list::chrome_height_with_select_header, view_header::HEADER_BOTTOM_SEPARATOR,
    };

    let mut chrome = chrome_height_with_select_header(
        inputs.toolbar_collapsed,
        inputs.header_on_line,
        inputs.select_visible,
    );
    if let Some(comment) = inputs.playlist_comment
        && inputs.strip_expanded
    {
        let width = playlist_strip_comment_width(inputs);
        chrome += HEADER_BOTTOM_SEPARATOR + playlist_strip_detail(comment, width).1;
    }
    chrome
}

/// The effective slot-list chrome (queue chrome + vertical artwork) the queue's
/// [`view`](QueuePage::view) budgets for these inputs: the single input to
/// `with_dynamic_slots`. Shared with `resync_slot_counts` so the stored
/// `slot_count` (which the within-list drag maps slots to items against, and
/// the scrollbar thumb and centered-row reads use) comes from the same formula
/// and inputs as the rendered count. A drift here silently mis-lands picks and
/// drops, so both paths MUST read this one helper.
pub(crate) fn queue_effective_chrome(inputs: &QueueChromeInputs<'_>) -> f32 {
    use crate::widgets::base_slot_list_layout::{
        BaseSlotListLayoutConfig, vertical_artwork_chrome,
    };

    let chrome = queue_chrome_height(inputs);
    // `bleed` and `slot_list_chrome` don't reach the vertical term (see
    // `playlist_strip_band_width`), so the render's bleed is moot here.
    let layout = BaseSlotListLayoutConfig {
        window_width: inputs.pane_width,
        window_height: inputs.window_height,
        show_artwork_column: inputs.show_artwork,
        slot_list_chrome: chrome,
        bleed: crate::widgets::base_slot_list_layout::ArtworkBleed::NONE,
        in_pane: inputs.in_pane,
    };
    chrome + vertical_artwork_chrome(&layout)
}

/// Whether the artwork panel is displaying the now-playing track's cover — the
/// gate for overlaying its lyrics, keyed to what actually RENDERS, not intent.
///
/// Locked (`QueueViewData::cover_locks_to_playing`): the panel shows the
/// playing cover only when it's in the filtered list AND its handle resolved
/// (`playing_art_shown`); during the cold-art window the panel falls back to
/// the centered row, which only reads as the now-playing cover when that row
/// shares the playing ALBUM (identical picture; `None` = no centered row →
/// blank panel, lyrics harmless). Unlocked: the cover follows the centered
/// row, so lyrics show only when the centered row IS the playing track. Pure
/// and regression-pinned.
fn cover_shows_now_playing(
    locked_to_playing: bool,
    playing_in_list: bool,
    playing_art_shown: bool,
    fallback_same_album: Option<bool>,
    centered_is_playing: bool,
) -> bool {
    if locked_to_playing {
        playing_in_list && (playing_art_shown || fallback_same_album.unwrap_or(true))
    } else {
        centered_is_playing
    }
}

/// Format a playlist's total duration for the strip, e.g. `4h 53m` / `47m`.
fn format_strip_duration(secs: f32) -> String {
    let total_mins = (secs / 60.0).round() as u32;
    let (h, m) = (total_mins / 60, total_mins % 60);
    if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

/// The playing playlist's cover edge and the gap after it, in `room`.
fn identity_cover(room: ToolbarRoom) -> (f32, f32) {
    if room.on_line() {
        (PLAYLIST_COVER_ON_LINE, PLAYLIST_NAME_GAP_AT_REST)
    } else if room.collapsed {
        (PLAYLIST_COVER_AT_REST, PLAYLIST_NAME_GAP_AT_REST)
    } else {
        (PLAYLIST_COVER_REVEALED, PLAYLIST_NAME_GAP_REVEALED)
    }
}

/// The playing playlist's cell around its name in `room`: the cover side, the
/// smart mark, the far side's padding (around the chevron on a name with a
/// menu) and the cell's divider. Its narrowest form, which a line keeps before
/// it folds the buttons into "more".
fn identity_chrome(room: ToolbarRoom, smart: bool) -> f32 {
    let (cover_size, name_gap) = identity_cover(room);
    let smart_w = if smart && !room.collapsed {
        PLAYLIST_SMART_MARK_W
    } else {
        0.0
    };
    let far_side = if room.compact {
        PLAYLIST_CHEVRON_GAP + PLAYLIST_CHEVRON_SIZE + PLAYLIST_COVER_INSET
    } else {
        PLAYLIST_IDENTITY_PAD
    };
    PLAYLIST_COVER_INSET + cover_size + name_gap + smart_w + far_side + 1.0
}

/// Wrap a row, or an album's header, in the queue's menu of `entries`, which
/// sends `act`'s message for the one picked.
fn queue_menu<'a>(
    base: Element<'a, QueueMessage>,
    entries: Vec<QueueContextEntry>,
    cm_id: crate::app_message::ContextMenuId,
    menus: crate::widgets::context_menu::RowMenus<'a>,
    act: impl Fn(QueueContextEntry) -> QueueMessage + Clone + 'a,
) -> Element<'a, QueueMessage> {
    use crate::widgets::context_menu::{
        LibraryContextEntry, context_menu, menu_button, menu_separator, offered, with_quick_add,
    };

    let (cm_open, cm_position) = crate::widgets::context_menu::open_state_for(menus.open, &cm_id);
    let entries = with_quick_add(
        offered(entries, menus, |entry| {
            matches!(
                entry,
                QueueContextEntry::Library(LibraryContextEntry::ShowPlays)
            )
        }),
        menus.quick_add,
        |entry| {
            matches!(
                entry,
                QueueContextEntry::Library(LibraryContextEntry::AddToPlaylist)
            )
        },
        QueueContextEntry::Library(LibraryContextEntry::AddToDefaultPlaylist),
    );
    context_menu(
        base,
        entries,
        move |entry, length| match entry {
            QueueContextEntry::Play => menu_button(
                Some("assets/icons/circle-play.svg"),
                "Play",
                act(QueueContextEntry::Play),
            ),
            QueueContextEntry::PlayNext => menu_button(
                Some("assets/icons/list-end.svg"),
                "Play Next",
                act(QueueContextEntry::PlayNext),
            ),
            QueueContextEntry::RemoveFromQueue => menu_button(
                Some("assets/icons/trash-2.svg"),
                "Remove from Queue",
                act(QueueContextEntry::RemoveFromQueue),
            ),
            QueueContextEntry::RemoveDuplicates => menu_button(
                Some("assets/icons/squares-unite.svg"),
                "Remove Duplicates",
                act(QueueContextEntry::RemoveDuplicates),
            ),
            QueueContextEntry::Separator => menu_separator(),
            QueueContextEntry::SaveAsPlaylist => menu_button(
                Some("assets/icons/list-music.svg"),
                "Save Queue as Playlist",
                act(QueueContextEntry::SaveAsPlaylist),
            ),
            QueueContextEntry::OpenBrowsingPanel => menu_button(
                Some("assets/icons/panel-right-open.svg"),
                "Library Browser",
                act(QueueContextEntry::OpenBrowsingPanel),
            ),
            QueueContextEntry::Library(entry) => {
                let act = act.clone();
                crate::widgets::context_menu::library_entry_view(
                    entry,
                    length,
                    menus.quick_add,
                    move |entry| act(QueueContextEntry::Library(entry)),
                )
            }
        },
        cm_open,
        cm_position,
        move |position| match position {
            Some(p) => QueueMessage::SetOpenMenu(Some(crate::app_message::OpenMenu::Context {
                id: cm_id.clone(),
                position: p,
            })),
            None => QueueMessage::SetOpenMenu(None),
        },
    )
    .boxed()
}

impl QueuePage {
    /// Where the toolbar offers the playlist's and the server's commands.
    fn places(data: &QueueToolbarData<'_>) -> CommandPlaces {
        command_places(CommandState {
            compact: data.base.room.compact,
            playlist: data.playlist.as_ref().map(|playlist| {
                if playlist.smart {
                    PlaylistKind::Smart
                } else {
                    PlaylistKind::Tracks
                }
            }),
            server_queue: data.server_queue,
        })
    }

    /// What the toolbar's tools come to on a line, as [`Self::toolbar`] draws
    /// it: whether its buttons fold into "more" beside the playlist's
    /// identity, and how many there are.
    pub(crate) fn toolbar_tools(
        &self,
        data: &QueueToolbarData<'_>,
    ) -> crate::widgets::view_header::LineTools {
        let identity = data.playlist.as_ref().map_or(0.0, |playlist| {
            identity_chrome(data.base.room, playlist.smart)
        });
        crate::widgets::view_header::LineTools::of(&self.toolbar_config(data), identity)
    }

    /// What the view's toolbar ([`Self::toolbar`]) is built from but the
    /// playing playlist's identity: its sort, buttons, search and count, which
    /// the state side also reads (whether a line folds them,
    /// `Nokkvi::line_tools_folded`).
    pub(crate) fn toolbar_config<'a>(
        &'a self,
        data: &QueueToolbarData<'a>,
    ) -> ViewHeaderConfig<'a, QueueSortMode, QueueMessage> {
        // Build ViewHeader using generic component
        const QUEUE_VIEW_OPTIONS: &[QueueSortMode] = &[
            QueueSortMode::Album,
            QueueSortMode::Artist,
            QueueSortMode::Title,
            QueueSortMode::Duration,
            QueueSortMode::Genre,
            QueueSortMode::Rating,
            QueueSortMode::MostPlayed,
            QueueSortMode::Random,
        ];

        // Auto-hide toolbar: collapse to a hairline when enabled and not
        // currently revealed (hover / active search / hotkey window).
        let autohide = crate::theme::is_autohide_toolbar();
        let places = Self::places(data);

        let header_buttons = {
            let mut btns = vec![HeaderButton::SortToggle(QueueMessage::SlotList(
                crate::widgets::SlotListPageMessage::ToggleSortOrder,
            ))];
            if let Some(entry_id) = data.playing_entry {
                btns.push(HeaderButton::CenterOnPlaying(
                    QueueMessage::FocusCurrentPlaying(entry_id, true),
                ));
            }
            btns.push(HeaderButton::Layout(
                data.layout,
                QueueMessage::SetLayout(data.layout.next()),
            ));
            // Trawl door for mouse users — the anchor is the feature's mark.
            btns.push(HeaderButton::Trawl(QueueMessage::OpenTrawl));
            // Server queue sync (OpenSubsonic indexBasedQueue): one neutral
            // "sync" trigger opening a close-on-click action menu with the
            // push / pull directions, wherever the playlist's name menu does
            // not hold them (`command_places`). Push / Pull are consequential
            // full-replaces, so the menu's labeled rows + consequence
            // subtitles make the direction explicit at the moment of choice,
            // vs two near-mirror arrow buttons one misclick apart.
            if !places.sync_menu.is_empty() {
                btns.push(HeaderButton::Menu(HeaderMenu::actions(
                    "assets/icons/arrow-down-up.svg",
                    "Server queue (push / pull)",
                    places
                        .sync_menu
                        .iter()
                        .map(|c| (c.message(), c.icon(), c.label(), c.consequence()))
                        .collect(),
                    |trigger_bounds| OpenMenu::QueueSync { trigger_bounds },
                    QueueMessage::SetOpenMenu,
                    data.sync_at,
                )));
            }
            // The default playlist's pin is gated by a user setting; when on,
            // it sits left of the columns menu.
            if let Some(name) = data.default_playlist_name {
                btns.push(HeaderButton::DefaultPlaylist(
                    name,
                    QueueMessage::OpenDefaultPlaylistPicker,
                ));
            }
            btns.push(HeaderButton::Menu(self.columns_menu(data)));
            btns
        };
        ViewHeaderConfig {
            room: data.base.room,
            current_view: self.queue_sort_mode,
            view_options: QUEUE_VIEW_OPTIONS,
            sort_ascending: self.common.sort_ascending,
            search_query: &self.common.search_query,
            filtered_count: data.base.shown,
            total_count: data.base.total,
            item_type: Noun::SONG,
            counted: crate::widgets::view_header::Counted::Whole,
            search_input_id: crate::views::QUEUE_SEARCH_ID,
            on_view_selected: Box::new(QueueMessage::SortModeSelected),
            show_search: true,
            on_search_change: Box::new(|q| {
                QueueMessage::SlotList(crate::widgets::SlotListPageMessage::SearchQueryChanged(q))
            }),
            // Queue has no refresh button; CenterOnPlaying only when there's a
            // currently-playing track in the queue.
            buttons: header_buttons,
            sort_actions: {
                let list = self.common.slot_list.list();
                let grouped = list.is_some_and(|list| list.viewport().layout().grouped());
                let group = grouped.then_some(("Group Albums", QueueMessage::GroupAlbums));
                let restore = self
                    .order_before_sort
                    .is_some()
                    .then_some(("Restore Order", QueueMessage::RestoreOrder));
                group.into_iter().chain(restore).collect()
            },
            on_roulette: Some(QueueMessage::Roulette),
            on_hover_enter: autohide.then_some({
                QueueMessage::SlotList(crate::widgets::SlotListPageMessage::ToolbarHoverEnter)
            }),
            on_hover_exit: autohide.then_some({
                QueueMessage::SlotList(crate::widgets::SlotListPageMessage::ToolbarHoverExit)
            }),
            on_dropdown_open: autohide.then_some(QueueMessage::SlotList(
                crate::widgets::SlotListPageMessage::ToolbarDropdownToggled(true),
            )),
            on_dropdown_close: autohide.then_some(QueueMessage::SlotList(
                crate::widgets::SlotListPageMessage::ToolbarDropdownToggled(false),
            )),
            total_duration_secs: data.base.duration_secs,
            // Show "Unsorted" until the user applies a queue sort — the queue
            // takes its order from whatever populated it, so the remembered
            // `queue_sort_mode` would otherwise misrepresent the actual order.
            sort_placeholder: (!self.queue_sorted)
                .then_some(crate::widgets::view_header::QUEUE_UNSORTED),
            more: Some(crate::widgets::view_header::MoreMenu::of(
                crate::View::Queue,
                QueueMessage::SetOpenMenu,
                data.base.more_at,
            )),
            library_picker: data
                .base
                .library_picker
                .map(|picker| picker.opening(QueueMessage::SetOpenMenu)),
        }
    }

    /// The view's toolbar, drawn by [`Self::view`] in its header's place: the
    /// sort, the buttons, the search and the count, led by the playing
    /// playlist's identity.
    pub(crate) fn toolbar<'a>(&'a self, data: &QueueToolbarData<'a>) -> Element<'a, QueueMessage> {
        let collapsed = data.base.room.collapsed;
        let compact = data.base.room.compact;
        let places = Self::places(data);
        let header_config = self.toolbar_config(data);
        // Icon cells beside the sort dropdown: the identity's name fits around them.
        let header_cells = header_config.buttons.len();

        // A playing playlist's identity rides in the toolbar: cover + name
        // first, its actions after the count, and its detail block under the
        // revealed toolbar.
        let identity: Option<widgets::view_header::HeaderIdentity<'a, QueueMessage>> =
            if let Some(playlist) = &data.playlist {
                let ctx = playlist.context;
                use iced::widget::svg;

                use crate::widgets::view_header::{
                    HeaderAction, HeaderIdentity, ICON_CELL_WIDTH, SORT_CELL_MIN_WIDTH,
                    count_label, line_folds, line_search_growth, strip_widths, strip_widths_beside,
                };

                let accent = crate::theme::accent();
                let smart = playlist.smart;
                // The Full toolbar's cells for the playlist; on the Compact one
                // they are rows of the menu under its name.
                let actions: Vec<_> = places
                    .cells
                    .iter()
                    .map(|command| HeaderAction {
                        icon: command.icon(),
                        tooltip: command.label(),
                        on_press: command.message(),
                    })
                    .collect();

                // Fit the name beside everything else in the bar; every cell
                // width here includes its 1 px divider.
                let (cover_size, name_gap) = identity_cover(data.base.room);
                let smart_mark = smart && !collapsed;
                let cell_chrome = identity_chrome(data.base.room, smart);
                let band = data.base.room.width;
                let fit = if compact {
                    let widths = strip_widths_beside(&header_config, cell_chrome);
                    let room = band - cell_chrome - widths.cells;
                    let name = playlist_name_width(&ctx.name);
                    let open = data.base.room.open_stretch();
                    // A line folded into "more" has lost the name before
                    // its tools (the name goes first), so the room the fold
                    // frees never brings it back.
                    let at_rest = compact_name_fit(room - data.base.room.lent, &widths, name, open)
                        .filter(|_| !line_folds(&header_config, cell_chrome));
                    IdentityFit {
                        name_w: if data.base.search_in_use {
                            searching_name_fit(
                                at_rest,
                                room - line_search_growth(data.base.room),
                                &widths,
                                name,
                                open,
                            )
                        } else {
                            at_rest
                        },
                        show_count: true,
                    }
                } else if collapsed {
                    // The Count strip keeps its count; the name takes what the
                    // strip's own cells leave.
                    let widths = strip_widths(&header_config);
                    IdentityFit {
                        name_w: name_allowance(band - cell_chrome - widths.cells - widths.count),
                        show_count: true,
                    }
                } else {
                    let count = count_label(
                        data.base.shown,
                        data.base.total,
                        Noun::SONG,
                        !self.common.search_query.is_empty(),
                    );
                    let controls = (SORT_CELL_MIN_WIDTH + 1.0)
                        + (header_cells + actions.len()) as f32 * (ICON_CELL_WIDTH + 1.0)
                        + header_config.library_picker_width()
                        + PLAYLIST_SEARCH_MIN_W;
                    identity_fit(band - cell_chrome - controls, count_cell_width(&count))
                };

                // The playlist's uploaded cover wins, as on every other playlist
                // surface. Otherwise a 2×2 quad of the queue's first distinct album
                // covers — it reads as "a playlist", not "the song playing now" —
                // with the single first-album cover as the warm-up fallback, and a
                // blank square (as a row shows before its art arrives) until any of
                // them is cached, so the name never shifts when the art lands.
                use crate::widgets::base_slot_list_layout::quad_artwork_grid;
                let cover_edge = Length::Fixed(cover_size);
                let single = |handle: &iced::widget::image::Handle| -> Element<'a, QueueMessage> {
                    iced::widget::image(handle.clone())
                        .width(cover_edge)
                        .height(cover_edge)
                        .content_fit(iced::ContentFit::Cover)
                        .boxed()
                };
                let cover: Element<'a, QueueMessage> = if let Some(handle) = playlist.custom_cover {
                    single(handle)
                } else if let Some(tiles) = &playlist.quad {
                    quad_artwork_grid(tiles, cover_size, 1.0)
                } else if let Some(handle) = playlist.cover {
                    single(handle)
                } else {
                    quad_artwork_grid(&[], cover_size, 1.0)
                };
                let cover = container(cover)
                    .width(cover_edge)
                    .height(cover_edge)
                    .clip(true);
                let cover: Element<'a, QueueMessage> = if compact {
                    // Part of one button, which has the tooltip.
                    cover.boxed()
                } else {
                    // The tooltip says where the queue came from, and names the
                    // playlist when a narrow toolbar shows the cover alone.
                    let cover_tip = match fit.name_w {
                        Some(_) => "Playing from playlist".to_string(),
                        None => format!("Playing from {}", ctx.name),
                    };
                    widgets::menu_chrome::tooltip_on(
                        cover.boxed(),
                        cover_tip,
                        iced::widget::tooltip::Position::Top,
                    )
                };

                // With its menu open the name is raised as a navigation's button
                // with an open menu is: the fill, without the line.
                use crate::widgets::nav_tab::{TabState, tab_look};
                let open_look = tab_look(TabState::Open);

                let mut identity_row = Row::new().align_y(Alignment::Center).push(cover);
                if let Some(name_w) = fit.name_w {
                    // At rest the name sits on the Count strip's line; revealed,
                    // it matches the sort control's size and weight.
                    let (size, color) = if compact && playlist.menu_at.is_some() {
                        (PLAYLIST_NAME_SIZE_AT_REST, open_look.ink)
                    } else if collapsed {
                        (PLAYLIST_NAME_SIZE_AT_REST, crate::theme::fg1())
                    } else {
                        (12.0, crate::theme::fg0())
                    };
                    let name = iced::widget::text(ctx.name.clone())
                        .font(crate::theme::weighted_ui_font(iced::font::Weight::Medium))
                        .size(size)
                        .color(color)
                        .wrapping(iced::widget::text::Wrapping::None)
                        .ellipsis(iced::widget::text::Ellipsis::End);
                    identity_row = identity_row
                        .push(Space::new().width(Length::Fixed(name_gap)).boxed())
                        .push(container(name).width(Length::Fit.max(name_w)).boxed());
                    if smart_mark {
                        // The Playlists view's smart mark, kept quiet so the
                        // playing row stays the list's only accent.
                        let mark = widgets::menu_chrome::tooltip_on(
                            crate::embedded_svg::svg_widget("assets/icons/sparkles.svg")
                                .width(Length::Fixed(12.0))
                                .height(Length::Fixed(12.0))
                                .style(|_theme, _status| svg::Style {
                                    color: Some(crate::theme::fg3()),
                                })
                                .boxed(),
                            "Smart playlist — updates itself from rules",
                            iced::widget::tooltip::Position::Top,
                        );
                        identity_row = identity_row
                            .push(
                                Space::new()
                                    .width(Length::Fixed(PLAYLIST_SMART_MARK_W - 12.0))
                                    .boxed(),
                            )
                            .push(mark);
                    }
                }
                let cell: Element<'a, QueueMessage> = if compact {
                    let is_open = playlist.menu_at.is_some();
                    let chevron_ink = if is_open {
                        open_look.ink
                    } else {
                        crate::theme::fg3()
                    };
                    let chevron = crate::embedded_svg::svg_widget("assets/icons/chevron-down.svg")
                        .width(Length::Fixed(PLAYLIST_CHEVRON_SIZE))
                        .height(Length::Fixed(PLAYLIST_CHEVRON_SIZE))
                        .style(move |_theme, _status| svg::Style {
                            color: Some(chevron_ink),
                        });
                    let face = container(
                        identity_row
                            .push(
                                Space::new()
                                    .width(Length::Fixed(PLAYLIST_CHEVRON_GAP))
                                    .boxed(),
                            )
                            .push(chevron.boxed()),
                    )
                    .padding([0.0, PLAYLIST_COVER_INSET])
                    .height(Length::Fill)
                    .align_y(Alignment::Center)
                    .style(move |_theme| container::Style {
                        background: is_open.then(|| open_look.fill.into()),
                        ..Default::default()
                    });
                    let button =
                        widgets::hover_overlay::HoverOverlay::new(face).border_radius(0.0.into());
                    // A name that shows whole says it already, and an open menu
                    // is in the tooltip's place. Below, or it would cover the
                    // tabs over the toolbar.
                    let cut = fit
                        .name_w
                        .is_none_or(|width| width < playlist_name_width(&ctx.name));
                    let trigger: Element<'a, QueueMessage> = if cut {
                        widgets::menu_chrome::menu_tooltip(
                            button.boxed(),
                            format!("Playing from {}", ctx.name),
                            iced::widget::tooltip::Position::Bottom,
                            is_open,
                        )
                    } else {
                        button.boxed()
                    };
                    widgets::checkbox_dropdown::action_menu(
                        trigger,
                        widgets::checkbox_dropdown::MenuEdge::Left,
                        places.name_menu.iter().map(|c| c.menu_row()).collect(),
                        QueueCommand::message,
                        |rect| {
                            QueueMessage::SetOpenMenu(
                                rect.map(|trigger_bounds| OpenMenu::QueuePlaylist {
                                    trigger_bounds,
                                }),
                            )
                        },
                        is_open,
                        playlist.menu_at,
                    )
                    .boxed()
                } else {
                    container(identity_row)
                        .padding(iced::Padding {
                            left: PLAYLIST_COVER_INSET,
                            right: PLAYLIST_IDENTITY_PAD,
                            ..iced::Padding::ZERO
                        })
                        .height(Length::Fill)
                        .align_y(Alignment::Center)
                        .boxed()
                };
                // Hovering the identity (not the controls beside it) opens the
                // detail block after a dwell; see `PlaylistStripHoverSettled`.
                let cell = mouse_area(cell)
                    .on_enter(QueueMessage::PlaylistStripHoverEnter(
                        PlaylistStripZone::Identity,
                    ))
                    .on_exit(QueueMessage::PlaylistStripHoverExit(
                        PlaylistStripZone::Identity,
                    ));

                // Detail block (comment + meta row, or the meta row alone when
                // there is no description — see `playlist_strip_detail`).
                let below: Option<Element<'a, QueueMessage>> =
                    if let Some(comment_width) = playlist.detail_width {
                        // The comment is clamped to the band it wraps in (the
                        // song-list column, excluding the horizontal artwork
                        // column), so a long description can't push the meta row
                        // out of the clipped block; `queue_chrome_height` sizes the
                        // block through the same helper and width, so the render
                        // and the slot-list chrome agree.
                        let (playlist_comment_display, playlist_detail_h) =
                            playlist_strip_detail(&ctx.comment, comment_width);
                        let meta_item =
                            |icon_path: &'static str, label: String| -> Element<'a, QueueMessage> {
                                row![
                                    crate::embedded_svg::svg_widget(icon_path)
                                        .width(Length::Fixed(12.0))
                                        .height(Length::Fixed(12.0))
                                        .style(|_theme, _status| svg::Style {
                                            color: Some(crate::theme::fg3()),
                                        }),
                                    iced::widget::text(label)
                                        .font(crate::theme::ui_font())
                                        .size(11)
                                        .color(crate::theme::fg3()),
                                ]
                                .spacing(5)
                                .align_y(Alignment::Center)
                                .boxed()
                            };

                        let count = if ctx.song_count > 0 {
                            ctx.song_count as usize
                        } else {
                            data.base.total
                        };
                        let count_label = Noun::SONG.count(count);

                        let mut meta_row = Row::new().spacing(14).align_y(Alignment::Center);
                        meta_row = meta_row.push(meta_item("assets/icons/music.svg", count_label));
                        if ctx.duration_secs > 0.0 {
                            meta_row = meta_row.push(meta_item(
                                "assets/icons/clock.svg",
                                format_strip_duration(ctx.duration_secs),
                            ));
                        }
                        if !ctx.updated.is_empty() {
                            let date =
                                nokkvi_data::utils::formatters::format_date_concise(&ctx.updated);
                            meta_row = meta_row.push(meta_item(
                                "assets/icons/calendar.svg",
                                format!("Updated {date}"),
                            ));
                        }

                        // Public/private chip — pill outline at 30% accent alpha.
                        let (chip_icon, chip_text) = if ctx.public {
                            ("assets/icons/lock-open.svg", "Public")
                        } else {
                            ("assets/icons/lock.svg", "Private")
                        };
                        let chip_border = iced::Color { a: 0.30, ..accent };
                        let chip = container(
                            row![
                                crate::embedded_svg::svg_widget(chip_icon)
                                    .width(Length::Fixed(11.0))
                                    .height(Length::Fixed(11.0))
                                    .style(|_theme, _status| svg::Style {
                                        color: Some(crate::theme::fg2()),
                                    }),
                                iced::widget::text(chip_text)
                                    .font(crate::theme::ui_font())
                                    .size(10.5)
                                    .color(crate::theme::fg2()),
                            ]
                            .spacing(4)
                            .align_y(Alignment::Center),
                        )
                        .padding([2, 8])
                        .style(move |_theme| container::Style {
                            border: iced::Border {
                                color: chip_border,
                                width: 1.0,
                                radius: crate::theme::ui_radius_pill(),
                            },
                            ..Default::default()
                        });
                        meta_row = meta_row.push(chip.boxed());

                        // A description-less playlist collapses the block to the meta row
                        // alone (the helper returned the meta-only height + an empty
                        // display), so the stats ride up flush under the name with no
                        // reserved comment line. The display string is empty iff the
                        // height is meta-only, so keying the branch off `is_empty()` keeps
                        // the rendered structure and `playlist_detail_h` in lockstep.
                        let detail_body: Element<'a, QueueMessage> =
                            if playlist_comment_display.is_empty() {
                                meta_row.boxed()
                            } else {
                                let comment_text = iced::widget::text(playlist_comment_display)
                                    .font(crate::theme::ui_font())
                                    .size(PLAYLIST_COMMENT_SIZE)
                                    .wrapping(iced::widget::text::Wrapping::Word)
                                    .color(crate::theme::fg2());
                                column![comment_text, meta_row].spacing(8).boxed()
                            };

                        // Under the toolbar across the band, from the cover's left
                        // edge. It keeps itself open while the cursor moves between
                        // it and the identity.
                        let detail = container(detail_body)
                            .width(Length::Fill)
                            .height(Length::Fixed(playlist_detail_h))
                            .padding(iced::Padding {
                                top: PLAYLIST_STRIP_DETAIL_TOP_PAD,
                                right: PLAYLIST_STRIP_PAD_X,
                                bottom: PLAYLIST_STRIP_DETAIL_BOTTOM_PAD,
                                left: PLAYLIST_DETAIL_INDENT,
                            })
                            .clip(true);
                        Some(
                            mouse_area(detail)
                                .on_enter(QueueMessage::PlaylistStripHoverEnter(
                                    PlaylistStripZone::Detail,
                                ))
                                .on_exit(QueueMessage::PlaylistStripHoverExit(
                                    PlaylistStripZone::Detail,
                                ))
                                .boxed(),
                        )
                    } else {
                        None
                    };

                Some(HeaderIdentity {
                    cell: cell.boxed(),
                    actions,
                    hide_count: !fit.show_count,
                    below,
                    least_width: cell_chrome,
                })
            } else {
                None
            };
        widgets::view_header::view_header_with_identity(header_config, identity)
    }

    /// The columns menu: Slots' own toggles, or in List and Albums every
    /// list's Row Height and Spacing over the toggles those two share.
    fn columns_menu(&self, data: &QueueToolbarData<'_>) -> HeaderMenu<'static, QueueMessage> {
        let slots = HeaderMenu::view_columns(
            crate::View::Queue,
            self.column_visibility.dropdown_entries(),
            QueueMessage::ToggleColumnVisible,
            QueueMessage::SetOpenMenu,
            data.base.columns_at,
        );
        match data.layout {
            QueueLayout::Slots => slots,
            QueueLayout::List | QueueLayout::Albums => {
                let checks = QueueListColumn::ALL.iter().map(|&column| MenuCheck {
                    message: QueueMessage::ToggleListColumn(column),
                    label: column.label(),
                    checked: self.list_column_shows(column),
                    idle: None,
                });
                slots.with_rows(MenuRows::ChoicesAndChecks {
                    choices: (data.base.list)
                        .choices(QueueMessage::SetRowHeight, QueueMessage::SetSpacing),
                    group: "Columns in List and Albums",
                    checks: checks.collect(),
                })
            }
        }
    }

    /// Build the view
    ///
    /// `toolbar` is `None` while something outside the page draws it
    /// (`header_on_line` in its chrome): the header's slot is then empty.
    pub fn view<'a>(
        &'a self,
        data: QueueViewData<'a>,
        toolbar: Option<QueueToolbarData<'a>>,
    ) -> Element<'a, QueueMessage> {
        use crate::widgets::slot_list::SlotListConfig;

        let header = toolbar.map_or_else(widgets::view_header::header_left_out, |data| {
            self.toolbar(&data)
        });

        // Compose with the tri-state "select all" header bar when the
        // multi-select column is on. The bar's tri-state derives from the
        // current selection set against the *filtered* (visible) row count.
        let header = crate::widgets::slot_list::compose_header_with_select(
            data.chrome.select_visible,
            self.common.select_all_state(data.queue_songs.len()),
            QueueMessage::SlotList(crate::widgets::SlotListPageMessage::SelectAllToggle),
            header,
        );

        // Slot-list chrome: every bar stacked above the list (view header,
        // the playlist detail block and its hairline, select-all bar), from the helper
        // `resync_slot_counts` reads too, so the stored `slot_count` the drag
        // mapper uses equals the count rendered here.
        let chrome_height = queue_chrome_height(&data.chrome);

        // Create layout config BEFORE empty checks to route empty states through
        // base_slot_list_layout, preserving the widget tree structure and search focus
        use crate::widgets::base_slot_list_layout::BaseSlotListLayoutConfig;
        let layout_config = BaseSlotListLayoutConfig {
            window_width: data.window_width,
            window_height: data.window_height,
            show_artwork_column: data.chrome.show_artwork,
            slot_list_chrome: chrome_height,
            bleed: data.bleed,
            in_pane: data.chrome.in_pane,
        };

        // If no songs in filtered results, show appropriate message (like albums view)
        if data.queue_songs.is_empty() {
            let message = if data.total_queue_count == 0 {
                "Queue is empty."
            } else {
                "No songs match your search."
            };
            return widgets::base_slot_list_empty_state(header, message, &layout_config);
        }

        // Both paths MUST read `queue_effective_chrome` (see its doc).
        let config = SlotListConfig::with_dynamic_slots(
            data.window_height,
            queue_effective_chrome(&data.chrome),
        )
        .with_modifiers(data.modifiers);

        // Capture values needed in closure
        let current_playing_song_id = data.current_playing_song_id;
        let current_playing_entry_id = data.current_playing_entry_id;
        // Effective applied sort: `None` when the queue is unsorted, so the
        // plays/genre columns auto-show only when a genuine Most Played / Genre
        // sort is in effect (not merely the remembered mode).
        let applied_sort_mode = self.queue_sorted.then_some(self.queue_sort_mode);
        let album_art = data.album_art; // Move artwork maps
        let placeholders = data.placeholders;
        let large_artwork = data.large_artwork;
        let queue_songs = data.queue_songs; // Move ownership to extend lifetime
        let shown = self.columns_in(data.layout);

        // Render the queue's song rows through the shared `song_list_pane`.
        // The queue maps the neutral row-event vocabulary back to the exact
        // `QueueMessage` each interaction emitted before extraction, and
        // supplies the queue-specific row context menu via the
        // `build_context_menu` closure — so behavior is byte-identical.
        let menus = data.menus;
        let slot_list_content = song_list_pane(
            SongListPaneParams {
                slot_list: &self.common.slot_list,
                songs: &queue_songs,
                list_config: &config,
                drop_indicator_slot: data.drop_indicator_slot,
                columns: shown.columns,
                artist: shown.artist,
                sort_mode: applied_sort_mode,
                album_art,
                placeholders,
                current_playing_song_id: current_playing_song_id.clone(),
                current_playing_entry_id,
                stable_viewport: data.stable_viewport,
            },
            |e| match e {
                SongListRowEvent::Slot(m) => QueueMessage::SlotList(m),
                SongListRowEvent::Drag(d) => QueueMessage::DragReorder(d),
                SongListRowEvent::TitleClick(i) => QueueMessage::ContextMenuAction(
                    i,
                    QueueContextEntry::Library(
                        crate::widgets::context_menu::LibraryContextEntry::GetInfo,
                    ),
                ),
                SongListRowEvent::SetRating(i, s) => QueueMessage::ClickSetRating(i, s),
                SongListRowEvent::ToggleLove(i) => QueueMessage::ClickToggleStar(i),
            },
            Some(|link| match link {
                SongRowLink::Artist(id) => QueueMessage::NavigateAndExpandArtist(id),
                SongRowLink::Album(id) => QueueMessage::NavigateAndExpandAlbum(id),
                SongRowLink::Genre(name) => QueueMessage::NavigateAndExpandGenre(name),
            }),
            move |slot_button, item_idx| {
                queue_menu(
                    slot_button,
                    super::queue_row_entries(),
                    crate::app_message::ContextMenuId::QueueRow(item_idx),
                    menus,
                    move |entry| QueueMessage::ContextMenuAction(item_idx, entry),
                )
            },
            Some(Box::new(move |header, rows: std::ops::Range<usize>| {
                queue_menu(
                    header,
                    super::queue_album_entries(),
                    crate::app_message::ContextMenuId::QueueAlbum(rows.start),
                    menus,
                    move |entry| QueueMessage::AlbumMenuAction(rows.clone(), entry),
                )
            })),
        );

        // Get large artwork: prioritize currently playing song, fall back
        // to centered song's large, then to either song's mini. Mini is
        // upscaled by Iced — blurry, but lets the panel track the centered
        // slot during a roulette spin's fast cruise where LoadLarge can't
        // keep up with offset changes (see Albums view for the same
        // pattern).
        // The playing track's own cover, resolvable only while the panel locks
        // to it (playing, or paused under the lyrics layer) AND present in the
        // FILTERED list (a search that hides it must not leak its cover while
        // the panel menu targets the centered album). The frosted
        // lyrics-backdrop variant wins when ready; sharp fallback.
        let playing_song = if data.cover_locks_to_playing {
            current_playing_song_id
                .as_ref()
                .and_then(|song_id| queue_songs.iter().find(|s| &s.id == song_id))
        } else {
            None
        };
        let playing_handle = playing_song.and_then(|song| {
            data.lyrics_blurred_cover.or_else(|| {
                crate::views::song_cover_key(song).and_then(|key| {
                    crate::views::panel_cover(large_artwork, album_art, placeholders, key)
                })
            })
        });
        let centered_song = self
            .common
            .get_center_item_index(queue_songs.len())
            .and_then(|center_idx| queue_songs.get(center_idx));
        let center_artwork_handle: Option<&iced::widget::image::Handle> =
            playing_handle.or_else(|| {
                centered_song
                    .and_then(crate::views::song_cover_key)
                    .and_then(|key| {
                        crate::views::panel_cover(large_artwork, album_art, placeholders, key)
                    })
            });

        use crate::widgets::base_slot_list_layout::{
            ArtworkPanelParts, single_artwork_panel_with_visualizer,
        };

        // Build artwork column component — the cover key the refresh action
        // targets (the album id, or the song's own cover under Track Artwork)
        let center_album_id: Option<String> = if data.cover_locks_to_playing {
            current_playing_song_id
                .as_ref()
                .and_then(|song_id| queue_songs.iter().find(|s| &s.id == song_id))
                .and_then(crate::views::song_cover_key)
                .map(str::to_owned)
        } else {
            None
        }
        .or_else(|| {
            self.common
                .get_center_item_index(queue_songs.len())
                .and_then(|center_idx| queue_songs.get(center_idx))
                .and_then(crate::views::song_cover_key)
                .map(str::to_owned)
        });
        let mut panel_menu_entries: Vec<_> = center_album_id
            .map(|id| {
                crate::widgets::context_menu::PanelMenuEntry::refresh_artwork(
                    QueueMessage::RefreshArtwork(id),
                )
            })
            .into_iter()
            .collect();
        panel_menu_entries.push(crate::widgets::context_menu::PanelMenuEntry::enter_theater(
            QueueMessage::EnterTheater,
        ));
        // Over the Cover, while this cover hosts the lifted player bar (or
        // would with the setting on): the way to turn it off from where it
        // shows, as the cover panes list it.
        let bar_entries: Vec<_> = data
            .bar_over_cover_row
            .map(|on| {
                let mut row = crate::widgets::context_menu::PanelMenuEntry::check(
                    crate::update::pane_settings::PLAYER_BAR_LAYER_LABEL,
                    on,
                    QueueMessage::SetBarOverCover(!on),
                );
                row.lead = crate::widgets::context_menu::PanelMenuLead::Title(
                    crate::update::pane_settings::OVER_THE_COVER_TITLE,
                );
                row
            })
            .into_iter()
            .collect();
        // Over the Cover Style, right after that row while the setting is on,
        // then Auto-Hide.
        let style_entries = data.bar_over_cover_style.map_or_else(Vec::new, |now| {
            crate::update::pane_settings::bar_over_cover_style_rows(
                now,
                QueueMessage::SetBarOverCoverStyle,
            )
        });
        let auto_hide_entries = data.bar_over_cover_auto_hide.map_or_else(Vec::new, |on| {
            crate::update::pane_settings::bar_over_cover_auto_hide_rows(
                on,
                QueueMessage::SetBarOverCoverAutoHide,
            )
        });
        // The MilkDrop preset rows are a group of their own, under a divider.
        let preset_entries = if data.milkdrop_on {
            crate::widgets::context_menu::milkdrop_panel_entries(
                data.milkdrop_locked,
                data.milkdrop_favorite,
                QueueMessage::Milkdrop,
            )
        } else {
            Vec::new()
        };
        let panel_menu_entries = crate::widgets::context_menu::join_panel_groups(vec![
            panel_menu_entries,
            bar_entries,
            style_entries,
            auto_hide_entries,
            preset_entries,
        ]);
        let (artwork_menu_open, artwork_menu_position, on_artwork_menu_change) =
            crate::widgets::context_menu::artwork_panel_open_state(
                crate::View::Queue,
                data.menus.open,
                QueueMessage::SetOpenMenu,
            );
        // Over-cover visualizer overlay: render whenever the active mode is set
        // to draw over the cover (carried by `over_art_visualizer`,
        // `Nokkvi::visualizer_slots`), independent of play state. This mirrors
        // the bottom-band path (`app_view`), which is also ungated: when audio
        // pauses, no fresh chunk reaches the FFT worker, so `display.bars` /
        // the ring waveform hold their last values and the overlay freezes in
        // place rather than vanishing. Otherwise (another placement or `Off`)
        // `over_art_visualizer` is `None` → plain cover.
        let over_art_overlay = data.over_art_visualizer;
        // Surfing boat over the cover — ungated to match the ring above; the boat
        // tick holds `visible` and the frozen position/handle while paused.
        let over_art_boat = data.over_art_boat;
        // Only overlay lyrics when the panel is actually DISPLAYING the
        // now-playing cover — not merely intending to. While locked, the
        // panel displays it only when its handle resolved; a cold-art
        // fallback to the centered row is fine only when that row shares the
        // playing album (same picture) or shows nothing. Unlocked, the cover
        // follows the centered row, so lyrics show only centered on the
        // playing track itself.
        let playing_id = current_playing_song_id.as_deref();
        // Same picture: the two rows share a cover key (one album under
        // Album Cover; under Own Cover, a track only shares its own).
        let fallback_same_album = centered_song.and_then(|cs| {
            playing_song
                .map(|ps| crate::views::song_cover_key(cs) == crate::views::song_cover_key(ps))
        });
        let centered_is_playing = playing_id.is_some()
            && centered_song.is_some_and(|cs| Some(cs.id.as_str()) == playing_id);
        let cover_is_now_playing = cover_shows_now_playing(
            data.cover_locks_to_playing,
            playing_song.is_some(),
            playing_handle.is_some(),
            fallback_same_album,
            centered_is_playing,
        );
        let lyrics_layer = data.lyrics.filter(|_| cover_is_now_playing);

        // The Cover Art setting swaps the picture for a black backdrop; the
        // lyrics and visualizer gates above are unaffected.
        let cover_hidden = crate::theme::artwork_cover().hides_cover(false);
        let panel = single_artwork_panel_with_visualizer(
            center_artwork_handle.filter(|_| !cover_hidden),
            over_art_overlay,
            over_art_boat,
            // Lyrics layer: haloed text topmost, its scrim slotted BELOW the
            // over-cover visualizer (both hero surfaces co-render).
            lyrics_layer,
            // The wheel scrolls a PLAIN sheet by hand; the viewport ignores it
            // over a synced sheet and over the empty state, so right-click and
            // left-click keep reaching the panel beneath either way.
            Some(QueueMessage::LyricsWheel),
            if cover_hidden {
                crate::widgets::base_slot_list_layout::ArtworkPlaceholder::Backdrop
            } else {
                crate::widgets::base_slot_list_layout::ArtworkPlaceholder::Blank
            },
            crate::widgets::base_slot_list_layout::PanelShape::FollowColumnMode,
        );
        // Theater Mode's way in: an expand icon revealed while the cursor is
        // over the cover, in the cover's corner. The right-click menu goes
        // around it and the whole column.
        let panel = iced::widget::hover(
            panel,
            crate::widgets::theater_corner::enter_layer(
                QueueMessage::EnterTheater,
                data.theater_corner_rise,
            ),
        )
        .boxed();
        let artwork_content = Some(
            ArtworkPanelParts {
                panel,
                menu: panel_menu_entries,
            }
            .with_menu(
                artwork_menu_open,
                artwork_menu_position,
                on_artwork_menu_change,
            ),
        );

        crate::widgets::base_slot_list_layout::base_slot_list_layout_with_handle(
            &layout_config,
            header,
            slot_list_content,
            artwork_content,
            Some(QueueMessage::ArtworkColumnDrag),
            Some(QueueMessage::ArtworkColumnVerticalDrag),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        IdentityFit, PLAYLIST_NAME_FLOOR_W, PLAYLIST_NAME_MAX_W, PLAYLIST_NAME_MIN_W,
        QueueChromeInputs, STRIP_FIT_SLACK, StripWidths, compact_name_fit, count_cell_width,
        cover_shows_now_playing, identity_fit, name_allowance, playlist_strip_band_width,
        playlist_strip_detail, searching_name_fit,
    };

    #[test]
    fn cover_now_playing_gate_covers_every_case() {
        // Playing, in the filtered list, art resolved → cover locks to it.
        assert!(cover_shows_now_playing(
            true,
            true,
            true,
            Some(false),
            false
        ));
        // Playing but its art is cold and the centered fallback shows a
        // DIFFERENT album → the panel displays the wrong cover; no lyrics.
        assert!(!cover_shows_now_playing(
            true,
            true,
            false,
            Some(false),
            false
        ));
        // Cold art but the centered fallback is the SAME album (identical
        // picture) → lyrics stay up through the cold-art window.
        assert!(cover_shows_now_playing(
            true,
            true,
            false,
            Some(true),
            false
        ));
        // Cold art, no centered row at all (blank panel) → lyrics harmless.
        assert!(cover_shows_now_playing(true, true, false, None, false));
        // Playing but search filtered it out → centered cover shown; no lyrics.
        assert!(!cover_shows_now_playing(
            true,
            false,
            false,
            Some(false),
            false
        ));
        // Paused, centered ON the playing track → cover is now-playing.
        assert!(cover_shows_now_playing(
            false,
            false,
            false,
            Some(true),
            true
        ));
        // Paused, scrolled away → different cover; no lyrics.
        assert!(!cover_shows_now_playing(
            false,
            false,
            false,
            Some(false),
            false
        ));
        // Nothing loaded → never (both branch inputs are false/None-derived).
        assert!(!cover_shows_now_playing(false, false, false, None, false));
    }

    /// Auto's artwork column at the resolver tests' share, for the band-width
    /// test.
    fn with_auto_artwork_mode() -> crate::theme::ThemeModeGuard {
        use nokkvi_data::types::player_settings::ArtworkColumnMode;
        let guard = crate::theme::THEME_MODE_LOCK.lock();
        crate::theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
        // Match the resolver tests' default so the portrait/landscape dims below
        // resolve deterministically regardless of any earlier test's writes.
        crate::theme::set_artwork_auto_max_pct(0.40);
        guard
    }

    // 1 line: 10 (top) + 1*16 + 8 (gap) + 20 (meta) + 12 (bottom) = 66.
    const ONE_LINE_H: f32 = 66.0;
    // 5 lines (MAX_LINES): 10 + 5*16 + 8 + 20 + 12 = 130.
    const MAX_LINES_H: f32 = 130.0;
    // No description: the phantom comment line + its 8px gap collapse away, so
    // the block is just the pads + the meta row = 10 + 20 + 12 = 42.
    const META_ONLY_H: f32 = 42.0;

    #[test]
    fn short_comment_renders_verbatim_at_one_line() {
        let (display, height) = playlist_strip_detail("Short note", 555.0);
        assert_eq!(display, "Short note", "a one-line comment is not altered");
        assert!(
            (height - ONE_LINE_H).abs() < f32::EPSILON,
            "short comment reserves exactly one line + meta row, got {height}"
        );
    }

    #[test]
    fn the_playing_playlists_time_reads_in_hours_and_minutes() {
        for (secs, reads) in [
            (17_580.0, "4h 53m"),
            (7_200.0, "2h 0m"),
            (3_599.0, "1h 0m"),
            (2_820.0, "47m"),
        ] {
            assert_eq!(super::format_strip_duration(secs), reads, "{secs} s");
        }
    }

    #[test]
    fn an_empty_or_whitespace_only_comment_collapses_to_meta_only() {
        // A playlist without a description drops the comment line and its gap,
        // so the hover block shows no dead space above the stats. Blanks read
        // the same as nothing.
        for comment in ["", "   \n\t "] {
            let (display, height) = playlist_strip_detail(comment, 555.0);
            assert_eq!(display, "");
            assert!(
                (height - META_ONLY_H).abs() < f32::EPSILON,
                "{comment:?} collapses to the meta row alone, got {height}"
            );
        }
    }

    #[test]
    fn overflowing_comment_is_ellipsized_and_height_caps() {
        // ~600 chars at a narrow width vastly exceeds the 5-line cap.
        let comment = "word ".repeat(120);
        let (display, height) = playlist_strip_detail(&comment, 200.0);
        assert!(
            display.ends_with('…'),
            "an overflowing comment must end with an ellipsis"
        );
        assert!(
            display.chars().count() < comment.chars().count(),
            "the display string must be shorter than the source"
        );
        assert!(
            (height - MAX_LINES_H).abs() < f32::EPSILON,
            "height must cap at MAX_LINES so the meta row stays in view, got {height}"
        );
    }

    #[test]
    fn a_comment_takes_a_line_per_line_break() {
        // Three short lines: a char count read them as one.
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        let (display, height) = playlist_strip_detail("one\ntwo\nthree", 555.0);
        assert_eq!(display, "one\ntwo\nthree");
        assert!(
            (height - (ONE_LINE_H + 2.0 * 16.0)).abs() < f32::EPSILON,
            "three lines, got {height}"
        );
    }

    #[test]
    fn a_comment_wraps_by_its_glyphs_not_its_length() {
        // The same number of characters: wide glyphs wrap onto more lines.
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        let (_, narrow) = playlist_strip_detail(&"ill ".repeat(20), 200.0);
        let (_, wide) = playlist_strip_detail(&"WMW ".repeat(20), 200.0);
        assert!(wide > narrow, "wide {wide} vs narrow {narrow}");
    }

    #[test]
    fn the_count_cell_fits_its_label_in_the_toolbar_face() {
        let _font = crate::theme::THEME_MODE_LOCK.lock();
        // Same length, different glyphs: the cell follows the label's width.
        assert!(count_cell_width("WWWW songs") > count_cell_width("1111 songs"));
        assert!(count_cell_width("12 of 59 songs") > count_cell_width("59 songs"));
    }

    /// The inputs of a queue filling a `width` x `height` content area, with
    /// its artwork panel and no playlist identity.
    fn band_inputs(width: f32, height: f32) -> QueueChromeInputs<'static> {
        QueueChromeInputs {
            pane_width: width,
            window_height: height,
            toolbar_collapsed: false,
            playlist_comment: None,
            strip_expanded: false,
            header_on_line: false,
            select_visible: false,
            show_artwork: true,
            in_pane: false,
        }
    }

    #[test]
    fn band_width_excludes_only_the_horizontal_artwork_column() {
        let _g = with_auto_artwork_mode();
        // Horizontal: the strip's content band is the pane minus the artwork
        // column, so it's narrower than the full window.
        let horizontal = playlist_strip_band_width(&band_inputs(1920.0, 1080.0));
        assert!(
            horizontal > 0.0 && horizontal < 1920.0,
            "horizontal artwork narrows the strip band, got {horizontal}"
        );
        // Vertical: artwork stacks above, leaving the strip full-width.
        let vertical = playlist_strip_band_width(&band_inputs(530.0, 1430.0));
        assert!(
            (vertical - 530.0).abs() < 1e-3,
            "vertical artwork leaves the strip full-width, got {vertical}"
        );
    }

    #[test]
    fn identity_fit_shrinks_the_name_then_drops_the_count_then_the_name() {
        // A 94 px count cell beside the room the controls leave for the name.
        let fit = |room: f32| identity_fit(room, 94.0);

        // Wide: the name's full allowance beside the count.
        assert_eq!(
            fit(1000.0),
            IdentityFit {
                name_w: Some(PLAYLIST_NAME_MAX_W),
                show_count: true
            }
        );
        // The name gives way first.
        let squeezed = fit(94.0 + 150.0);
        assert_eq!(squeezed.name_w, Some(150.0));
        assert!(squeezed.show_count);
        // Then the count cell, which hands its width back to the name.
        let no_count = fit(94.0 + PLAYLIST_NAME_MIN_W - 1.0);
        assert!(!no_count.show_count);
        assert_eq!(no_count.name_w, Some(94.0 + PLAYLIST_NAME_MIN_W - 1.0));
        // Then the name: the cover alone.
        assert_eq!(
            fit(PLAYLIST_NAME_FLOOR_W - 1.0),
            IdentityFit {
                name_w: None,
                show_count: false
            }
        );
    }

    #[test]
    fn the_compact_name_gives_way_before_the_count_and_outlasts_it() {
        let widths = StripWidths {
            cells: 0.0,
            count: 140.0,
            count_alone: Some(87.0),
        };
        // A name wider than it may ever get, so the room decides.
        let fit = |room: f32| compact_name_fit(room + STRIP_FIT_SLACK, &widths, 400.0, (0.0, 0.0));

        assert_eq!(fit(1000.0), Some(PLAYLIST_NAME_MAX_W));
        // It shortens beside the whole count...
        assert_eq!(fit(140.0 + 120.0), Some(120.0));
        assert_eq!(
            fit(140.0 + PLAYLIST_NAME_FLOOR_W),
            Some(PLAYLIST_NAME_FLOOR_W)
        );
        // ...then takes the duration's room...
        let dropped = 140.0 + PLAYLIST_NAME_FLOOR_W - 1.0;
        assert_eq!(fit(dropped), Some(dropped - 87.0));
        // ...then the count's...
        let alone = 87.0 + PLAYLIST_NAME_FLOOR_W - 1.0;
        assert_eq!(fit(alone), Some(alone));
        // ...and last goes itself.
        assert_eq!(fit(PLAYLIST_NAME_FLOOR_W - 1.0), None);
    }

    #[test]
    fn a_name_on_the_shared_line_leaves_the_stretch_before_it_open() {
        let widths = StripWidths {
            cells: 0.0,
            count: 140.0,
            count_alone: Some(87.0),
        };
        let open = crate::widgets::view_header::ToolbarRoom::line(900.0, 37.0).open_stretch();
        let (wanted, least) = open;
        assert!(least >= 40.0 && wanted > least);
        let fit = |room: f32| compact_name_fit(room + STRIP_FIT_SLACK, &widths, 400.0, open);
        for room in (0..600).map(|room| room as f32) {
            let Some(name) = fit(room) else {
                assert!(
                    room < PLAYLIST_NAME_FLOOR_W + least,
                    "the name goes only when it would leave less than the least, not at {room}"
                );
                continue;
            };
            let count = [140.0, 87.0, 0.0]
                .into_iter()
                .find(|count| room - count - name >= least)
                .unwrap_or_else(|| panic!("{name} of {room} leaves the stretch"));
            let left = room - count - name;
            assert!(
                left >= wanted || (name - PLAYLIST_NAME_FLOOR_W).abs() < 0.01,
                "{left} before a name of {name} in {room}: the name gives way first"
            );
        }
        assert_eq!(fit(600.0), Some(PLAYLIST_NAME_MAX_W));
    }

    #[test]
    fn a_short_playlist_name_shows_whole_in_the_room_it_needs() {
        let widths = StripWidths {
            cells: 0.0,
            count: 100.0,
            count_alone: None,
        };
        let fit = |room: f32| compact_name_fit(room + STRIP_FIT_SLACK, &widths, 46.0, (0.0, 0.0));
        assert_eq!(fit(146.0), Some(46.0));
        assert_eq!(fit(46.0), Some(46.0));
        assert_eq!(fit(45.0), None);
    }

    /// A search in use beside the name keeps the name it had at rest while
    /// there is room for both, cuts it where there is not, and leaves the
    /// cover alone below the floor: the tools never give way to it while the
    /// name could.
    #[test]
    fn a_search_in_use_takes_the_names_room_first() {
        let widths = StripWidths {
            cells: 200.0,
            count: 100.0,
            count_alone: Some(40.0),
        };
        let open = (72.0, 40.0);
        let fit = |room: f32| {
            let at_rest = compact_name_fit(room, &widths, 400.0, open);
            (
                at_rest,
                searching_name_fit(at_rest, room - 124.0, &widths, 400.0, open),
            )
        };
        // Room for both: the name is what it was.
        let (rest, used) = fit(600.0);
        assert_eq!(rest, Some(PLAYLIST_NAME_MAX_W));
        assert_eq!(used, rest);
        // Less: the name gives the search what it needs, the count stays.
        let (rest, used) = fit(400.0);
        let left = 400.0 - 124.0 - 100.0 - STRIP_FIT_SLACK - 40.0;
        assert_eq!(used, Some(left));
        assert!(rest.is_some_and(|rest| rest > left));
        // Too little for its floor: the cover alone.
        let (_, used) = fit(124.0 + 100.0 + STRIP_FIT_SLACK + 40.0 + PLAYLIST_NAME_FLOOR_W - 1.0);
        assert_eq!(used, None);
        // No name at rest, none in use.
        assert_eq!(searching_name_fit(None, 900.0, &widths, 400.0, open), None);
    }

    #[test]
    fn name_allowance_caps_and_floors() {
        assert_eq!(name_allowance(1000.0), Some(PLAYLIST_NAME_MAX_W));
        assert_eq!(name_allowance(150.0), Some(150.0));
        assert_eq!(
            name_allowance(PLAYLIST_NAME_FLOOR_W),
            Some(PLAYLIST_NAME_FLOOR_W)
        );
        assert_eq!(name_allowance(PLAYLIST_NAME_FLOOR_W - 1.0), None);
    }

    /// A queue row's menu and an album header's offer Quick Add's playlist
    /// too, right above Add to Playlist.
    #[tokio::test]
    async fn the_queues_menus_offer_quick_add() {
        use iced::Widget as _;

        use super::queue_menu;
        use crate::{
            app_message::{ContextMenuId, OpenMenu},
            test_helpers::{Hand, software_renderer},
            views::QueueMessage,
            widgets::context_menu::RowMenus,
        };

        let renderer = software_renderer().await;
        let id = ContextMenuId::QueueRow(4);
        let open = OpenMenu::Context {
            id: id.clone(),
            position: iced::Point::new(5.0, 5.0),
        };
        for entries in [
            crate::views::queue::queue_row_entries(),
            crate::views::queue::queue_album_entries(),
        ] {
            // A server without a play log (here beside no default playlist)
            // has no Show Plays; an album's header never has.
            let is_row = entries.iter().any(|entry| {
                matches!(
                    entry,
                    crate::views::queue::QueueContextEntry::Library(
                        crate::widgets::context_menu::LibraryContextEntry::GetInfo
                    )
                )
            });
            for (quick_add, play_log) in [(Some("Gym"), true), (None, false)] {
                let menu = queue_menu(
                    iced::widget::Space::new().width(300).height(40).boxed(),
                    entries.clone(),
                    id.clone(),
                    RowMenus {
                        open: Some(&open),
                        quick_add,
                        play_log,
                    },
                    |entry| QueueMessage::ContextMenuAction(4, entry),
                );
                let sent = Hand::new(&renderer, menu, (300.0, 700.0)).down(None);
                let sent: Vec<_> = sent.iter().map(|sent| format!("{sent:?}")).collect();
                let at = |entry: &str| {
                    let says = format!("ContextMenuAction(4, Library({entry}))");
                    sent.iter().position(|sent| *sent == says)
                };
                let plays = at("ShowPlays").is_some();
                assert_eq!(plays, is_row && play_log, "{sent:?}");
                let ask = at("AddToPlaylist").expect("Add to Playlist");
                // A message that closes the menu follows each pick.
                let quick = quick_add.map(|_| ask - 2);
                assert_eq!(at("AddToDefaultPlaylist"), quick, "{sent:?}");
            }
        }
    }
}
