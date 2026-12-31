//! Row menus: what a right-click entry does, the same in every view.
//!
//! Every library row menu (Albums, Artists, Genres, Playlists, Songs, the
//! Similar tab and the Queue) offers entries from one vocabulary,
//! [`LibraryContextEntry`]. A view says what its rows are ([`MenuRow`]) and
//! which rows a click acts on (`SlotListPageState::menu_targets`);
//! [`row_action`] says what the entry does for them; the view hands that up
//! as `XAction::Row(RowAction)`, and `Nokkvi::handle_row_action` runs it.
//! Until 2026-12-13 each view mapped every entry to its own action variant
//! and the root forwarded each one per view, so one new entry was the same
//! edit in seven places (Instant Mix touched 35 files and repaired a drifted
//! copy on the way).

use nokkvi_data::{
    backend::{
        albums::AlbumUIViewData, artists::ArtistUIViewData, genres::GenreUIViewData,
        playlists::PlaylistUIViewData, queue::QueueSongUIViewData, songs::SongUIViewData,
    },
    types::{
        batch::{BatchItem, BatchPayload},
        history_rows::Whose,
        info_modal::InfoModalItem,
        song::Song,
        trawl::TrawlSeed,
    },
};

use crate::{
    app_message::MixRequest, views::ArtistRef, widgets::context_menu::LibraryContextEntry,
};

/// What a row-menu entry asks for, whichever view it came from.
#[derive(Debug, Clone)]
pub enum RowAction {
    /// Play: replace the queue with the rows, in their order.
    Play(BatchPayload),
    /// Shuffle Play: replace the queue with the rows, shuffled once.
    ShufflePlay(BatchPayload),
    /// Add the rows to the queue (Shift+A too).
    AddToQueue(BatchPayload),
    /// Quick Add: the rows' songs go to the default playlist, no dialog.
    AddToDefaultPlaylist(BatchPayload),
    /// Open the add-to-playlist dialog for the rows' songs.
    AddToPlaylist(BatchPayload),
    /// Add the rows to the Trawl crate as seeds.
    AddToMix(Vec<TrawlSeed>),
    /// A mix like the rows replaces the queue (`update/instant_mix.rs`).
    InstantMix(MixRequest),
    /// Show Plays: the History view with the plays of the clicked song.
    ShowPlays(PlaysOf),
    /// Get Info on the clicked row.
    ShowInfo(InfoTarget),
    /// Show in File Manager for the clicked row.
    ShowInFolder(FolderTarget),
    /// Find Similar: the Similar tab with songs like the clicked row.
    FindSimilar { id: String, seed_name: String },
    /// Top Songs of the clicked row's artist, in the Similar tab.
    TopSongs {
        artist_name: String,
        artist_id: Option<String>,
    },
    /// The Similar Artists modal for the clicked row's artist.
    SimilarArtists(ArtistRef),
}

/// The song or artist whose plays alone the History view shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaysOf {
    pub whose: Whose,
    /// Their name, for the bar over the rows.
    pub title: String,
}

impl PlaysOf {
    pub fn song(id: String, title: String) -> Self {
        Self {
            whose: Whose::Song(id),
            title,
        }
    }
}

/// What Get Info shows.
#[derive(Debug, Clone)]
pub enum InfoTarget {
    /// A record the row already holds.
    Item(Box<InfoModalItem>),
    /// A queue song, read fresh by id: a queue row is a thin projection
    /// whose saved `Song` may predate newer fields.
    Song(String),
}

/// Which folder Show in File Manager opens.
#[derive(Debug, Clone)]
pub enum FolderTarget {
    /// An album's: the path of one of its songs is asked for.
    Album(String),
    /// A song's, by its library-relative path.
    Path(String),
    /// A queue song's, by id (a queue row carries no path).
    Song(String),
}

/// What a row is, for its menu: the entity it stands for.
#[derive(Debug, Clone, Copy)]
pub(crate) enum MenuRow<'a> {
    Song(SongRow<'a>),
    Album {
        album: &'a AlbumUIViewData,
        /// One of its songs' paths, when the view holds them (an expanded
        /// album in the Albums view): Get Info offers the folder with it.
        track_path: Option<&'a str>,
    },
    Artist(&'a ArtistUIViewData),
    Genre(&'a GenreUIViewData),
    Playlist(&'a PlaylistUIViewData),
    /// An artist's release-type header. In a batch the view puts its albums
    /// in its place; on its own it offers only the batch entries.
    Section,
}

/// A song row, in the shape its view holds it and from where it came.
#[derive(Debug, Clone, Copy)]
pub(crate) enum SongRow<'a> {
    /// The Songs view and the tracks under an album: the native API's rows,
    /// whose path is the file's.
    Library(&'a SongUIViewData),
    /// A track under a playlist: Subsonic's `getPlaylist` row, whose path
    /// Navidrome makes up (album artist / album / track - title) unless the
    /// player reports real paths, so its folder is asked for by id.
    Playlist(&'a SongUIViewData),
    /// A Similar / Top Songs result: Subsonic's too, so its folder is asked
    /// for by id as well.
    Found(&'a Song),
    /// A play in the History view: a kept row that may be older than the
    /// file, so its details and its folder are asked for by id.
    Played(&'a Song),
    /// A queue row.
    Queued(&'a QueueSongUIViewData),
}

impl<'a> SongRow<'a> {
    /// The song's id, title, artist and artist id.
    fn fields(self) -> (&'a str, &'a str, &'a str, Option<&'a str>) {
        match self {
            Self::Library(song) | Self::Playlist(song) => (
                &song.id,
                &song.title,
                &song.artist,
                song.artist_id.as_deref(),
            ),
            Self::Found(song) | Self::Played(song) => (
                &song.id,
                &song.title,
                &song.artist,
                song.artist_id.as_deref(),
            ),
            Self::Queued(row) => (&row.id, &row.title, &row.artist, Some(&row.artist_id)),
        }
    }

    /// The song as the queue and the Trawl crate take it.
    fn song(self) -> Song {
        match self {
            Self::Library(song) | Self::Playlist(song) => song.clone().into(),
            Self::Found(song) | Self::Played(song) => song.clone(),
            // A queue row is a projection: rebuild a playable song from it
            // (streaming keys on the id).
            Self::Queued(row) => Song {
                id: row.id.clone(),
                title: row.title.clone(),
                artist: row.artist.clone(),
                artist_id: Some(row.artist_id.clone()),
                album: row.album.clone(),
                album_id: Some(row.album_id.clone()),
                // Keeps the song's own cover once queued again.
                cover_art: row.own_cover.clone(),
                duration: row.duration_seconds,
                genre: (!row.genre.is_empty()).then(|| row.genre.clone()),
                starred: row.starred,
                rating: row.rating,
                play_count: row.play_count,
                updated_at: row.updated_at.clone(),
                ..Default::default()
            },
        }
    }

    fn info(self) -> InfoTarget {
        match self {
            Self::Library(song) | Self::Playlist(song) => {
                InfoTarget::Item(Box::new(InfoModalItem::from_song_view_data(song)))
            }
            Self::Found(song) => InfoTarget::Item(Box::new(InfoModalItem::from_song(song))),
            Self::Played(song) => InfoTarget::Song(song.id.clone()),
            Self::Queued(row) => InfoTarget::Song(row.id.clone()),
        }
    }

    fn folder(self) -> FolderTarget {
        match self {
            Self::Library(song) => FolderTarget::Path(song.path.clone()),
            Self::Playlist(song) => FolderTarget::Song(song.id.clone()),
            Self::Found(song) | Self::Played(song) => FolderTarget::Song(song.id.clone()),
            Self::Queued(row) => FolderTarget::Song(row.id.clone()),
        }
    }
}

impl MenuRow<'_> {
    /// What the row stands for in a play / queue / playlist batch. A section
    /// header stands for nothing of its own: its view puts its albums in.
    pub(crate) fn batch_item(self) -> Option<BatchItem> {
        match self {
            Self::Song(song) => Some(BatchItem::Song(Box::new(song.song()))),
            Self::Album { album, .. } => Some(BatchItem::Album(album.id.clone())),
            Self::Artist(artist) => Some(BatchItem::Artist(artist.id.clone())),
            Self::Genre(genre) => Some(BatchItem::Genre(genre.genre_ref())),
            Self::Playlist(playlist) => Some(BatchItem::Playlist(playlist.id.clone())),
            Self::Section => None,
        }
    }

    /// The Trawl seed the row adds to the crate.
    fn trawl_seed(self) -> Option<TrawlSeed> {
        match self {
            Self::Song(song) => Some(TrawlSeed::from_song(song.song())),
            Self::Album { album, .. } => Some(TrawlSeed::from_album(
                album.id.clone(),
                album.name.clone(),
                album.artist.clone(),
            )),
            Self::Artist(artist) => Some(TrawlSeed::from_artist(
                artist.id.clone(),
                artist.name.clone(),
            )),
            Self::Genre(genre) => Some(TrawlSeed::from_genre(genre.genre_ref(), genre.album_count)),
            Self::Playlist(playlist) => Some(TrawlSeed::from_playlist(
                playlist.id.clone(),
                playlist.name.clone(),
                playlist.song_count,
            )),
            Self::Section => None,
        }
    }
}

/// The rows as a batch; `None` when none of them stands for anything.
pub(crate) fn batch_payload(rows: &[MenuRow<'_>]) -> Option<BatchPayload> {
    let payload: BatchPayload = rows.iter().filter_map(|row| row.batch_item()).collect();
    (!payload.items.is_empty()).then_some(payload)
}

/// An Instant Mix like the rows. Queue rows go by song id (the backend reads
/// each full `Song` from the queue's pool); every other row as a seed.
fn mix_request(rows: &[MenuRow<'_>]) -> Option<MixRequest> {
    let queued: Option<Vec<(String, String)>> = rows
        .iter()
        .map(|row| match row {
            MenuRow::Song(SongRow::Queued(song)) => Some((song.id.clone(), song.title.clone())),
            MenuRow::Song(_)
            | MenuRow::Album { .. }
            | MenuRow::Artist(_)
            | MenuRow::Genre(_)
            | MenuRow::Playlist(_)
            | MenuRow::Section => None,
        })
        .collect();
    match queued {
        Some(rows) => MixRequest::for_queue_rows(rows),
        None => MixRequest::from_seeds(rows.iter().filter_map(|row| row.trawl_seed()).collect()),
    }
}

/// What `entry` does when clicked on `row`. `targets` are the rows an entry
/// that takes the selection acts on (`LibraryContextEntry::takes_selection`,
/// resolved by `SlotListPageState::menu_targets`); the other entries act on
/// `row` alone. `None` for an entry with nothing to act on, one this kind of
/// row doesn't offer, and the entries only one view offers (Remove from
/// Playlist and the Similar tab's whole-list entries), which that view
/// handles before it asks here.
pub(crate) fn row_action(
    entry: LibraryContextEntry,
    row: MenuRow<'_>,
    targets: &[MenuRow<'_>],
) -> Option<RowAction> {
    use LibraryContextEntry as Entry;
    match entry {
        Entry::Play => batch_payload(targets).map(RowAction::Play),
        Entry::ShufflePlay => batch_payload(targets).map(RowAction::ShufflePlay),
        Entry::AddToQueue => batch_payload(targets).map(RowAction::AddToQueue),
        Entry::AddToDefaultPlaylist => batch_payload(targets).map(RowAction::AddToDefaultPlaylist),
        Entry::AddToPlaylist => batch_payload(targets).map(RowAction::AddToPlaylist),
        Entry::AddToMix => {
            let seeds: Vec<TrawlSeed> = targets.iter().filter_map(|row| row.trawl_seed()).collect();
            (!seeds.is_empty()).then_some(RowAction::AddToMix(seeds))
        }
        Entry::InstantMix => mix_request(targets).map(RowAction::InstantMix),
        Entry::ShowPlays => match row {
            MenuRow::Song(song) => {
                let (id, title, ..) = song.fields();
                Some(RowAction::ShowPlays(PlaysOf::song(
                    id.to_owned(),
                    title.to_owned(),
                )))
            }
            // Every song that credits them. Stats alone offers it.
            MenuRow::Artist(artist) => Some(RowAction::ShowPlays(PlaysOf {
                whose: Whose::Artist(artist.id.clone()),
                title: artist.name.clone(),
            })),
            MenuRow::Album { .. } | MenuRow::Genre(_) | MenuRow::Playlist(_) | MenuRow::Section => {
                None
            }
        },
        Entry::GetInfo => info_target(row).map(RowAction::ShowInfo),
        Entry::ShowInFolder => folder_target(row).map(RowAction::ShowInFolder),
        Entry::FindSimilar => {
            similar_seed(row).map(|(id, seed_name)| RowAction::FindSimilar { id, seed_name })
        }
        Entry::TopSongs => {
            top_songs_artist(row).map(|(artist_name, artist_id)| RowAction::TopSongs {
                artist_name,
                artist_id,
            })
        }
        Entry::SimilarArtists => row_artist(row).map(RowAction::SimilarArtists),
        // One view's own entries, what its page does itself (a row that opens,
        // a listen's words), and the divider (no button).
        Entry::CopyTrackInfo
        | Entry::Unfold { .. }
        | Entry::RemoveFromPlaylist
        | Entry::ReplaceQueueWithAllFound
        | Entry::AddAllFoundToQueue
        | Entry::AddAllFoundToPlaylist
        | Entry::Separator => None,
    }
}

/// Get Info: a genre has no info modal, a section header nothing of its own.
fn info_target(row: MenuRow<'_>) -> Option<InfoTarget> {
    match row {
        MenuRow::Song(song) => Some(song.info()),
        MenuRow::Album { album, track_path } => Some(InfoTarget::Item(Box::new(
            InfoModalItem::from_album_view_data(album, track_path.map(str::to_owned)),
        ))),
        MenuRow::Artist(artist) => Some(InfoTarget::Item(Box::new(
            InfoModalItem::from_artist_view_data(artist),
        ))),
        MenuRow::Playlist(playlist) => Some(InfoTarget::Item(Box::new(
            InfoModalItem::from_playlist_view_data(playlist),
        ))),
        MenuRow::Genre(_) | MenuRow::Section => None,
    }
}

/// Show in File Manager: an artist, a genre and a playlist have no folder of
/// their own.
fn folder_target(row: MenuRow<'_>) -> Option<FolderTarget> {
    match row {
        MenuRow::Song(song) => Some(song.folder()),
        MenuRow::Album { album, .. } => Some(FolderTarget::Album(album.id.clone())),
        MenuRow::Artist(_) | MenuRow::Genre(_) | MenuRow::Playlist(_) | MenuRow::Section => None,
    }
}

/// Find Similar's seed: the id `getSimilarSongs2` takes and the name the tab
/// shows. Genre rows don't offer it (a server older than 0.64 has no answer
/// for a genre id; Instant Mix falls back there), nor playlist rows.
fn similar_seed(row: MenuRow<'_>) -> Option<(String, String)> {
    match row {
        MenuRow::Song(song) => {
            let (id, title, _, _) = song.fields();
            Some((id.to_owned(), title.to_owned()))
        }
        MenuRow::Album { album, .. } => Some((album.id.clone(), album.name.clone())),
        MenuRow::Artist(artist) => Some((artist.id.clone(), artist.name.clone())),
        MenuRow::Genre(_) | MenuRow::Playlist(_) | MenuRow::Section => None,
    }
}

/// Top Songs' artist: a song's (none for a song without one) or the artist
/// row itself. Album rows don't offer it.
fn top_songs_artist(row: MenuRow<'_>) -> Option<(String, Option<String>)> {
    match row {
        MenuRow::Song(song) => {
            let (_, _, artist, artist_id) = song.fields();
            (!artist.is_empty()).then(|| (artist.to_owned(), artist_id.map(str::to_owned)))
        }
        MenuRow::Artist(artist) => Some((artist.name.clone(), Some(artist.id.clone()))),
        MenuRow::Album { .. } | MenuRow::Genre(_) | MenuRow::Playlist(_) | MenuRow::Section => None,
    }
}

/// The artist Similar Artists asks about: an artist row is itself, an album
/// or song row its artist (an id the server left out stays empty, and the
/// modal toasts instead of opening).
fn row_artist(row: MenuRow<'_>) -> Option<ArtistRef> {
    match row {
        MenuRow::Song(song) => {
            let (_, _, artist, artist_id) = song.fields();
            Some(ArtistRef::new(artist_id.unwrap_or_default(), artist))
        }
        MenuRow::Album { album, .. } => Some(ArtistRef::new(&album.artist_id, &album.artist)),
        MenuRow::Artist(artist) => Some(ArtistRef::new(&artist.id, &artist.name)),
        MenuRow::Genre(_) | MenuRow::Playlist(_) | MenuRow::Section => None,
    }
}
