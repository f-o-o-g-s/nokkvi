//! Harbour — the home / landing view.
//!
//! A proper slot-list [`super::ViewPage`] (like Similar): a single flattened,
//! *heterogeneous* row list rendered through the shared slot-list machinery,
//! with a large horizontal artwork column and themed row chrome.
//!
//! Harbour owns its own row flattening ([`build_harbour_rows`]) because the
//! app's generic expansion machinery is homogeneous and single-open, and
//! Harbour needs many independently-collapsible sections mixing albums,
//! playlists, genres, and search results under one list.
//!
//! Two modes under a stable root:
//! - **Shelves** (empty search): two action rows lead, the Trawl door and
//!   [`HarbourRow::InstantMix`] (songs like the playing queue song, or like
//!   seeds pre-drawn with the shelves; [`MixFrom`]). Then the discovery
//!   shelves, Recently Played/Added
//!   and the play-gated Most Played group, in one of two [`ShelfStyle`]s. By
//!   default each is ONE row that plays what it shows in one press
//!   ([`HarbourRow::ShelfPlay`], [`shelf_play_target`]); with Expandable
//!   Harbour Shelves on (Settings → General) each is a collapsible header
//!   capped at [`HOT_PICKS_PER_SECTION`] hot picks and starting collapsed.
//!   Either way the home reads as a compact index, and centering a shelf
//!   previews it in the large artwork column ([`section_preview_panel`]).
//!   The shelves are followed by the
//!   Random block: five one-press [`HarbourRow::RandomPlay`] action rows
//!   (Albums, Artists, Songs, Genres, Playlists — mirroring the top nav's tab
//!   order), each previewing a PRE-DRAWN pick that activation plays verbatim.
//!   Picks re-roll on every shelves load, so Refresh is the re-roll.
//! - **Search** (non-empty header search): the whole-library search grouped
//!   into expandable per-entity sections, each defaulting to expanded.

use std::collections::{HashMap, HashSet};

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{container, image, mouse_area, text},
};
use nokkvi_data::{
    backend::{albums::AlbumUIViewData, genres::GenreUIViewData},
    types::{artist::Artist, batch::BatchItem, song::Song},
    utils::{formatters::format_relative_time, noun::Noun},
};

use crate::{
    app_message::Message,
    theme,
    widgets::{
        self, SlotListPageMessage, SlotListPageState,
        view_header::{HeaderButton, SortMode, ViewHeaderConfig},
    },
};

/// Hot picks per shelf — every discovery section shows at most this many items.
/// Doubles as the loader's per-section fetch/truncate limit (referenced by
/// `update::harbour`) so the fetch cap and the render cap never drift.
pub(crate) const HOT_PICKS_PER_SECTION: usize = 4;

/// Minimum query length before the header search fires network work and before
/// the view drops the "keep typing" hint for the "searching / results" states.
/// Shared by the render gate (this module, [`build_harbour_rows`]) and the
/// fetch gate (`update::harbour::handle_harbour_search`) so the two can never
/// diverge — a mismatch would strand the user on a fake spinner at the boundary
/// length (fetch short-circuits while the view already left the hint state).
pub(crate) const SEARCH_MIN_CHARS: usize = 2;

/// Left inset for Harbour's rows — the same 8px rail the Albums/Songs
/// covers sit on. One const, one rail: covers, teaser thumbs, and the
/// Trawl anchor all start here. (History: the rows briefly wandered to 14
/// via a Space-in-spaced-row compound and to 12 chasing an optical theory
/// that turned out to be the section headers' padding being silently
/// OVERWRITTEN to 0 by a second `.padding()` call — iced's `.padding()`
/// is a setter, not additive. Keep exactly one padding call per row.)
const HARBOUR_ROW_INSET: f32 = crate::widgets::slot_list::SLOT_LIST_SLOT_PADDING;

/// Per-type result cap for whole-library search fan-outs (Harbour's grouped
/// preview AND the Trawl modal share it — refine the query rather than page).
pub(crate) const SEARCH_PREVIEW_LIMIT: usize = 8;

/// Songs per random song-batch draw — the Random Songs row, the Random Genres
/// row, and a genre item's random play all fetch this many. One const so the
/// row subtitles ("Play {N} random songs") and the fetch cap can never drift.
pub(crate) const RANDOM_SONGS_DRAW: usize = 100;

// The draws go through Subsonic `getRandomSongs`, which Navidrome clamps to its
// own row cap. Past that the server silently truncates and every row subtitle
// would over-promise, so make the ceiling a compile error rather than a warn log.
const _: () = assert!(RANDOM_SONGS_DRAW <= nokkvi_data::services::api::random::MAX_RANDOM_SONGS);

/// Songs one press of a song shelf plays (Recently Played, Most Played
/// Tracks), in the shelf's order. Recently Played fetches this many; Most
/// Played Tracks takes them from its deeper tally pool.
pub(crate) const SHELF_SONG_BATCH: usize = 100;

/// How the shelves behave (Settings → General → Expandable Harbour Shelves).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShelfStyle {
    /// One press plays the shelf ([`HarbourRow::ShelfPlay`]): its top album,
    /// artist or genre, or its songs. The default.
    OnePress,
    /// A collapsible header that opens on its picks ([`HarbourRow::Section`]).
    Expandable,
}

impl ShelfStyle {
    pub(crate) fn from_expandable(expandable: bool) -> Self {
        if expandable {
            Self::Expandable
        } else {
            Self::OnePress
        }
    }
}

/// Stable identity for every collapsible Harbour section (shelf + search
/// group). Membership in the page's `collapsed` set is keyed on this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HarbourSectionId {
    RecentlyPlayed,
    RecentlyAdded,
    MostPlayedTracks,
    MostPlayedAlbums,
    MostPlayedArtists,
    MostPlayedGenres,
    SearchArtists,
    SearchAlbums,
    SearchSongs,
    SearchGenres,
    SearchPlaylists,
}

/// The five one-press random draws of the Random block, in render order —
/// mirroring the nav's built-in tab order (`NAV_TABS`: Albums, Artists, Songs,
/// Genres, Playlists). Activation plays the row's PRE-DRAWN pick — exactly what
/// the row previews (`play_random_kind` in `update::harbour`); a shelves reload
/// is what re-rolls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RandomKind {
    Albums,
    Artists,
    Songs,
    Genres,
    Playlists,
}

impl RandomKind {
    /// Render order of the Random block.
    pub(crate) const ALL: [RandomKind; 5] = [
        RandomKind::Albums,
        RandomKind::Artists,
        RandomKind::Songs,
        RandomKind::Genres,
        RandomKind::Playlists,
    ];

    /// The row title ("Random Album"). Singular — one press plays ONE random
    /// album/artist/genre/playlist. Songs stays plural: that draw is a
    /// [`RANDOM_SONGS_DRAW`]-song batch, and a singular title would lie.
    pub(crate) fn title(self) -> String {
        format!("Random {}", self.noun())
    }

    /// The bare entity noun — the preview pill's bold line (the eyebrow
    /// already says RANDOM, so the pill avoids repeating it).
    pub(crate) fn noun(self) -> &'static str {
        match self {
            Self::Albums => "Album",
            Self::Artists => "Artist",
            Self::Songs => "Songs",
            Self::Genres => "Genre",
            Self::Playlists => "Playlist",
        }
    }

    /// The row's fallback subtitle — names what one press plays. Shown only
    /// while the pick hasn't drawn (shelves loading / empty library); a landed
    /// pick replaces it with the pick's own facts ([`random_teaser`]).
    pub(crate) fn subtitle(self) -> String {
        match self {
            Self::Albums => "Play a random album".to_string(),
            Self::Artists => "Play a random artist".to_string(),
            Self::Songs => format!("Play {RANDOM_SONGS_DRAW} random songs"),
            Self::Genres => format!("Play {RANDOM_SONGS_DRAW} songs from a random genre"),
            Self::Playlists => "Play a random playlist".to_string(),
        }
    }

    /// The row/pill glyph — the same entity icons the nav bar and section
    /// headers use.
    pub(crate) fn icon(self) -> &'static str {
        match self {
            Self::Albums => "assets/icons/disc-3.svg",
            Self::Artists => "assets/icons/mic.svg",
            Self::Songs => "assets/icons/music-2.svg",
            Self::Genres => "assets/icons/tags.svg",
            Self::Playlists => "assets/icons/list-music.svg",
        }
    }
}

/// The five entity groups of a whole-library search — the `See all` target and
/// the section identity in the grouped results.
#[derive(Debug, Clone, Copy)]
pub enum HarbourSection {
    Artists,
    Albums,
    Songs,
    Genres,
    Playlists,
}

impl HarbourSection {
    /// The full library view a "See all" on this group routes to.
    pub(crate) fn target_view(self) -> crate::View {
        match self {
            Self::Artists => crate::View::Artists,
            Self::Albums => crate::View::Albums,
            Self::Songs => crate::View::Songs,
            Self::Genres => crate::View::Genres,
            Self::Playlists => crate::View::Playlists,
        }
    }
}

/// What playing an item row does. Most items map to a batch item; genres play
/// ~100 server-random songs of the genre instead of enqueuing the whole thing.
#[derive(Debug, Clone)]
pub(crate) enum PlayTarget {
    Item(BatchItem),
    GenreRandom(String),
    /// A song shelf's batch, played in the shelf's order.
    Songs(Vec<Song>),
}

/// A shelf's title in the given style. The one-press entity shelves read
/// singular ("Most Played Album"), like the Random block: one press plays ONE
/// album. The song shelves play a batch, so they stay plural.
pub(crate) fn shelf_title(id: HarbourSectionId, style: ShelfStyle) -> &'static str {
    let one_press = style == ShelfStyle::OnePress;
    match id {
        HarbourSectionId::RecentlyPlayed => "Recently Played",
        HarbourSectionId::RecentlyAdded => "Recently Added",
        HarbourSectionId::MostPlayedTracks => "Most Played Tracks",
        HarbourSectionId::MostPlayedAlbums if one_press => "Most Played Album",
        HarbourSectionId::MostPlayedAlbums => "Most Played Albums",
        HarbourSectionId::MostPlayedArtists if one_press => "Most Played Artist",
        HarbourSectionId::MostPlayedArtists => "Most Played Artists",
        HarbourSectionId::MostPlayedGenres if one_press => "Most Played Genre",
        HarbourSectionId::MostPlayedGenres => "Most Played Genres",
        HarbourSectionId::SearchArtists
        | HarbourSectionId::SearchAlbums
        | HarbourSectionId::SearchSongs
        | HarbourSectionId::SearchGenres
        | HarbourSectionId::SearchPlaylists => "",
    }
}

/// What one press of a [`HarbourRow::ShelfPlay`] row plays, or `None` for an
/// empty shelf.
///
/// The Random block's rule: an entity shelf plays ONE entity, the top pick its
/// row names (the newest album, your most played album / artist, a capped
/// random draw from your most played genre), and a song shelf plays a batch of
/// its songs ([`shelf_song_batch`]).
pub(crate) fn shelf_play_target(
    harbour: &crate::state::HarbourState,
    id: HarbourSectionId,
) -> Option<PlayTarget> {
    let songs = |songs: &[Song], flavor| {
        let batch: Vec<Song> = shelf_song_batch(songs, flavor).cloned().collect();
        (!batch.is_empty()).then_some(PlayTarget::Songs(batch))
    };
    match id {
        HarbourSectionId::RecentlyPlayed => songs(&harbour.recently_played, ShelfFlavor::Recent),
        HarbourSectionId::MostPlayedTracks => {
            songs(&harbour.most_played_songs, ShelfFlavor::MostPlayed)
        }
        HarbourSectionId::RecentlyAdded => harbour
            .recently_added
            .first()
            .map(|a| PlayTarget::Item(BatchItem::Album(a.id.clone()))),
        HarbourSectionId::MostPlayedAlbums => harbour
            .most_played_albums
            .first()
            .map(|a| PlayTarget::Item(BatchItem::Album(a.id.clone()))),
        HarbourSectionId::MostPlayedArtists => harbour
            .most_played_artists
            .first()
            .map(|a| PlayTarget::Item(BatchItem::Artist(a.id.clone()))),
        HarbourSectionId::MostPlayedGenres => harbour
            .most_played_genres
            .first()
            .map(|g| PlayTarget::GenreRandom(g.name.clone())),
        HarbourSectionId::SearchArtists
        | HarbourSectionId::SearchAlbums
        | HarbourSectionId::SearchSongs
        | HarbourSectionId::SearchGenres
        | HarbourSectionId::SearchPlaylists => None,
    }
}

/// The songs one press of a song shelf plays: the shelf's order, capped at
/// [`SHELF_SONG_BATCH`]. Most Played Tracks skips never-played songs, which a
/// small library's play-count sort still returns at its tail.
fn shelf_song_batch(songs: &[Song], flavor: ShelfFlavor) -> impl Iterator<Item = &Song> {
    songs
        .iter()
        .filter(move |s| flavor == ShelfFlavor::Recent || s.play_count.unwrap_or(0) > 0)
        .take(SHELF_SONG_BATCH)
}

/// Whether a one-press shelf has anything to play: the activate SFX and the
/// Shift+A toast name read it, and `has_shelf_pick_agrees_with_what_a_press_plays`
/// keeps it in step with `shelf_play_target`, which the play and add-to-queue
/// handlers resolve. Like [`has_random_pick`].
pub(crate) fn has_shelf_pick(harbour: &crate::state::HarbourState, id: HarbourSectionId) -> bool {
    match id {
        HarbourSectionId::RecentlyPlayed => {
            shelf_song_batch(&harbour.recently_played, ShelfFlavor::Recent)
                .next()
                .is_some()
        }
        HarbourSectionId::MostPlayedTracks => {
            shelf_song_batch(&harbour.most_played_songs, ShelfFlavor::MostPlayed)
                .next()
                .is_some()
        }
        HarbourSectionId::RecentlyAdded => !harbour.recently_added.is_empty(),
        HarbourSectionId::MostPlayedAlbums => !harbour.most_played_albums.is_empty(),
        HarbourSectionId::MostPlayedArtists => !harbour.most_played_artists.is_empty(),
        HarbourSectionId::MostPlayedGenres => !harbour.most_played_genres.is_empty(),
        HarbourSectionId::SearchArtists
        | HarbourSectionId::SearchAlbums
        | HarbourSectionId::SearchSongs
        | HarbourSectionId::SearchGenres
        | HarbourSectionId::SearchPlaylists => false,
    }
}

/// Join a set of optional metadata facets into a single ` • `-separated line,
/// dropping the empty ones (a missing field shortens the line, no placeholder).
/// ` • ` matches the app's shipped metadata separator (`metadata_pill`), so the
/// subtitles and the preview-panel pill read as one system.
fn join_facts(parts: Vec<Option<String>>) -> String {
    parts.into_iter().flatten().collect::<Vec<_>>().join(" • ")
}

/// The section identity glyph — one mapping consumed by BOTH the header's
/// expanded/empty art square and [`section_preview_panel`]'s pill eyebrow, so
/// the two can never drift. Search groups share their shelf sibling's glyph.
pub(crate) fn section_icon(id: HarbourSectionId) -> &'static str {
    match id {
        HarbourSectionId::RecentlyPlayed => "assets/icons/clock.svg",
        HarbourSectionId::RecentlyAdded => "assets/icons/calendar.svg",
        HarbourSectionId::MostPlayedTracks | HarbourSectionId::SearchSongs => {
            "assets/icons/music-2.svg"
        }
        HarbourSectionId::MostPlayedAlbums | HarbourSectionId::SearchAlbums => {
            "assets/icons/disc-3.svg"
        }
        HarbourSectionId::MostPlayedArtists | HarbourSectionId::SearchArtists => {
            "assets/icons/mic.svg"
        }
        HarbourSectionId::MostPlayedGenres | HarbourSectionId::SearchGenres => {
            "assets/icons/tags.svg"
        }
        HarbourSectionId::SearchPlaylists => "assets/icons/list-music.svg",
    }
}

/// A collapsed section header's first-pick teaser: the concrete subtitle line
/// plus the art keys the header square resolves through the same
/// custom→quad→single ladder as item rows ([`harbour_art_element`]).
#[derive(Debug)]
pub(crate) struct SectionTeaser {
    /// The first pick's ` • `-joined line ("Karma Police • Radiohead •
    /// Played 2 hours ago"). Missing facts drop — never a placeholder.
    pub subtitle: String,
    /// Single-mini key (album id, or artist id for artist sections).
    pub art_album_id: Option<String>,
    /// Album ids feeding the 2×2 quad (fewer than 2 = single mini).
    pub art_album_ids: Vec<String>,
    /// Custom playlist cover key — wins outright when its 80px mini is cached.
    pub custom_playlist_id: Option<String>,
}

/// The section header's subtitle line, resolved from its state:
/// - an empty shelf reads "Nothing here yet" in BOTH states (never a fake
///   pick, never a permanently-blank line);
/// - an expanded header quantifies its contents — "{count} picks" for shelves,
///   "{n} matches" for search groups below [`SEARCH_PREVIEW_LIMIT`] (the
///   fan-out returned under its cap, so it IS the true total) and
///   "8+ matches" at the cap, an honest floor;
/// - a collapsed header shows its first pick's concrete teaser line.
pub(crate) fn section_header_subtitle(
    teaser: Option<&SectionTeaser>,
    expanded: bool,
    count: usize,
    is_search: bool,
) -> String {
    let Some(teaser) = teaser else {
        return "Nothing here yet".to_string();
    };
    if !expanded {
        return teaser.subtitle.clone();
    }
    if is_search {
        if count >= SEARCH_PREVIEW_LIMIT {
            format!("{SEARCH_PREVIEW_LIMIT}+ matches")
        } else if count == 1 {
            "1 match".to_string()
        } else {
            format!("{count} matches")
        }
    } else if count == 1 {
        "1 pick".to_string()
    } else {
        format!("{count} picks")
    }
}

/// The Instant Mix row's glyph (art square and pill eyebrow), registered in
/// both icon sets.
pub(crate) const INSTANT_MIX_ICON: &str = "assets/icons/sparkles.svg";

/// The Instant Mix row's title (also its name in the IPC focused-row reply).
pub(crate) const INSTANT_MIX_TITLE: &str = "Instant Mix";

/// The queue song playing now, as the Instant Mix row needs it: a mix of
/// songs like it continues the queue (`AppService::continue_with_mix`).
/// Built by `Nokkvi::instant_mix_playing` only while a queue song plays
/// (not paused, not stopped, not internet radio).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MixPlaying {
    pub song_id: String,
    pub title: String,
    pub artist: String,
    /// The song's cover key (`SongCover::cover_key` under Track Artwork):
    /// the panel's cover.
    pub cover: Option<String>,
}

/// What Enter on the Instant Mix row mixes from. ONE resolution
/// ([`MixFrom::resolve`]), made by [`build_harbour_rows`], read by the
/// subtitle, the panel, Enter and Shift+A, so the row always says what a
/// press runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MixFrom {
    /// A queue song is playing: it keeps playing and songs like it replace
    /// the rest of the queue.
    Playing(MixPlaying),
    /// The seeds pre-drawn on the last shelves load
    /// (`HarbourState::instant_mix_seeds`, non-empty): their mix replaces
    /// the queue.
    Seeds,
    /// Nothing to mix from: no song plays and no seeds are drawn (shelves
    /// still loading, an empty library, or every pool song rated one star).
    Nothing,
}

impl MixFrom {
    /// The playing queue song wins, else the seeds pre-drawn with the
    /// shelves. The row ([`build_harbour_rows`]) and the playback tick's
    /// cover check (`Nokkvi::instant_mix_cover_tick`) both resolve here.
    pub(crate) fn resolve(
        harbour: &crate::state::HarbourState,
        now_playing: Option<MixPlaying>,
    ) -> Self {
        match now_playing {
            Some(playing) => Self::Playing(playing),
            None if !harbour.instant_mix_seeds.is_empty() => Self::Seeds,
            None => Self::Nothing,
        }
    }
}

/// Whether Enter or Shift+A on the Instant Mix row starts a build. ONE
/// predicate, read by the activate-SFX classifier (`update::slot_list`), the
/// IPC focused-row name and both handlers' gate (`instant_mix_gate`), so the
/// "activates nothing" cue agrees with what a press does: nothing while a
/// build runs, a toast with nothing to mix from.
pub(crate) fn instant_mix_runs(harbour: &crate::state::HarbourState, from: &MixFrom) -> bool {
    !harbour.instant_mix_building && !matches!(from, MixFrom::Nothing)
}

/// The Instant Mix row's subtitle: "Building…" while a mix is built,
/// otherwise what Enter mixes from (the playing song, or the seeds by name).
pub(crate) fn instant_mix_subtitle(harbour: &crate::state::HarbourState, from: &MixFrom) -> String {
    if harbour.instant_mix_building {
        return "Building…".to_string();
    }
    match from {
        MixFrom::Playing(p) => format!(
            "Songs like {}",
            join_facts(vec![
                Some(p.title.clone()),
                (!p.artist.is_empty()).then(|| p.artist.clone()),
            ])
        ),
        MixFrom::Seeds => seeds_phrase(&harbour.instant_mix_seeds),
        MixFrom::Nothing if harbour.shelves_loading => "Picking songs to mix from…".to_string(),
        MixFrom::Nothing => "Nothing to mix from yet — play something or Refresh".to_string(),
    }
}

/// The seeds named for the row: one is `Like <Title> • <Artist>`, two are
/// `Like <A> and <B>`, more name the first two and count the rest (`Like
/// <A>, <B> and 3 more`), so the line stays readable at five.
fn seeds_phrase(seeds: &[Song]) -> String {
    match seeds {
        [] => String::new(),
        [one] => format!(
            "Like {}",
            join_facts(vec![
                Some(one.title.clone()),
                (!one.artist.is_empty()).then(|| one.artist.clone()),
            ])
        ),
        [a, b] => format!("Like {} and {}", a.title, b.title),
        [a, b, rest @ ..] => format!("Like {}, {} and {} more", a.title, b.title, rest.len()),
    }
}

/// The cover the centred Instant Mix row's panel shows, and the one the
/// handler warms: the playing song's, or the first seed's. Shared so the
/// two cannot disagree.
pub(crate) fn instant_mix_cover(
    harbour: &crate::state::HarbourState,
    from: &MixFrom,
) -> Option<String> {
    match from {
        MixFrom::Playing(p) => p.cover.clone(),
        MixFrom::Seeds => harbour.instant_mix_seeds.first().and_then(song_cover),
        MixFrom::Nothing => None,
    }
}

/// The centred Instant Mix row's pill: (title, meta). The playing case says
/// that song plays on and the queue after it is replaced; the seeds case
/// names the pool they came from and every seed.
fn instant_mix_pill_text(harbour: &crate::state::HarbourState, from: &MixFrom) -> (String, String) {
    use crate::state::InstantMixPool;
    match from {
        MixFrom::Playing(p) => (
            format!("Songs like {}", p.title),
            join_facts(vec![
                (!p.artist.is_empty()).then(|| p.artist.clone()),
                Some("Keeps playing, the queue after it is replaced".to_string()),
            ]),
        ),
        MixFrom::Seeds => {
            let n = harbour.instant_mix_seeds.len();
            let title = match harbour.instant_mix_pool {
                Some(InstantMixPool::RecentlyPlayed) | None => {
                    format!("Songs like {n} of your recent plays")
                }
                Some(InstantMixPool::MostPlayed) => format!("Songs like {n} of your most played"),
                Some(InstantMixPool::Random) => {
                    format!("Songs like {n} random {}", Noun::PICK.word(n))
                }
            };
            let names = harbour
                .instant_mix_seeds
                .iter()
                .map(|s| s.title.clone())
                .collect::<Vec<_>>()
                .join(" • ");
            (title, names)
        }
        MixFrom::Nothing => (
            INSTANT_MIX_TITLE.to_string(),
            instant_mix_subtitle(harbour, from),
        ),
    }
}

/// One flattened Harbour row. The single source of row order is
/// [`build_harbour_rows`], consumed by both the view (render) and the update
/// handler (which resolves the centered row into an action).
#[derive(Debug)]
pub(crate) enum HarbourRow {
    /// The Trawl mix-builder door — a fixed action row (first slot in
    /// shelves mode; absent during search). Activation opens the modal
    /// instead of expanding/playing; deliberately NOT a Section so it never
    /// joins the collapse machinery.
    Trawl {
        /// Seed count for the live subtitle ("3 seeds • Interleave").
        seeds: usize,
        /// Active blend, the subtitle's second fact.
        blend: nokkvi_data::types::trawl::TrawlBlend,
    },
    /// The Instant Mix action row (second slot in shelves mode, right under
    /// the Trawl door; absent during search). Enter mixes songs like what
    /// `from` names, Shift+A appends that mix; deliberately NOT a Section.
    InstantMix {
        from: MixFrom,
        /// [`instant_mix_subtitle`], resolved once with the row.
        subtitle: String,
    },
    /// A collapsible section header. `see_all` is `Some` for search groups
    /// (routes to the full library view) and `None` for shelves.
    Section {
        id: HarbourSectionId,
        title: String,
        /// Items under this header (capped at the hot-picks / preview limit).
        /// Not rendered inline anymore — it feeds the view-header "N items"
        /// sum and the expanded "{count} picks" / "{n} matches" subtitle.
        count: usize,
        expanded: bool,
        see_all: Option<HarbourSection>,
        /// Section identity glyph ([`section_icon`]) — the art square of an
        /// expanded or empty header.
        glyph: &'static str,
        /// First-pick teaser (cover + concrete subtitle) a collapsed header
        /// shows; `None` for an empty shelf.
        teaser: Option<SectionTeaser>,
    },
    /// A playable item under an expanded section.
    Item {
        title: String,
        subtitle: String,
        /// Single-mini fallback + the large side-panel cover key.
        art_album_id: Option<String>,
        /// Album ids feeding the 2x2 quad thumbnail (empty = single mini).
        art_album_ids: Vec<String>,
        play: PlayTarget,
    },
    /// A one-press random draw (the Random block): activation plays the
    /// PRE-DRAWN pick this row previews ([`random_teaser`]), so the played
    /// content matches the previewed content. What is pre-drawn is the ENTITY —
    /// the album / artist / song batch / genre / playlist — and picks re-roll on
    /// the next shelves load. [`RandomKind::Genres`] is the one partial case: only
    /// the genre identity is pre-drawn, and its capped track list is fetched fresh
    /// on each activation, so two presses play two different track sets from the
    /// same genre. Deliberately NOT a `Section` — nothing to expand, nothing joins
    /// the collapse machinery.
    RandomPlay { kind: RandomKind },
    /// A one-press shelf ([`ShelfStyle::OnePress`]): activation plays what the
    /// row shows ([`shelf_play_target`]), the top album / artist / genre or
    /// the shelf's songs. Deliberately NOT a `Section`: nothing to expand, so
    /// it never joins the collapse machinery (the RandomPlay precedent).
    ShelfPlay {
        id: HarbourSectionId,
        /// The shelf's pick count, so the view header's total reads the same
        /// in both shelf styles.
        count: usize,
        /// The row's cover and subtitle; `None` for an empty shelf.
        teaser: Option<SectionTeaser>,
    },
    /// A non-interactive centered hint (search prompts / empty states).
    Hint(String),
}

/// Which "Most Played" shelves show. Each is hidden when its top item has no
/// plays (a fresh/near-empty library), so the shelf never shows arbitrary
/// zero-play rows.
struct MostPlayedShelves {
    songs: bool,
    albums: bool,
    artists: bool,
    /// Genres derive from the tracks pool, so they need plays (`songs`) AND at
    /// least one tagged genre: otherwise the header would render an empty
    /// "(0)" section when the top tracks carry no genre.
    genres: bool,
}

impl MostPlayedShelves {
    fn of(harbour: &crate::state::HarbourState) -> Self {
        let played = |plays: Option<u32>| plays.unwrap_or(0) > 0;
        let songs = harbour
            .most_played_songs
            .first()
            .is_some_and(|s| played(s.play_count));
        Self {
            songs,
            albums: harbour
                .most_played_albums
                .first()
                .is_some_and(|a| played(a.play_count)),
            artists: harbour
                .most_played_artists
                .first()
                .is_some_and(|a| played(a.play_count)),
            genres: songs && !harbour.most_played_genres.is_empty(),
        }
    }
}

/// The toolbar's "N items" total: every shelf's pick count (expanded,
/// collapsed or one-press alike), so it reflects the populated home rather
/// than dropping to "0 items" when every shelf is collapsed (the default
/// landing state) and reads the same in both shelf styles. A search counts
/// its groups' matches.
///
/// Counted without building the rows (each is a handful of strings):
/// `the_item_count_is_the_rows_total` holds it to [`build_harbour_rows`].
pub(crate) fn harbour_item_count(harbour: &crate::state::HarbourState) -> usize {
    let query = harbour.search_query.trim();
    if query.is_empty() {
        let shown = MostPlayedShelves::of(harbour);
        let shelf = |shows: bool, len: usize| {
            if shows {
                len.min(HOT_PICKS_PER_SECTION)
            } else {
                0
            }
        };
        return shelf(true, harbour.recently_played.len())
            + shelf(true, harbour.recently_added.len())
            + shelf(shown.songs, harbour.most_played_songs.len())
            + shelf(shown.albums, harbour.most_played_albums.len())
            + shelf(shown.artists, harbour.most_played_artists.len())
            + shelf(shown.genres, harbour.most_played_genres.len());
    }
    if query.chars().count() < SEARCH_MIN_CHARS {
        return 0;
    }
    harbour.search_results.as_ref().map_or(0, |results| {
        results.artists.len()
            + results.albums.len()
            + results.songs.len()
            + results.genres.len()
            + results.playlists.len()
    })
}

/// The pick counts `rows` carry: what [`harbour_item_count`] must come to.
/// Item and Hint rows add nothing (a section's items are tallied through its
/// header).
#[cfg(test)]
pub(crate) fn rows_item_count(rows: &[HarbourRow]) -> usize {
    rows.iter()
        .map(|r| match r {
            HarbourRow::Section { count, .. } | HarbourRow::ShelfPlay { count, .. } => *count,
            HarbourRow::Trawl { .. }
            | HarbourRow::InstantMix { .. }
            | HarbourRow::Item { .. }
            | HarbourRow::RandomPlay { .. }
            | HarbourRow::Hint(_) => 0,
        })
        .sum()
}

/// The Trawl row's live subtitle: an invitation when the crate is empty,
/// otherwise the crate's two facts joined app-style ("3 seeds • Interleave").
pub(crate) fn trawl_row_subtitle(
    seeds: usize,
    blend: nokkvi_data::types::trawl::TrawlBlend,
) -> String {
    if seeds == 0 {
        "Build a mix from anything in the library".to_string()
    } else {
        format!("{} • {}", Noun::SEED.count(seeds), blend.label())
    }
}

/// Build the flattened Harbour row list. The ONE source of row order —
/// [`HarbourPage::view`] renders it and `handle_harbour` re-derives it to
/// resolve the centered row into an action, so the two never drift.
pub(crate) fn build_harbour_rows(
    harbour: &crate::state::HarbourState,
    collapsed: &HashSet<HarbourSectionId>,
    trawl: &nokkvi_data::types::trawl::TrawlCrate,
    style: ShelfStyle,
    now_playing: Option<MixPlaying>,
) -> Vec<HarbourRow> {
    let mut rows = Vec::new();
    let query = harbour.search_query.trim();

    if query.is_empty() {
        // ── Shelves mode ──────────────────────────────────────────────────
        // The Trawl door leads the index — a stable first slot (the picker's
        // pinned "Clear default" precedent), hidden during search.
        rows.push(HarbourRow::Trawl {
            seeds: trawl.len(),
            blend: trawl.blend,
        });
        // The Instant Mix row right under it: the playing queue song wins,
        // else the seeds pre-drawn with the shelves.
        let from = MixFrom::resolve(harbour, now_playing);
        let subtitle = instant_mix_subtitle(harbour, &from);
        rows.push(HarbourRow::InstantMix { from, subtitle });
        push_song_section(
            &mut rows,
            HarbourSectionId::RecentlyPlayed,
            &harbour.recently_played,
            collapsed,
            ShelfFlavor::Recent,
            style,
        );
        push_album_section(
            &mut rows,
            HarbourSectionId::RecentlyAdded,
            &harbour.recently_added,
            collapsed,
            ShelfFlavor::Recent,
            style,
        );
        let shown = MostPlayedShelves::of(harbour);
        if shown.songs {
            push_song_section(
                &mut rows,
                HarbourSectionId::MostPlayedTracks,
                &harbour.most_played_songs,
                collapsed,
                ShelfFlavor::MostPlayed,
                style,
            );
        }
        if shown.albums {
            push_album_section(
                &mut rows,
                HarbourSectionId::MostPlayedAlbums,
                &harbour.most_played_albums,
                collapsed,
                ShelfFlavor::MostPlayed,
                style,
            );
        }
        if shown.artists {
            push_artist_section(
                &mut rows,
                HarbourSectionId::MostPlayedArtists,
                &harbour.most_played_artists,
                collapsed,
                style,
            );
        }
        if shown.genres {
            push_genre_section(
                &mut rows,
                HarbourSectionId::MostPlayedGenres,
                &harbour.most_played_genres,
                collapsed,
                style,
            );
        }
        // The "Random" block: five one-press quick-play rows (no expansion, no
        // picks to browse — each previews the pre-drawn pick activation plays),
        // ordered to mirror the nav's built-in tab order (`NAV_TABS`). Pushed
        // unconditionally: a row whose draw hasn't landed shows its action copy
        // and its entity glyph rather than vanishing from the index.
        for kind in RandomKind::ALL {
            rows.push(HarbourRow::RandomPlay { kind });
        }
        return rows;
    }

    // ── Search mode ───────────────────────────────────────────────────────
    if query.chars().count() < SEARCH_MIN_CHARS {
        rows.push(HarbourRow::Hint(
            "Keep typing to search your library…".to_string(),
        ));
        return rows;
    }
    let Some(results) = &harbour.search_results else {
        // No results yet: a live fan-out shows the searching hint; the
        // no-fan-out case is reachable only after a failed search (the error
        // arm clears the stale results), since every keystroke at or past the
        // threshold arms `search_loading` before the next render.
        rows.push(HarbourRow::Hint(if harbour.search_loading {
            "Searching…".to_string()
        } else {
            "Search failed — edit the query to retry.".to_string()
        }));
        return rows;
    };
    if results.is_empty() {
        rows.push(HarbourRow::Hint("No matches.".to_string()));
        return rows;
    }

    // Search sections default EXPANDED: they start OUT of the collapsed set,
    // so `!collapsed.contains(id)` is `true` until the user collapses one.
    if !results.artists.is_empty() {
        // Teaser: the bare name — the item rows' constant "Artist" fact would
        // be redundant beside the "Artists" section title.
        let teaser = results.artists.first().map(|a| SectionTeaser {
            subtitle: a.name.clone(),
            art_album_id: Some(a.id.clone()),
            art_album_ids: Vec::new(),
            custom_playlist_id: None,
        });
        let expanded = push_search_header(
            &mut rows,
            HarbourSectionId::SearchArtists,
            "Artists",
            HarbourSection::Artists,
            results.artists.len(),
            collapsed,
            teaser,
        );
        if expanded {
            for a in &results.artists {
                rows.push(HarbourRow::Item {
                    title: a.name.clone(),
                    subtitle: "Artist".to_string(),
                    // Artist images live in `album_art` keyed by the artist id
                    // (warmed via the `ar-{id}` endpoint) — the same single-mini
                    // path the standalone Artists view uses.
                    art_album_id: Some(a.id.clone()),
                    art_album_ids: Vec::new(),
                    play: PlayTarget::Item(BatchItem::Artist(a.id.clone())),
                });
            }
        }
    }
    if !results.albums.is_empty() {
        let teaser = results.albums.first().map(|a| SectionTeaser {
            subtitle: join_facts(vec![
                Some(a.name.clone()),
                a.artist
                    .clone()
                    .or_else(|| a.album_artist.clone())
                    .filter(|s| !s.is_empty()),
            ]),
            art_album_id: Some(a.id.clone()),
            art_album_ids: vec![a.id.clone()],
            custom_playlist_id: None,
        });
        let expanded = push_search_header(
            &mut rows,
            HarbourSectionId::SearchAlbums,
            "Albums",
            HarbourSection::Albums,
            results.albums.len(),
            collapsed,
            teaser,
        );
        if expanded {
            for a in &results.albums {
                let subtitle = a
                    .artist
                    .clone()
                    .or_else(|| a.album_artist.clone())
                    .unwrap_or_default();
                rows.push(HarbourRow::Item {
                    title: a.name.clone(),
                    subtitle,
                    art_album_id: Some(a.id.clone()),
                    art_album_ids: vec![a.id.clone()],
                    play: PlayTarget::Item(BatchItem::Album(a.id.clone())),
                });
            }
        }
    }
    if !results.songs.is_empty() {
        let teaser = results.songs.first().map(|s| SectionTeaser {
            subtitle: join_facts(vec![
                Some(s.title.clone()),
                (!s.artist.is_empty()).then(|| s.artist.clone()),
            ]),
            art_album_id: song_cover(s),
            art_album_ids: song_cover(s).into_iter().collect(),
            custom_playlist_id: None,
        });
        let expanded = push_search_header(
            &mut rows,
            HarbourSectionId::SearchSongs,
            "Songs",
            HarbourSection::Songs,
            results.songs.len(),
            collapsed,
            teaser,
        );
        if expanded {
            for s in &results.songs {
                rows.push(HarbourRow::Item {
                    title: s.title.clone(),
                    subtitle: s.artist.clone(),
                    art_album_id: song_cover(s),
                    art_album_ids: song_cover(s).into_iter().collect(),
                    play: PlayTarget::Item(BatchItem::Song(Box::new(s.clone()))),
                });
            }
        }
    }
    if !results.genres.is_empty() {
        // Teaser quad from the same resolved side-map the item rows read
        // (blank chassis until the fan-out lands, then atomic upgrade).
        let teaser = results.genres.first().map(|g| {
            let album_ids = harbour
                .search_genre_album_ids
                .get(&g.name)
                .cloned()
                .unwrap_or_default();
            SectionTeaser {
                subtitle: format!("{} • {}", g.name, Noun::ALBUM.count(g.album_count)),
                art_album_id: album_ids.first().cloned(),
                art_album_ids: album_ids,
                custom_playlist_id: None,
            }
        });
        let expanded = push_search_header(
            &mut rows,
            HarbourSectionId::SearchGenres,
            "Genres",
            HarbourSection::Genres,
            results.genres.len(),
            collapsed,
            teaser,
        );
        if expanded {
            for g in &results.genres {
                // Quad thumbnail from the genre's resolved album ids (filled by
                // a follow-up fan-out; empty until it lands → blank, like the
                // shelf genres before their quad ids arrive).
                let album_ids = harbour
                    .search_genre_album_ids
                    .get(&g.name)
                    .cloned()
                    .unwrap_or_default();
                rows.push(HarbourRow::Item {
                    title: g.name.clone(),
                    subtitle: Noun::ALBUM.count(g.album_count),
                    art_album_id: album_ids.first().cloned(),
                    art_album_ids: album_ids,
                    play: PlayTarget::GenreRandom(g.name.clone()),
                });
            }
        }
    }
    if !results.playlists.is_empty() {
        let teaser = results.playlists.first().map(|p| {
            let album_ids = harbour
                .search_playlist_album_ids
                .get(&p.id)
                .cloned()
                .unwrap_or_default();
            SectionTeaser {
                subtitle: format!("{} • {}", p.name, Noun::SONG.count(p.song_count)),
                art_album_id: album_ids.first().cloned(),
                art_album_ids: album_ids,
                custom_playlist_id: Some(p.id.clone()),
            }
        });
        let expanded = push_search_header(
            &mut rows,
            HarbourSectionId::SearchPlaylists,
            "Playlists",
            HarbourSection::Playlists,
            results.playlists.len(),
            collapsed,
            teaser,
        );
        if expanded {
            for p in &results.playlists {
                // Quad thumbnail from the playlist's resolved album ids. A custom
                // uploaded cover wins in render_row IF its 80px mini is already
                // cached (from a Playlists-view visit) — Harbour doesn't warm the
                // custom mini for its own rows (the Random Playlist pick shares
                // this behavior).
                let album_ids = harbour
                    .search_playlist_album_ids
                    .get(&p.id)
                    .cloned()
                    .unwrap_or_default();
                rows.push(HarbourRow::Item {
                    title: p.name.clone(),
                    subtitle: Noun::SONG.count(p.song_count),
                    art_album_id: album_ids.first().cloned(),
                    art_album_ids: album_ids,
                    play: PlayTarget::Item(BatchItem::Playlist(p.id.clone())),
                });
            }
        }
    }

    rows
}

/// The Random Genre pick's song fact — what one press actually plays. The draw is
/// capped at [`RANDOM_SONGS_DRAW`], so a big genre reads "100 of 4210 songs"
/// rather than promising its whole catalogue; a genre at or under the cap plays
/// in full and reads plainly. `None` when the count is unknown (the count rides
/// the opportunistic Subsonic `getGenres` enrichment, which degrades to zeros) —
/// the fact drops rather than claiming "0 songs".
fn genre_songs_fact(song_count: u32) -> Option<String> {
    let total = song_count as usize;
    match total {
        0 => None,
        n if n <= RANDOM_SONGS_DRAW => Some(Noun::SONG.count(n)),
        n => Some(format!("{RANDOM_SONGS_DRAW} of {}", Noun::SONG.count(n))),
    }
}

/// A RandomPlay row's teaser: the pre-drawn pick's facts + the art keys its
/// 80px square resolves through the shared custom→quad→single ladder — or the
/// action-copy fallback ([`RandomKind::subtitle`]) with no art while the draw
/// hasn't landed. ONE resolver for the row renderer and the artwork panel, so
/// the preview can't drift from the row.
pub(crate) struct RandomTeaser {
    pub subtitle: String,
    /// Single-mini key (album id; artist id for the artist pick).
    pub art_album_id: Option<String>,
    /// Album ids feeding the 2×2 quad (genre/playlist picks).
    pub art_album_ids: Vec<String>,
    /// Custom playlist cover key — wins outright when its 80px mini is cached.
    pub custom_playlist_id: Option<String>,
}

/// Resolve the [`RandomTeaser`] for a RandomPlay row from the current picks.
pub(crate) fn random_teaser(
    harbour: &crate::state::HarbourState,
    kind: RandomKind,
) -> RandomTeaser {
    let fallback = || RandomTeaser {
        subtitle: kind.subtitle(),
        art_album_id: None,
        art_album_ids: Vec::new(),
        custom_playlist_id: None,
    };
    match kind {
        RandomKind::Albums => {
            harbour
                .random_album
                .as_ref()
                .map_or_else(fallback, |a| RandomTeaser {
                    subtitle: join_facts(vec![
                        Some(a.name.clone()),
                        (!a.artist.is_empty()).then(|| a.artist.clone()),
                        a.year.map(|y| y.to_string()),
                    ]),
                    art_album_id: Some(a.id.clone()),
                    art_album_ids: vec![a.id.clone()],
                    custom_playlist_id: None,
                })
        }
        RandomKind::Artists => {
            harbour
                .random_artist
                .as_ref()
                .map_or_else(fallback, |a| RandomTeaser {
                    subtitle: join_facts(vec![
                        Some(a.name.clone()),
                        a.album_count.map(|n| Noun::ALBUM.count(n)),
                    ]),
                    art_album_id: Some(a.id.clone()),
                    art_album_ids: Vec::new(),
                    custom_playlist_id: None,
                })
        }
        RandomKind::Songs => harbour.random_songs.first().map_or_else(fallback, |s| {
            let n = harbour.random_songs.len();
            RandomTeaser {
                subtitle: join_facts(vec![
                    Some(s.title.clone()),
                    (!s.artist.is_empty()).then(|| s.artist.clone()),
                    Some(Noun::SONG.count(n)),
                ]),
                art_album_id: song_cover(s),
                art_album_ids: song_cover(s).into_iter().collect(),
                custom_playlist_id: None,
            }
        }),
        RandomKind::Genres => {
            harbour
                .random_genre
                .as_ref()
                .map_or_else(fallback, |g| RandomTeaser {
                    // Album count is deliberately absent: this row plays songs,
                    // and pairing "312 albums" with a 100-song draw reads as a
                    // contradiction. `genre_songs_fact` names what plays.
                    subtitle: join_facts(vec![
                        Some(g.name.clone()),
                        genre_songs_fact(g.song_count),
                    ]),
                    art_album_id: g.artwork_album_ids.first().cloned(),
                    art_album_ids: g.artwork_album_ids.clone(),
                    custom_playlist_id: None,
                })
        }
        RandomKind::Playlists => {
            harbour
                .random_playlist
                .as_ref()
                .map_or_else(fallback, |p| RandomTeaser {
                    subtitle: join_facts(vec![
                        Some(p.name.clone()),
                        Some(Noun::SONG.count(p.song_count as usize)),
                        Some(nokkvi_data::utils::formatters::format_duration_short(
                            p.duration as f64,
                        )),
                    ]),
                    art_album_id: p.artwork_album_ids.first().cloned(),
                    art_album_ids: p.artwork_album_ids.clone(),
                    custom_playlist_id: Some(p.id.clone()),
                })
        }
    }
}

/// Whether a RandomPlay row's pick has landed. ONE predicate, read by all three
/// paths that must agree about it: the activate-SFX classifier
/// (`update::slot_list`), the play handler (`play_random_kind`) and the
/// add-to-queue handler (`add_random_kind_to_queue`). A RandomPlay row renders
/// whether or not its draw succeeded, so without a shared predicate the
/// "activates nothing" escape cue could disagree with the "no pick" toast.
pub(crate) fn has_random_pick(harbour: &crate::state::HarbourState, kind: RandomKind) -> bool {
    match kind {
        RandomKind::Albums => harbour.random_album.is_some(),
        RandomKind::Artists => harbour.random_artist.is_some(),
        RandomKind::Songs => !harbour.random_songs.is_empty(),
        RandomKind::Genres => harbour.random_genre.is_some(),
        RandomKind::Playlists => harbour.random_playlist.is_some(),
    }
}

/// The fact flavor a song/album shelf's rows carry, so each shelf's subtitle
/// matches its sort story: a recency fact for the Recently shelves, a
/// play-count fact for Most Played.
#[derive(Clone, Copy, PartialEq)]
enum ShelfFlavor {
    Recent,
    MostPlayed,
}

/// Push a song shelf. The flavor picks the third fact: "Played 3 days ago"
/// (Recent) or "42 plays" (MostPlayed).
fn push_song_section(
    rows: &mut Vec<HarbourRow>,
    id: HarbourSectionId,
    songs: &[Song],
    collapsed: &HashSet<HarbourSectionId>,
    flavor: ShelfFlavor,
    style: ShelfStyle,
) {
    let expanded = !collapsed.contains(&id);
    // One fact builder for the teaser AND the item rows, so the header's
    // first-pick line can't drift from the row it previews.
    let song_fact = |s: &Song| match flavor {
        ShelfFlavor::Recent => s
            .play_date
            .as_deref()
            .map(|d| format!("Played {}", format_relative_time(d))),
        ShelfFlavor::MostPlayed => Some(Noun::PLAY.count(s.play_count.unwrap_or(0))),
    };
    let count = songs.len().min(HOT_PICKS_PER_SECTION);
    if style == ShelfStyle::OnePress {
        // A press plays the batch, so the third fact counts it (the Random
        // Songs row's shape) instead of dating the first song.
        let batch = shelf_song_batch(songs, flavor).count();
        let teaser = shelf_song_batch(songs, flavor)
            .next()
            .map(|s| SectionTeaser {
                subtitle: join_facts(vec![
                    Some(s.title.clone()),
                    (!s.artist.is_empty()).then(|| s.artist.clone()),
                    Some(Noun::SONG.count(batch)),
                ]),
                art_album_id: song_cover(s),
                art_album_ids: song_cover(s).into_iter().collect(),
                custom_playlist_id: None,
            });
        rows.push(HarbourRow::ShelfPlay { id, count, teaser });
        return;
    }
    let teaser = songs.first().map(|s| SectionTeaser {
        subtitle: join_facts(vec![
            Some(s.title.clone()),
            (!s.artist.is_empty()).then(|| s.artist.clone()),
            song_fact(s),
        ]),
        art_album_id: song_cover(s),
        art_album_ids: song_cover(s).into_iter().collect(),
        custom_playlist_id: None,
    });
    rows.push(HarbourRow::Section {
        id,
        title: shelf_title(id, style).to_string(),
        count,
        expanded,
        see_all: None,
        glyph: section_icon(id),
        teaser,
    });
    if expanded {
        for s in songs.iter().take(HOT_PICKS_PER_SECTION) {
            rows.push(HarbourRow::Item {
                title: s.title.clone(),
                subtitle: join_facts(vec![
                    (!s.artist.is_empty()).then(|| s.artist.clone()),
                    song_fact(s),
                ]),
                art_album_id: song_cover(s),
                art_album_ids: song_cover(s).into_iter().collect(),
                play: PlayTarget::Item(BatchItem::Song(Box::new(s.clone()))),
            });
        }
    }
}

/// Push an album shelf. The flavor picks the extra fact: "Added 3 days ago"
/// (Recent) or "42 plays" (MostPlayed) — so neither shelf reads as sorted by
/// something it isn't.
fn push_album_section(
    rows: &mut Vec<HarbourRow>,
    id: HarbourSectionId,
    albums: &[AlbumUIViewData],
    collapsed: &HashSet<HarbourSectionId>,
    flavor: ShelfFlavor,
    style: ShelfStyle,
) {
    let expanded = !collapsed.contains(&id);
    // Shared fact builder (teaser + the most-played item rows). The teaser
    // drops the Recent item rows' release-year fact — the pick's title
    // occupies the line.
    let album_fact = |a: &AlbumUIViewData| match flavor {
        ShelfFlavor::Recent => a
            .created_at
            .as_deref()
            .map(|d| format!("Added {}", format_relative_time(d))),
        ShelfFlavor::MostPlayed => Some(Noun::PLAY.count(a.play_count.unwrap_or(0))),
    };
    let teaser = albums.first().map(|a| SectionTeaser {
        subtitle: join_facts(vec![
            Some(a.name.clone()),
            (!a.artist.is_empty()).then(|| a.artist.clone()),
            album_fact(a),
        ]),
        art_album_id: Some(a.id.clone()),
        art_album_ids: vec![a.id.clone()],
        custom_playlist_id: None,
    });
    let count = albums.len().min(HOT_PICKS_PER_SECTION);
    if style == ShelfStyle::OnePress {
        rows.push(HarbourRow::ShelfPlay { id, count, teaser });
        return;
    }
    rows.push(HarbourRow::Section {
        id,
        title: shelf_title(id, style).to_string(),
        count,
        expanded,
        see_all: None,
        glyph: section_icon(id),
        teaser,
    });
    if expanded {
        for a in albums.iter().take(HOT_PICKS_PER_SECTION) {
            let subtitle = match flavor {
                ShelfFlavor::Recent => album_item_subtitle(a),
                ShelfFlavor::MostPlayed => join_facts(vec![
                    (!a.artist.is_empty()).then(|| a.artist.clone()),
                    album_fact(a),
                ]),
            };
            rows.push(HarbourRow::Item {
                title: a.name.clone(),
                subtitle,
                art_album_id: Some(a.id.clone()),
                art_album_ids: vec![a.id.clone()],
                play: PlayTarget::Item(BatchItem::Album(a.id.clone())),
            });
        }
    }
}

/// Push an artist shelf. Artist images live in `album_art` keyed by the artist
/// id (warmed via the `ar-{id}` endpoint — see the search-artist path), so the
/// row keys its thumbnail on the artist id and shows a play-count subtitle.
/// Playing an artist enqueues their whole catalogue.
fn push_artist_section(
    rows: &mut Vec<HarbourRow>,
    id: HarbourSectionId,
    artists: &[Artist],
    collapsed: &HashSet<HarbourSectionId>,
    style: ShelfStyle,
) {
    let expanded = !collapsed.contains(&id);
    let teaser = artists.first().map(|a| SectionTeaser {
        subtitle: join_facts(vec![
            Some(a.name.clone()),
            Some(Noun::PLAY.count(a.play_count.unwrap_or(0))),
        ]),
        art_album_id: Some(a.id.clone()),
        art_album_ids: Vec::new(),
        custom_playlist_id: None,
    });
    let count = artists.len().min(HOT_PICKS_PER_SECTION);
    if style == ShelfStyle::OnePress {
        rows.push(HarbourRow::ShelfPlay { id, count, teaser });
        return;
    }
    rows.push(HarbourRow::Section {
        id,
        title: shelf_title(id, style).to_string(),
        count,
        expanded,
        see_all: None,
        glyph: section_icon(id),
        teaser,
    });
    if expanded {
        for a in artists.iter().take(HOT_PICKS_PER_SECTION) {
            rows.push(HarbourRow::Item {
                title: a.name.clone(),
                subtitle: Noun::PLAY.count(a.play_count.unwrap_or(0)),
                art_album_id: Some(a.id.clone()),
                art_album_ids: Vec::new(),
                play: PlayTarget::Item(BatchItem::Artist(a.id.clone())),
            });
        }
    }
}

/// The ` • `-joined item subtitle for a "Recently Added" shelf row: artist,
/// `Added <relative>` (`created_at`), plus the release year. A blank artist /
/// missing date simply shortens the line.
fn album_item_subtitle(a: &AlbumUIViewData) -> String {
    join_facts(vec![
        (!a.artist.is_empty()).then(|| a.artist.clone()),
        a.created_at
            .as_deref()
            .map(|d| format!("Added {}", format_relative_time(d))),
        a.year.map(|y| y.to_string()),
    ])
}

/// Push the Most Played Genres shelf. Its genres come from the play tally and
/// carry no real album/song counts — only their track share (`song_count`),
/// shown as "N of your top tracks".
fn push_genre_section(
    rows: &mut Vec<HarbourRow>,
    id: HarbourSectionId,
    genres: &[GenreUIViewData],
    collapsed: &HashSet<HarbourSectionId>,
    style: ShelfStyle,
) {
    let expanded = !collapsed.contains(&id);
    // Shared facts line (teaser + item rows).
    let genre_facts = |g: &GenreUIViewData| {
        let n = g.song_count;
        format!("{n} of your top tracks")
    };
    let teaser = genres.first().map(|g| SectionTeaser {
        subtitle: format!("{} • {}", g.name, genre_facts(g)),
        art_album_id: g.artwork_album_ids.first().cloned(),
        art_album_ids: g.artwork_album_ids.clone(),
        custom_playlist_id: None,
    });
    let count = genres.len().min(HOT_PICKS_PER_SECTION);
    if style == ShelfStyle::OnePress {
        rows.push(HarbourRow::ShelfPlay { id, count, teaser });
        return;
    }
    rows.push(HarbourRow::Section {
        id,
        title: shelf_title(id, style).to_string(),
        count,
        expanded,
        see_all: None,
        glyph: section_icon(id),
        teaser,
    });
    if expanded {
        for g in genres.iter().take(HOT_PICKS_PER_SECTION) {
            rows.push(HarbourRow::Item {
                title: g.name.clone(),
                subtitle: genre_facts(g),
                art_album_id: g.artwork_album_ids.first().cloned(),
                art_album_ids: g.artwork_album_ids.clone(),
                play: PlayTarget::GenreRandom(g.name.clone()),
            });
        }
    }
}

/// Push a search-group `Section` header and return whether it is expanded.
/// `teaser` carries the group's first match (built at the call site, which
/// knows the entity type) for the collapsed-header teaser.
fn push_search_header(
    rows: &mut Vec<HarbourRow>,
    id: HarbourSectionId,
    title: &str,
    section: HarbourSection,
    count: usize,
    collapsed: &HashSet<HarbourSectionId>,
    teaser: Option<SectionTeaser>,
) -> bool {
    let expanded = !collapsed.contains(&id);
    rows.push(HarbourRow::Section {
        id,
        title: title.to_string(),
        count,
        expanded,
        see_all: Some(section),
        glyph: section_icon(id),
        teaser,
    });
    expanded
}

/// Harbour page. Owns the shared slot-list state plus the set of *collapsed*
/// sections (default: every shelf section). Search sections stay out of the
/// set so they default expanded.
#[derive(Debug)]
pub struct HarbourPage {
    pub common: SlotListPageState,
    pub collapsed: HashSet<HarbourSectionId>,
}

impl Default for HarbourPage {
    fn default() -> Self {
        // Every shelf section starts COLLAPSED — the home reads as a compact
        // index of sections; centering one previews it in the artwork column,
        // expanding reveals its hot picks. (Search groups stay expanded — see
        // build_harbour_rows — so results are visible the moment you type.)
        let collapsed = HashSet::from([
            HarbourSectionId::RecentlyPlayed,
            HarbourSectionId::RecentlyAdded,
            HarbourSectionId::MostPlayedTracks,
            HarbourSectionId::MostPlayedAlbums,
            HarbourSectionId::MostPlayedArtists,
            HarbourSectionId::MostPlayedGenres,
        ]);
        Self {
            common: SlotListPageState::new_without_sort_mode(),
            collapsed,
        }
    }
}

impl HarbourPage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Toggle a section's collapsed membership.
    pub(crate) fn toggle_section(&mut self, id: HarbourSectionId) {
        if !self.collapsed.remove(&id) {
            self.collapsed.insert(id);
        }
    }
}

/// Messages emitted by the Harbour view.
#[derive(Debug, Clone)]
pub enum HarbourMessage {
    /// Unified slot-list carrier.
    SlotList(SlotListPageMessage),
    /// Context-menu open/close request — intercepted by the chrome prologue.
    SetOpenMenu(Option<crate::app_message::OpenMenu>),
    /// Artwork column drag handle event — intercepted at root.
    ArtworkColumnDrag(crate::widgets::artwork_split_handle::DragEvent),
    /// Always-Vertical artwork drag handle event — intercepted at root.
    ArtworkColumnVerticalDrag(crate::widgets::artwork_split_handle::DragEvent),
    /// Header search input changed (immediate; gated on min-length in handler).
    SearchChanged(String),
    /// "See all" on a search-result group — route to that view with the query.
    SeeAll(HarbourSection),
    /// Expand/collapse a section (chevron / row click).
    ToggleSection(HarbourSectionId),
    /// Shift+Enter: toggle the centered section (the expand-center hotkey).
    ExpandCenter,
    NoOp,
}

/// What Harbour's toolbar shows of the app's state.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HarbourToolbarData<'a> {
    pub base: super::ToolbarData,
    /// The search is the shelves' state's, not the page's.
    pub search_query: &'a str,
}

/// Borrowed app state the Harbour view renders from.
pub(crate) struct HarbourViewData<'a> {
    pub harbour: &'a crate::state::HarbourState,
    /// One-press or expandable shelves (Settings → General).
    pub shelf_style: ShelfStyle,
    /// The Trawl crate — seed count + blend feed the Trawl row's subtitle.
    pub trawl_crate: &'a nokkvi_data::types::trawl::TrawlCrate,
    /// The queue song playing now, for the Instant Mix row
    /// (`Nokkvi::instant_mix_playing`).
    pub instant_mix_playing: Option<MixPlaying>,
    /// 80px album-cover cache (row thumbnails).
    pub album_art: &'a HashMap<String, image::Handle>,
    /// Blurred stand-ins for covers on their way (`ArtworkState::placeholders`).
    pub placeholders: &'a HashMap<String, crate::state::Placeholder>,
    /// Large-cover cache (side artwork panel).
    pub large_artwork: &'a HashMap<String, image::Handle>,
    /// User-uploaded playlist covers, 80px (row thumbnails).
    pub playlist_custom_art: &'a HashMap<String, image::Handle>,
    /// User-uploaded playlist covers, resolution-sized (the large artwork
    /// column) — so a centered custom-cover playlist stays crisp instead of
    /// upscaling its 80px mini.
    pub playlist_custom_large_art: &'a HashMap<String, image::Handle>,
    /// 300px collage-tile caches (keyed by playlist / genre id) feeding the
    /// large artwork column's mosaic for a centered collection or its section
    /// header — the same caches the real Playlists/Genres views render from.
    pub playlist_collage: &'a HashMap<String, Vec<image::Handle>>,
    pub genre_collage: &'a HashMap<String, Vec<image::Handle>>,
    pub window_width: f32,
    pub window_height: f32,
    /// Slot-list chrome inputs (header collapse, select-all bar, pane size),
    /// shared with `resync_slot_counts` so the stored `slot_count` equals the
    /// rendered one. `window_width` / `window_height` above carry its pane size.
    pub chrome: crate::widgets::slot_list::SlotListChrome,
    pub modifiers: iced::keyboard::Modifiers,
    pub bleed: crate::widgets::base_slot_list_layout::ArtworkBleed,
    pub stable_viewport: bool,
    /// The trawling-longship state the centered Trawl row's animated scene
    /// renders from (stepped per frame by `update::boat::step_harbour_scene`).
    pub harbour_boat: &'a crate::widgets::boat::BoatState,
    /// The sea heights that SAME step sampled — the scene draws this exact
    /// array so the hull sits on the drawn water (coherence contract, see
    /// `widgets::harbour_sea`).
    pub harbour_sea_bars: &'a [f64],
    /// Travelling phase of the procedural sea (drives the decorative back
    /// parallax layer).
    pub harbour_sea_phase: f32,
    /// Completed sea-phase cycles — varies the scene's rare events
    /// (shooting star, leaping fish) per cycle.
    pub harbour_sea_cycle: u32,
    /// How the scene's night light is following the music.
    pub harbour_music: &'a crate::widgets::harbour_light::HarbourMusic,
}

impl HarbourPage {
    /// The view's artwork panel: what the centred row previews (a cover, a
    /// collage, a shelf's sample, the Trawl scene on the Trawl row), blank
    /// while the shelves load. Drawn by the pane layout's Browsing Art pane, at
    /// the pane's shape, in place of the view's own artwork column; the
    /// view builds its column from the rows it already has
    /// ([`center_row_panel`]).
    pub(crate) fn artwork_panel<'a>(
        &'a self,
        data: &HarbourViewData<'a>,
        shape: crate::widgets::base_slot_list_layout::PanelShape,
    ) -> crate::widgets::base_slot_list_layout::ArtworkPanelParts<'a, HarbourMessage> {
        let rows = build_harbour_rows(
            data.harbour,
            &self.collapsed,
            data.trawl_crate,
            data.shelf_style,
            data.instant_mix_playing.clone(),
        );
        // Blank while the first shelves load, as the view says "Loading
        // your library…" in place of its rows and its panel.
        let loading = data.harbour.search_query.trim().is_empty()
            && data.harbour.shelves_loading
            && data.harbour.shelves_empty();
        let center_row = (!loading)
            .then(|| self.common.get_center_item_index(rows.len()))
            .flatten()
            .and_then(|idx| rows.get(idx));
        // Harbour's panels have no menu of their own.
        crate::widgets::base_slot_list_layout::ArtworkPanelParts::bare(center_row_panel(
            center_row, data, shape,
        ))
    }

    /// The view's toolbar, drawn by [`Self::view`] in its header's place.
    pub(crate) fn toolbar<'a>(data: &HarbourToolbarData<'a>) -> Element<'a, HarbourMessage> {
        widgets::view_header::view_header(Self::toolbar_config(data))
    }

    /// What the view's toolbar ([`Self::toolbar`]) is built from: its sort,
    /// buttons, search and count, which the state side also reads (whether a
    /// line folds them, `Nokkvi::line_tools_folded`).
    /// Nothing in it is the page's own: it has no sort and no column toggles.
    pub(crate) fn toolbar_config<'a>(
        data: &HarbourToolbarData<'a>,
    ) -> ViewHeaderConfig<'a, String, HarbourMessage> {
        // No sort dropdown — pass an empty slice so the header hides it.
        let empty_options: &[String] = &[];
        ViewHeaderConfig {
            room: data.base.room,
            current_view: "Harbour".to_string(),
            view_options: empty_options,
            sort_ascending: true,
            search_query: data.search_query,
            filtered_count: data.base.shown,
            total_count: data.base.total,
            item_type: Noun::ITEM,
            search_input_id: crate::views::HARBOUR_SEARCH_ID,
            on_view_selected: Box::new(|_| HarbourMessage::NoOp),
            show_search: true,
            on_search_change: Box::new(HarbourMessage::SearchChanged),
            // The refresh button reloads the shelves AND re-rolls the Random
            // block's draws — the mouse twin of the R hotkey.
            buttons: vec![HeaderButton::Refresh(HarbourMessage::SlotList(
                SlotListPageMessage::RefreshViewData,
            ))],
            sort_actions: Vec::new(),
            on_roulette: None,
            on_hover_enter: None,
            on_hover_exit: None,
            on_dropdown_open: None,
            on_dropdown_close: None,
            total_duration_secs: None,
            sort_placeholder: None,
            more: Some(crate::widgets::view_header::MoreMenu::of(
                crate::View::Harbour,
                HarbourMessage::SetOpenMenu,
                data.base.more_at,
            )),
            library_picker: data
                .base
                .library_picker
                .map(|picker| picker.opening(HarbourMessage::SetOpenMenu)),
        }
    }

    /// Render the Harbour view — mirrors Similar's slot-list layout.
    ///
    /// `toolbar` is `None` while something outside the page draws it
    /// (`header_on_line` in its chrome): the header's slot is then empty.
    pub(crate) fn view<'a>(
        &'a self,
        data: HarbourViewData<'a>,
        toolbar: Option<HarbourToolbarData<'a>>,
    ) -> Element<'a, HarbourMessage> {
        let header = toolbar.map_or_else(widgets::view_header::header_left_out, |data| {
            Self::toolbar(&data)
        });
        let rows = build_harbour_rows(
            data.harbour,
            &self.collapsed,
            data.trawl_crate,
            data.shelf_style,
            data.instant_mix_playing.clone(),
        );

        use crate::widgets::{
            base_slot_list_layout::BaseSlotListLayoutConfig,
            slot_list::{SlotListConfig, slot_list_view_with_scroll},
        };

        let slot_list_chrome = data.chrome.height();
        let layout_config = BaseSlotListLayoutConfig {
            window_width: data.window_width,
            window_height: data.window_height,
            show_artwork_column: data.chrome.show_artwork,
            slot_list_chrome,
            bleed: data.bleed,
            in_pane: data.chrome.in_pane,
        };

        // While the very first shelf load is still in flight (no data yet, no
        // active search), show a loading state through the shared layout so the
        // header text_input keeps focus across the swap.
        if data.harbour.search_query.trim().is_empty()
            && data.harbour.shelves_loading
            && data.harbour.shelves_empty()
        {
            return widgets::base_slot_list_empty_state(
                header,
                "Loading your library…",
                &layout_config,
            );
        }
        if rows.is_empty() {
            return widgets::base_slot_list_empty_state(
                header,
                "Nothing here yet.",
                &layout_config,
            );
        }

        // `effective()` adds the artwork stacked above the list at this pane
        // size; `resync_slot_counts` sizes the stored count from the same call.
        let config =
            SlotListConfig::with_dynamic_slots(data.window_height, data.chrome.effective())
                .with_modifiers(data.modifiers);

        // EFFECTIVE center (honors a click-to-focus `selected_offset`), not the
        // raw viewport center — the update handlers resolve the center through
        // the same accessor, so the artwork panel, the warm path, and Enter all
        // agree on which row is "centered" after a click (Radios precedent).
        let center_index = self.common.get_center_item_index(rows.len());

        let slot_list_content = slot_list_view_with_scroll(
            &self.common.slot_list,
            &rows,
            &config,
            HarbourMessage::SlotList(SlotListPageMessage::NavigateUp),
            HarbourMessage::SlotList(SlotListPageMessage::NavigateDown),
            crate::views::scroll_seek_msg(rows.len(), HarbourMessage::SlotList),
            Some(crate::widgets::slot_list::SlotHoverCallback::for_slot_list(
                HarbourMessage::SlotList,
            )),
            |row, ctx| render_row(row, ctx, &data),
        );

        use crate::widgets::slot_list::slot_list_background_container;
        let slot_list_content = slot_list_background_container(slot_list_content);

        // The artwork column, unless the pane layout's Browsing Art pane draws
        // this panel in the view's place.
        let artwork_content = data.chrome.show_artwork.then(|| {
            center_row_panel(
                center_index.and_then(|idx| rows.get(idx)),
                &data,
                crate::widgets::base_slot_list_layout::PanelShape::FollowColumnMode,
            )
        });

        crate::widgets::base_slot_list_layout::base_slot_list_layout_with_handle(
            &layout_config,
            header,
            slot_list_content,
            artwork_content,
            Some(HarbourMessage::ArtworkColumnDrag),
            Some(HarbourMessage::ArtworkColumnVerticalDrag),
        )
    }
}

/// Render one flattened Harbour row.
fn render_row<'a>(
    row: &HarbourRow,
    ctx: crate::widgets::slot_list::SlotListRowContext,
    data: &HarbourViewData<'a>,
) -> Element<'a, HarbourMessage> {
    use crate::widgets::slot_list::{
        SlotTextColumn, child_slot_button, slot_list_static_icon_color, slot_list_text_column,
    };

    match row {
        HarbourRow::Section {
            id,
            title,
            count,
            expanded,
            see_all,
            glyph,
            teaser,
        } => {
            let m = ctx.metrics;
            // Parent style from the shared state machine (mirrors
            // render_genre_row): an expanded header wears the loud highlight
            // fill + forced-legible text; a collapsed/centered header gets the
            // accent selection ring — both fall out of `to_container_style`.
            let style = ctx.slot_style(*expanded, false, 0);

            // Header art square: a collapsed populated header teases its first
            // pick's cover through the same ladder as item rows; an expanded or
            // empty header shows the section identity glyph on the quiet fg2
            // channel (accent stays exclusive to the Trawl CTA and See-all —
            // the loud expanded fill forces it legible anyway). The cover→glyph
            // swap co-occurs with the fill flip so the expanded header never
            // stacks an identical cover directly above child row 1.
            let art_el: Element<'a, HarbourMessage> = match teaser {
                Some(t) if !*expanded => harbour_art_element(
                    t.custom_playlist_id.as_deref(),
                    t.art_album_id.as_ref(),
                    &t.art_album_ids,
                    data,
                    m.artwork_size,
                    ctx.is_center,
                    ctx.opacity,
                ),
                _ => glyph_art_square(glyph, m.artwork_size, style, ctx.opacity, theme::fg2()),
            };

            let subtitle =
                section_header_subtitle(teaser.as_ref(), *expanded, *count, see_all.is_some());

            // Two-line text column via the SHARED slot_list_text_column — one
            // text chassis for headers, items, and RandomPlay rows, so the
            // font, line spacing, and subtitle color can't drift between them
            // (a hand-built header column had no inter-line spacing and a
            // brighter fg3 subtitle, visibly mismatching the rows below).
            // Title keeps `m.title_size` bold — a step below the items'
            // `title_size_lg`, the retained parent/child cue — and the column
            // renders in BOTH states so the title baseline never jitters on
            // toggle.
            let text_col = slot_list_text_column(
                SlotTextColumn {
                    title: title.clone(),
                    title_on_press: None,
                    title_size: m.title_size,
                    subtitle,
                    subtitle_on_press: None,
                    subtitle_size: m.subtitle_size,
                    is_bold: true,
                },
                style,
                100,
            );

            // Item-mirroring geometry — [pad 8][art][6][text⋯][See-all][caret]
            // — so the header square shares one left rail with the Trawl
            // anchor and every item cover; the caret moves to the RIGHT edge.
            // NOTE: no .padding() here — the wrap below is this row's ONE
            // padding call (a second .padding() would silently replace it).
            let mut header_row = iced::widget::Row::new()
                .spacing(6.0)
                .align_y(Alignment::Center)
                .height(Length::Fill)
                .push(art_el)
                .push(text_col);

            if let Some(section) = see_all {
                let section = *section;
                // On a forced-legible filled (expanded) header this resolves to
                // style.text_color; on a plain/collapsed header it stays
                // accent_bright at ctx.opacity — mirrors the caret.
                let see_all_color =
                    slot_list_static_icon_color(style, theme::accent_bright(), ctx.opacity);
                // "See all" label + a chevron-right SVG (no unicode arrow).
                let see_all_label = iced::widget::Row::new()
                    .spacing(3.0)
                    .align_y(Alignment::Center)
                    .push(
                        text("See all")
                            .size(m.metadata_size)
                            .font(theme::ui_font())
                            .color(see_all_color)
                            .boxed(),
                    )
                    .push(
                        crate::embedded_svg::svg_widget("assets/icons/chevron-right.svg")
                            .width(Length::Fixed(12.0))
                            .height(Length::Fixed(12.0))
                            .style(move |_theme, _status| iced::widget::svg::Style {
                                color: Some(see_all_color),
                            })
                            .boxed(),
                    );
                header_row = header_row.push(
                    mouse_area(container(see_all_label).padding(iced::Padding {
                        left: 6.0,
                        right: 6.0,
                        top: 2.0,
                        bottom: 2.0,
                    }))
                    .on_press(HarbourMessage::SeeAll(section))
                    .interaction(iced::mouse::Interaction::Pointer)
                    .boxed(),
                );
            }
            header_row = header_row.push(caret_icon(
                *expanded,
                slot_list_static_icon_color(style, theme::fg2(), ctx.opacity),
            ));

            let styled = container(header_row.padding(iced::Padding {
                left: HARBOUR_ROW_INSET,
                right: 8.0,
                top: 4.0,
                bottom: 4.0,
            }))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .style(move |_: &iced::Theme| style.to_container_style());

            // The header's card sits inset in its cell like every row's, with
            // the click target over the whole cell.
            let id = *id;
            mouse_area(
                container(styled)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .padding(ctx.card_padding),
            )
            .on_press(HarbourMessage::ToggleSection(id))
            .interaction(iced::mouse::Interaction::Pointer)
            .boxed()
        }
        HarbourRow::Trawl { seeds, blend } => {
            // The mix-builder door: anchor glyph (the feature's CTA mark) in
            // the art square, live crate subtitle, standard slot-button
            // plumbing — activation opens the modal (update/harbour.rs).
            // Accent tint (the CTA's exclusive channel) through the shared
            // chassis — section headers use the same square with a quiet fg2.
            let m = ctx.metrics;
            let style = ctx.slot_style(false, false, 0);
            let anchor = glyph_art_square(
                "assets/icons/anchor.svg",
                m.artwork_size,
                style,
                ctx.opacity,
                theme::accent(),
            );

            let content_row = iced::widget::Row::new()
                .spacing(6.0)
                .align_y(Alignment::Center)
                .height(Length::Fill)
                // This row's ONE padding call — see HARBOUR_ROW_INSET.
                .padding(iced::Padding::new(0.0).left(HARBOUR_ROW_INSET))
                .push(anchor)
                .push(slot_list_text_column(
                    SlotTextColumn {
                        title: "Trawl".to_string(),
                        title_on_press: None,
                        title_size: m.title_size_lg,
                        subtitle: trawl_row_subtitle(*seeds, *blend),
                        subtitle_on_press: None,
                        subtitle_size: m.subtitle_size,
                        is_bold: ctx.is_center,
                    },
                    style,
                    100,
                ));

            child_slot_button(
                content_row,
                &ctx,
                style,
                data.stable_viewport,
                HarbourMessage::SlotList,
            )
        }
        HarbourRow::InstantMix { subtitle, .. } => {
            // The Instant Mix action row, drawn like the Trawl door: the
            // sparkles glyph in the shared chassis on the quiet fg2 channel
            // (accent stays exclusive to the Trawl CTA and See-all), the
            // live subtitle naming what Enter mixes from, standard
            // slot-button plumbing. The same widgets in every case.
            let m = ctx.metrics;
            let style = ctx.slot_style(false, false, 0);
            let glyph = glyph_art_square(
                INSTANT_MIX_ICON,
                m.artwork_size,
                style,
                ctx.opacity,
                theme::fg2(),
            );

            let content_row = iced::widget::Row::new()
                .spacing(6.0)
                .align_y(Alignment::Center)
                .height(Length::Fill)
                // This row's ONE padding call — see HARBOUR_ROW_INSET.
                .padding(iced::Padding::new(0.0).left(HARBOUR_ROW_INSET))
                .push(glyph)
                .push(slot_list_text_column(
                    SlotTextColumn {
                        title: INSTANT_MIX_TITLE.to_string(),
                        title_on_press: None,
                        title_size: m.title_size_lg,
                        subtitle: subtitle.clone(),
                        subtitle_on_press: None,
                        subtitle_size: m.subtitle_size,
                        is_bold: ctx.is_center,
                    },
                    style,
                    100,
                ));

            child_slot_button(
                content_row,
                &ctx,
                style,
                data.stable_viewport,
                HarbourMessage::SlotList,
            )
        }
        HarbourRow::Item {
            title,
            subtitle,
            art_album_id,
            art_album_ids,
            play,
        } => {
            let m = ctx.metrics;
            let style = ctx.slot_style(false, false, 1);

            // Cover via the shared custom→quad→single ladder (also the
            // collapsed section headers' teaser square).
            let custom_playlist_id = match play {
                PlayTarget::Item(BatchItem::Playlist(pid)) => Some(pid.as_str()),
                _ => None,
            };
            let art_el: Element<'a, HarbourMessage> = harbour_art_element(
                custom_playlist_id,
                art_album_id.as_ref(),
                art_album_ids,
                data,
                m.artwork_size,
                ctx.is_center,
                ctx.opacity,
            );

            let content_row = iced::widget::Row::new()
                .spacing(6.0)
                .align_y(Alignment::Center)
                .height(Length::Fill)
                // This row's ONE padding call — see HARBOUR_ROW_INSET.
                .padding(iced::Padding::new(0.0).left(HARBOUR_ROW_INSET))
                .push(art_el)
                .push(slot_list_text_column(
                    SlotTextColumn {
                        title: title.clone(),
                        title_on_press: None,
                        title_size: m.title_size_lg,
                        subtitle: subtitle.clone(),
                        subtitle_on_press: None,
                        subtitle_size: m.subtitle_size,
                        is_bold: ctx.is_center,
                    },
                    style,
                    100,
                ));

            child_slot_button(
                content_row,
                &ctx,
                style,
                data.stable_viewport,
                HarbourMessage::SlotList,
            )
        }
        HarbourRow::RandomPlay { kind } => {
            // A one-press quick-play row previewing its pre-drawn pick: the
            // pick's cover through the shared custom→quad→single ladder (the
            // entity glyph in the quiet fg2 chassis while no draw has landed —
            // accent stays exclusive to the Trawl CTA), the pick's facts as
            // the subtitle, standard slot-button plumbing. Activation plays
            // exactly what is shown (update/harbour.rs); Refresh re-rolls.
            let m = ctx.metrics;
            let style = ctx.slot_style(false, false, 0);
            let teaser = random_teaser(data.harbour, *kind);
            // A playlist pick ALWAYS carries `custom_playlist_id` (it is the
            // cache key, not evidence of a cover), so it only counts as art once
            // that 80px mini is actually cached — Harbour never warms playlist
            // minis for its own rows. Gating on the id alone made the Random
            // Playlist row skip the glyph branch and render a bare grey square
            // whenever its quad ids were unresolved.
            let has_custom_art = teaser
                .custom_playlist_id
                .as_deref()
                .is_some_and(|pid| data.playlist_custom_art.contains_key(pid));
            let art_el: Element<'a, HarbourMessage> = if teaser.art_album_id.is_some()
                || !teaser.art_album_ids.is_empty()
                || has_custom_art
            {
                harbour_art_element(
                    teaser.custom_playlist_id.as_deref(),
                    teaser.art_album_id.as_ref(),
                    &teaser.art_album_ids,
                    data,
                    m.artwork_size,
                    ctx.is_center,
                    ctx.opacity,
                )
            } else {
                glyph_art_square(
                    kind.icon(),
                    m.artwork_size,
                    style,
                    ctx.opacity,
                    theme::fg2(),
                )
            };

            let content_row = iced::widget::Row::new()
                .spacing(6.0)
                .align_y(Alignment::Center)
                .height(Length::Fill)
                // This row's ONE padding call — see HARBOUR_ROW_INSET.
                .padding(iced::Padding::new(0.0).left(HARBOUR_ROW_INSET))
                .push(art_el)
                .push(slot_list_text_column(
                    SlotTextColumn {
                        title: kind.title(),
                        title_on_press: None,
                        title_size: m.title_size_lg,
                        subtitle: teaser.subtitle,
                        subtitle_on_press: None,
                        subtitle_size: m.subtitle_size,
                        is_bold: ctx.is_center,
                    },
                    style,
                    100,
                ));

            child_slot_button(
                content_row,
                &ctx,
                style,
                data.stable_viewport,
                HarbourMessage::SlotList,
            )
        }
        HarbourRow::ShelfPlay { id, count, teaser } => {
            // A one-press shelf, drawn like a RandomPlay row: the first pick's
            // cover through the shared custom→quad→single ladder (the shelf
            // glyph in the quiet fg2 chassis while it's empty), the facts of
            // what plays as the subtitle, standard slot-button plumbing.
            // Activation plays what is shown (`play_harbour_shelf`).
            let m = ctx.metrics;
            let style = ctx.slot_style(false, false, 0);
            let art_el: Element<'a, HarbourMessage> = match teaser {
                Some(t) => harbour_art_element(
                    t.custom_playlist_id.as_deref(),
                    t.art_album_id.as_ref(),
                    &t.art_album_ids,
                    data,
                    m.artwork_size,
                    ctx.is_center,
                    ctx.opacity,
                ),
                None => glyph_art_square(
                    section_icon(*id),
                    m.artwork_size,
                    style,
                    ctx.opacity,
                    theme::fg2(),
                ),
            };

            let content_row = iced::widget::Row::new()
                .spacing(6.0)
                .align_y(Alignment::Center)
                .height(Length::Fill)
                // This row's ONE padding call — see HARBOUR_ROW_INSET.
                .padding(iced::Padding::new(0.0).left(HARBOUR_ROW_INSET))
                .push(art_el)
                .push(slot_list_text_column(
                    SlotTextColumn {
                        title: shelf_title(*id, ShelfStyle::OnePress).to_string(),
                        title_on_press: None,
                        title_size: m.title_size_lg,
                        subtitle: section_header_subtitle(teaser.as_ref(), false, *count, false),
                        subtitle_on_press: None,
                        subtitle_size: m.subtitle_size,
                        is_bold: ctx.is_center,
                    },
                    style,
                    100,
                ));

            child_slot_button(
                content_row,
                &ctx,
                style,
                data.stable_viewport,
                HarbourMessage::SlotList,
            )
        }
        HarbourRow::Hint(msg) => container(
            text(msg.clone())
                .size(ctx.metrics.subtitle_size)
                .font(theme::ui_font())
                .color(theme::fg4()),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .boxed(),
    }
}

/// Resolve a Harbour row's 80px art square through the shared ladder:
/// user-uploaded playlist cover (wins outright, suppresses the quad) → 2×2
/// quad from the row's own album ids (atomic upgrade once all tiles land) →
/// single mini → blank `bg2` chassis until a cover warms. ONE ladder for Item
/// rows AND collapsed teaser headers, so the two can't drift.
fn harbour_art_element<'a, M: 'a>(
    custom_playlist_id: Option<&str>,
    art_album_id: Option<&String>,
    art_album_ids: &[String],
    data: &HarbourViewData<'a>,
    art_size: f32,
    is_center: bool,
    opacity: f32,
) -> Element<'a, M> {
    use crate::widgets::slot_list::{slot_list_artwork_column, slot_list_artwork_quad_column};

    let custom_art = custom_playlist_id.and_then(|pid| data.playlist_custom_art.get(pid));
    let art_handle = custom_art.or_else(|| {
        art_album_id
            .and_then(|id| crate::views::mini_or_placeholder(data.album_art, data.placeholders, id))
    });
    let quad = if custom_art.is_some() {
        None
    } else {
        crate::services::collage_artwork::resolve_quad_handles(art_album_ids, data.album_art)
    };
    match quad {
        Some(tiles) => slot_list_artwork_quad_column(&tiles, art_size, is_center, false, opacity),
        None => slot_list_artwork_column(art_handle, art_size, is_center, false, opacity),
    }
}

/// A centered SVG glyph in a `bg2` chassis square — the Trawl anchor block,
/// shared with the expanded/empty section headers so the two squares stay
/// pixel-identical. `tint` is the glyph's fallback color (accent for the Trawl
/// CTA, quiet `fg2` for headers), routed through [`slot_list_static_icon_color`]
/// so loud-fill (forced-legible) rows swap it for the row's legible text color.
///
/// [`slot_list_static_icon_color`]: crate::widgets::slot_list::slot_list_static_icon_color
fn glyph_art_square<'a, M: 'a>(
    icon: &'static str,
    art_size: f32,
    style: crate::widgets::slot_list::SlotListSlotStyle,
    opacity: f32,
    tint: iced::Color,
) -> Element<'a, M> {
    let tint = crate::widgets::slot_list::slot_list_static_icon_color(style, tint, opacity);
    container(
        crate::embedded_svg::svg_widget(icon)
            .width(Length::Fixed(art_size * 0.55))
            .height(Length::Fixed(art_size * 0.55))
            .style(move |_theme, _status| iced::widget::svg::Style { color: Some(tint) }),
    )
    .width(Length::Fixed(art_size))
    .height(Length::Fixed(art_size))
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .style(move |_theme: &iced::Theme| container::Style {
        background: Some(
            iced::Color {
                a: opacity,
                ..theme::bg2()
            }
            .into(),
        ),
        ..Default::default()
    })
    .boxed()
}

/// The section-header caret: chevron-down when expanded, chevron-right when
/// collapsed. An SVG (never a unicode glyph) tinted to the secondary text color.
fn caret_icon<'a>(expanded: bool, color: iced::Color) -> Element<'a, HarbourMessage> {
    let path = if expanded {
        "assets/icons/chevron-down.svg"
    } else {
        "assets/icons/chevron-right.svg"
    };
    crate::embedded_svg::svg_widget(path)
        .width(Length::Fixed(14.0))
        .height(Length::Fixed(14.0))
        .style(move |_theme, _status| iced::widget::svg::Style { color: Some(color) })
        .boxed()
}

/// The Harbour artwork panel for the centred row, keyed on what that row is.
/// One builder for the view's own artwork column and the pane layout's
/// Browsing Art pane ([`HarbourPage::artwork_panel`]); `shape` is the column's
/// or the pane's.
fn center_row_panel<'a>(
    center_row: Option<&HarbourRow>,
    data: &HarbourViewData<'a>,
    shape: crate::widgets::base_slot_list_layout::PanelShape,
) -> Element<'a, HarbourMessage> {
    use crate::widgets::base_slot_list_layout::{
        collage_artwork_panel, single_artwork_panel_with_menu,
    };
    // A blank menu-less single panel — the art-less fallback shared by
    // hints, search-group headers, and items whose covers have not warmed.
    let blank_panel = || {
        single_artwork_panel_with_menu::<HarbourMessage>(
            None,
            shape,
            Vec::new(),
            false,
            None,
            |_| HarbourMessage::NoOp,
        )
    };
    // Side panel content, keyed on the centered row:
    // - a centered *collection* Item (playlist/genre) shows its 3×3 collage
    //   of 300px album tiles — the large-column mosaic the real
    //   Playlists/Genres views render, warmed on center by the handler;
    // - a centered single-cover Item (album/song, or a custom-art playlist),
    //   or a collection whose collage has not warmed, shows its crisp large
    //   cover;
    // - a centered *shelf* Section header (see_all == None) shows a preview
    //   panel summarising that section (cover/mosaic sample + a 3-line pill);
    // - search-group headers, hints, and art-less items leave the panel blank.
    match center_row {
        Some(HarbourRow::Item {
            art_album_id, play, ..
        }) => {
            // A user-uploaded playlist cover wins outright (mirrors the row's
            // custom-art precedence), at large-column resolution — the 80px
            // `playlist_custom_art` mini is never upscaled here. It suppresses
            // the collage mosaic.
            let custom_large = match play {
                PlayTarget::Item(BatchItem::Playlist(pid)) => {
                    data.playlist_custom_large_art.get(pid)
                }
                _ => None,
            };
            let collage = collection_collage(play, data).filter(|v| !v.is_empty());
            if let Some(handle) = custom_large {
                single_artwork_panel_with_menu::<HarbourMessage>(
                    Some(handle),
                    shape,
                    Vec::new(),
                    false,
                    None,
                    |_| HarbourMessage::NoOp,
                )
            } else if let Some(handles) = collage {
                collage_artwork_panel::<HarbourMessage>(handles)
            } else {
                // Single-cover item — the crisp large cover warmed on center.
                single_artwork_panel_with_menu::<HarbourMessage>(
                    art_album_id.as_ref().and_then(|id| {
                        crate::views::panel_cover(
                            data.large_artwork,
                            data.album_art,
                            data.placeholders,
                            id,
                        )
                    }),
                    shape,
                    Vec::new(),
                    false,
                    None,
                    |_| HarbourMessage::NoOp,
                )
            }
        }
        Some(
            HarbourRow::Section {
                id, see_all: None, ..
            }
            | HarbourRow::ShelfPlay { id, .. },
        ) => section_preview_panel(*id, data, shape),
        // The centered Trawl door: the trawling-longship scene — the
        // themed logo dragging its anchor across a procedural sea — over
        // a quiet pill naming the crate's state (kept fg2-level — Harbour
        // opens centered on this row, so the landing view must not shout).
        Some(HarbourRow::Trawl { seeds, blend }) => {
            let meta = if *seeds == 0 {
                "The crate is empty".to_string()
            } else {
                trawl_row_subtitle(*seeds, *blend)
            };
            // The pill is passed as a factory: the scene's square arm
            // builds its panel inside a repeatedly-invoked responsive
            // closure, so it constructs the pill fresh per call.
            crate::widgets::harbour_sea::trawl_scene(
                data.harbour_boat,
                data.harbour_sea_bars,
                data.harbour_sea_phase,
                data.harbour_sea_cycle,
                data.harbour_music,
                shape,
                move || {
                    section_pill(
                        "assets/icons/anchor.svg",
                        "TRAWL",
                        "Build a mix".to_string(),
                        meta.clone(),
                    )
                },
            )
        }
        // A centered RandomPlay row previews its pre-drawn pick under a
        // quiet pill naming the draw: a custom playlist cover wins
        // outright, then the genre/playlist collage mosaic, then the
        // pick's large cover (mini fallback until it warms) — the same
        // ladder as Item rows. No pick yet = pill over the blank square.
        Some(HarbourRow::RandomPlay { kind }) => {
            use crate::widgets::base_slot_list_layout::{
                collage_artwork_panel_with_pill, single_artwork_panel_with_pill,
            };
            let teaser = random_teaser(data.harbour, *kind);
            let pill = Some(section_pill(
                kind.icon(),
                "RANDOM",
                kind.noun().to_string(),
                teaser.subtitle.clone(),
            ));
            let custom_large = teaser
                .custom_playlist_id
                .as_ref()
                .and_then(|pid| data.playlist_custom_large_art.get(pid));
            let collage = match kind {
                // Read by NAME — the key `harbour_center_collage_target`
                // warms under (a genre's `id` is a `tag.id` hash).
                RandomKind::Genres => data
                    .harbour
                    .random_genre
                    .as_ref()
                    .and_then(|g| data.genre_collage.get(&g.name)),
                RandomKind::Playlists => data
                    .harbour
                    .random_playlist
                    .as_ref()
                    .and_then(|p| data.playlist_collage.get(&p.id)),
                RandomKind::Albums | RandomKind::Artists | RandomKind::Songs => None,
            }
            .filter(|v| !v.is_empty());
            if let Some(handle) = custom_large {
                single_artwork_panel_with_pill::<HarbourMessage>(
                    Some(handle),
                    shape,
                    pill,
                    Vec::new(),
                    false,
                    None,
                    |_| HarbourMessage::NoOp,
                )
            } else if let Some(handles) = collage {
                collage_artwork_panel_with_pill::<HarbourMessage>(
                    handles,
                    pill,
                    Vec::new(),
                    false,
                    None,
                    |_| HarbourMessage::NoOp,
                )
            } else {
                let cover = teaser.art_album_id.as_ref().and_then(|id| {
                    crate::views::panel_cover(
                        data.large_artwork,
                        data.album_art,
                        data.placeholders,
                        id,
                    )
                });
                single_artwork_panel_with_pill::<HarbourMessage>(
                    cover,
                    shape,
                    pill,
                    Vec::new(),
                    false,
                    None,
                    |_| HarbourMessage::NoOp,
                )
            }
        }
        // The centred Instant Mix row previews what Enter mixes from:
        // the playing song's cover, or the first seed's, under a quiet
        // pill naming the source. One panel shape in every case (cover
        // or blank, building or not), so the tree never swaps.
        Some(HarbourRow::InstantMix { from, .. }) => {
            use crate::widgets::base_slot_list_layout::single_artwork_panel_with_pill;
            let (title, meta) = instant_mix_pill_text(data.harbour, from);
            let pill = Some(section_pill(INSTANT_MIX_ICON, "INSTANT MIX", title, meta));
            let cover = instant_mix_cover(data.harbour, from).and_then(|id| {
                crate::views::panel_cover(
                    data.large_artwork,
                    data.album_art,
                    data.placeholders,
                    &id,
                )
            });
            single_artwork_panel_with_pill::<HarbourMessage>(
                cover,
                shape,
                pill,
                Vec::new(),
                false,
                None,
                |_| HarbourMessage::NoOp,
            )
        }
        _ => blank_panel(),
    }
}

/// The side-panel preview for a centered *shelf* section header. Fills what was
/// a blank panel with a representative cover behind a 3-line banded pill
/// (eyebrow + title + meta) summarising the section — the same banded-pill frame
/// the Queue "Playing From" and Playlists/Genres panels ship, so it reads as one
/// system. Album shelves surface their top album; the collection shelves surface
/// a representative cover from the first resolvable album across their picks.
/// An empty section returns a blank artwork square so the header keeps a valid
/// panel (preserving `text_input` focus).
fn section_preview_panel<'a>(
    id: HarbourSectionId,
    data: &HarbourViewData<'a>,
    shape: crate::widgets::base_slot_list_layout::PanelShape,
) -> Element<'a, HarbourMessage> {
    use crate::widgets::base_slot_list_layout::{
        collage_artwork_panel_with_pill, single_artwork_panel, single_artwork_panel_with_pill,
    };

    let harbour = data.harbour;

    // The representative cover: prefer the crisp large cover (warmed on center
    // by the handler, see `section_cover_album_id`), fall back to the 80px mini
    // until it lands. Panel and warm-path resolve the SAME id so they agree.
    let cover_id = section_cover_album_id(harbour, id);
    let cover = cover_id.as_ref().and_then(|a| {
        crate::views::panel_cover(data.large_artwork, data.album_art, data.placeholders, a)
    });

    // Resolve (eyebrow label, title, meta line) for the section, or bail to a
    // blank square when the section has no data. The eyebrow icon comes from
    // the shared [`section_icon`] mapping (also the header glyph — no drift).
    let resolved: Option<(&'static str, String, String)> = match id {
        HarbourSectionId::RecentlyPlayed => harbour.recently_played.first().map(|s| {
            let meta = join_facts(vec![
                (!s.artist.is_empty()).then(|| s.artist.clone()),
                s.play_date
                    .as_deref()
                    .map(|d| format!("Played {}", format_relative_time(d))),
            ]);
            (shelf_title(id, data.shelf_style), s.title.clone(), meta)
        }),
        HarbourSectionId::RecentlyAdded => harbour.recently_added.first().map(|a| {
            let meta = join_facts(vec![
                (!a.artist.is_empty()).then(|| a.artist.clone()),
                a.created_at
                    .as_deref()
                    .map(|d| format!("Added {}", format_relative_time(d))),
                a.year.map(|y| y.to_string()),
            ]);
            (shelf_title(id, data.shelf_style), a.name.clone(), meta)
        }),
        HarbourSectionId::MostPlayedTracks => harbour.most_played_songs.first().map(|s| {
            let meta = join_facts(vec![
                (!s.artist.is_empty()).then(|| s.artist.clone()),
                Some(Noun::PLAY.count(s.play_count.unwrap_or(0))),
            ]);
            (shelf_title(id, data.shelf_style), s.title.clone(), meta)
        }),
        HarbourSectionId::MostPlayedAlbums => harbour.most_played_albums.first().map(|a| {
            let meta = join_facts(vec![
                (!a.artist.is_empty()).then(|| a.artist.clone()),
                Some(Noun::PLAY.count(a.play_count.unwrap_or(0))),
            ]);
            (shelf_title(id, data.shelf_style), a.name.clone(), meta)
        }),
        HarbourSectionId::MostPlayedArtists => harbour.most_played_artists.first().map(|a| {
            (
                shelf_title(id, data.shelf_style),
                a.name.clone(),
                Noun::PLAY.count(a.play_count.unwrap_or(0)),
            )
        }),
        HarbourSectionId::MostPlayedGenres => harbour.most_played_genres.first().map(|first| {
            let n = first.song_count;
            let meta = format!("{n} of your top tracks");
            (
                shelf_title(id, data.shelf_style),
                format!("Featuring {}", first.name),
                meta,
            )
        }),
        // Search-group headers never reach here (see_all is Some); guard anyway.
        _ => None,
    };

    // The Most Played Genres shelf (the one collection shelf) previews its
    // first pick's 3×3 collage of 300px tiles behind the pill — the same crisp
    // mosaic the real Genres view renders, contextualised by the pill's
    // "Featuring {first}" line — falling back to the single representative
    // cover until that collage warms. Album shelves stay single-cover.
    let collage = section_first_collage(id, data).filter(|v| !v.is_empty());

    match resolved {
        Some((label, title, meta)) => {
            let pill = Some(section_pill(section_icon(id), label, title, meta));
            match collage {
                Some(handles) => collage_artwork_panel_with_pill::<HarbourMessage>(
                    handles,
                    pill,
                    Vec::new(),
                    false,
                    None,
                    |_| HarbourMessage::NoOp,
                ),
                None => single_artwork_panel_with_pill::<HarbourMessage>(
                    cover,
                    shape,
                    pill,
                    Vec::new(),
                    false,
                    None,
                    |_| HarbourMessage::NoOp,
                ),
            }
        }
        None => single_artwork_panel::<HarbourMessage>(None, shape),
    }
}

/// The 300px collage tiles for a centered collection Item (playlist / genre),
/// borrowed from the shared collage cache. `None` for albums/songs (no play
/// target resolves to a collage) and until the handler warms the collage on
/// center — the panel then shows the item's single large cover instead.
fn collection_collage<'a>(
    play: &PlayTarget,
    data: &HarbourViewData<'a>,
) -> Option<&'a Vec<image::Handle>> {
    match play {
        PlayTarget::Item(BatchItem::Playlist(pid)) => data.playlist_collage.get(pid),
        PlayTarget::GenreRandom(gid) => data.genre_collage.get(gid),
        PlayTarget::Item(_) | PlayTarget::Songs(_) => None,
    }
}

/// The 300px collage tiles a collection *section* header previews — its first
/// pick's collage (the pill names that pick via "Featuring {first}"). `None`
/// for album shelves and until the first pick's collage warms. The set of
/// collage-previewing sections comes from the shared [`section_collage_source`]
/// so it can't drift from the handler's on-center warm.
fn section_first_collage<'a>(
    id: HarbourSectionId,
    data: &HarbourViewData<'a>,
) -> Option<&'a Vec<image::Handle>> {
    use crate::app_message::CollageTarget;
    let (target, entity_id, _album_ids) = section_collage_source(data.harbour, id)?;
    match target {
        CollageTarget::Playlist => data.playlist_collage.get(entity_id),
        CollageTarget::Genre => data.genre_collage.get(entity_id),
    }
}

/// For a collection *section* header, the first pick's collage source as
/// `(target, entity_id, album_ids)`, borrowed from `harbour` state. `None` for
/// album shelves and every non-collection section. The single enumeration of
/// "which section headers preview a collage", shared by the view's section
/// preview ([`section_first_collage`]) and the handler's on-center collage warm
/// (`harbour_center_collage_target`) so the two sets can't diverge.
pub(crate) fn section_collage_source(
    harbour: &crate::state::HarbourState,
    id: HarbourSectionId,
) -> Option<(crate::app_message::CollageTarget, &str, &[String])> {
    use crate::app_message::CollageTarget;
    match id {
        HarbourSectionId::MostPlayedGenres => harbour.most_played_genres.first().map(|g| {
            // NAME, like every genre-collage key in Harbour. (A tally genre's
            // `id` is its stamped tag id, or the name when the stamp missed.)
            (
                CollageTarget::Genre,
                g.name.as_str(),
                g.artwork_album_ids.as_slice(),
            )
        }),
        _ => None,
    }
}

/// A song item's cover key, owned for the row: its album id, or its own
/// `mf-` cover under Track Artwork (`views::song_cover_key`).
fn song_cover(song: &nokkvi_data::types::song::Song) -> Option<String> {
    crate::views::song_cover_key(song).map(str::to_owned)
}

/// The representative album id for a section — the cover the preview panel
/// shows. Shared by the panel and the artwork-warm path (handler) so both
/// resolve to the SAME cover: album shelves use their top album; the Most
/// Played Genres shelf uses the first album id across its items' collage ids.
pub(crate) fn section_cover_album_id(
    harbour: &crate::state::HarbourState,
    id: HarbourSectionId,
) -> Option<String> {
    match id {
        HarbourSectionId::RecentlyPlayed => harbour.recently_played.first().and_then(song_cover),
        HarbourSectionId::RecentlyAdded => harbour.recently_added.first().map(|a| a.id.clone()),
        HarbourSectionId::MostPlayedTracks => {
            harbour.most_played_songs.first().and_then(song_cover)
        }
        HarbourSectionId::MostPlayedAlbums => {
            harbour.most_played_albums.first().map(|a| a.id.clone())
        }
        // Artist images key on the artist id (album_art / large_artwork by id);
        // the section warm routes this through the artist large-art loader.
        HarbourSectionId::MostPlayedArtists => {
            harbour.most_played_artists.first().map(|a| a.id.clone())
        }
        HarbourSectionId::MostPlayedGenres => harbour
            .most_played_genres
            .iter()
            .flat_map(|g| g.artwork_album_ids.iter())
            .next()
            .cloned(),
        _ => None,
    }
}

/// The 3-line summary pill used in every section preview panel: an accent
/// eyebrow (icon + section label), a bold title, and a secondary meta line.
/// Identical shape for all four sections so the panel reads as one system.
fn section_pill<'a>(
    icon: &'static str,
    label: &'static str,
    title: String,
    meta: String,
) -> Element<'a, HarbourMessage> {
    let eyebrow = iced::widget::Row::new()
        .spacing(6.0)
        .align_y(Alignment::Center)
        .push(
            crate::embedded_svg::svg_widget(icon)
                .width(Length::Fixed(12.0))
                .height(Length::Fixed(12.0))
                .style(|_theme, _status| iced::widget::svg::Style {
                    color: Some(theme::accent()),
                })
                .boxed(),
        )
        .push(
            text(label)
                .size(11)
                .font(theme::ui_font())
                .color(theme::accent())
                .boxed(),
        );

    iced::widget::Column::new()
        .spacing(6.0)
        .width(Length::Fill)
        .push(eyebrow.boxed())
        .push(
            text(title)
                .size(15)
                .font(theme::weighted_ui_font(iced::font::Weight::Bold))
                .color(theme::fg0())
                .width(Length::Fill)
                .boxed(),
        )
        .push(
            text(meta)
                .size(12)
                .font(theme::ui_font())
                .color(theme::fg2())
                .width(Length::Fill)
                .boxed(),
        )
        .boxed()
}

// ============================================================================
// ViewPage trait implementation
// ============================================================================

impl super::ViewPage for HarbourPage {
    fn common(&self) -> &SlotListPageState {
        &self.common
    }
    fn common_mut(&mut self) -> &mut SlotListPageState {
        &mut self.common
    }

    fn search_input_id(&self) -> &'static str {
        super::HARBOUR_SEARCH_ID
    }

    fn expand_center_message(&self) -> Option<Message> {
        Some(Message::Harbour(HarbourMessage::ExpandCenter))
    }

    fn sort_mode_options(&self) -> Option<&'static [SortMode]> {
        None
    }
    fn toggle_sort_order_message(&self) -> Message {
        Message::NoOp
    }

    fn add_to_queue_message(&self) -> Option<Message> {
        Some(Message::Harbour(HarbourMessage::SlotList(
            SlotListPageMessage::AddCenterToQueue,
        )))
    }

    fn reload_message(&self) -> Option<Message> {
        Some(Message::LoadHarbour)
    }

    fn slot_list_message(&self, msg: SlotListPageMessage) -> Message {
        Message::Harbour(HarbourMessage::SlotList(msg))
    }

    fn uses_horizontal_artwork_column(&self) -> bool {
        true
    }
}
