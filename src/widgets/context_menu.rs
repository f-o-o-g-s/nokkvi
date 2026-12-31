//! Context Menu Widget
//!
//! A generic right-click context menu that wraps any child element.
//! Adapted from Halloy's `widget/context_menu.rs` for our use case.
//!
//! Usage:
//! ```ignore
//! context_menu(
//!     my_button_element,
//!     vec![Entry::Play, Entry::AddToQueue],
//!     |entry, length| entry.view(length, item_id),
//! )
//! ```

use std::slice;

use iced::{
    Element, Event, Length, Point, Rectangle, Size, Theme, Vector, Widget as _,
    advanced::{
        Layout, Renderer as _, Shell, Widget, layout, overlay, renderer,
        widget::{self, tree},
    },
    mouse, touch,
    widget::{button, column, container, row, text},
};

use crate::{
    theme,
    widgets::{
        menu_constants::{
            MENU_ICON_SIZE, MENU_MIN_WIDTH, MENU_TEXT_SIZE, menu_layer_bounds, row_gives_up,
        },
        menu_dismiss,
    },
};

// ============================================================================
// Shared Library Context Menu Entry
// ============================================================================

/// What the rows under a row that opens are, as its menu names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowHolds {
    Songs,
    Albums,
}

/// What a view's row menus need from the app: which menu is open, and the
/// playlist Quick Add adds to.
#[derive(Debug, Clone, Copy, Default)]
pub struct RowMenus<'a> {
    pub open: Option<&'a crate::app_message::OpenMenu>,
    /// The default playlist's name while Quick Add is on and one is set
    /// (`Nokkvi::quick_add_target`): every menu that offers Add to Playlist
    /// then offers that playlist by name above it.
    pub quick_add: Option<&'a str>,
    /// The server keeps a play log (`Nokkvi::shows_play_log`): without one
    /// [`offered`] takes Show Plays out of the menus.
    pub play_log: bool,
}

/// What the playing song's menus can offer beyond what is always there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StripOffers {
    /// Show in File Manager: a local music path is set.
    pub folder: bool,
    /// Show Plays: the server keeps a play log.
    pub plays: bool,
}

/// A menu's `entries` less Show Plays where the server keeps no play log.
pub(crate) fn offered<T>(
    mut entries: Vec<T>,
    menus: RowMenus<'_>,
    is_show_plays: impl Fn(&T) -> bool,
) -> Vec<T> {
    entries.retain(|entry| menus.play_log || !is_show_plays(entry));
    entries
}

/// Context menu entries shared across all library views (albums, songs, artists, genres, playlists).
/// Queue view has its own `QueueContextEntry` with queue-specific actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryContextEntry {
    /// Replace the queue with the rows in their order and play: a day's plays
    /// in the History view, whose Enter folds it.
    Play,
    /// Replace the queue with this collection/selection in a fresh random order
    /// and play from the top (one-shot Shuffle Play; never touches shuffle mode).
    ShufflePlay,
    /// Build a mix of songs like this row (or like the multi-selection, as
    /// one mix), replace the queue with it and play: `update/instant_mix.rs`.
    InstantMix,
    AddToQueue,
    /// Quick Add: add to the default playlist with no dialog. Never in a
    /// menu's own list: [`with_quick_add`] puts it in as the menu is drawn.
    AddToDefaultPlaylist,
    /// Pick the playlist in a dialog.
    AddToPlaylist,
    /// Add this row (or the multi-selection) to the Trawl crate as seeds.
    AddToMix,
    Separator,
    /// The History view with the plays of this song alone. A song row's, and
    /// only where the server keeps a play log ([`offered`]).
    ShowPlays,
    GetInfo,
    /// Copy the row's artist and title: a listen the library has no song for.
    CopyTrackInfo,
    ShowInFolder,
    /// Open Find Similar panel for this song/album/artist
    FindSimilar,
    /// Open Top Songs panel for this artist
    TopSongs,
    /// Open the Similar Artists modal for the row's artist (ListenBrainz).
    SimilarArtists,
    /// Show the rows under this one, or hide them while it is `open`: what
    /// Shift+Enter does. In lists only ([`with_unfold`]).
    Unfold {
        holds: RowHolds,
        open: bool,
    },
    /// Remove this track (by playlist position) from its parent playlist.
    /// Emitted only on child rows under a NON-smart playlist parent — the
    /// server rejects track mutations on smart playlists.
    RemoveFromPlaylist,
    ReplaceQueueWithAllFound,
    AddAllFoundToQueue,
    AddAllFoundToPlaylist,
}

impl LibraryContextEntry {
    /// Whether the entry acts on the selection the clicked row belongs to
    /// (else on the clicked row alone). The selection is read once, and only
    /// for these: reading it clears it (`SlotListPageState::menu_targets`),
    /// so a single-row entry leaves the ticks alone.
    pub(crate) fn takes_selection(self) -> bool {
        match self {
            Self::Play
            | Self::ShufflePlay
            | Self::InstantMix
            | Self::AddToQueue
            | Self::AddToDefaultPlaylist
            | Self::AddToPlaylist
            | Self::AddToMix => true,
            Self::Separator
            | Self::ShowPlays
            | Self::GetInfo
            | Self::CopyTrackInfo
            | Self::ShowInFolder
            | Self::FindSimilar
            | Self::TopSongs
            | Self::SimilarArtists
            | Self::Unfold { .. }
            | Self::RemoveFromPlaylist
            // The Similar tab's whole-list entries take every result.
            | Self::ReplaceQueueWithAllFound
            | Self::AddAllFoundToQueue
            | Self::AddAllFoundToPlaylist => false,
        }
    }
}

/// Join menu `groups` into one entry list with `separator` between them. A
/// group left empty (an entry a flag hides) is skipped, so a menu never
/// starts or ends with a divider and never shows two in a row.
pub(crate) fn join_groups<T: Clone>(groups: &[&[T]], separator: &T) -> Vec<T> {
    let mut entries = Vec::new();
    for group in groups.iter().filter(|group| !group.is_empty()) {
        if !entries.is_empty() {
            entries.push(separator.clone());
        }
        entries.extend_from_slice(group);
    }
    entries
}

// The library row menus read as groups, in one order everywhere: what plays
// now, what adds, what opens a panel, what is about the row, and a
// destructive entry last.

/// Plays now: the row itself, or a mix like it.
const PLAYS: &[LibraryContextEntry] = &[
    LibraryContextEntry::ShufflePlay,
    LibraryContextEntry::InstantMix,
];

/// Adds the row somewhere and leaves playback alone.
const ADDS: &[LibraryContextEntry] = &[
    LibraryContextEntry::AddToQueue,
    LibraryContextEntry::AddToPlaylist,
    LibraryContextEntry::AddToMix,
];

fn library_groups(groups: &[&[LibraryContextEntry]]) -> Vec<LibraryContextEntry> {
    join_groups(groups, &LibraryContextEntry::Separator)
}

/// `entries` with Quick Add's `add` right above their Add to Playlist, for a
/// menu that has one while Quick Add has a playlist to add to.
pub(crate) fn with_quick_add<T>(
    mut entries: Vec<T>,
    quick_add: Option<&str>,
    is_add_to_playlist: impl Fn(&T) -> bool,
    add: T,
) -> Vec<T> {
    if quick_add.is_some()
        && let Some(at) = entries.iter().position(is_add_to_playlist)
    {
        entries.insert(at, add);
    }
    entries
}

/// Context entries for a row that is only played or added: a genre (no info
/// modal and no folder) and an artist's release-type section header (which
/// stands for its albums).
pub(crate) fn batch_entries() -> Vec<LibraryContextEntry> {
    library_groups(&[PLAYS, ADDS])
}

/// The menu of a listen the library has no song for.
pub(crate) fn listen_entries() -> Vec<LibraryContextEntry> {
    vec![LibraryContextEntry::CopyTrackInfo]
}

/// The menu of a day's heading in the History view.
pub(crate) fn day_entries() -> Vec<LibraryContextEntry> {
    let plays: Vec<_> = std::iter::once(LibraryContextEntry::Play)
        .chain(PLAYS.iter().copied())
        .collect();
    library_groups(&[&plays, ADDS])
}

/// Context entries for an album row (Albums view, and the album rows
/// expanded under an artist or a genre).
pub(crate) fn library_entries_with_folder() -> Vec<LibraryContextEntry> {
    library_groups(&[
        PLAYS,
        ADDS,
        &[
            LibraryContextEntry::FindSimilar,
            LibraryContextEntry::SimilarArtists,
        ],
        &[
            LibraryContextEntry::GetInfo,
            LibraryContextEntry::ShowInFolder,
        ],
    ])
}

/// `entries`, the menu of a row that opens, with the one that shows or hides
/// the rows it `holds`: the first of those that open something. For a list,
/// where the count that opens a slot can have left a narrow row.
pub(crate) fn with_unfold(
    entries: &[LibraryContextEntry],
    holds: RowHolds,
    open: bool,
) -> Vec<LibraryContextEntry> {
    let unfold = LibraryContextEntry::Unfold { holds, open };
    let mut groups: Vec<Vec<LibraryContextEntry>> = entries
        .split(|entry| matches!(entry, LibraryContextEntry::Separator))
        .map(<[_]>::to_vec)
        .collect();
    let panels = groups
        .iter_mut()
        .find(|group| matches!(group.first(), Some(LibraryContextEntry::FindSimilar)));
    match panels {
        Some(panels) => panels.insert(0, unfold),
        None => groups.push(vec![unfold]),
    }
    let groups: Vec<_> = groups.iter().map(Vec::as_slice).collect();
    library_groups(&groups)
}

/// Opens a panel about a song: songs like it, its artist's top songs and
/// similar artists.
const SONG_PANELS: &[LibraryContextEntry] = &[
    LibraryContextEntry::FindSimilar,
    LibraryContextEntry::TopSongs,
    LibraryContextEntry::SimilarArtists,
];

const SHOW_PLAYS_ICON: &str = "assets/icons/clock.svg";
const SHOW_PLAYS_LABEL: &str = "Show Plays";

/// About the song row itself.
const SONG_ABOUT: &[LibraryContextEntry] = &[
    LibraryContextEntry::ShowPlays,
    LibraryContextEntry::GetInfo,
    LibraryContextEntry::ShowInFolder,
];

/// Context entries for a track row expanded under a playlist parent: a
/// song row's, then `RemoveFromPlaylist` (destructive, its own last group),
/// which is hidden for smart parents — the server rejects track mutations on
/// smart playlists (error 50/403), so the entry must never be offered there.
pub(crate) fn playlist_child_entries(parent_is_smart: bool) -> Vec<LibraryContextEntry> {
    let remove: &[LibraryContextEntry] = if parent_is_smart {
        &[]
    } else {
        &[LibraryContextEntry::RemoveFromPlaylist]
    };
    library_groups(&[PLAYS, ADDS, SONG_PANELS, SONG_ABOUT, remove])
}

/// Context entries for a song row (Songs view, and the track rows expanded
/// under an album or a playlist). Includes Find Similar + Top Songs.
pub(crate) fn song_entries_with_folder() -> Vec<LibraryContextEntry> {
    library_groups(&[PLAYS, ADDS, SONG_PANELS, SONG_ABOUT])
}

/// Context entries for an artist row (includes Find Similar + Top Songs;
/// no Show in File Manager, since an artist has no folder of its own).
pub(crate) fn artist_entries() -> Vec<LibraryContextEntry> {
    library_groups(&[
        PLAYS,
        ADDS,
        &[
            LibraryContextEntry::FindSimilar,
            LibraryContextEntry::TopSongs,
            LibraryContextEntry::SimilarArtists,
        ],
        &[LibraryContextEntry::GetInfo],
    ])
}

/// Library context menu entries for Similar/Top Songs view: the three
/// whole-list actions lead, and there is no Shuffle Play (Replace Queue
/// with All Found plays the list).
pub(crate) fn similar_entries() -> Vec<LibraryContextEntry> {
    library_groups(&[
        &[
            LibraryContextEntry::ReplaceQueueWithAllFound,
            LibraryContextEntry::AddAllFoundToQueue,
            LibraryContextEntry::AddAllFoundToPlaylist,
        ],
        &[LibraryContextEntry::InstantMix],
        ADDS,
        &[
            LibraryContextEntry::FindSimilar,
            LibraryContextEntry::TopSongs,
            LibraryContextEntry::SimilarArtists,
        ],
        &[
            LibraryContextEntry::ShowPlays,
            LibraryContextEntry::GetInfo,
            LibraryContextEntry::ShowInFolder,
        ],
    ])
}

/// Instant Mix's icon and label in every menu that offers it, shared with
/// Harbour's row (`views::harbour::INSTANT_MIX_ICON` / `INSTANT_MIX_TITLE`)
/// so one feature reads the same wherever it is started.
pub(crate) const INSTANT_MIX_ICON: &str = crate::views::harbour::INSTANT_MIX_ICON;
pub(crate) const INSTANT_MIX_LABEL: &str = crate::views::harbour::INSTANT_MIX_TITLE;

/// Top Songs' icon in every menu (the sparkles it once had in the library
/// menus are Instant Mix's).
pub(crate) const TOP_SONGS_ICON: &str = "assets/icons/star.svg";

/// How much of the default playlist's name its menu row shows: about two
/// lines of the menu's width, with the words around it.
const QUICK_ADD_NAME_CHARS: usize = 20;

/// Quick Add's row, naming the playlist. Shortened here rather than by iced's
/// ellipsis, which starts the second line with the space it broke at.
fn quick_add_label(playlist: Option<&str>) -> String {
    match playlist {
        Some(name) if !name.is_empty() => {
            let name = super::trawl_modal::truncate_label(name, QUICK_ADD_NAME_CHARS);
            format!("Add to \"{name}\"")
        }
        _ => "Add to Default Playlist".to_string(),
    }
}

/// Render a standard library context menu entry. `quick_add` is
/// [`RowMenus::quick_add`].
pub(crate) fn library_entry_view<'a, Message: Clone + 'a>(
    entry: LibraryContextEntry,
    _length: Length,
    quick_add: Option<&str>,
    on_action: impl Fn(LibraryContextEntry) -> Message,
) -> Element<'a, Message> {
    match entry {
        LibraryContextEntry::Play => menu_button(
            Some("assets/icons/play.svg"),
            "Play",
            on_action(LibraryContextEntry::Play),
        ),
        LibraryContextEntry::ShufflePlay => menu_button(
            Some("assets/icons/shuffle.svg"),
            "Shuffle Play",
            on_action(LibraryContextEntry::ShufflePlay),
        ),
        LibraryContextEntry::InstantMix => menu_button(
            Some(INSTANT_MIX_ICON),
            INSTANT_MIX_LABEL,
            on_action(LibraryContextEntry::InstantMix),
        ),
        LibraryContextEntry::AddToQueue => menu_button(
            Some("assets/icons/list-plus.svg"),
            "Add to Queue",
            on_action(LibraryContextEntry::AddToQueue),
        ),
        LibraryContextEntry::AddToDefaultPlaylist => icon_row_of(
            Some("assets/icons/pin.svg"),
            // A name can be one long word, which only a break inside it fits.
            menu_label(&quick_add_label(quick_add))
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                .boxed(),
            on_action(LibraryContextEntry::AddToDefaultPlaylist),
            ROW_AIR,
        ),
        LibraryContextEntry::AddToPlaylist => menu_button(
            Some("assets/icons/list-music.svg"),
            // Beside the one-click add, the dots say this one asks.
            if quick_add.is_some() {
                "Add to Playlist…"
            } else {
                "Add to Playlist"
            },
            on_action(LibraryContextEntry::AddToPlaylist),
        ),
        LibraryContextEntry::AddToMix => menu_button(
            Some("assets/icons/anchor.svg"),
            "Add to Mix",
            on_action(LibraryContextEntry::AddToMix),
        ),
        LibraryContextEntry::Separator => menu_separator(),
        LibraryContextEntry::ShowPlays => menu_button(
            Some(SHOW_PLAYS_ICON),
            SHOW_PLAYS_LABEL,
            on_action(LibraryContextEntry::ShowPlays),
        ),
        LibraryContextEntry::GetInfo => menu_button(
            Some("assets/icons/info.svg"),
            "Get Info",
            on_action(LibraryContextEntry::GetInfo),
        ),
        LibraryContextEntry::CopyTrackInfo => menu_button(
            Some("assets/icons/copy.svg"),
            "Copy Track Info",
            on_action(LibraryContextEntry::CopyTrackInfo),
        ),
        LibraryContextEntry::ShowInFolder => menu_button(
            Some("assets/icons/folder-open.svg"),
            "Show in File Manager",
            on_action(LibraryContextEntry::ShowInFolder),
        ),
        LibraryContextEntry::FindSimilar => menu_button(
            Some("assets/icons/radar.svg"),
            "Find Similar",
            on_action(LibraryContextEntry::FindSimilar),
        ),
        LibraryContextEntry::Unfold { holds, open } => menu_button(
            Some(if open {
                "assets/icons/chevron-up.svg"
            } else {
                "assets/icons/chevron-down.svg"
            }),
            match (holds, open) {
                (RowHolds::Songs, false) => "Show Songs",
                (RowHolds::Songs, true) => "Hide Songs",
                (RowHolds::Albums, false) => "Show Albums",
                (RowHolds::Albums, true) => "Hide Albums",
            },
            on_action(entry),
        ),
        LibraryContextEntry::RemoveFromPlaylist => menu_button(
            Some("assets/icons/list-minus.svg"),
            "Remove from Playlist",
            on_action(LibraryContextEntry::RemoveFromPlaylist),
        ),
        LibraryContextEntry::TopSongs => menu_button(
            Some(TOP_SONGS_ICON),
            "Top Songs",
            on_action(LibraryContextEntry::TopSongs),
        ),
        LibraryContextEntry::SimilarArtists => menu_button(
            Some("assets/icons/compass.svg"),
            "Similar Artists",
            on_action(LibraryContextEntry::SimilarArtists),
        ),
        LibraryContextEntry::ReplaceQueueWithAllFound => menu_button(
            Some("assets/icons/circle-play.svg"),
            "Replace Queue with All Found",
            on_action(LibraryContextEntry::ReplaceQueueWithAllFound),
        ),
        LibraryContextEntry::AddAllFoundToQueue => menu_button(
            Some("assets/icons/list-tree.svg"),
            "Add All Found to Queue",
            on_action(LibraryContextEntry::AddAllFoundToQueue),
        ),
        LibraryContextEntry::AddAllFoundToPlaylist => menu_button(
            Some("assets/icons/library.svg"),
            "Create Playlist from All Found",
            on_action(LibraryContextEntry::AddAllFoundToPlaylist),
        ),
    }
}

// ============================================================================
// Strip Context Menu Entry (now-playing metadata strip)
// ============================================================================

/// Context menu entries for the track info strip (now-playing metadata).
#[derive(Debug, Clone, Copy)]
pub enum StripContextEntry {
    GoToQueue,
    GoToAlbum,
    GoToArtist,
    Separator,
    CopyTrackInfo,
    ToggleStar,
    ShowPlays,
    ShowInFolder,
    /// A mix like the song the strip names: it keeps its place (playing, or
    /// resumed from a pause) and the mix replaces the rest of the queue.
    InstantMix,
    FindSimilar,
    TopSongs,
}

/// Build strip context menu entries, grouped like the row menus: where to
/// go, what plays now, what opens a panel, then the track itself.
pub(crate) fn strip_entries(offers: StripOffers) -> Vec<StripContextEntry> {
    let track: Vec<_> = [
        (true, StripContextEntry::CopyTrackInfo),
        (true, StripContextEntry::ToggleStar),
        (offers.plays, StripContextEntry::ShowPlays),
        (offers.folder, StripContextEntry::ShowInFolder),
    ]
    .into_iter()
    .filter_map(|(there, entry)| there.then_some(entry))
    .collect();
    join_groups(
        &[
            &[
                StripContextEntry::GoToQueue,
                StripContextEntry::GoToAlbum,
                StripContextEntry::GoToArtist,
            ],
            &[StripContextEntry::InstantMix],
            &[StripContextEntry::FindSimilar, StripContextEntry::TopSongs],
            &track,
        ],
        &StripContextEntry::Separator,
    )
}

/// One row of a strip menu: an action on the playing song, or, on the
/// Metadata Strip pane's menu only, a row of the pane's settings.
#[derive(Debug, Clone)]
pub(crate) enum StripMenuRow<Message> {
    Action(StripContextEntry),
    Setting(PanelMenuEntry<Message>),
}

/// The rows of a strip menu: the playing song's actions (none while a
/// station plays), then `settings`, the groups of the pane's settings. The
/// strip on a bar and the Track Info panel pass no settings.
pub(crate) fn strip_menu_rows<Message>(
    is_radio: bool,
    offers: StripOffers,
    settings: Vec<Vec<PanelMenuEntry<Message>>>,
) -> Vec<StripMenuRow<Message>> {
    let actions = if is_radio {
        Vec::new()
    } else {
        strip_entries(offers)
    };
    let settings = join_panel_groups_under(!actions.is_empty(), settings);
    actions
        .into_iter()
        .map(StripMenuRow::Action)
        .chain(settings.into_iter().map(StripMenuRow::Setting))
        .collect()
}

/// Render a strip context menu entry.
/// `is_starred`: whether the currently playing track is starred.
pub(crate) fn strip_entry_view<'a, Message: Clone + 'a>(
    entry: StripContextEntry,
    _length: Length,
    is_starred: bool,
    on_action: impl Fn(StripContextEntry) -> Message,
) -> Element<'a, Message> {
    match entry {
        StripContextEntry::GoToQueue => menu_button(
            Some("assets/icons/list-music.svg"),
            "Go to Queue",
            on_action(StripContextEntry::GoToQueue),
        ),
        StripContextEntry::GoToAlbum => menu_button(
            Some("assets/icons/disc-3.svg"),
            "Go to Album",
            on_action(StripContextEntry::GoToAlbum),
        ),
        StripContextEntry::GoToArtist => menu_button(
            Some("assets/icons/mic.svg"),
            "Go to Artist",
            on_action(StripContextEntry::GoToArtist),
        ),
        StripContextEntry::Separator => menu_separator(),
        StripContextEntry::ShowPlays => menu_button(
            Some(SHOW_PLAYS_ICON),
            SHOW_PLAYS_LABEL,
            on_action(StripContextEntry::ShowPlays),
        ),
        StripContextEntry::CopyTrackInfo => menu_button(
            Some("assets/icons/copy.svg"),
            "Copy Track Info",
            on_action(StripContextEntry::CopyTrackInfo),
        ),
        StripContextEntry::ToggleStar => {
            let (icon, label) = if is_starred {
                ("assets/icons/star-filled.svg", "Unlove")
            } else {
                ("assets/icons/star.svg", "Love")
            };
            menu_button(Some(icon), label, on_action(StripContextEntry::ToggleStar))
        }
        StripContextEntry::ShowInFolder => menu_button(
            Some("assets/icons/folder-open.svg"),
            "Show in File Manager",
            on_action(StripContextEntry::ShowInFolder),
        ),
        StripContextEntry::InstantMix => menu_button(
            Some(INSTANT_MIX_ICON),
            INSTANT_MIX_LABEL,
            on_action(StripContextEntry::InstantMix),
        ),
        StripContextEntry::FindSimilar => menu_button(
            Some("assets/icons/radar.svg"),
            "Find Similar",
            on_action(StripContextEntry::FindSimilar),
        ),
        StripContextEntry::TopSongs => menu_button(
            Some(TOP_SONGS_ICON),
            "Top Songs",
            on_action(StripContextEntry::TopSongs),
        ),
    }
}

// ============================================================================
// Radio Context Menu Entry
// ============================================================================

/// Context menu entries for internet radio stations.
#[derive(Debug, Clone, Copy)]
pub(crate) enum RadioContextEntry {
    Edit,
    Delete,
    Separator,
    CopyStreamUrl,
    /// Pick an image file and upload it as the station's custom logo.
    SetArtwork,
    /// Delete the uploaded logo server-side; automatic artwork (ICY
    /// now-playing / tower glyph) returns. Listed only when the station
    /// actually has an uploaded logo.
    ResetArtwork,
    RefreshArtwork,
}

/// Radio-station context entries, in three groups: the station, its
/// artwork, and Delete on its own at the end. `has_custom_art` (the
/// station's `logo_cover_art().is_some()`) gates the "Reset Artwork" entry —
/// there is nothing to reset on a station without an uploaded logo.
pub(crate) fn radio_entries(has_custom_art: bool) -> Vec<RadioContextEntry> {
    let artwork: &[RadioContextEntry] = if has_custom_art {
        &[
            RadioContextEntry::SetArtwork,
            RadioContextEntry::ResetArtwork,
            RadioContextEntry::RefreshArtwork,
        ]
    } else {
        &[
            RadioContextEntry::SetArtwork,
            RadioContextEntry::RefreshArtwork,
        ]
    };
    join_groups(
        &[
            &[RadioContextEntry::Edit, RadioContextEntry::CopyStreamUrl],
            artwork,
            &[RadioContextEntry::Delete],
        ],
        &RadioContextEntry::Separator,
    )
}

pub(crate) fn radio_entry_view<'a, Message: Clone + 'a>(
    entry: RadioContextEntry,
    _length: Length,
    on_action: impl Fn(RadioContextEntry) -> Message,
) -> Element<'a, Message> {
    match entry {
        RadioContextEntry::Edit => menu_button(
            Some("assets/icons/pencil.svg"),
            "Edit Station",
            on_action(RadioContextEntry::Edit),
        ),
        RadioContextEntry::CopyStreamUrl => menu_button(
            Some("assets/icons/copy.svg"),
            "Copy Stream URL",
            on_action(RadioContextEntry::CopyStreamUrl),
        ),
        // The three artwork rows delegate to the PanelMenuEntry constructors
        // so the icon + label vocabulary has ONE definition shared with the
        // artwork-panel menus (and the playlist row menu) — a future rename
        // can't fork the wording between surfaces.
        RadioContextEntry::SetArtwork => {
            PanelMenuEntry::set_custom_artwork(on_action(RadioContextEntry::SetArtwork)).view()
        }
        RadioContextEntry::ResetArtwork => {
            PanelMenuEntry::reset_artwork(on_action(RadioContextEntry::ResetArtwork)).view()
        }
        RadioContextEntry::RefreshArtwork => {
            PanelMenuEntry::refresh_artwork(on_action(RadioContextEntry::RefreshArtwork)).view()
        }
        RadioContextEntry::Delete => menu_button(
            Some("assets/icons/trash-2.svg"),
            "Delete Station",
            on_action(RadioContextEntry::Delete),
        ),
        RadioContextEntry::Separator => menu_separator(),
    }
}

// ============================================================================
// Artwork-Panel Menu Entry
// ============================================================================

/// One entry of a view's large-artwork-panel right-click menu: a static icon +
/// label pair and the message it dispatches. The panel helpers in
/// `widgets::base_slot_list_layout` take a `Vec<PanelMenuEntry<Message>>` and
/// wrap the panel in a [`context_menu`] when the list is non-empty — views
/// declare their entries with the constructors below instead of the old
/// hardcoded single "Refresh Artwork" action.
#[derive(Debug, Clone)]
pub(crate) struct PanelMenuEntry<Message> {
    pub icon: &'static str,
    pub label: &'static str,
    pub message: Message,
    /// What the row leads with: its icon, or a choice's check box.
    pub mark: PanelMenuMark,
    /// What is drawn above the row: nothing, or the start of a group.
    pub lead: PanelMenuLead,
}

/// What a panel-menu row leads with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelMenuMark {
    /// The entry's icon: an action.
    Icon,
    /// A check box: one of a set of choices, ticked on the one in force, or
    /// an on/off setting, ticked while it is on.
    Choice(bool),
}

/// What a panel-menu row has above it. The panel menus read as groups like
/// the row menus do: a divider between groups, and a title over a group of
/// choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelMenuLead {
    None,
    /// A divider: the row starts a group.
    Divider,
    /// A divider and the group's title.
    Title(&'static str),
    /// The group's title alone: a titled group that opens the menu has
    /// nothing above it to divide from.
    Heading(&'static str),
    /// The menu's own title alone ([`with_menu_title`]) over a row that
    /// opens no titled group. Drawn as a title, not a group's heading.
    MenuTitle(&'static str),
    /// The menu's own title, then a divider and the group's title: a menu
    /// that names what it is about ([`with_menu_title`]) and opens on a
    /// titled group.
    Headings(&'static str, &'static str),
}

impl<Message> PanelMenuEntry<Message> {
    /// "Refresh Artwork" — evict + re-fetch the entity's artwork.
    pub(crate) fn refresh_artwork(message: Message) -> Self {
        Self {
            icon: "assets/icons/refresh-cw.svg",
            label: "Refresh Artwork",
            message,
            mark: PanelMenuMark::Icon,
            lead: PanelMenuLead::None,
        }
    }

    /// "Set Custom Artwork…" — open the native file picker and upload.
    pub(crate) fn set_custom_artwork(message: Message) -> Self {
        Self {
            icon: "assets/icons/folder-open.svg",
            label: "Set Custom Artwork…",
            message,
            mark: PanelMenuMark::Icon,
            lead: PanelMenuLead::None,
        }
    }

    /// "Player Style…", the last entry of the song's menu on the card: that
    /// menu covers a good part of the card, so the way back to the bar is on
    /// it too.
    pub(crate) fn player_style(message: Message) -> Self {
        Self {
            icon: "assets/icons/settings.svg",
            label: "Player Style…",
            message,
            mark: PanelMenuMark::Icon,
            lead: PanelMenuLead::None,
        }
    }

    /// "Enter Theater Mode" — the Queue cover's way into the now-playing
    /// layout.
    pub(crate) fn enter_theater(message: Message) -> Self {
        Self {
            icon: "assets/icons/maximize-2.svg",
            label: "Enter Theater Mode",
            message,
            mark: PanelMenuMark::Icon,
            lead: PanelMenuLead::None,
        }
    }

    /// "Exit Theater Mode" — leave the now-playing layout (Theater Mode's
    /// panel menu).
    pub(crate) fn exit_theater(message: Message) -> Self {
        Self {
            icon: "assets/icons/minimize-2.svg",
            label: "Exit Theater Mode",
            message,
            mark: PanelMenuMark::Icon,
            lead: PanelMenuLead::None,
        }
    }

    /// One choice of the Cover Pane Fit setting, on the menu of a pane that
    /// shows the cover; `active` ticks the one in force.
    pub(crate) fn cover_fit(
        fit: nokkvi_data::types::player_settings::CoverPaneFit,
        active: bool,
        message: Message,
    ) -> Self {
        use nokkvi_data::types::player_settings::CoverPaneFit;
        Self {
            // A choice draws its check box; the icon is unused.
            icon: super::checkbox_glyph::CHECK_SVG_PATH,
            label: match fit {
                CoverPaneFit::Native => "Native Shape",
                CoverPaneFit::Crop => "Crop to Fill",
                CoverPaneFit::Stretch => "Stretch to Fill",
            },
            message,
            mark: PanelMenuMark::Choice(active),
            lead: PanelMenuLead::None,
        }
    }

    /// A check-box row: one choice of a setting (`checked` on the one in
    /// force) or an on/off setting (`checked` while it is on). `label` is
    /// the Settings row's own word for it.
    pub(crate) fn check(label: &'static str, checked: bool, message: Message) -> Self {
        Self {
            // A check row draws its check box; the icon is unused.
            icon: super::checkbox_glyph::CHECK_SVG_PATH,
            label,
            message,
            mark: PanelMenuMark::Choice(checked),
            lead: PanelMenuLead::None,
        }
    }

    /// "Reset to Defaults": put every setting the menu lists back to its
    /// default.
    pub(crate) fn reset_to_defaults(message: Message) -> Self {
        Self {
            icon: "assets/icons/rotate-ccw.svg",
            label: "Reset to Defaults",
            message,
            mark: PanelMenuMark::Icon,
            lead: PanelMenuLead::None,
        }
    }

    /// This entry as the first of a titled group of choices.
    #[must_use]
    pub(crate) fn starts_titled_group(mut self, title: &'static str) -> Self {
        self.lead = PanelMenuLead::Title(title);
        self
    }

    /// "Reset Artwork" — delete the custom image so the automatic art returns.
    pub(crate) fn reset_artwork(message: Message) -> Self {
        Self {
            icon: "assets/icons/rotate-ccw.svg",
            label: "Reset Artwork",
            message,
            mark: PanelMenuMark::Icon,
            lead: PanelMenuLead::None,
        }
    }

    /// "Next Preset" — MilkDrop: jump to another preset.
    pub(crate) fn next_preset(message: Message) -> Self {
        Self {
            icon: "assets/icons/skip-forward.svg",
            label: "Next Preset",
            message,
            mark: PanelMenuMark::Icon,
            lead: PanelMenuLead::None,
        }
    }

    /// "Choose Preset…" — MilkDrop: open the preset picker.
    pub(crate) fn choose_preset(message: Message) -> Self {
        Self {
            icon: "assets/icons/list.svg",
            label: "Choose Preset…",
            message,
            mark: PanelMenuMark::Icon,
            lead: PanelMenuLead::None,
        }
    }

    /// "Previous Preset" — MilkDrop: go back to the preset before this one.
    pub(crate) fn previous_preset(message: Message) -> Self {
        Self {
            icon: "assets/icons/skip-back.svg",
            label: "Previous Preset",
            message,
            mark: PanelMenuMark::Icon,
            lead: PanelMenuLead::None,
        }
    }

    /// "Lock Preset" / "Unlock Preset" — MilkDrop: stop or resume the timer.
    pub(crate) fn lock_preset(locked: bool, message: Message) -> Self {
        let (icon, label) = if locked {
            ("assets/icons/lock-open.svg", "Unlock Preset")
        } else {
            ("assets/icons/lock.svg", "Lock Preset")
        };
        Self {
            icon,
            label,
            message,
            mark: PanelMenuMark::Icon,
            lead: PanelMenuLead::None,
        }
    }

    /// "Favorite Preset" / "Unfavorite Preset" — MilkDrop curation.
    pub(crate) fn favorite_preset(is_favorite: bool, message: Message) -> Self {
        Self {
            icon: "assets/icons/heart.svg",
            label: if is_favorite {
                "Unfavorite Preset"
            } else {
                "Favorite Preset"
            },
            message,
            mark: PanelMenuMark::Icon,
            lead: PanelMenuLead::None,
        }
    }

    /// "Never Show This Preset" — MilkDrop curation: hide it for good.
    pub(crate) fn hide_preset(message: Message) -> Self {
        Self {
            icon: "assets/icons/eye-off.svg",
            label: "Never Show This Preset",
            message,
            mark: PanelMenuMark::Icon,
            lead: PanelMenuLead::None,
        }
    }

    /// The same row sending `f` of its message: a view's panel entry as a
    /// row of the root's menu (the pane layout's Browsing Art pane lists the
    /// followed view's entries in its own menu).
    pub(crate) fn map<B>(self, f: impl FnOnce(Message) -> B) -> PanelMenuEntry<B> {
        PanelMenuEntry {
            icon: self.icon,
            label: self.label,
            message: f(self.message),
            mark: self.mark,
            lead: self.lead,
        }
    }

    /// Render this entry as a standard menu row. Consumes the entry (the
    /// message moves into the button).
    pub(crate) fn view<'a>(self) -> Element<'a, Message>
    where
        Message: Clone + 'a,
    {
        self.view_with_air(ROW_AIR)
    }

    /// [`Self::view`] with `air` px over and under the row's words
    /// ([`ContextMenu::tightening`]).
    pub(crate) fn view_with_air<'a>(self, air: f32) -> Element<'a, Message>
    where
        Message: Clone + 'a,
    {
        let row = match self.mark {
            PanelMenuMark::Icon => icon_row(Some(self.icon), self.label, self.message, air),
            PanelMenuMark::Choice(checked) => choice_row(self.label, checked, self.message, air),
        };
        match self.lead {
            PanelMenuLead::None => row,
            PanelMenuLead::Divider => column![menu_separator(), row].boxed(),
            PanelMenuLead::Title(title) => {
                column![menu_separator(), menu_group_title(title), row].boxed()
            }
            PanelMenuLead::Heading(title) => column![menu_group_title(title), row].boxed(),
            PanelMenuLead::MenuTitle(title) => column![menu_title(title), row].boxed(),
            PanelMenuLead::Headings(menu, group) => column![
                menu_title(menu),
                menu_separator(),
                menu_group_title(group),
                row
            ]
            .boxed(),
        }
    }
}

/// `entries`, a joined panel menu, under `title`: a title over the first
/// row, naming what the menu is about (the Browsing Art pane's says what it
/// follows right now). The first row keeps its group's title under it,
/// divided from the menu's; the menu's title is drawn brighter and bolder
/// ([`menu_title`]) so the two never read as two headings in a row. No
/// rows, no title.
pub(crate) fn with_menu_title<Message>(
    title: &'static str,
    mut entries: Vec<PanelMenuEntry<Message>>,
) -> Vec<PanelMenuEntry<Message>> {
    if let Some(first) = entries.first_mut() {
        first.lead = match first.lead {
            PanelMenuLead::None | PanelMenuLead::Divider | PanelMenuLead::MenuTitle(_) => {
                PanelMenuLead::MenuTitle(title)
            }
            PanelMenuLead::Title(group)
            | PanelMenuLead::Heading(group)
            | PanelMenuLead::Headings(_, group) => PanelMenuLead::Headings(title, group),
        };
    }
    entries
}

/// Join panel-menu `groups` into one entry list, a divider above the first
/// entry of every group but the first. An empty group is skipped, and a
/// group whose first entry already carries a title keeps it (the title draws
/// the divider; a titled group that opens the menu keeps the title alone).
pub(crate) fn join_panel_groups<Message>(
    groups: Vec<Vec<PanelMenuEntry<Message>>>,
) -> Vec<PanelMenuEntry<Message>> {
    join_panel_groups_under(false, groups)
}

/// [`join_panel_groups`] for groups that go under other rows of a menu
/// (`rows_above`: the strip's song actions over the Metadata Strip pane's
/// settings), so the first group is divided from them too.
pub(crate) fn join_panel_groups_under<Message>(
    rows_above: bool,
    groups: Vec<Vec<PanelMenuEntry<Message>>>,
) -> Vec<PanelMenuEntry<Message>> {
    let mut entries: Vec<PanelMenuEntry<Message>> = Vec::new();
    for group in groups {
        let first_of_menu = !rows_above && entries.is_empty();
        for (index, mut entry) in group.into_iter().enumerate() {
            if index == 0 {
                entry.lead = match (first_of_menu, entry.lead) {
                    // The menu's first row has nothing above it to divide from.
                    (true, PanelMenuLead::None | PanelMenuLead::Divider) => PanelMenuLead::None,
                    (true, PanelMenuLead::Title(title) | PanelMenuLead::Heading(title)) => {
                        PanelMenuLead::Heading(title)
                    }
                    // A menu's title stays on the menu's first row only.
                    (true, lead @ (PanelMenuLead::Headings(..) | PanelMenuLead::MenuTitle(_))) => {
                        lead
                    }
                    (
                        false,
                        PanelMenuLead::None | PanelMenuLead::Divider | PanelMenuLead::MenuTitle(_),
                    ) => PanelMenuLead::Divider,
                    (
                        false,
                        PanelMenuLead::Title(title)
                        | PanelMenuLead::Heading(title)
                        | PanelMenuLead::Headings(_, title),
                    ) => PanelMenuLead::Title(title),
                };
            }
            entries.push(entry);
        }
    }
    entries
}

/// The MilkDrop rows of the cover panels' menus and the Now Playing card's, in menu
/// order; `map` wraps each control in the host's message type.
pub(crate) fn milkdrop_panel_entries<Message>(
    locked: bool,
    is_favorite: bool,
    map: impl Fn(crate::app_message::MilkdropControl) -> Message,
) -> Vec<PanelMenuEntry<Message>> {
    use crate::app_message::MilkdropControl as C;
    vec![
        PanelMenuEntry::next_preset(map(C::Next)),
        PanelMenuEntry::previous_preset(map(C::Previous)),
        PanelMenuEntry::choose_preset(map(C::ChoosePreset)),
        PanelMenuEntry::lock_preset(locked, map(C::ToggleLock)),
        PanelMenuEntry::favorite_preset(is_favorite, map(C::ToggleFavorite)),
        PanelMenuEntry::hide_preset(map(C::Hide)),
    ]
}

// ============================================================================
// Helper: Resolve per-instance open state from the root menu coordinator
// ============================================================================

/// Returns `(is_open, open_position)` for a `context_menu` instance keyed by
/// `id`, derived from the root-level `Nokkvi.open_menu`. Use this at each call
/// site to drive the controlled `is_open` / `open_position` props.
pub(crate) fn open_state_for(
    open_menu: Option<&crate::app_message::OpenMenu>,
    id: &crate::app_message::ContextMenuId,
) -> (bool, Option<Point>) {
    match open_menu {
        Some(crate::app_message::OpenMenu::Context {
            id: open_id,
            position,
        }) if open_id == id => (true, Some(*position)),
        _ => (false, None),
    }
}

/// Resolve the `(is_open, open_position, on_change)` trio every artwork-panel
/// call site builds for `ContextMenuId::ArtworkPanel(view)`.
///
/// The returned closure maps the controlled-component callback (`Some(p)` →
/// open at `p`, `None` → close) into the view's per-page `SetOpenMenu` message
/// constructor. Each library view's `view.rs` previously inlined the same
/// 18-line block; this helper collapses it to a single `let` destructure.
pub(crate) fn artwork_panel_open_state<M>(
    view: crate::View,
    open_menu: Option<&crate::app_message::OpenMenu>,
    on_set_open_menu: impl Fn(Option<crate::app_message::OpenMenu>) -> M + Clone,
) -> (bool, Option<Point>, impl Fn(Option<Point>) -> M + Clone) {
    panel_menu_open_state(
        crate::app_message::ContextMenuId::ArtworkPanel(view),
        open_menu,
        on_set_open_menu,
    )
}

/// The `(is_open, open_position, on_change)` trio for any single-instance
/// panel menu keyed by `id` — the shared body behind
/// [`artwork_panel_open_state`], also used by Theater Mode's panel
/// (`ContextMenuId::TheaterPanel`).
pub(crate) fn panel_menu_open_state<M>(
    id: crate::app_message::ContextMenuId,
    open_menu: Option<&crate::app_message::OpenMenu>,
    on_set_open_menu: impl Fn(Option<crate::app_message::OpenMenu>) -> M + Clone,
) -> (bool, Option<Point>, impl Fn(Option<Point>) -> M + Clone) {
    let (is_open, position) = open_state_for(open_menu, &id);
    let on_change = move |position: Option<Point>| match position {
        Some(p) => on_set_open_menu(Some(crate::app_message::OpenMenu::Context {
            id: id.clone(),
            position: p,
        })),
        None => on_set_open_menu(None),
    };
    (is_open, position, on_change)
}

// ============================================================================
// Public API
// ============================================================================

/// Create a context menu wrapping the given base element.
///
/// Controlled component: `is_open` and `open_position` are passed in by the
/// parent (derived from `Nokkvi.open_menu`), and the widget emits
/// `on_open_change(Some(cursor_pos))` when the user right-clicks the base or
/// `on_open_change(None)` when the menu should close. The parent stashes the
/// position into `OpenMenu::Context { id, position }` so the next render
/// passes it back here.
///
/// - `base` — the wrapped content (e.g., a slot list slot button)
/// - `entries` — menu items to show when opened
/// - `entry_view` — renders each entry into an `Element`; receives the entry
///   and a `Length` hint (use `Length::Fill` for full-width buttons)
/// - `is_open` — whether this widget instance owns the currently open menu
/// - `open_position` — anchor point for the overlay (passed in from parent)
/// - `on_open_change` — emitted with `Some(cursor_pos)` to request open or
///   `None` to request close
pub(crate) fn context_menu<'a, T, Message>(
    base: Element<'a, Message>,
    entries: Vec<T>,
    entry_view: impl Fn(T, Length) -> Element<'a, Message> + 'a,
    is_open: bool,
    open_position: Option<Point>,
    on_open_change: impl Fn(Option<Point>) -> Message + 'a,
) -> ContextMenu<'a, T, Message> {
    ContextMenu {
        base,
        entries,
        entry_view: Box::new(entry_view),
        on_open_change: Box::new(on_open_change),
        is_open,
        open_position,
        menu: None,
        inner_first: false,
        tight_view: None,
    }
}

/// Wrap a slot-list row with a standard library context menu.
///
/// Pass the bare `XxxMessage::ContextMenuAction` tuple-variant constructor as
/// `on_context_action`: the helper supplies `item_index` as the first argument.
/// Pass `XxxMessage::SetOpenMenu` as `on_set_open_menu`.
pub(crate) fn wrap_library_row<'a, Message>(
    view: crate::View,
    item_index: usize,
    base: Element<'a, Message>,
    entries: Vec<LibraryContextEntry>,
    menus: RowMenus<'a>,
    on_context_action: impl Fn(usize, LibraryContextEntry) -> Message + 'a,
    on_set_open_menu: impl Fn(Option<crate::app_message::OpenMenu>) -> Message + 'a,
) -> Element<'a, Message>
where
    Message: Clone + 'a,
{
    wrap_with_library_menu(
        crate::app_message::ContextMenuId::LibraryRow { view, item_index },
        base,
        entries,
        menus,
        move |entry| on_context_action(item_index, entry),
        on_set_open_menu,
    )
}

/// Like [`wrap_library_row`] for Similar/TopSongs rows, which use
/// `ContextMenuId::SimilarRow` instead of `LibraryRow`.
pub(crate) fn wrap_similar_row<'a, Message>(
    item_index: usize,
    base: Element<'a, Message>,
    entries: Vec<LibraryContextEntry>,
    menus: RowMenus<'a>,
    on_context_action: impl Fn(usize, LibraryContextEntry) -> Message + 'a,
    on_set_open_menu: impl Fn(Option<crate::app_message::OpenMenu>) -> Message + 'a,
) -> Element<'a, Message>
where
    Message: Clone + 'a,
{
    wrap_with_library_menu(
        crate::app_message::ContextMenuId::SimilarRow(item_index),
        base,
        entries,
        menus,
        move |entry| on_context_action(item_index, entry),
        on_set_open_menu,
    )
}

/// `base` under the right-click menu `cm_id`, its `entries` the library's. Its
/// open state and its opening and closing are handled here, in one place.
pub(crate) fn wrap_with_library_menu<'a, Message>(
    cm_id: crate::app_message::ContextMenuId,
    base: Element<'a, Message>,
    entries: Vec<LibraryContextEntry>,
    menus: RowMenus<'a>,
    on_entry: impl Fn(LibraryContextEntry) -> Message + 'a,
    on_set_open_menu: impl Fn(Option<crate::app_message::OpenMenu>) -> Message + 'a,
) -> Element<'a, Message>
where
    Message: Clone + 'a,
{
    let (cm_open, cm_position) = open_state_for(menus.open, &cm_id);
    let entries = offered(entries, menus, |entry| {
        matches!(entry, LibraryContextEntry::ShowPlays)
    });
    let entries = with_quick_add(
        entries,
        menus.quick_add,
        |entry| matches!(entry, LibraryContextEntry::AddToPlaylist),
        LibraryContextEntry::AddToDefaultPlaylist,
    );
    context_menu(
        base,
        entries,
        move |entry, length| library_entry_view(entry, length, menus.quick_add, &on_entry),
        cm_open,
        cm_position,
        move |position| match position {
            Some(p) => on_set_open_menu(Some(crate::app_message::OpenMenu::Context {
                id: cm_id.clone(),
                position: p,
            })),
            None => on_set_open_menu(None),
        },
    )
    .boxed()
}

/// Wrap a now-playing strip with the strip context menu (Go to Queue/Album/
/// Artist, Copy Track Info, Love/Unlove, Find Similar, Top Songs, optional
/// Show in File Manager).
///
/// Shared by the three strip placements (player-bar strip, top strip,
/// merged nav-bar strip), which differ only in their message type. Radio
/// playback gets NO context menu: `is_radio` returns the bare strip, exactly
/// preserving each placement's conditional widget-tree shape.
///
/// `on_action` / `on_set_open_menu` are fn pointers on purpose — all call
/// sites pass bare tuple-variant constructors (`*Message::StripContextAction`
/// / `*Message::SetOpenMenu`); loosen to `impl Fn + Clone` only if a future
/// caller needs captures.
pub(crate) fn wrap_strip_context_menu<'a, Message: Clone + 'a>(
    base: Element<'a, Message>,
    is_radio: bool,
    offers: StripOffers,
    is_starred: bool,
    open_state: (bool, Option<Point>),
    on_action: fn(StripContextEntry) -> Message,
    on_set_open_menu: fn(Option<crate::app_message::OpenMenu>) -> Message,
) -> Element<'a, Message> {
    wrap_strip_context_menu_as(
        crate::app_message::ContextMenuId::Strip,
        base,
        is_radio,
        offers,
        is_starred,
        open_state,
        on_action,
        on_set_open_menu,
        Vec::new(),
    )
}

/// [`wrap_strip_context_menu`] under a menu id of the caller's: a second
/// surface that shows the playing track (the pane layout's Track Info
/// panel) can be on screen beside the strip, and two menus under one id
/// would both open on one right-click.
///
/// `settings` are the groups of settings the surface's own menu lists under
/// the song's actions (the Metadata Strip pane; empty elsewhere). A surface
/// that lists some keeps its menu while a station plays, with the settings
/// alone.
#[expect(
    clippy::too_many_arguments,
    reason = "the strip menu's inputs plus the id and the pane's settings; a struct would only \
              rename the list"
)]
pub(crate) fn wrap_strip_context_menu_as<'a, Message: Clone + 'a>(
    id: crate::app_message::ContextMenuId,
    base: Element<'a, Message>,
    is_radio: bool,
    offers: StripOffers,
    is_starred: bool,
    open_state: (bool, Option<Point>),
    on_action: fn(StripContextEntry) -> Message,
    on_set_open_menu: fn(Option<crate::app_message::OpenMenu>) -> Message,
    settings: Vec<Vec<PanelMenuEntry<Message>>>,
) -> Element<'a, Message> {
    let rows = strip_menu_rows(is_radio, offers, settings);
    if rows.is_empty() {
        return base;
    }
    let (is_open, position) = open_state;
    context_menu(
        base,
        rows,
        move |row, length| match row {
            StripMenuRow::Action(entry) => strip_entry_view(entry, length, is_starred, on_action),
            StripMenuRow::Setting(entry) => entry.view(),
        },
        is_open,
        position,
        move |position| match position {
            Some(p) => on_set_open_menu(Some(crate::app_message::OpenMenu::Context {
                id: id.clone(),
                position: p,
            })),
            None => on_set_open_menu(None),
        },
    )
    .boxed()
}

// ============================================================================
// Widget
// ============================================================================

pub(crate) struct ContextMenu<'a, T, Message> {
    base: Element<'a, Message>,
    entries: Vec<T>,
    entry_view: Box<dyn Fn(T, Length) -> Element<'a, Message> + 'a>,
    /// Emitted with `Some(cursor_pos)` to request open or `None` to request
    /// close. Pure state-change request — the actual open/close happens after
    /// the parent dispatches `Message::SetOpenMenu`.
    on_open_change: Box<dyn Fn(Option<Point>) -> Message + 'a>,
    /// Whether this widget instance owns the currently open menu (controlled
    /// by parent via `Nokkvi.open_menu`).
    is_open: bool,
    /// Anchor point for the overlay when open (passed in from parent).
    open_position: Option<Point>,
    /// Cached menu element, rebuilt when opening.
    menu: Option<Element<'a, Message>>,
    /// Set by [`Self::inner_menus_first`].
    inner_first: bool,
    /// Set by [`Self::tightening`].
    tight_view: Option<TightView<'a, T, Message>>,
}

/// A row with the given air over and under its words, in place of
/// [`ROW_AIR`].
type TightView<'a, T, Message> = Box<dyn Fn(T, f32) -> Element<'a, Message> + 'a>;

impl<'a, T, Message> ContextMenu<'a, T, Message> {
    /// Let a window lower than the menu take air off its rows, drawn by
    /// `view`, down to [`LEAST_ROW_AIR`]: only what is left over then scrolls.
    pub(crate) fn tightening(mut self, view: impl Fn(T, f32) -> Element<'a, Message> + 'a) -> Self {
        self.tight_view = Some(Box::new(view));
        self
    }

    /// Let a right press reach the base first, and open this menu only when
    /// nothing in the base took it. For a menu around a surface that holds
    /// menus of its own (the player bar's, around a metadata strip with its
    /// song menu): by default this widget takes the press before its base
    /// sees it, so the inner menu would never open.
    pub(crate) fn inner_menus_first(mut self) -> Self {
        self.inner_first = true;
        self
    }
}

/// Tree-state. Open/closed and position both live on the parent now; only the
/// overlay's persistent widget tree (button hover/press state) stays here.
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

impl<T, Message> iced::advanced::widget::Meta for ContextMenu<'_, T, Message> {}

impl<'a, T, Message> Widget<Message, Theme, iced::Renderer> for ContextMenu<'a, T, Message>
where
    T: Clone + 'a,
    Message: 'a,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::new())
    }

    fn diff(&mut self, tree: &mut widget::Tree) {
        tree.diff_children(slice::from_mut(&mut self.base));
    }

    fn size(&self) -> Size<Length> {
        self.base.size()
    }

    // The base fills our bounds exactly (zero translation, same size), so it
    // shares our `Layout` everywhere below.
    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) {
        self.base.layout(&mut tree.children[0], renderer, limits);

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
        (self.base).operate(&mut tree.children[0], layout, viewport, renderer, operation);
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
        self.base.draw(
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
        // Around a surface with menus of its own: the base sees the press
        // first, and this menu opens only when nothing in it took the press.
        let right_press = matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))
        );
        if self.inner_first && right_press {
            self.base.update(
                &mut tree.children[0],
                event,
                layout,
                cursor,
                renderer,
                shell,
                viewport,
            );
            if !shell.is_event_captured()
                && let Some(cursor_pos) = cursor.position_over(layout.bounds())
            {
                let position = Point::new(cursor_pos.x + 5.0, cursor_pos.y + 5.0);
                shell.publish((self.on_open_change)(Some(position)));
                shell.request_redraw();
                shell.capture_event();
            }
            return;
        }

        // Intercept right-click on our bounds to request open at the cursor
        // position. If a different context menu was already open elsewhere,
        // the parent's `SetOpenMenu` handler replaces it atomically.
        if right_press && let Some(cursor_pos) = cursor.position_over(layout.bounds()) {
            let position = Point::new(cursor_pos.x + 5.0, cursor_pos.y + 5.0);
            shell.publish((self.on_open_change)(Some(position)));
            shell.request_redraw();
            // Capture so the child button doesn't also process the right-click.
            shell.capture_event();
            return;
        }

        // Forward to child
        self.base.update(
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
        self.base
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
        // Let the child provide its overlays first
        let Some(base_state) = tree.children.first_mut() else {
            return Vec::new();
        };
        let mut overlays =
            self.base
                .overlay(base_state, layout, renderer, viewport, translation, window);

        let state = tree.state.downcast_mut::<State>();
        let our_overlay = if self.is_open
            && let Some(position) = self.open_position
        {
            build_overlay(
                state,
                &mut self.menu,
                &self.entries,
                &self.entry_view,
                self.tight_view.as_deref(),
                &*self.on_open_change,
                position + translation,
                renderer,
                window,
            )
        } else {
            // Drop cached menu element + reset persisted tree so next open
            // starts fresh.
            self.menu = None;
            state.menu_tree = widget::Tree::empty();
            None
        };

        // The menu goes last so it draws above the base's own overlays.
        overlays.extend(our_overlay);
        overlays
    }
}

// ============================================================================
// Overlay Builder
// ============================================================================

fn build_menu_element<'a, T, Message>(
    entries: &[T],
    entry_view: &dyn Fn(T, Length) -> Element<'a, Message>,
) -> Element<'a, Message>
where
    T: Clone + 'a,
    Message: 'a,
{
    use iced::widget::scrollable::{self, Scrollbar};

    // Shared menu-panel chrome — see `widgets::menu_chrome`. The rows scroll
    // where the menu is taller than the window ([`MenuOverlay::new`] caps its
    // height); a menu that fits lays out exactly as the bare rows, and draws
    // no scrollbar.
    container(
        iced::widget::scrollable(column(
            entries.iter().cloned().map(|e| entry_view(e, Length::Fill)),
        ))
        .direction(scrollable::Direction::Vertical(
            Scrollbar::new()
                .width(MENU_SCROLLBAR_WIDTH)
                .scroller_width(MENU_SCROLLBAR_WIDTH)
                .margin(0),
        ))
        .style(theme::settings_scrollable_style),
    )
    .padding(4)
    .style(super::menu_chrome::container_style)
    .boxed()
}

/// The air over and under a row's words.
const ROW_AIR: f32 = 4.0;
/// ... and the least of it in a low window, which makes a row as tall as the
/// least one of the playback modes' menu (`player_modes_menu`).
const LEAST_ROW_AIR: f32 = 1.5;
/// Between a menu and the window's edges.
const WINDOW_INSET: f32 = 5.0;

/// The air each of `rows` rows keeps for `menu`, drawn with [`ROW_AIR`], to
/// fit a `window` it is too tall for; `None` where it fits.
fn tight_air<Message>(
    menu: &mut Element<'_, Message>,
    rows: usize,
    renderer: &iced::Renderer,
    window: Size,
) -> Option<f32> {
    let mut tree = widget::Tree::new(&*menu);
    tree.diff(menu);
    let limits = layout::Limits::new(Size::ZERO, Size::new(window.width, f32::INFINITY));
    menu.layout(&mut tree, renderer, &limits);
    let over = tree.size.height - (window.height - 2.0 * WINDOW_INSET);
    let given = row_gives_up(over, rows, 2.0 * (ROW_AIR - LEAST_ROW_AIR));
    (given > 0.0).then_some(ROW_AIR - given / 2.0)
}

/// The scrollbar of a menu taller than the window: thin, over the rows'
/// right padding (the rows keep their width).
const MENU_SCROLLBAR_WIDTH: f32 = 3.0;

#[expect(
    clippy::too_many_arguments,
    reason = "called once, from overlay(), with the widget's fields borrowed separately"
)]
fn build_overlay<'a, 'b, T, Message>(
    state: &'b mut State,
    menu: &'b mut Option<Element<'a, Message>>,
    entries: &[T],
    entry_view: &(dyn Fn(T, Length) -> Element<'a, Message> + 'a),
    tight_view: Option<&dyn Fn(T, f32) -> Element<'a, Message>>,
    on_open_change: &'b dyn Fn(Option<Point>) -> Message,
    position: Point,
    renderer: &iced::Renderer,
    window: Size,
) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>>
where
    T: Clone + 'a,
    Message: 'a,
{
    if entries.is_empty() {
        return None;
    }

    // Always (re)build the menu Element — it's cheap and ensures the view
    // closure captures fresh data. We diff against the persisted `menu_tree`
    // so button widget state (is_pressed, hover) survives the view rebuild.
    let m = menu.get_or_insert_with(|| {
        let mut whole = build_menu_element(entries, entry_view);
        let tight = tight_view.and_then(|view| {
            let air = tight_air(&mut whole, entries.len(), renderer, window)?;
            Some(build_menu_element(entries, &|entry, _| view(entry, air)))
        });
        tight.unwrap_or(whole)
    });
    // diff against the persisted `menu_tree` unconditionally: on a fresh (empty)
    // tree it allocates+populates the child state; on a populated tree it reconciles
    // while preserving button state (is_pressed, hover). Since iced's `Tree::new` no
    // longer eagerly populates children, the old `is_empty()` guard would otherwise
    // leave the overlay rendering against an empty child tree.
    state.menu_tree.diff(&mut *m as &mut Element<'a, Message>);

    menu.as_mut().map(|m| {
        overlay::Element::new(Box::new(MenuOverlay::new(
            m,
            state,
            on_open_change,
            position,
            renderer,
            window,
        )))
    })
}

// ============================================================================
// Menu Overlay
// ============================================================================

struct MenuOverlay<'a, 'b, Message> {
    menu: &'b mut Element<'a, Message>,
    state: &'b mut State,
    on_open_change: &'b dyn Fn(Option<Point>) -> Message,
    /// The menu content's layout: the visible menu, in window coordinates.
    layout: Layout,
}

impl<'a, 'b, Message> MenuOverlay<'a, 'b, Message> {
    /// Lays the menu out at `position` (window coordinates), clamped inside
    /// the `window` with a small inset. A menu taller than that inset is cut
    /// to it and its rows scroll ([`build_menu_element`]): laid out against
    /// the whole window, the player bar's menu ran past a 712 px window's
    /// bottom edge and its last row (Reset to Defaults) was out of reach.
    fn new(
        menu: &'b mut Element<'a, Message>,
        state: &'b mut State,
        on_open_change: &'b dyn Fn(Option<Point>) -> Message,
        position: Point,
        renderer: &iced::Renderer,
        window: Size,
    ) -> Self {
        let viewport = Rectangle::new(
            Point::new(WINDOW_INSET, WINDOW_INSET),
            Size::new(
                (window.width - 2.0 * WINDOW_INSET).max(0.0),
                (window.height - 2.0 * WINDOW_INSET).max(0.0),
            ),
        );
        let limits = layout::Limits::new(Size::ZERO, viewport.size())
            .width(Length::Shrink)
            .height(Length::Shrink);

        menu.layout(&mut state.menu_tree, renderer, &limits);
        let menu_size = state.menu_tree.size;

        let mut menu_bounds = Rectangle::new(position, menu_size);

        // Clamp to viewport
        if menu_bounds.x < viewport.x {
            menu_bounds.x = viewport.x;
        } else if menu_bounds.x + menu_bounds.width > viewport.x + viewport.width {
            menu_bounds.x = viewport.x + viewport.width - menu_bounds.width;
        }

        if menu_bounds.y < viewport.y {
            menu_bounds.y = viewport.y;
        } else if menu_bounds.y + menu_bounds.height > viewport.y + viewport.height {
            menu_bounds.y = viewport.y + viewport.height - menu_bounds.height;
        }

        Self {
            menu,
            state,
            on_open_change,
            layout: Layout::new(menu_size).move_to(menu_bounds.position()),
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
        let menu_layout = self.layout;
        let cursor_over = cursor.position_over(menu_layout.bounds());

        // Escape / outside-press dismissal — see `widgets::menu_dismiss` for
        // the capture semantics (outside presses deliberately stay
        // uncaptured). A press with no cursor position counts as outside.
        if menu_dismiss::handle_dismiss(
            event,
            shell,
            || menu_dismiss::press_began(event) && cursor_over.is_none(),
            || (self.on_open_change)(None),
        ) {
            return;
        }

        // Delegate to the menu content (buttons handle their own clicks)
        let captured = shell.is_event_captured();
        self.menu.update(
            &mut self.state.menu_tree,
            event,
            menu_layout,
            cursor,
            renderer,
            shell,
            &menu_layout.bounds(),
        );
        let taken = !captured && shell.is_event_captured();
        if cursor_over.is_none() {
            return;
        }

        // Close menu after a click on a row. Must use ButtonReleased (not
        // ButtonPressed) because iced buttons fire on_press during the release
        // event. Closing on press would destroy the overlay before the button
        // can emit its message. Only a row's button takes the release: one
        // after a press on a title, a divider or the padding, or after a drag
        // of the scroller, leaves the menu open.
        if taken
            && matches!(
                event,
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                    | Event::Touch(touch::Event::FingerLifted { .. })
            )
        {
            shell.publish((self.on_open_change)(None));
            shell.request_redraw();
        }

        // Every press and the wheel stop at the menu, between its rows too:
        // what it covers must not take them.
        if menu_dismiss::press_began(event) {
            shell.capture_event();
        }
        menu_dismiss::keep_wheel(event, true, shell);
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
        // it to what lies under, the hover and the right-click with it.
        if over == mouse::Interaction::None && cursor.is_over(menu_layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            over
        }
    }
}

// ============================================================================
// Menu Item Helpers
// ============================================================================

/// Render a standard menu button with an optional icon.
///
/// Use this in your `entry_view` closure to render each menu entry.
pub(crate) fn menu_button<'a, Message: Clone + 'a>(
    icon_path: Option<&str>,
    label: &str,
    message: Message,
) -> Element<'a, Message> {
    icon_row(icon_path, label, message, ROW_AIR)
}

/// A menu row's words.
fn menu_label<'a>(label: &str) -> iced::widget::Text<'a> {
    text(label.to_string())
        .size(MENU_TEXT_SIZE)
        .font(theme::ui_font())
        .color(theme::fg0())
}

/// [`menu_button`] with `air` px over and under its words.
fn icon_row<'a, Message: Clone + 'a>(
    icon_path: Option<&str>,
    label: &str,
    message: Message,
    air: f32,
) -> Element<'a, Message> {
    icon_row_of(icon_path, menu_label(label).boxed(), message, air)
}

/// [`icon_row`] around a label built by the caller.
fn icon_row_of<'a, Message: Clone + 'a>(
    icon_path: Option<&str>,
    label: Element<'a, Message>,
    message: Message,
    air: f32,
) -> Element<'a, Message> {
    use iced::widget::svg;

    let content: Element<'a, Message> = if let Some(icon) = icon_path {
        row![
            crate::embedded_svg::svg_widget(icon)
                .width(Length::Fixed(MENU_ICON_SIZE))
                .height(Length::Fixed(MENU_ICON_SIZE))
                .style(|_theme, _status| svg::Style {
                    color: Some(theme::fg1()),
                }),
            label,
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .boxed()
    } else {
        label
    };

    button(
        container(content)
            .width(Length::Fill)
            .padding(iced::Padding {
                left: 8.0,
                right: 16.0,
                top: 0.0,
                bottom: 0.0,
            }),
    )
    .on_press(message)
    .padding(iced::Padding {
        top: air,
        bottom: air,
        left: 0.0,
        right: 0.0,
    })
    .width(Length::Fixed(MENU_MIN_WIDTH))
    .style(move |_theme, status| {
        // Hover/press fill = `bg2()` with `ui_radius_xs()` corners so the
        // highlight nests neatly inside the `ui_radius_md()` panel
        // outline in rounded mode (4 px vs 12 px concentric).
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => Some(theme::bg2().into()),
            _ => None,
        };
        button::Style {
            background: bg,
            text_color: theme::fg0(),
            border: iced::Border {
                radius: theme::ui_radius_xs(),
                ..Default::default()
            },
            ..Default::default()
        }
    })
    .boxed()
}

/// Render one of a set of choices: the menus' check box (ticked on the
/// choice in force) where an action has its icon, the label on the same
/// column as the actions' labels, with `air` px over and under it.
fn choice_row<'a, Message: Clone + 'a>(
    label: &str,
    checked: bool,
    message: Message,
    air: f32,
) -> Element<'a, Message> {
    use super::checkbox_glyph::GLYPH_SIZE;
    // The box is wider than an icon and centred on the icons' column: half
    // the difference comes off each side, so the labels share one column.
    let inset = (GLYPH_SIZE - MENU_ICON_SIZE) / 2.0;
    let gap = 8.0 - inset;
    let content = row![
        super::checkbox_glyph::element::<Message>(checked),
        text(label.to_string())
            .size(MENU_TEXT_SIZE)
            .font(theme::ui_font())
            .color(theme::fg0()),
    ]
    .spacing(gap)
    .align_y(iced::Alignment::Center);

    button(
        container(content)
            .width(Length::Fill)
            .padding(iced::Padding {
                left: 8.0 - inset,
                right: 16.0,
                top: 0.0,
                bottom: 0.0,
            }),
    )
    .on_press(message)
    .padding(iced::Padding {
        top: air,
        bottom: air,
        left: 0.0,
        right: 0.0,
    })
    .width(Length::Fixed(MENU_MIN_WIDTH))
    .style(move |_theme, status| {
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => Some(theme::bg2().into()),
            _ => None,
        };
        button::Style {
            background: bg,
            text_color: theme::fg0(),
            border: iced::Border {
                radius: theme::ui_radius_xs(),
                ..Default::default()
            },
            ..Default::default()
        }
    })
    .boxed()
}

/// The title of a whole menu, naming what it is about: in the rows' own
/// colour and bold, so it reads apart from a group's dim title
/// ([`menu_group_title`]) that may sit under it.
pub(crate) fn menu_title<'a, Message: 'a>(title: &str) -> Element<'a, Message> {
    container(
        text(title.to_string())
            .size(MENU_TEXT_SIZE - 1.0)
            .font(theme::weighted_ui_font(iced::font::Weight::Bold))
            .color(theme::fg0()),
    )
    .width(Length::Fixed(MENU_MIN_WIDTH))
    .padding(iced::Padding {
        left: 8.0,
        right: 16.0,
        top: 5.0,
        bottom: 3.0,
    })
    .boxed()
}

/// The title over a group of choices: small and dim, on the labels' column.
pub(crate) fn menu_group_title<'a, Message: 'a>(title: &str) -> Element<'a, Message> {
    container(
        text(title.to_string())
            .size(MENU_TEXT_SIZE - 2.0)
            .font(theme::weighted_ui_font(iced::font::Weight::Medium))
            .color(theme::fg3()),
    )
    .width(Length::Fixed(MENU_MIN_WIDTH))
    .padding(iced::Padding {
        left: 8.0,
        right: 16.0,
        top: 5.0,
        bottom: 2.0,
    })
    .boxed()
}

/// Render a separator line for grouping menu items.
///
/// Color matches `theme::border()` (the panel outline) so the
/// inter-section divider reads as a continuation of the chrome line —
/// matches the `hamburger_menu` separator vocabulary.
pub(crate) fn menu_separator<'a, Message: 'a>() -> Element<'a, Message> {
    container(iced::widget::Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(|_theme| container::Style {
            background: Some(theme::border().into()),
            ..Default::default()
        })
        .padding(iced::Padding {
            left: 8.0,
            right: 8.0,
            top: 2.0,
            bottom: 2.0,
        })
        .boxed()
}

#[cfg(test)]
mod tests {
    use iced::Point;

    use super::*;
    use crate::{
        View,
        app_message::{ContextMenuId, OpenMenu},
    };

    // --- open_state_for -----------------------------------------------------

    #[test]
    fn open_state_for_returns_closed_when_no_menu_open() {
        let id = ContextMenuId::ArtworkPanel(View::Albums);
        let (open, pos) = open_state_for(None, &id);
        assert!(!open);
        assert!(pos.is_none());
    }

    #[test]
    fn open_state_for_returns_open_when_id_matches() {
        let id = ContextMenuId::ArtworkPanel(View::Albums);
        let menu = OpenMenu::Context {
            id: id.clone(),
            position: Point::new(12.0, 34.0),
        };
        let (open, pos) = open_state_for(Some(&menu), &id);
        assert!(open);
        assert_eq!(pos, Some(Point::new(12.0, 34.0)));
    }

    #[test]
    fn open_state_for_returns_closed_when_id_differs() {
        let queried_id = ContextMenuId::ArtworkPanel(View::Albums);
        let other_menu = OpenMenu::Context {
            id: ContextMenuId::ArtworkPanel(View::Songs),
            position: Point::new(1.0, 2.0),
        };
        let (open, pos) = open_state_for(Some(&other_menu), &queried_id);
        assert!(!open);
        assert!(pos.is_none());
    }

    #[test]
    fn open_state_for_returns_closed_for_non_context_variant() {
        let id = ContextMenuId::ArtworkPanel(View::Queue);
        let hamburger = OpenMenu::Hamburger;
        let (open, pos) = open_state_for(Some(&hamburger), &id);
        assert!(!open);
        assert!(pos.is_none());
    }

    // --- radio_entries gating ------------------------------------------------

    /// "Set Custom Artwork…" is always offered; "Reset Artwork" only when the
    /// station actually has an uploaded logo (`logo_cover_art().is_some()`).
    #[test]
    fn radio_entries_gate_reset_on_custom_art() {
        let with = radio_entries(true);
        assert!(
            with.iter()
                .any(|e| matches!(e, RadioContextEntry::ResetArtwork)),
            "custom-art station must offer Reset Artwork"
        );
        assert!(
            with.iter()
                .any(|e| matches!(e, RadioContextEntry::SetArtwork)),
        );

        let without = radio_entries(false);
        assert!(
            !without
                .iter()
                .any(|e| matches!(e, RadioContextEntry::ResetArtwork)),
            "a station without custom art has nothing to reset"
        );
        assert!(
            without
                .iter()
                .any(|e| matches!(e, RadioContextEntry::SetArtwork)),
            "Set Custom Artwork… must always be offered"
        );
        // The pre-existing entries survive in both forms.
        for entries in [&with, &without] {
            for expected in ["Edit", "CopyStreamUrl", "RefreshArtwork", "Delete"] {
                let found = entries.iter().any(|e| {
                    matches!(
                        (e, expected),
                        (RadioContextEntry::Edit, "Edit")
                            | (RadioContextEntry::CopyStreamUrl, "CopyStreamUrl")
                            | (RadioContextEntry::RefreshArtwork, "RefreshArtwork")
                            | (RadioContextEntry::Delete, "Delete")
                    )
                });
                assert!(found, "missing {expected}");
            }
        }
    }

    /// The words of a row are the action it sends, in the menus of the
    /// library's rows, of the playing song and of a station.
    #[tokio::test]
    async fn a_menu_row_does_what_it_says() {
        use LibraryContextEntry as Row;
        use RadioContextEntry as Station;
        use StripContextEntry as Song;

        use crate::test_helpers::{Hand, software_renderer};

        let renderer = software_renderer().await;
        let sends = |view: Element<'static, String>, says, action: String| {
            let sent = Hand::new(&renderer, view, (400.0, 40.0)).click_on(says);
            assert_eq!(sent, [action], "{says:?}");
        };
        let unfold = |holds, open| Row::Unfold { holds, open };
        for (says, row) in [
            ("Shuffle Play", Row::ShufflePlay),
            ("Instant Mix", Row::InstantMix),
            ("Add to Queue", Row::AddToQueue),
            ("Add to Playlist", Row::AddToPlaylist),
            ("Add to Mix", Row::AddToMix),
            ("Show Plays", Row::ShowPlays),
            ("Get Info", Row::GetInfo),
            ("Show in File Manager", Row::ShowInFolder),
            ("Find Similar", Row::FindSimilar),
            ("Top Songs", Row::TopSongs),
            ("Similar Artists", Row::SimilarArtists),
            ("Show Songs", unfold(RowHolds::Songs, false)),
            ("Hide Albums", unfold(RowHolds::Albums, true)),
            ("Remove from Playlist", Row::RemoveFromPlaylist),
            (
                "Replace Queue with All Found",
                Row::ReplaceQueueWithAllFound,
            ),
            ("Add All Found to Queue", Row::AddAllFoundToQueue),
            ("Create Playlist from All Found", Row::AddAllFoundToPlaylist),
        ] {
            let view = library_entry_view(row, Length::Fill, None, |row| format!("{row:?}"));
            sends(view, says, format!("{row:?}"));
        }
        for (says, row) in [
            ("Go to Queue", Song::GoToQueue),
            ("Go to Album", Song::GoToAlbum),
            ("Go to Artist", Song::GoToArtist),
            ("Copy Track Info", Song::CopyTrackInfo),
            ("Love", Song::ToggleStar),
            ("Show in File Manager", Song::ShowInFolder),
            ("Instant Mix", Song::InstantMix),
            ("Find Similar", Song::FindSimilar),
            ("Top Songs", Song::TopSongs),
        ] {
            let view = strip_entry_view(row, Length::Fill, false, |row| format!("{row:?}"));
            sends(view, says, format!("{row:?}"));
        }
        for (says, row) in [
            ("Edit Station", Station::Edit),
            ("Copy Stream URL", Station::CopyStreamUrl),
            ("Set Custom Artwork…", Station::SetArtwork),
            ("Reset Artwork", Station::ResetArtwork),
            ("Refresh Artwork", Station::RefreshArtwork),
            ("Delete Station", Station::Delete),
        ] {
            let view = radio_entry_view(row, Length::Fill, |row| format!("{row:?}"));
            sends(view, says, format!("{row:?}"));
        }
    }

    /// With Quick Add on, a library row's menu names the default playlist
    /// right above Add to Playlist, which says it asks; off, it is as it was.
    #[tokio::test]
    async fn a_row_menu_offers_quick_add_above_add_to_playlist() {
        use crate::test_helpers::{Hand, software_renderer};

        let renderer = software_renderer().await;
        let open = OpenMenu::Context {
            id: ContextMenuId::LibraryRow {
                view: View::Songs,
                item_index: 4,
            },
            position: Point::new(5.0, 5.0),
        };
        // Show Plays goes where the server keeps no play log.
        for play_log in [false, true] {
            let row = wrap_library_row(
                View::Songs,
                4,
                iced::widget::Space::new().width(300).height(40).boxed(),
                song_entries_with_folder(),
                RowMenus {
                    open: Some(&open),
                    quick_add: None,
                    play_log,
                },
                |row, entry| format!("{row} {entry:?}"),
                |_| "closed".to_string(),
            );
            let sent = Hand::new(&renderer, row, (300.0, 600.0)).down(None);
            assert!(sent.contains(&"4 GetInfo".to_string()), "{sent:?}");
            assert_eq!(sent.contains(&"4 ShowPlays".to_string()), play_log);
        }
        for (quick_add, adds) in [
            (
                Some("Gym"),
                &["AddToQueue", "AddToDefaultPlaylist", "AddToPlaylist"][..],
            ),
            (None, &["AddToQueue", "AddToPlaylist"][..]),
        ] {
            let row = wrap_library_row(
                View::Songs,
                4,
                iced::widget::Space::new().width(300).height(40).boxed(),
                batch_entries(),
                RowMenus {
                    open: Some(&open),
                    quick_add,
                    play_log: true,
                },
                |row, entry| format!("{row} {entry:?}"),
                |_| "closed".to_string(),
            );
            let sent = Hand::new(&renderer, row, (300.0, 400.0)).down(None);
            let sent: Vec<_> = sent.iter().filter(|sent| *sent != "closed").collect();
            let expected: Vec<_> = ["ShufflePlay", "InstantMix"]
                .iter()
                .chain(adds)
                .chain(&["AddToMix"])
                .map(|entry| format!("4 {entry}"))
                .collect();
            assert_eq!(sent, expected.iter().collect::<Vec<_>>());
        }

        for (says, row, quick_add) in [
            (
                "Add to \"Gym\"",
                LibraryContextEntry::AddToDefaultPlaylist,
                Some("Gym"),
            ),
            (
                "Add to Default Playlist",
                LibraryContextEntry::AddToDefaultPlaylist,
                Some(""),
            ),
            (
                "Add to Playlist…",
                LibraryContextEntry::AddToPlaylist,
                Some("Gym"),
            ),
            ("Add to Playlist", LibraryContextEntry::AddToPlaylist, None),
        ] {
            let view = library_entry_view(row, Length::Fill, quick_add, |row| format!("{row:?}"));
            let sent = Hand::new(&renderer, view, (400.0, 40.0)).click_on(says);
            assert_eq!(sent, [format!("{row:?}")], "{says}");
        }
    }

    /// A playlist's name can be any length, and one long word: its row stays a
    /// few lines high, inside the menu.
    #[tokio::test]
    async fn a_long_playlist_name_is_cut_short() {
        assert_eq!(
            quick_add_label(Some("Songs for a long drive")),
            "Add to \"Songs for a long dr…\""
        );
        assert_eq!(
            quick_add_label(Some("Songs for long roads")),
            "Add to \"Songs for long roads\""
        );

        let renderer = crate::test_helpers::software_renderer().await;
        let height = |name: &str| {
            let entry = LibraryContextEntry::AddToDefaultPlaylist;
            let mut row = library_entry_view(entry, Length::Fill, Some(name), |_| ());
            let room = iced::Size::new(400.0, 400.0);
            crate::test_helpers::mount(&renderer, &mut row, room)
                .size
                .height
        };
        assert!(height(&"W".repeat(20)) > height("W"), "it wraps");
        assert_eq!(height(&"W".repeat(300)), height(&"W".repeat(20)));
    }

    // --- artwork_panel_open_state ------------------------------------------

    /// Tiny stand-in message type so the helper's generic-message bound
    /// stays exercised without dragging the real `*Message` enums into the
    /// test scope.
    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Set(Option<OpenMenu>),
    }

    #[test]
    fn artwork_panel_open_state_reports_closed_when_no_menu_open() {
        let (open, pos, _on_change) = artwork_panel_open_state(View::Albums, None, TestMsg::Set);
        assert!(!open);
        assert!(pos.is_none());
    }

    #[test]
    fn artwork_panel_open_state_reports_open_for_matching_view() {
        let menu = OpenMenu::Context {
            id: ContextMenuId::ArtworkPanel(View::Albums),
            position: Point::new(7.0, 9.0),
        };
        let (open, pos, _on_change) =
            artwork_panel_open_state(View::Albums, Some(&menu), TestMsg::Set);
        assert!(open);
        assert_eq!(pos, Some(Point::new(7.0, 9.0)));
    }

    #[test]
    fn artwork_panel_open_state_reports_closed_for_different_view() {
        let other = OpenMenu::Context {
            id: ContextMenuId::ArtworkPanel(View::Songs),
            position: Point::new(0.0, 0.0),
        };
        let (open, pos, _on_change) =
            artwork_panel_open_state(View::Albums, Some(&other), TestMsg::Set);
        assert!(!open);
        assert!(pos.is_none());
    }

    #[test]
    fn artwork_panel_open_state_close_callback_emits_set_none() {
        let (_open, _pos, on_change) = artwork_panel_open_state(View::Albums, None, TestMsg::Set);
        assert_eq!(on_change(None), TestMsg::Set(None));
    }

    #[test]
    fn artwork_panel_open_state_open_callback_wraps_context_with_view() {
        let (_open, _pos, on_change) = artwork_panel_open_state(View::Queue, None, TestMsg::Set);
        let pt = Point::new(100.0, 200.0);
        let msg = on_change(Some(pt));
        let TestMsg::Set(payload) = msg;
        match payload {
            Some(OpenMenu::Context { id, position }) => {
                assert_eq!(id, ContextMenuId::ArtworkPanel(View::Queue));
                assert_eq!(position, pt);
            }
            other => panic!("unexpected payload: {other:?}"),
        }
    }

    #[test]
    fn panel_menu_groups_are_divided_and_the_first_row_is_not() {
        use nokkvi_data::types::player_settings::CoverPaneFit;
        let groups = vec![
            vec![
                PanelMenuEntry::enter_theater(1),
                PanelMenuEntry::refresh_artwork(2),
            ],
            // An empty group leaves no divider behind.
            Vec::new(),
            vec![
                PanelMenuEntry::cover_fit(CoverPaneFit::Native, true, 3)
                    .starts_titled_group("Cover Fit"),
                PanelMenuEntry::cover_fit(CoverPaneFit::Crop, false, 4),
            ],
            vec![PanelMenuEntry::next_preset(5)],
        ];

        let entries = join_panel_groups(groups);

        let leads: Vec<PanelMenuLead> = entries.iter().map(|entry| entry.lead).collect();
        assert_eq!(
            leads,
            [
                PanelMenuLead::None,
                PanelMenuLead::None,
                PanelMenuLead::Title("Cover Fit"),
                PanelMenuLead::None,
                PanelMenuLead::Divider,
            ]
        );
        assert_eq!(entries[2].mark, PanelMenuMark::Choice(true));
        assert_eq!(entries[3].mark, PanelMenuMark::Choice(false));
        assert_eq!(entries[0].mark, PanelMenuMark::Icon);

        // A titled group that opens the menu has nothing above it to divide
        // from, and keeps its title.
        let alone = || {
            vec![vec![
                PanelMenuEntry::cover_fit(CoverPaneFit::Native, true, 1)
                    .starts_titled_group("Cover Fit"),
            ]]
        };
        assert_eq!(
            join_panel_groups(alone())[0].lead,
            PanelMenuLead::Heading("Cover Fit")
        );
        // Under other rows of a menu, the first group is divided from them.
        assert_eq!(
            join_panel_groups_under(true, alone())[0].lead,
            PanelMenuLead::Title("Cover Fit")
        );
        assert_eq!(
            join_panel_groups_under(true, vec![vec![PanelMenuEntry::next_preset(1)]])[0].lead,
            PanelMenuLead::Divider
        );
    }

    #[test]
    fn a_menu_title_heads_the_first_row_and_keeps_its_groups_title() {
        use nokkvi_data::types::player_settings::CoverPaneFit;
        // Over an action, the menu's title alone.
        let actions = join_panel_groups(vec![vec![
            PanelMenuEntry::refresh_artwork(1),
            PanelMenuEntry::enter_theater(2),
        ]]);
        let titled = with_menu_title("Album", actions);
        assert_eq!(titled[0].lead, PanelMenuLead::MenuTitle("Album"));
        assert_eq!(titled[1].lead, PanelMenuLead::None);

        // Over a titled group, both titles, the group's under a divider.
        let fit = join_panel_groups(vec![vec![
            PanelMenuEntry::cover_fit(CoverPaneFit::Native, true, 1)
                .starts_titled_group("Cover Fit"),
        ]]);
        let titled = with_menu_title("Artist", fit);
        assert_eq!(
            titled[0].lead,
            PanelMenuLead::Headings("Artist", "Cover Fit")
        );
        // A titled menu joined under other groups keeps only its group's.
        assert_eq!(
            join_panel_groups(vec![vec![PanelMenuEntry::next_preset(0)], titled])[1].lead,
            PanelMenuLead::Title("Cover Fit")
        );

        // A menu titled over an action, joined under other groups, keeps
        // only the divider.
        let actions = with_menu_title(
            "Album",
            join_panel_groups(vec![vec![PanelMenuEntry::refresh_artwork(1)]]),
        );
        assert_eq!(
            join_panel_groups(vec![vec![PanelMenuEntry::next_preset(0)], actions])[1].lead,
            PanelMenuLead::Divider
        );

        // No rows, no title.
        assert!(with_menu_title::<i32>("Album", Vec::new()).is_empty());
    }

    /// The menu overlay on the software renderer (tiny-skia, no GPU), as the
    /// window lays it out.
    mod fit {
        use iced::{
            advanced::{
                renderer::{Headless, Settings},
                shell::{Bus, Waker},
            },
            time::{Duration, Instant},
            window,
        };

        use super::super::*;

        /// What the overlay's own close request sends here.
        const CLOSE: usize = usize::MAX;

        async fn software_renderer() -> iced::Renderer {
            <iced::Renderer as Headless>::new(Settings::default(), Some("tiny-skia"))
                .await
                .expect("the software renderer needs no GPU")
        }

        fn row_view(row: usize, _: Length) -> Element<'static, usize> {
            menu_button(None, &format!("Row {row}"), row)
        }

        /// A menu of `rows` rows, its tree diffed as `build_overlay` diffs it.
        fn menu_of(rows: usize) -> (Element<'static, usize>, State) {
            let rows: Vec<usize> = (0..rows).collect();
            let mut menu = build_menu_element(&rows, &row_view);
            let mut state = State::new();
            state.menu_tree.diff(&mut menu);
            (menu, state)
        }

        /// The rows a menu picks from `event` at `at` (its close request left out).
        fn send(
            overlay: &mut MenuOverlay<'_, '_, usize>,
            renderer: &iced::Renderer,
            event: &Event,
            at: Point,
        ) -> Vec<usize> {
            static HEADLESS: window::Headless = window::Headless;
            let mut bus = Bus::new();
            let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
            overlay::Overlay::update(
                overlay,
                event,
                mouse::Cursor::Available(at),
                renderer,
                &mut shell,
            );
            bus.drain()
                .map(|(row, _)| row)
                .filter(|row| *row != CLOSE)
                .collect()
        }

        /// Everything the overlay sends for `event` at `at`, its close
        /// request ([`CLOSE`]) included.
        fn send_all(
            overlay: &mut MenuOverlay<'_, '_, usize>,
            renderer: &iced::Renderer,
            event: &Event,
            at: Point,
        ) -> Vec<usize> {
            static HEADLESS: window::Headless = window::Headless;
            let mut bus = Bus::new();
            let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
            overlay::Overlay::update(
                overlay,
                event,
                mouse::Cursor::Available(at),
                renderer,
                &mut shell,
            );
            bus.drain().map(|(row, _)| row).collect()
        }

        fn click(
            overlay: &mut MenuOverlay<'_, '_, usize>,
            renderer: &iced::Renderer,
            at: Point,
        ) -> Vec<usize> {
            let mut picked = send(
                overlay,
                renderer,
                &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                at,
            );
            picked.extend(send(
                overlay,
                renderer,
                &Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                at,
            ));
            picked
        }

        /// A menu taller than the window (the player bar's settings menu ran
        /// past a 712 px window's bottom edge at 125 % Interface Scale and
        /// lost Reset to Defaults) fits inside the window's inset and scrolls:
        /// the wheel brings its last row into reach.
        #[tokio::test]
        async fn a_menu_taller_than_the_window_fits_in_it_and_scrolls() {
            let renderer = software_renderer().await;
            let (mut menu, mut state) = menu_of(20);
            let window = Size::new(400.0, 300.0);
            let close = |_: Option<Point>| CLOSE;
            let mut overlay = MenuOverlay::new(
                &mut menu,
                &mut state,
                &close,
                Point::new(20.0, 40.0),
                &renderer,
                window,
            );
            let bounds = overlay.layout.bounds();
            assert!(
                bounds.y >= 0.0 && bounds.y + bounds.height <= window.height,
                "{bounds:?} in a {window:?} window"
            );
            let bottom = Point::new(bounds.center_x(), bounds.y + bounds.height - 12.0);
            let shown_last = click(&mut overlay, &renderer, bottom);
            assert!(
                matches!(shown_last.as_slice(), [row] if *row < 19),
                "{shown_last:?}"
            );
            send(
                &mut overlay,
                &renderer,
                &Event::Mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Lines { x: 0.0, y: -40.0 },
                }),
                bounds.center(),
            );
            // The smooth scroll runs on frames: one well after it ends.
            send(
                &mut overlay,
                &renderer,
                &Event::Window(window::Event::RedrawRequested(
                    Instant::now() + Duration::from_secs(5),
                )),
                bounds.center(),
            );
            assert_eq!(click(&mut overlay, &renderer, bottom), vec![19]);
        }

        /// A menu that tightens gives up the air of its rows before it
        /// scrolls: one that fits is laid out as it always was, and a window
        /// down to its least height holds every row.
        #[tokio::test]
        async fn a_menu_that_tightens_scrolls_only_what_is_left_over() {
            let renderer = software_renderer().await;
            let rows: Vec<_> = (0..20)
                .map(|row| match row % 5 {
                    0 => PanelMenuEntry::reset_to_defaults(row).starts_titled_group("Group"),
                    _ => PanelMenuEntry::reset_to_defaults(row),
                })
                .collect();
            let whole = |air: f32| {
                let mut menu = build_menu_element(&rows, &|entry, _| entry.view_with_air(air));
                let mut tree = widget::Tree::new(&menu);
                tree.diff(&mut menu);
                let limits = layout::Limits::new(Size::ZERO, Size::new(400.0, 5000.0));
                menu.layout(&mut tree, &renderer, &limits);
                tree.size.height
            };
            let (tall, least) = (whole(ROW_AIR), whole(LEAST_ROW_AIR));
            assert!(tall - least >= 99.0, "{tall} to {least}");
            // Every pixel around the two limits, each seventh between them.
            let near = |height: f32| {
                let room = height - 2.0 * WINDOW_INSET;
                (room - tall).abs() < 3.0 || (room - least).abs() < 3.0
            };
            let heights = (200..800_u16)
                .map(f32::from)
                .filter(|height| height % 7.0 == 0.0 || near(*height));
            for height in heights {
                let mut state = State::new();
                let mut menu = None;
                let window = Size::new(400.0, height);
                let shown = build_overlay(
                    &mut state,
                    &mut menu,
                    &rows,
                    &|entry, _| entry.view(),
                    Some(&PanelMenuEntry::view_with_air),
                    &|_| CLOSE,
                    Point::new(20.0, 40.0),
                    &renderer,
                    window,
                );
                assert!(shown.is_some());
                drop(shown);
                let drawn = state.menu_tree.size.height;
                let room = height - 2.0 * WINDOW_INSET;
                assert!((drawn - tall.min(room)).abs() < 0.1, "{height}: {drawn}");
                // What the rows need beside what they are shown in.
                let scrolling = &state.menu_tree.children[0];
                let content = scrolling.children[0].size.height;
                // iced draws the scrollbar over the least hair too many.
                assert_eq!(content > scrolling.size.height, room < least, "{height}");
                let content = content + 8.0;
                assert!(
                    (content - tall.min(room.max(least))).abs() < 0.1,
                    "{height}: {content}"
                );
            }
        }

        /// The scrollbar of a menu taller than the window scrolls it without
        /// closing it: a drag of its scroller picks nothing and leaves the
        /// menu open (its release closed the menu, so only the wheel could
        /// reach the last rows). A row's click still picks the row and closes
        /// the menu.
        #[tokio::test]
        async fn its_scrollbar_scrolls_it_without_closing_it() {
            let renderer = software_renderer().await;
            let (mut menu, mut state) = menu_of(20);
            let window = Size::new(400.0, 300.0);
            let close = |_: Option<Point>| CLOSE;
            let mut overlay = MenuOverlay::new(
                &mut menu,
                &mut state,
                &close,
                Point::new(20.0, 40.0),
                &renderer,
                window,
            );
            let bounds = overlay.layout.bounds();
            let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
            let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
            // The scroller: the 3 px bar inside the 4 px padding on the right,
            // at the top of its track.
            let grab = Point::new(bounds.x + bounds.width - 4.0 - 1.5, bounds.y + 4.0 + 6.0);
            let to = Point::new(grab.x, grab.y + 60.0);
            let mut sent = send_all(&mut overlay, &renderer, &press, grab);
            sent.extend(send_all(
                &mut overlay,
                &renderer,
                &Event::Mouse(mouse::Event::CursorMoved { position: to }),
                to,
            ));
            sent.extend(send_all(&mut overlay, &renderer, &release, to));
            assert!(sent.is_empty(), "the scroller's drag sent {sent:?}");
            // A row: picked, and the menu closes.
            let row = Point::new(bounds.center_x(), bounds.y + 40.0);
            let mut sent = send_all(&mut overlay, &renderer, &press, row);
            sent.extend(send_all(&mut overlay, &renderer, &release, row));
            assert!(
                matches!(sent.as_slice(), [picked, CLOSE] if *picked != CLOSE),
                "{sent:?}"
            );
            // The menu's own padding: no row, and the menu stays open.
            let ground = Point::new(bounds.x + 1.5, bounds.y + 1.5);
            let mut sent = send_all(&mut overlay, &renderer, &press, ground);
            sent.extend(send_all(&mut overlay, &renderer, &release, ground));
            assert!(sent.is_empty(), "a click on the padding sent {sent:?}");
        }

        /// What is under an open menu is out of reach all over it: a title, a
        /// divider and the padding take the press and the wheel and do nothing
        /// (a click on Theater Mode's "Cover Fit" sought the song under it).
        /// Outside the menu a press closes it and does what it lands on.
        #[tokio::test]
        async fn nothing_goes_through_a_menu_between_its_rows() {
            use iced::mouse::Button;

            use crate::test_helpers::Hand;

            const UNDER: usize = 100;
            const REOPEN: usize = 101;
            let renderer = software_renderer().await;
            let at = Point::new(20.0, 40.0);
            let room = Size::new(600.0, 400.0);
            let entries = with_menu_title(
                "Album",
                join_panel_groups(vec![
                    vec![
                        PanelMenuEntry::refresh_artwork(0),
                        PanelMenuEntry::next_preset(1),
                    ],
                    vec![PanelMenuEntry::check("Bars", true, 2).starts_titled_group("Style")],
                    vec![PanelMenuEntry::previous_preset(3)],
                ]),
            );
            let size = {
                let mut menu = build_menu_element(&entries, &|entry, _| entry.view());
                let mut tree = widget::Tree::new(&menu);
                tree.diff(&mut menu);
                menu.layout(
                    &mut tree,
                    &renderer,
                    &layout::Limits::new(Size::ZERO, room)
                        .width(Length::Shrink)
                        .height(Length::Shrink),
                );
                tree.size
            };
            // A page under the menu that answers every button and the wheel.
            let page = iced::widget::Space::new()
                .width(Length::Fill)
                .height(2000.0);
            let page = iced::widget::mouse_area(page)
                .on_press(UNDER)
                .on_release(UNDER)
                .on_middle_press(UNDER);
            let under = iced::widget::scrollable(page)
                .smooth_scroll(false)
                .width(Length::Fill)
                .height(Length::Fill)
                .on_scroll(|_| UNDER)
                .boxed();
            let menu = context_menu(
                under,
                entries,
                |entry, _| entry.view(),
                true,
                Some(at),
                |to| to.map_or(CLOSE, |_| REOPEN),
            );
            let mut hand = Hand::new(&renderer, menu, room);
            let click = |button| {
                [
                    mouse::Event::ButtonPressed(button),
                    mouse::Event::ButtonReleased(button),
                ]
            };
            let wheel = mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x: 0.0, y: -3.0 },
            };
            let gestures: [(&str, Vec<mouse::Event>); 4] = [
                ("left", click(Button::Left).into()),
                ("right", click(Button::Right).into()),
                ("middle", click(Button::Middle).into()),
                ("wheel", vec![wheel]),
            ];
            let mut wrong = Vec::new();
            let mut picked = Vec::new();
            let mut between = 0;
            // Down the menu's middle, and down its left padding.
            for x in [at.x + size.width / 2.0, at.x + 1.5] {
                for down in 0..size.height as u16 {
                    let to = Point::new(x, at.y + f32::from(down) + 0.5);
                    for (name, events) in &gestures {
                        let events: Vec<_> = events.iter().map(|event| (*event, to)).collect();
                        let sent = hand.gesture(&events);
                        match sent.as_slice() {
                            [] if *name == "left" => between += 1,
                            [] => {}
                            [row, CLOSE] if *name == "left" && *row < 4 => picked.push(*row),
                            _ => wrong.push(format!("{name} at {to:?}: {sent:?}")),
                        }
                    }
                }
            }
            assert!(wrong.is_empty(), "{wrong:#?}");
            picked.dedup();
            assert_eq!(picked, [0, 1, 2, 3], "each row does what it says");
            assert!(between > 40, "titles, dividers and padding: {between}");

            let outside = Point::new(500.0, 300.0);
            for (name, expected) in [
                ("left", vec![CLOSE, UNDER, UNDER]),
                ("right", vec![CLOSE, REOPEN]),
                ("wheel", vec![UNDER]),
            ] {
                let events = &gestures
                    .iter()
                    .find(|(said, _)| *said == name)
                    .expect("one")
                    .1;
                // The menu here stays open for the release: it is the press
                // that closes it.
                let events: Vec<_> = events.iter().map(|event| (*event, outside)).collect();
                assert_eq!(hand.gesture(&events), expected, "{name} beside the menu");
            }
        }

        /// A menu that fits is laid out as it was before menus could scroll:
        /// the size of its rows and padding, wherever it opens.
        #[tokio::test]
        async fn a_menu_that_fits_keeps_its_size() {
            let renderer = software_renderer().await;
            let rows: Vec<usize> = (0..4).collect();
            let mut bare = container(column(rows.iter().map(|row| row_view(*row, Length::Fill))))
                .padding(4)
                .boxed();
            let mut bare_tree = widget::Tree::new(&bare);
            bare_tree.diff(&mut bare);
            let window = Size::new(1400.0, 700.0);
            bare.layout(
                &mut bare_tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, window)
                    .width(Length::Shrink)
                    .height(Length::Shrink),
            );
            let (mut menu, mut state) = menu_of(4);
            let close = |_: Option<Point>| CLOSE;
            let overlay = MenuOverlay::new(
                &mut menu,
                &mut state,
                &close,
                Point::new(100.0, 120.0),
                &renderer,
                window,
            );
            assert_eq!(overlay.layout.bounds().size(), bare_tree.size);
            assert_eq!(overlay.layout.bounds().position(), Point::new(100.0, 120.0));
        }
    }
}
