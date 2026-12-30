//! Queue Page Component
//!
//! Self-contained queue view with slot list navigation showing currently playing queue.
//! Uses message bubbling pattern to communicate global actions to root.
//!
//! Queue is the outlier in the slot-list family: it uses its own
//! `QueueSortMode` enum (not `SortMode`), carries no `CommonViewAction`,
//! and carries playlist-edit / quick-save / drag-reorder behaviors that
//! aren't shared with the library views.
//!
//! Module layout:
//! - `mod.rs`: types (Page, Message, Action, ViewData, QueueContextEntry,
//!   re-export of QueueSortMode), trait impls, tests for column declarations
//! - `playlist_menu.rs`: which toolbar place offers each playlist and server
//!   command (the menu under the playlist's name on the Compact toolbar)
//! - `update.rs`: `impl QueuePage { fn update }` + the toggle-column test
//! - `view.rs`: `impl QueuePage { fn view }`, the per-mode column-visibility
//!   helpers (`rating_column_visible` etc.), the `BREAKPOINT_HIDE_QUEUE_STARS`
//!   constant, and helper tests

// Re-export QueueSortMode from data crate (canonical definition)
pub(crate) use nokkvi_data::types::queue_sort_mode::QueueSortMode;
use nokkvi_data::{
    backend::queue::QueueSongUIViewData,
    types::{
        list_columns::{QueueListColumn, QueueListColumns},
        name_set::Named as _,
        player_settings::{ListRowHeight, ListSpacing, QueueLayout},
    },
};

use crate::{
    app_message::Message,
    widgets::{SlotListPageMessage, SlotListPageState, drag_column::DragEvent},
};

mod playlist_menu;
mod update;
pub(crate) mod view;

/// Queue page local state
#[derive(Debug)]
pub struct QueuePage {
    pub common: SlotListPageState,
    /// Queue uses its own sort mode enum (QueueSortMode), separate from
    /// the library views' SortMode. This is the *remembered* mode: it drives
    /// the dropdown's highlighted entry once a sort is applied, the sort-order
    /// toggle target, the hotkey cycle, and persistence — but it is shown only
    /// when [`Self::queue_sorted`] is true.
    pub queue_sort_mode: QueueSortMode,
    /// Whether the current queue order is the result of an applied queue sort.
    /// The queue takes its order from whatever populated it (play album, restore
    /// a session, add/remove, drag, consume, an SSE refresh, …), so by default
    /// it is *not* in `queue_sort_mode` order — the dropdown shows a grayed
    /// "Unsorted" placeholder rather than a stale remembered mode. Only
    /// `apply_queue_sort` promotes this to true; `handle_queue_loaded` demotes
    /// it back the moment a reloaded order no longer matches the applied mode.
    pub queue_sorted: bool,
    /// Slots' columns, ticked in the columns menu while Slots is on. Persisted
    /// to config.toml.
    pub column_visibility: QueueColumnVisibility,
    /// The columns of List and Albums, which follow `column_visibility` until
    /// the first tick made there ([`Self::columns_in`]). Persisted to
    /// config.toml.
    pub list_columns: QueueListColumns,
    /// Cache of the last `(mode, ascending, queue_len)` that was applied. The
    /// queue sort short-circuits when this matches — covers the common
    /// "user toggles same sort mode again" case and most "queue length
    /// unchanged since last sort" cases. Same-length-different-content
    /// requires the caller to manually re-trigger or invalidate.
    pub last_sort_signature: Option<(QueueSortMode, bool, usize)>,
    /// The rows' order (`entry_id`s) before the first sort of this queue, for
    /// the sort menu's Restore Order. `None` until a sort moves something, and
    /// again once the order is back or the queue is another one.
    pub order_before_sort: Option<Vec<u64>>,
    /// Whether this run has said that a queue's albums are scattered: every
    /// mix is, so a new queue says it once.
    pub told_scattered: bool,
    /// The playing row Auto-Follow last brought into view, by `entry_id`. The
    /// list layouts follow a row once ([`Self::follow_due`]).
    pub followed_entry: Option<u64>,
    /// Set by a removal the user made ([`FollowHold`]).
    pub follow_hold: Option<FollowHold>,
    /// Transient: whether the toolbar's playlist identity has opened its
    /// detail block. Follows [`QueuePage::playlist_strip_hovered`] once a hover
    /// timer settles (`PlaylistStripHoverSettled`). Cleared through
    /// [`QueuePage::collapse_playlist_strip`] whenever the active playlist
    /// changes or clears, and on every edge that unmounts the identity's
    /// hover `mouse_area` (edit mode, view switch, window unfocus, Theater
    /// Mode, session reset), where its `on_exit` can never fire.
    pub playlist_strip_expanded: bool,
    /// Transient: whether the pointer is over the identity.
    pub playlist_identity_hovered: bool,
    /// Transient: whether the pointer is over the open detail block.
    pub playlist_detail_hovered: bool,
    /// Bumped on every hover edge; a hover timer acts only while its captured
    /// value is still current.
    pub playlist_strip_hover_gen: u64,
    /// Source rows for an in-progress drag-reorder, captured by per-row
    /// `entry_id` at *pick* time. The slot→item resolution depends on the live
    /// `viewport_offset`, which playback's auto-follow (or a mid-drag wheel
    /// scroll / queue reload) can shift between pick and drop — resolving the
    /// source positionally at drop time then moves the *wrong* row. Snapshot the
    /// source identity up front instead: `entry_id` survives both a viewport
    /// shift and a buffer reorder, exactly like the cross-pane and `MoveBatch`
    /// paths. `len() == 1` is a single-row drag, `> 1` a multi-selection batch.
    /// Taken (cleared) on drop, and on any aborted/search-swallowed drag.
    pub drag_source: Option<Vec<u64>>,
    /// Live RAW cursor position of an in-progress within-list drag, updated on
    /// every `DragEvent::Dragged`. Drives the app-level floating identity ghost.
    /// `None` between the pick and the first cursor move, and whenever idle.
    pub drag_cursor: Option<iced::Point>,
    /// Which vertical edge band the drag cursor currently sits in — drives
    /// tick-based edge auto-scroll. `EdgeZone::None` when centred or idle.
    pub drag_edge: crate::widgets::drag_column::EdgeZone,
    /// Live drop-target slot for the drag, feeding the drop-indicator line.
    pub drag_target_slot: Option<usize>,
    /// Where in the queue songs dropped from another pane go, until the reload
    /// that brings them: a list then scrolls to the first.
    pub dropped_at: Option<usize>,
}

// The columns Slots can hide, in columns-dropdown order (declaration order ==
// dropdown order via `dropdown_entries`). The title and the artist always show
// there; List and Albums have a set of their own (`QueueListColumn`).
super::define_view_columns! {
    QueueColumn => QueueColumnVisibility {
        Select("Select"): select = false => set_queue_show_select @ queue_show_select,
        Index("Index"): index = false => set_queue_show_index @ queue_show_index,
        Thumbnail("Thumbnail"): thumbnail = true => set_queue_show_thumbnail @ queue_show_thumbnail,
        Stars("Stars"): stars = true => set_queue_show_stars @ queue_show_stars,
        Album("Album"): album = false => set_queue_show_album @ queue_show_album,
        Genre("Genre"): genre = false => set_queue_show_genre @ queue_show_genre,
        Duration("Duration"): duration = true => set_queue_show_duration @ queue_show_duration,
        Love("Love"): love = true => set_queue_show_love @ queue_show_love,
        Plays("Plays"): plays = false => set_queue_show_plays @ queue_show_plays,
    }
}

/// Slots' column of the same name; the artist is List's and Albums' alone.
fn slots_column(column: QueueListColumn) -> Option<QueueColumn> {
    match column {
        QueueListColumn::Select => Some(QueueColumn::Select),
        QueueListColumn::Index => Some(QueueColumn::Index),
        QueueListColumn::Thumbnail => Some(QueueColumn::Thumbnail),
        QueueListColumn::Stars => Some(QueueColumn::Stars),
        QueueListColumn::Artist => None,
        QueueListColumn::Album => Some(QueueColumn::Album),
        QueueListColumn::Genre => Some(QueueColumn::Genre),
        QueueListColumn::Duration => Some(QueueColumn::Duration),
        QueueListColumn::Love => Some(QueueColumn::Love),
        QueueListColumn::Plays => Some(QueueColumn::Plays),
    }
}

/// What a song's row shows in one of the Queue's layouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct QueueRowColumns {
    pub columns: QueueColumnVisibility,
    /// The song's artist (an album header names its own either way).
    pub artist: bool,
}

impl QueuePage {
    /// The columns `layout` draws: Slots has its set, List and Albums share
    /// theirs.
    pub(crate) fn columns_in(&self, layout: QueueLayout) -> QueueRowColumns {
        let mut columns = self.column_visibility;
        match layout {
            QueueLayout::Slots => QueueRowColumns {
                columns,
                artist: true,
            },
            QueueLayout::List | QueueLayout::Albums => {
                for &column in QueueListColumn::ALL {
                    if let Some(slots) = slots_column(column) {
                        columns.set(slots, self.list_column_shows(column));
                    }
                }
                QueueRowColumns {
                    columns,
                    artist: self.list_column_shows(QueueListColumn::Artist),
                }
            }
        }
    }

    /// Whether List and Albums show `column`.
    fn list_column_shows(&self, column: QueueListColumn) -> bool {
        self.list_columns
            .shows(column, shown_in_slots(self.column_visibility))
    }

    /// Flip `column` in List and Albums and return whether it shows now.
    fn toggle_list_column(&mut self, column: QueueListColumn) -> bool {
        let shown = !self.list_column_shows(column);
        self.list_columns
            .set(column, shown, shown_in_slots(self.column_visibility));
        shown
    }
}

/// Whether Slots, showing `columns`, shows a column. Its rows always name the
/// artist.
fn shown_in_slots(columns: QueueColumnVisibility) -> impl Fn(QueueListColumn) -> bool {
    move |column| slots_column(column).is_none_or(|column| columns.get(column))
}

/// What the Queue toolbar shows of the app's state.
pub struct QueueToolbarData<'a> {
    pub base: super::ToolbarData,
    /// Per-row `entry_id` of the playing row: Center on Playing is offered
    /// while there is one.
    pub playing_entry: Option<u64>,
    /// The playlist that filled the queue (editing one happens in the
    /// decoupled `PlaylistEditor` view, never in the queue).
    pub playlist: Option<PlayingPlaylist<'a>>,
    /// The default playlist's name (empty when none is set) while its pin
    /// shows (`queue_show_default_playlist`).
    pub default_playlist_name: Option<&'a str>,
    /// The queue can be pushed to and pulled from the server: it advertises
    /// the OpenSubsonic `indexBasedQueue` extension (fail-safe off until the
    /// login-time probe confirms it), and no station plays (the queue
    /// snapshot/position would be meaningless).
    pub server_queue: bool,
    /// The server-sync button's bounds while its menu is open
    /// (`OpenMenu::QueueSync`).
    pub sync_at: Option<iced::Rectangle>,
    /// The Queue Layout setting, which the layout button shows and steps.
    pub layout: QueueLayout,
}

/// The playlist the queue's toolbar names.
pub struct PlayingPlaylist<'a> {
    pub context: &'a crate::state::ActivePlaylistContext,
    /// A smart playlist's tracks are rules-derived, so it has no quick-save
    /// (the server re-evaluates the rules). Resolved by
    /// `Nokkvi::active_playlist_is_smart` (freshest library signal, falling
    /// back to the play-time context flag).
    pub smart: bool,
    /// Its uploaded (custom) cover, when it has one and it is cached.
    /// Preferred over `quad` and `cover`, as on every other playlist surface.
    pub custom_cover: Option<&'a iced::widget::image::Handle>,
    /// 2×2 quad tiles: the first ≤4 distinct album covers of the unfiltered
    /// queue, present only when every tile is warm in the 80px `album_art`
    /// cache and the queue spans ≥2 distinct albums. Preferred over `cover`.
    pub quad: Option<Vec<&'a iced::widget::image::Handle>>,
    /// Its collage's first tile, falling back to the mini cover. `None` while
    /// its artwork isn't cached yet: a blank square shows.
    pub cover: Option<&'a iced::widget::image::Handle>,
    /// The menu under its name (`OpenMenu::QueuePlaylist`): the name cell's
    /// bounds while it is open.
    pub menu_at: Option<iced::Rectangle>,
    /// The width the detail block's comment wraps in, while the block shows
    /// under the revealed toolbar (`QueueChromeInputs::strip_expanded`).
    pub detail_width: Option<f32>,
}

/// View data passed from root (read-only)
pub struct QueueViewData<'a> {
    pub queue_songs: nokkvi_data::utils::search::ShownRows<'a, QueueSongUIViewData>,
    pub album_art: &'a std::collections::HashMap<String, iced::widget::image::Handle>,
    /// Blurred stand-ins for album covers on their way, wherever nokkvi holds
    /// the album's row (`ArtworkState::placeholders`).
    pub placeholders: &'a std::collections::HashMap<String, crate::state::Placeholder>,
    pub large_artwork: &'a std::collections::HashMap<String, iced::widget::image::Handle>,
    /// Frosted variant of the playing track's cover for the lyrics backdrop
    /// (`None` = blur off / not ready / not this track — the view falls back
    /// to the sharp handle).
    pub lyrics_blurred_cover: Option<&'a iced::widget::image::Handle>,
    pub window_width: f32,
    pub window_height: f32,
    /// Inputs of the queue's slot-list chrome (pane width, header collapse,
    /// playlist comment and detail block, select-all bar), shared with
    /// `resync_slot_counts` so the stored `slot_count` equals the rendered one.
    /// `window_width` / `window_height` above carry the same pane width and
    /// height.
    pub chrome: view::QueueChromeInputs<'a>,
    /// The Queue Layout setting: whose columns the rows show.
    pub layout: QueueLayout,
    pub modifiers: iced::keyboard::Modifiers,
    pub current_playing_song_id: Option<String>,
    /// Per-row `entry_id` of the playing row. Drift-immune handle used
    /// by the header's "Center on Playing" button and by the auto-
    /// follow producers (see `FocusCurrentPlaying`).
    pub current_playing_entry_id: Option<u64>,
    /// The artwork panel locks to the playing track's cover: while playback
    /// runs, and while paused under the lyrics layer (pausing must not swap
    /// the sheet's cover for the centered row's). Otherwise it follows the
    /// centered row.
    pub cover_locks_to_playing: bool,
    /// Where Theater Mode's corner icon sits (`Nokkvi::theater_corner_rise`):
    /// that far above the cover's corner, riding above the player bar lifted
    /// over this cover (Over the Cover), or `None` while that bar is down
    /// (the icon goes with it).
    pub theater_corner_rise: Option<f32>,
    /// The Over the Cover setting while this cover hosts the lifted player
    /// bar or would with it on (`Nokkvi::bar_would_host`): the cover's menu
    /// lists it as its Over the Cover row. `None`: no row.
    pub bar_over_cover_row: Option<bool>,
    /// The Over the Cover Style in force (its label) while the menu lists the
    /// Over the Cover row with the setting on: the style group follows that
    /// row, as on the cover panes. `None`: no group.
    pub bar_over_cover_style: Option<&'static str>,
    /// Over the Cover's Auto-Hide while the style group is listed: its row
    /// follows that group. `None`: no row.
    pub bar_over_cover_auto_hide: Option<bool>,
    /// MilkDrop is the over-cover mode: the cover menu gains the preset rows.
    pub milkdrop_on: bool,
    pub milkdrop_locked: bool,
    /// The preset on screen is a favorite (labels the Favorite row).
    pub milkdrop_favorite: bool,
    pub total_queue_count: usize, // Total count before filtering (for empty state detection)
    pub stable_viewport: bool,
    /// Where the artwork column runs past the chrome this frame (the lowered
    /// layout, `Nokkvi::artwork_bleed`). Forwarded into
    /// `BaseSlotListLayoutConfig.bleed`. Always `NONE` in split-view.
    pub bleed: crate::widgets::base_slot_list_layout::ArtworkBleed,
    /// Borrowed root open-menu state, so the rows' and the artwork panel's
    /// context menus resolve their own open/closed status.
    pub menus: crate::widgets::context_menu::RowMenus<'a>,
    /// Visual slot index where the cross-pane-drag drop indicator should
    /// draw — `Some` only when a drag is active and the cursor is over a
    /// queue slot. The queue view renders a 2 px accent line at the top
    /// of this slot inside its slot-list area (no chrome math).
    pub drop_indicator_slot: Option<usize>,
    /// Cloned visualizer drawn over the now-playing cover art, paired with which
    /// widget mode to render and the Visualizer Height fraction. `Some` when the
    /// active mode is placed over the cover; `None` for the other placements
    /// and `Off`. The view renders it regardless of play state — when paused, no
    /// fresh audio reaches the FFT worker, so the waveform holds its last frame
    /// and the overlay freezes in place instead of vanishing. (The bottom-band
    /// placement is ungated the same way.) The `Visualizer` is `Clone`/Arc-backed, so
    /// this shares the live audio state with no extra plumbing. The `f32` is
    /// `cfg.height_percent`: Bars/Lines occupy that fraction of the cover height
    /// (bottom-anchored); Scope ignores it (the ring sizes off `scope.radius`).
    pub over_art_visualizer: Option<(
        crate::widgets::visualizer::Visualizer,
        crate::widgets::visualizer::VisualizationMode,
        f32,
    )>,
    /// Surfing boat overlaid on the over-cover Lines visualizer. `Some` only
    /// when the active mode is Lines placed `OverCover` and the boat is visible;
    /// `None` otherwise (including Scope/Bars over the cover, where the boat has
    /// no waveform to surf). Rendered regardless of play state by the view
    /// alongside `over_art_visualizer` (frozen in place while paused). Borrows
    /// the live `BoatState`, so its position is
    /// already driven by the per-frame tick. `pub(crate)` because
    /// `OverCoverBoat` wraps the crate-private `BoatState`.
    pub(crate) over_art_boat: Option<crate::widgets::base_slot_list_layout::OverCoverBoat<'a>>,
    /// Synced-lyrics layer for the now-playing cover. `Some` only when the
    /// layer is wanted for the playing song (`Nokkvi::lyrics_layer_wanted`)
    /// and queue playback is active. The over-cover visualizer
    /// co-renders beneath the lyric text (above the lyrics scrim). Carries
    /// borrowed lines + the active index; an empty doc arrives with
    /// `empty_message` set (the faded no-match state).
    pub(crate) lyrics: Option<crate::widgets::lyrics_viewport::LyricsPanelData<'a>>,
}

/// Context menu entries for queue items
#[derive(Debug, Clone, Copy)]
pub enum QueueContextEntry {
    Play,
    PlayNext,
    Separator,
    RemoveFromQueue,
    /// Remove every later copy of a song from the whole queue (or, in the
    /// playlist editor, the whole buffer), whatever row was clicked.
    RemoveDuplicates,
    SaveAsPlaylist,
    OpenBrowsingPanel,
    /// An entry every library row menu shares (Instant Mix, the adds, the
    /// panels, Get Info): drawn and resolved as there (`views::row_menu`).
    Library(crate::widgets::context_menu::LibraryContextEntry),
}

/// A queue row's menu, grouped like the library row menus: what plays now,
/// what removes, what adds, what opens a panel, what is about the row, and
/// last the Library Browser, which is about the view. Remove Duplicates and
/// Save Queue as Playlist act on the whole queue, not the row.
pub(crate) fn queue_row_entries() -> Vec<QueueContextEntry> {
    use QueueContextEntry::Library;

    use crate::widgets::context_menu::LibraryContextEntry as Entry;
    crate::widgets::context_menu::join_groups(
        &[
            &[
                QueueContextEntry::Play,
                QueueContextEntry::PlayNext,
                Library(Entry::InstantMix),
            ],
            &[
                QueueContextEntry::RemoveFromQueue,
                QueueContextEntry::RemoveDuplicates,
            ],
            &[
                Library(Entry::AddToPlaylist),
                Library(Entry::AddToMix),
                QueueContextEntry::SaveAsPlaylist,
            ],
            &[
                Library(Entry::FindSimilar),
                Library(Entry::TopSongs),
                Library(Entry::SimilarArtists),
            ],
            &[
                Library(Entry::ShowPlays),
                Library(Entry::GetInfo),
                Library(Entry::ShowInFolder),
            ],
            &[QueueContextEntry::OpenBrowsingPanel],
        ],
        &QueueContextEntry::Separator,
    )
}

/// An album header's menu: the row menu's entries that act on every song they
/// are given.
pub(crate) fn queue_album_entries() -> Vec<QueueContextEntry> {
    use QueueContextEntry::Library;

    use crate::widgets::context_menu::LibraryContextEntry as Entry;
    crate::widgets::context_menu::join_groups(
        &[
            &[QueueContextEntry::Play, QueueContextEntry::PlayNext],
            &[QueueContextEntry::RemoveFromQueue],
            &[Library(Entry::AddToPlaylist), Library(Entry::AddToMix)],
        ],
        &QueueContextEntry::Separator,
    )
}

/// The two hover zones of the queue toolbar's playlist identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistStripZone {
    /// The identity cell (cover + name) in the toolbar.
    Identity,
    /// The detail block open under the revealed toolbar.
    Detail,
}

/// Messages for local queue page interactions
#[derive(Debug, Clone)]
pub enum QueueMessage {
    // Shared slot-list navigation/activation/selection/sort/search
    SlotList(SlotListPageMessage),

    FocusCurrentPlaying(u64, bool), // Auto-scroll slot list to center currently playing track (by per-row entry_id, flash)

    // Mouse click on star/heart (item_index, value)
    ClickSetRating(usize, usize), // (item_index, rating 1-5)
    ClickToggleStar(usize),       // item_index

    // Context menu
    ContextMenuAction(usize, QueueContextEntry), // (item_index, entry)
    /// An album header's menu: the entry, over all its rows.
    AlbumMenuAction(std::ops::Range<usize>, QueueContextEntry),
    /// The toolbar's layout button, with the layout to change to.
    SetLayout(QueueLayout),
    /// The columns menu's Row Height and Spacing, in List and Albums.
    SetRowHeight(ListRowHeight),
    SetSpacing(ListSpacing),

    // Drag-and-drop reordering
    DragReorder(DragEvent),

    // View header interactions
    SortModeSelected(QueueSortMode),
    /// The sort menu's "Group Albums": bring each album's scattered songs
    /// together.
    GroupAlbums,
    /// The sort menu's "Restore Order": put the rows back as they were
    /// before they were sorted.
    RestoreOrder,
    ToggleColumnVisible(QueueColumn),
    /// The same in List and Albums, whose columns are a set of their own.
    ToggleListColumn(QueueListColumn),
    /// Sort dropdown's "Roulette" entry was selected — intercepted at the
    /// root handler before the page's `update` runs.
    Roulette,

    // Playlist editing entry points. The editor itself is the decoupled
    // `PlaylistEditor` view; the queue only launches it / quick-saves.
    EditPlaylist,      // Enter edit mode for the currently-playing playlist
    QuickSavePlaylist, // Save current queue back to the active playlist without entering edit mode

    /// Refresh artwork for a specific album (album_id)
    RefreshArtwork(String),
    /// Enter Theater Mode (the cover's corner icon and its menu row).
    EnterTheater,
    /// The cover menu's Over the Cover row: turn the setting on or off.
    SetBarOverCover(bool),
    /// The cover menu's Over the Cover Style row: the style, by its label.
    SetBarOverCoverStyle(&'static str),
    /// The cover menu's Auto-Hide row: turn Over the Cover's Auto-Hide on
    /// or off.
    SetBarOverCoverAutoHide(bool),
    /// A MilkDrop preset control from the cover's menu (bubbled to the root).
    Milkdrop(crate::app_message::MilkdropControl),
    /// Navigate to a view and apply an ID filter
    NavigateAndFilter(crate::View, nokkvi_data::types::filter::LibraryFilter),
    /// Navigate to Albums and auto-expand the album with this id (no filter set).
    NavigateAndExpandAlbum(String),
    /// Navigate to Artists and auto-expand the artist with this id (no filter set).
    NavigateAndExpandArtist(String),
    /// Navigate to Genres and auto-expand the genre with this id (no filter set).
    NavigateAndExpandGenre(String),
    /// Column-dropdown open/close request — bubbled to root
    /// `Message::SetOpenMenu`. Intercepted in `handle_queue` before the
    /// page's `update` runs.
    SetOpenMenu(Option<crate::app_message::OpenMenu>),
    /// Artwork column drag handle event — intercepted at root, page never sees it.
    ArtworkColumnDrag(crate::widgets::artwork_split_handle::DragEvent),
    /// Always-Vertical artwork drag handle event — intercepted at root.
    ArtworkColumnVerticalDrag(crate::widgets::artwork_split_handle::DragEvent),
    /// Header chip clicked — bubble to root, opens the default-playlist picker.
    OpenDefaultPlaylistPicker,
    /// Header anchor button — open the Trawl mix builder.
    OpenTrawl,
    /// Header button — push the local queue to the server (indexBasedQueue).
    PushQueue,
    /// Header button — pull/restore the queue saved on the server.
    PullQueue,
    /// Pointer entered the toolbar's playlist identity or its open detail
    /// block. Starts the dwell that opens the detail block. Handled locally;
    /// no root action.
    PlaylistStripHoverEnter(PlaylistStripZone),
    /// Pointer left the identity or its detail block. Starts the short grace
    /// before the block closes, so moving between the two keeps it open.
    PlaylistStripHoverExit(PlaylistStripZone),
    /// A hover timer fired, carrying the hover generation it was started for:
    /// when still current, the detail block follows where the pointer settled.
    PlaylistStripHoverSettled(u64),
    /// Mouse wheel over a PLAIN lyrics sheet on the now-playing cover, carrying
    /// the scroll as a LINE delta (positive = forward through the sheet). A
    /// delta, never an absolute: two notches between renders would otherwise
    /// both read the same stale base and one would be lost. Handled in
    /// `handle_queue`'s pointer-motion fast-path block — a touchpad sends
    /// bursts of these, and that block returns before the row list is read.
    LyricsWheel(f32),
}

/// Actions that bubble up to root for global state mutation
#[derive(Debug, Clone)]
pub enum QueueAction {
    PlaySong(usize),                // song index in queue
    FocusOnSong(u64, bool),         // per-row entry_id to scroll to (bubbles up to handler), flash
    SortModeChanged(QueueSortMode), // trigger reload/resort
    SortOrderChanged(bool),         // trigger resort
    RestoreOrder,                   // undo the sorts
    GroupAlbums,                    // bring scattered albums together
    SearchChanged(String),          // trigger filter
    SetRating(String, usize),       // (song_id, rating) - set absolute rating
    ToggleStar(String, bool),       // (song_id, new_starred) - toggle starred state
    MoveItem {
        /// Per-row `entry_id` of the dragged row, captured at pick time so a
        /// mid-drag viewport shift / reload can't re-resolve it to a different
        /// row. The handler re-finds its current position before moving.
        source_entry_id: u64,
        /// Destination item index (insert-before), resolved from the *live*
        /// cursor at drop time. `total_items` means "append at end".
        to: usize,
    }, // single-row drag-and-drop reorder (source by entry_id)
    MoveBatch {
        /// Per-row `entry_id`s of the dragged rows, captured at pick time.
        entry_ids: Vec<u64>,
        target: usize,
    }, // multi-selection drag reorder (sources by entry_id)
    /// Remove one or more queue rows by their per-row `entry_id`s.
    /// Duplicate-aware: targets specific rows rather than every row that
    /// shares a song_id.
    RemoveFromQueue(Vec<u64>),
    /// Change and save the Queue Layout setting.
    SetLayout(QueueLayout),
    /// Change and save the List Row Height setting, and the List Spacing.
    SetRowHeight(ListRowHeight),
    SetSpacing(ListSpacing),
    /// Remove every later copy of a song from the WHOLE queue (the page only
    /// sees the filtered rows under a search). The backend picks the rows
    /// from the live play cursor, keeping its row as the song's copy, and
    /// the root mirrors its answer.
    RemoveDuplicates,
    /// Insert one or more queue rows after the currently-playing position,
    /// referenced by per-row `entry_id` so a single duplicate row can be
    /// promoted without dragging the other duplicate with it.
    PlayNext(Vec<u64>),
    ShowToast(String), // informational toast (e.g. drag disabled reason)
    SaveAsPlaylist,    // open dialog to save queue as new playlist
    OpenBrowsingPanel, // toggle the library browser panel
    /// A row menu's shared entry (`views::row_menu`).
    Row(crate::views::RowAction),
    EditPlaylist,                       // enter edit mode from playlist context bar
    RefreshArtwork(String),             // album_id - refresh artwork from server
    EnterTheater,                       // enter Theater Mode from the now-playing cover
    SetBarOverCover(bool),              // the cover menu's Over the Cover row
    SetBarOverCoverStyle(&'static str), // the cover menu's Over the Cover Style row (its label)
    SetBarOverCoverAutoHide(bool),      // the cover menu's Auto-Hide row
    Milkdrop(crate::app_message::MilkdropControl), // a MilkDrop preset control
    NavigateAndFilter(crate::View, nokkvi_data::types::filter::LibraryFilter), // Navigate to target view and filter
    NavigateAndExpandAlbum(String), // album_id - navigate to Albums and auto-expand
    NavigateAndExpandArtist(String), // artist_id - navigate to Artists and auto-expand
    NavigateAndExpandGenre(String), // genre name - navigate to Genres and auto-expand
    /// User toggled a queue column's visibility — persist to config.toml.
    ColumnVisibilityChanged(QueueColumn, bool),
    /// The same for a column of List and Albums.
    ListColumnChanged(QueueListColumn, bool),
    /// Bubble to root: open the default-playlist picker overlay.
    OpenDefaultPlaylistPicker,
    /// Header anchor button — open the Trawl mix builder.
    OpenTrawl,
    /// Push the local queue to the server (savePlayQueueByIndex).
    PushQueue,
    /// Pull/restore the queue saved on the server (getPlayQueueByIndex).
    PullQueue,
    None,
}

/// Which playing row Auto-Follow leaves alone after the user removed rows, so
/// the cursor stays where they are working.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowHold {
    /// This row, for as long as it plays.
    While(u64),
    /// Whichever plays once this removed one is gone.
    After(u64),
}

impl Default for QueuePage {
    fn default() -> Self {
        Self {
            common: SlotListPageState::new_without_sort_mode(),
            queue_sort_mode: QueueSortMode::Album,
            queue_sorted: false,
            column_visibility: QueueColumnVisibility::default(),
            list_columns: QueueListColumns::default(),
            last_sort_signature: None,
            order_before_sort: None,
            told_scattered: false,
            followed_entry: None,
            follow_hold: None,
            playlist_strip_expanded: false,
            playlist_identity_hovered: false,
            playlist_detail_hovered: false,
            playlist_strip_hover_gen: 0,
            drag_source: None,
            drag_cursor: None,
            drag_edge: crate::widgets::drag_column::EdgeZone::None,
            drag_target_slot: None,
            dropped_at: None,
        }
    }
}

impl QueuePage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether Auto-Follow still has to bring the playing row into view. The
    /// slots always centre on a row, so every move and reload puts them back
    /// on it. A list is scrolled freely: it follows a row when it starts to
    /// play, and an edit of the queue around it leaves the scroll alone.
    ///
    /// Neither while a removal of the user's holds it off: that changes the
    /// playing row's place, or which row plays, and following it would put the
    /// cursor, and the next press, on a song nobody picked.
    pub fn follow_due(&self, entry_id: u64) -> bool {
        if self.follow_hold == Some(FollowHold::While(entry_id)) {
            return false;
        }
        self.common.slot_list.list().is_none() || self.followed_entry != Some(entry_id)
    }

    /// Another row plays: a hold for the one after a removed song is for it,
    /// and one for a song that ended is over.
    pub fn hold_follow_on(&mut self, playing: Option<u64>) {
        self.follow_hold = match self.follow_hold {
            Some(FollowHold::After(removed)) if playing != Some(removed) => {
                playing.map(FollowHold::While)
            }
            Some(FollowHold::While(held)) if playing != Some(held) => None,
            hold => hold,
        };
    }

    /// Close the playlist identity's detail block and forget the hover, dropping
    /// any pending hover timer. Called wherever the identity's hover
    /// `mouse_area` unmounts or the active playlist changes, since its
    /// `on_exit` can't fire there.
    pub fn collapse_playlist_strip(&mut self) {
        self.playlist_strip_expanded = false;
        self.playlist_identity_hovered = false;
        self.playlist_detail_hovered = false;
        self.playlist_strip_hover_gen = self.playlist_strip_hover_gen.wrapping_add(1);
    }

    /// Whether the pointer is over the identity or its open detail block.
    pub fn playlist_strip_hovered(&self) -> bool {
        self.playlist_identity_hovered || self.playlist_detail_hovered
    }

    /// One hover edge on the identity or its detail block: record it and start
    /// the timer that settles the block onto it. Entering waits a dwell, so
    /// passing over the identity on the way to the toolbar's controls opens
    /// nothing; leaving waits a short grace. Each zone keeps its own flag, so
    /// crossing between them in either direction (an exit and an enter in
    /// either order) keeps the block open.
    pub(super) fn playlist_strip_hover_edge(
        &mut self,
        zone: PlaylistStripZone,
        entered: bool,
    ) -> iced::Task<QueueMessage> {
        const DWELL: std::time::Duration = std::time::Duration::from_millis(300);
        const GRACE: std::time::Duration = std::time::Duration::from_millis(120);
        match zone {
            PlaylistStripZone::Identity => self.playlist_identity_hovered = entered,
            PlaylistStripZone::Detail => self.playlist_detail_hovered = entered,
        }
        self.playlist_strip_hover_gen = self.playlist_strip_hover_gen.wrapping_add(1);
        let generation = self.playlist_strip_hover_gen;
        let delay = if entered { DWELL } else { GRACE };
        iced::Task::perform(async move { tokio::time::sleep(delay).await }, move |()| {
            QueueMessage::PlaylistStripHoverSettled(generation)
        })
    }

    /// Reset all in-progress within-list drag state — called when a drag ends
    /// (drop, or an aborted / search-swallowed gesture) so a stranded drag can
    /// never keep the ghost alive or drive auto-scroll. The mid-drag unmount
    /// paths (view switch, session reset) call this too, wired in M5.
    pub fn clear_drag(&mut self) {
        self.drag_source = None;
        self.drag_cursor = None;
        self.drag_edge = crate::widgets::drag_column::EdgeZone::None;
        self.drag_target_slot = None;
    }

    /// One cursor move of an in-progress within-list drag: record the live
    /// cursor, edge band, and drop-target slot for the floating ghost + tick
    /// auto-scroll, but ONLY once a pick was accepted (`drag_source` set). A
    /// search-swallowed pick leaves it None, so this stays inert; the consumers
    /// (ghost render, tick auto-scroll) additionally gate on search being empty.
    /// Reads no rows, so the root handler can call it per `CursorMoved` without
    /// touching the queue.
    pub fn track_drag_motion(
        &mut self,
        cursor: iced::Point,
        edge: crate::widgets::drag_column::EdgeZone,
        target_slot: usize,
    ) {
        if !self.common.search_query.is_empty() {
            // A search activated mid-drag — cancel the gesture so it can't
            // resume when the search clears, matching the editor (whose
            // top-level guard clears on every event during a search).
            self.clear_drag();
        } else if self.drag_source.is_some() {
            self.drag_cursor = Some(cursor);
            self.drag_edge = edge;
            self.drag_target_slot = Some(target_slot);
        }
    }
}

// ============================================================================
// ViewPage trait implementation
// ============================================================================

impl super::ViewPage for QueuePage {
    fn common(&self) -> &SlotListPageState {
        &self.common
    }
    fn common_mut(&mut self) -> &mut SlotListPageState {
        &mut self.common
    }

    fn search_input_id(&self) -> &'static str {
        super::QUEUE_SEARCH_ID
    }

    // Queue uses QueueSortMode, not SortMode — sort_mode_selected_message returns None (default).
    fn toggle_sort_order_message(&self) -> Message {
        Message::Queue(QueueMessage::SlotList(SlotListPageMessage::ToggleSortOrder))
    }

    // Queue items are already in the queue, so add_to_queue_message returns None (default).
    // Queue has no reload_message (client-side filtering, no server fetch needed on Escape).

    fn slot_list_message(&self, msg: SlotListPageMessage) -> Message {
        Message::Queue(QueueMessage::SlotList(msg))
    }

    fn uses_horizontal_artwork_column(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_column_visibility_default_leaves_out_what_the_albums_layout_shows() {
        let v = QueueColumnVisibility::default();
        assert!(v.stars);
        // The album's header names it; a song on its own has its cover.
        assert!(!v.album);
        assert!(v.thumbnail);
        assert!(v.duration);
        assert!(v.love);
        // Plays is opt-in (auto-shown only when sort = MostPlayed).
        assert!(!v.plays);
    }

    #[test]
    fn queue_column_visibility_get_set_round_trip() {
        let mut v = QueueColumnVisibility::default();
        v.set(QueueColumn::Album, true);
        assert!(v.get(QueueColumn::Stars));
        v.set(QueueColumn::Stars, false);
        assert!(!v.get(QueueColumn::Stars));
        // Other columns unchanged.
        assert!(v.get(QueueColumn::Album));
        assert!(v.get(QueueColumn::Duration));
        assert!(v.get(QueueColumn::Love));
        assert!(!v.get(QueueColumn::Plays));

        v.set(QueueColumn::Album, false);
        v.set(QueueColumn::Duration, false);
        v.set(QueueColumn::Love, false);
        v.set(QueueColumn::Plays, true);
        assert!(!v.get(QueueColumn::Album));
        assert!(!v.get(QueueColumn::Duration));
        assert!(!v.get(QueueColumn::Love));
        assert!(v.get(QueueColumn::Plays));
    }

    #[test]
    fn queue_column_visibility_default_keeps_genre_off() {
        let v = QueueColumnVisibility::default();
        assert!(!v.genre);
    }

    #[test]
    fn queue_column_visibility_restore_from_reads_settings() {
        use nokkvi_data::types::{player_settings::LivePlayerSettings, view_columns::ViewColumns};

        // Alternating true/false by declaration order so every ADJACENT pair of
        // fields differs. `restore_from` must map each `LivePlayerSettings` field
        // to the matching struct field; a copy-pasted `@ settings_field` token
        // (the realistic drift — duplicating a neighbor) would read a value that
        // differs from the expected one and trip the matching assert below.
        let settings = LivePlayerSettings {
            view_columns: ViewColumns {
                queue_show_select: true,
                queue_show_index: false,
                queue_show_thumbnail: true,
                queue_show_stars: false,
                queue_show_album: true,
                queue_show_duration: false,
                queue_show_love: true,
                queue_show_plays: false,
                queue_show_genre: true,
                ..ViewColumns::default()
            },
            ..Default::default()
        };

        let v = QueueColumnVisibility::restore_from(&settings);
        assert_eq!(v.select, settings.view_columns.queue_show_select);
        assert_eq!(v.index, settings.view_columns.queue_show_index);
        assert_eq!(v.thumbnail, settings.view_columns.queue_show_thumbnail);
        assert_eq!(v.stars, settings.view_columns.queue_show_stars);
        assert_eq!(v.album, settings.view_columns.queue_show_album);
        assert_eq!(v.duration, settings.view_columns.queue_show_duration);
        assert_eq!(v.love, settings.view_columns.queue_show_love);
        assert_eq!(v.plays, settings.view_columns.queue_show_plays);
        assert_eq!(v.genre, settings.view_columns.queue_show_genre);
    }
}
