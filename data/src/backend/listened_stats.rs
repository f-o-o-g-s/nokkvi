//! ListenBrainz's own counts for the Stats view, a part at a time, with the
//! library's songs, artists and albums for the names in them. Read-only.

use std::{
    collections::{HashMap, hash_map::Entry},
    sync::Arc,
};

use futures::{StreamExt, stream};

use super::{app_service::AppService, year_in_music::as_play};
use crate::{
    services::{
        api::songs::SongsApiService,
        listenbrainz_history::{ListenMatcher, ListensError},
        listenbrainz_stats::{Activity, Counted, StatsRange, TopEntry, TopKind},
    },
    types::{
        error::NokkviError,
        history::HistorySong,
        history_match::{name_key, names_a_part, words_for},
        stats::Ranked,
    },
};

/// What one request brings, in the page's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListenedPart {
    Activity,
    Top(TopKind),
    Hours,
}

impl ListenedPart {
    pub const ALL: [Self; 5] = [
        Self::Activity,
        Self::Top(TopKind::Songs),
        Self::Top(TopKind::Artists),
        Self::Top(TopKind::Albums),
        Self::Hours,
    ];
}

#[derive(Debug, Clone)]
pub enum ListenedNumbers {
    Activity(Activity),
    Top(ListenedTop),
    Hours(Box<[[u32; 24]; 7]>),
}

/// A list of the most played with what the library has of it.
#[derive(Debug, Clone)]
pub struct ListenedTop {
    pub kind: TopKind,
    /// Without an `id` where the library lacks it.
    pub entries: Vec<Ranked>,
    /// How many there are in all, these included.
    pub total: u32,
    /// The songs whose covers stand for them.
    pub songs: HashMap<String, Arc<HistorySong>>,
    /// Navidrome no longer takes this session.
    pub session_ended: bool,
}

impl AppService {
    /// Ask ListenBrainz for one `part` of `range`; `None` where it has no such
    /// numbers. `known` are songs at hand to find its names among.
    pub async fn listened_part(
        &self,
        part: ListenedPart,
        range: StatsRange,
        matcher: ListenMatcher,
        known: Vec<Arc<HistorySong>>,
    ) -> Result<Option<Counted<ListenedNumbers>>, ListensError> {
        let client = self.own_listens_client().await?;
        Ok(match part {
            ListenedPart::Activity => (client.activity(range).await?)
                .map(|counted| counted.map(ListenedNumbers::Activity)),
            ListenedPart::Hours => (client.hours(range).await?)
                .map(|counted| counted.map(|hours| ListenedNumbers::Hours(Box::new(hours)))),
            ListenedPart::Top(kind) => {
                let Some(counted) = client.top(kind, range).await? else {
                    return Ok(None);
                };
                let entries = counted.value.entries.clone();
                let mut top = self.top_of(kind, entries, &matcher, &known).await;
                top.total = counted.value.total;
                Some(counted.map(|_| ListenedNumbers::Top(top)))
            }
        })
    }

    /// `entries` as the page and the recap list them, with what the library has
    /// of each. `total` is left to the caller.
    pub(super) async fn top_of(
        &self,
        kind: TopKind,
        entries: Vec<TopEntry>,
        matcher: &ListenMatcher,
        known: &[Arc<HistorySong>],
    ) -> ListenedTop {
        let api = self.songs_api().await;
        let (mut found, trouble) = look_for(api, kind, &entries, matcher, known).await;
        let shared = Shared::of(kind, &entries, &found);
        shared.settle(&entries, &mut found, &self.own_mbids(&shared).await);
        let mut top = ranked(kind, entries, found);
        top.session_ended = trouble.as_ref().is_some_and(NokkviError::is_unauthorized);
        top
    }

    /// The library's own MusicBrainz ids of what entries [`Shared`] want, one
    /// request each. One without is left out, and one that can't be read too.
    async fn own_mbids(&self, shared: &Shared) -> HashMap<String, String> {
        let read = async |id: String| {
            let api = self.artists_api().await?;
            let mbid = api.load_artist(&id).await?.mbz_artist_id;
            anyhow::Ok(mbid.map(|mbid| (id, mbid.to_lowercase())))
        };
        let reads: Vec<_> = shared.0.keys().cloned().map(read).collect();
        let answers: Vec<_> = stream::iter(reads).buffer_unordered(4).collect().await;
        (answers.into_iter())
            .filter_map(|answer| {
                answer.unwrap_or_else(|_| {
                    tracing::debug!(" [STATS] A MusicBrainz id wasn't read");
                    None
                })
            })
            .collect()
    }
}

/// What the library has for each of `entries`: among the songs at hand, then on
/// the server; and why not every name was looked up there.
pub(super) async fn look_for(
    api: anyhow::Result<SongsApiService>,
    kind: TopKind,
    entries: &[TopEntry],
    matcher: &ListenMatcher,
    known: &[Arc<HistorySong>],
) -> (Vec<Option<Found>>, Option<anyhow::Error>) {
    let mut failed = None;
    matcher.learn(known);
    let found = if kind == TopKind::Songs {
        let plays = entries.iter().map(as_play).collect();
        let songs;
        (songs, failed) = matcher.songs_of(api.as_ref().ok(), plays).await;
        (songs.iter())
            .map(|song| song.as_ref().map(Found::song))
            .collect()
    } else {
        // What earlier looks brought too: nothing is asked for twice.
        let mut names = Names::of(kind, &matcher.held());
        let lacks: Vec<String> = (entries.iter())
            .filter(|entry| names.find(entry).is_none())
            .map(|entry| match kind {
                TopKind::Albums => words_for(&entry.artist, Some(&entry.name)),
                TopKind::Artists | TopKind::Songs => words_for(&entry.name, None),
            })
            .filter(|words| !words.is_empty())
            .collect();
        if let (Ok(api), false) = (&api, lacks.is_empty()) {
            let more;
            (more, failed) = matcher.songs_by_texts(api, lacks).await;
            names.learn(&more);
        }
        entries.iter().map(|entry| names.find(entry)).collect()
    };
    let trouble = failed.or_else(|| api.err());
    if trouble.is_some() {
        // Not the error: a request's address has the names in it.
        tracing::warn!(" [STATS] Some names weren't looked up in the library");
    }
    (found, trouble)
}

/// What the library has for an entry.
#[derive(Debug, Clone)]
pub(super) struct Found {
    id: String,
    name: String,
    by: String,
    cover: Arc<HistorySong>,
}

impl Found {
    fn song(song: &Arc<HistorySong>) -> Self {
        Self {
            id: song.song.id.clone(),
            name: song.song.title.clone(),
            by: song.song.artist.clone(),
            cover: Arc::clone(song),
        }
    }
}

impl Found {
    /// The most played song stands for all of them; of two alike the first id,
    /// so that the same one does every time.
    fn worth(&self) -> (u32, std::cmp::Reverse<&str>) {
        let song = &self.cover.song;
        (
            song.play_count.unwrap_or(0),
            std::cmp::Reverse(song.id.as_str()),
        )
    }
}

/// Whether the credit `by` names `one` in whole words: "a + b" names "b". Both
/// are [`name_key`]s.
fn names(by: &str, one: &str) -> bool {
    let words = |name: &str| -> Vec<String> {
        name.split(|it: char| !it.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let (by, one) = (words(by), words(one));
    !one.is_empty() && by.windows(one.len()).any(|part| part == one)
}

/// The artists of a credit, by their [`name_key`]: "A + B" is by two, and "A B"
/// by one, whom an "A" is not.
fn credited(by: &str) -> Vec<String> {
    const BETWEEN: [&str; 12] = [
        " + ", " & ", ", ", "; ", " / ", " and ", " x ", " vs. ", " vs ", " with ", " feat. ",
        " ft. ",
    ];
    let mut by = by.to_lowercase();
    for between in BETWEEN {
        by = by.replace(between, "\n");
    }
    by.lines().map(name_key).collect()
}

/// The artists or the albums some songs name.
struct Names {
    kind: TopKind,
    /// By the name, and by the artist for an album.
    found: HashMap<(String, String), Found>,
    /// The albums of a name, by one artist of those the album is by.
    by_one: HashMap<String, Vec<(String, Found)>>,
}

impl Names {
    fn of(kind: TopKind, songs: &[Arc<HistorySong>]) -> Self {
        let mut names = Self {
            kind,
            found: HashMap::new(),
            by_one: HashMap::new(),
        };
        names.learn(songs);
        names
    }

    fn learn(&mut self, songs: &[Arc<HistorySong>]) {
        for song in songs {
            if self.kind == TopKind::Artists {
                for credit in &song.artists {
                    self.put(&credit.name, "", || Found {
                        id: credit.id.clone(),
                        name: credit.name.clone(),
                        by: String::new(),
                        cover: Arc::clone(song),
                    });
                }
                continue;
            }
            let Some(id) = &song.song.album_id else {
                continue;
            };
            // Many albums share a name: its artist has to be right too.
            // A song's own artist can be a guest on a compilation.
            let own = song.song.album_artist.as_deref();
            let by = own.filter(|by| !by.is_empty()).unwrap_or(&song.song.artist);
            self.put(&song.song.album, by, || Found {
                id: id.clone(),
                name: song.song.album.clone(),
                by: by.to_owned(),
                cover: Arc::clone(song),
            });
            for credit in &song.artists {
                let one = name_key(&credit.name);
                // A guest on the song has no part in the album.
                if !names(&name_key(by), &one) {
                    continue;
                }
                let album = Found {
                    id: id.clone(),
                    name: song.song.album.clone(),
                    by: by.to_owned(),
                    cover: Arc::clone(song),
                };
                let albums = self.by_one.entry(name_key(&album.name)).or_default();
                match (albums.iter_mut()).find(|(held, it)| *held == one && it.id == album.id) {
                    Some((_, held)) if album.worth() > held.worth() => *held = album,
                    Some(_) => {}
                    None => albums.push((one, album)),
                }
            }
        }
    }

    fn put(&mut self, name: &str, by: &str, found: impl FnOnce() -> Found) {
        let key = (name_key(name), name_key(by));
        if key.0.is_empty() {
            return;
        }
        let found = found();
        match self.found.entry(key) {
            Entry::Vacant(place) => {
                place.insert(found);
            }
            Entry::Occupied(mut held) => {
                if found.worth() > held.get().worth() {
                    held.insert(found);
                }
            }
        }
    }

    fn find(&self, entry: &TopEntry) -> Option<Found> {
        let key = (name_key(&entry.name), name_key(&entry.artist));
        if let Some(found) = self.found.get(&key) {
            return Some(found.clone());
        }
        // An artist goes by another name now, or the credit is written another
        // way: one artist in both will do, where that leaves one album.
        let credited = credited(&entry.artist);
        let mut fit = (self.by_one.get(&key.0)?.iter())
            .filter(|(one, _)| credited.contains(one))
            .map(|(_, album)| album);
        let album = fit.next()?;
        fit.all(|other| other.id == album.id).then(|| album.clone())
    }
}

/// The library's artists that entries with different MusicBrainz ids were found
/// as, with the plays by each of those ids: two artists of one name, and the
/// library's can be one of them alone. Two editions of an album are that album,
/// and two recordings of a song that song.
struct Shared(HashMap<String, Vec<(String, u32)>>);

impl Shared {
    fn of(kind: TopKind, entries: &[TopEntry], found: &[Option<Found>]) -> Self {
        let mut wanted: HashMap<String, Vec<(String, u32)>> = HashMap::new();
        if kind != TopKind::Artists {
            return Self(wanted);
        }
        for (entry, found) in entries.iter().zip(found) {
            let (Some(found), Some(mbid)) = (found, mbid_of(entry)) else {
                continue;
            };
            let by = wanted.entry(found.id.clone()).or_default();
            match by.iter_mut().find(|(held, _)| *held == mbid) {
                Some((_, plays)) => *plays += entry.plays,
                None => by.push((mbid, entry.plays)),
            }
        }
        wanted.retain(|_, by| by.len() > 1);
        Self(wanted)
    }

    /// Leave each to the entry with its `own` id, or where that isn't known to
    /// the most played one: for the others the library has nothing.
    fn settle(
        &self,
        entries: &[TopEntry],
        found: &mut [Option<Found>],
        own: &HashMap<String, String>,
    ) {
        for (entry, place) in entries.iter().zip(found) {
            let Some((id, by)) = (place.as_ref()).and_then(|it| self.0.get_key_value(&it.id))
            else {
                continue;
            };
            // `rev`: of several with the most plays the first.
            let most_played = || by.iter().rev().max_by_key(|(_, plays)| *plays);
            let theirs = (own.get(id)).or_else(|| most_played().map(|(mbid, _)| mbid));
            if mbid_of(entry).is_some_and(|mbid| Some(&mbid) != theirs) {
                *place = None;
            }
        }
    }
}

fn mbid_of(entry: &TopEntry) -> Option<String> {
    entry.mbid.as_ref().map(|mbid| mbid.to_lowercase())
}

/// `entries` as the page lists them. Two that are one in the library, as two
/// recordings of a song are, stand there once with the plays of both. Among
/// those the library lacks a name is one entry too: two ids tell artists apart,
/// and works that share a title ("I. Allegro"), not the editions of an album or
/// the recordings of a song.
pub(super) fn ranked(
    kind: TopKind,
    entries: Vec<TopEntry>,
    found: Vec<Option<Found>>,
) -> ListenedTop {
    let mut top = ListenedTop {
        kind,
        entries: Vec::with_capacity(entries.len()),
        total: 0,
        songs: HashMap::new(),
        session_ended: false,
    };
    let ids_tell = |entry: &TopEntry| match kind {
        TopKind::Artists => true,
        TopKind::Songs => names_a_part(&entry.name),
        TopKind::Albums => false,
    };
    let mut places: HashMap<(Option<String>, String, String), Vec<usize>> = HashMap::new();
    for (entry, found) in entries.into_iter().zip(found) {
        let (key, mbid) = match &found {
            Some(found) => ((Some(found.id.clone()), String::new(), String::new()), None),
            None => (
                (None, name_key(&entry.name), name_key(&entry.artist)),
                mbid_of(&entry).filter(|_| ids_tell(&entry)),
            ),
        };
        let places = places.entry(key).or_default();
        let held = places.iter().copied().find(|at| {
            let held = top.entries.get(*at).and_then(|held| held.mbid.as_ref());
            held.is_none() || mbid.is_none() || held == mbid.as_ref()
        });
        if let Some(held) = held.and_then(|at| top.entries.get_mut(at)) {
            held.plays += entry.plays;
            held.mbid = held.mbid.take().or(mbid);
            continue;
        }
        places.push(top.entries.len());
        let plays = entry.plays;
        top.entries.push(match found {
            Some(found) => {
                let cover = found.cover.song.id.clone();
                top.songs.insert(cover.clone(), found.cover);
                Ranked {
                    id: Some(found.id),
                    name: found.name,
                    by: found.by,
                    plays,
                    cover_song: Some(cover),
                    ..Ranked::default()
                }
            }
            None => Ranked {
                mbid,
                name: entry.name,
                by: entry.artist,
                plays,
                ..Ranked::default()
            },
        });
    }
    top.entries
        .sort_by_key(|entry| std::cmp::Reverse(entry.plays));
    top
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        services::api::test_server::{ScriptedServer, songs_api_of},
        types::{history::Credit, stats::sample::song},
    };

    fn entry(name: &str, artist: &str, plays: u32) -> TopEntry {
        TopEntry {
            name: name.to_owned(),
            artist: artist.to_owned(),
            plays,
            ..TopEntry::default()
        }
    }

    /// `id` of the library's album or artist, name, plays and cover.
    fn said(top: &ListenedTop) -> Vec<(Option<&str>, &str, u32, Option<&str>)> {
        (top.entries.iter())
            .map(|it| {
                (
                    it.id.as_deref(),
                    it.name.as_str(),
                    it.plays,
                    it.cover_song.as_deref(),
                )
            })
            .collect()
    }

    /// `own` is the MusicBrainz id the server has for an id of the library's.
    fn found_with(
        kind: TopKind,
        entries: Vec<TopEntry>,
        songs: Vec<HistorySong>,
        own: &[(&str, &str)],
    ) -> ListenedTop {
        let songs: Vec<_> = songs.into_iter().map(Arc::new).collect();
        let names = Names::of(kind, &songs);
        let mut found: Vec<_> = entries.iter().map(|entry| names.find(entry)).collect();
        let own = own
            .iter()
            .map(|(id, mbid)| (id.to_string(), mbid.to_string()));
        Shared::of(kind, &entries, &found).settle(&entries, &mut found, &own.collect());
        ranked(kind, entries, found)
    }

    fn found(kind: TopKind, entries: Vec<TopEntry>, songs: Vec<HistorySong>) -> ListenedTop {
        found_with(kind, entries, songs, &[])
    }

    /// The matcher asks for a song once. The library has it on every look after
    /// that one, too: a Refresh, All Time after This Year.
    #[tokio::test]
    async fn a_song_the_log_lacks_is_found_on_every_look() {
        let server = ScriptedServer::start(|_| {
            let row = serde_json::json!([{"id": "s2", "title": "Steam", "artist": "Sample Trio"}]);
            (200, row.to_string())
        })
        .await;
        let matcher = ListenMatcher::default();
        let known = [Arc::new(song(
            "s1",
            "Green Tea",
            "Sample Trio",
            "Kettle Songs",
            324,
        ))];
        for look in ["first", "second"] {
            let entries = vec![
                entry("Steam", "Sample Trio", 7),
                entry("Green Tea", "Sample Trio", 5),
                entry("Elsewhere", "Nobody Here", 3),
            ];
            let api = Ok(songs_api_of(&server));
            let (found, _) = look_for(api, TopKind::Songs, &entries, &matcher, &known).await;
            let top = ranked(TopKind::Songs, entries, found);
            assert_eq!(
                said(&top),
                [
                    (Some("s2"), "Steam", 7, Some("s2")),
                    (Some("s1"), "Green Tea", 5, Some("s1")),
                    (None, "Elsewhere", 3, None)
                ],
                "the {look} look"
            );
            assert!(top.songs.contains_key("s2"), "its cover, the {look} look");
        }
        assert_eq!(server.requests().len(), 1, "looked up once");
    }

    /// What the library lacks is asked for once, on a server that takes one name
    /// at a time above all; what it has keeps being found.
    #[tokio::test]
    async fn the_next_range_asks_for_no_name_twice() {
        let server = ScriptedServer::start(|request| {
            if request.query.matches("title=").count() > 1 {
                return (500, String::new());
            }
            let found = request
                .param("title")
                .is_some_and(|text| text.contains("echo"));
            let rows = serde_json::json!([{"id": "s7", "title": "Fog", "artist": "Echo",
                "album": "Echo Songs", "albumId": "al7",
                "participants": {"artist": [{"id": "a7", "name": "Echo"}]}}]);
            (
                200,
                if found {
                    rows.to_string()
                } else {
                    "[]".to_owned()
                },
            )
        })
        .await;
        let matcher = ListenMatcher::default();
        for look in ["first", "second"] {
            for (kind, entries, id) in [
                (
                    TopKind::Artists,
                    vec![entry("Echo", "", 9), entry("Nobody", "", 5)],
                    "a7",
                ),
                (
                    TopKind::Albums,
                    vec![entry("Echo Songs", "Echo", 9), entry("None", "Nobody", 5)],
                    "al7",
                ),
            ] {
                let api = Ok(songs_api_of(&server));
                let (found, trouble) = look_for(api, kind, &entries, &matcher, &[]).await;
                assert!(trouble.is_none());
                let ids: Vec<_> = (found.iter())
                    .map(|found| found.as_ref().map(|found| found.id.as_str()))
                    .collect();
                assert_eq!(ids, [Some(id), None], "{kind:?}, the {look} look");
            }
        }
        // The refused list, both artists, and the one album the answer about
        // the artist didn't bring.
        assert_eq!(server.requests().len(), 4);
    }

    #[test]
    fn an_artist_is_found_by_name_with_their_most_played_song() {
        let mut quiet = song("s1", "Steam", "Sample Trio", "Kettle Songs", 198);
        let mut loud = song("s2", "Green Tea", "Sample Trio", "Kettle Songs", 324);
        for (song, plays) in [(&mut quiet, 3), (&mut loud, 9)] {
            song.song.play_count = Some(plays);
            song.artists = vec![Credit {
                id: "a1".into(),
                name: "Sample Trio".into(),
            }];
        }
        let entries = vec![entry("sample trio", "", 40), entry("Nobody", "", 7)];
        let top = found(TopKind::Artists, entries, vec![quiet, loud]);
        assert_eq!(
            said(&top),
            [
                (Some("a1"), "Sample Trio", 40, Some("s2")),
                (None, "Nobody", 7, None)
            ]
        );
        assert_eq!(top.songs.keys().collect::<Vec<_>>(), ["s2"]);
    }

    #[test]
    fn an_album_needs_the_right_artist_too() {
        let mut one = song("s1", "Steam", "Sample Trio", "Greatest Hits", 198);
        one.song.album_id = Some("al1".into());
        one.song.album_artist = Some("Various Artists".into());
        let entries = vec![
            entry("Greatest Hits", "Another Band", 12),
            entry("Greatest Hits", "Various Artists", 5),
        ];
        let top = found(TopKind::Albums, entries, vec![one]);
        assert_eq!(
            said(&top),
            [
                (None, "Greatest Hits", 12, None),
                (Some("al1"), "Greatest Hits", 5, Some("s1"))
            ]
        );
        assert_eq!(top.entries[1].by, "Various Artists");
    }

    /// Two rows for one song would be one row for the ring and the menus.
    /// ListenBrainz keeps the name an artist had: "Old Name + Sample Trio" is the
    /// album "New Name & Sample Trio" of the library.
    #[test]
    fn an_album_of_two_is_found_by_the_one_that_kept_their_name() {
        let album = |id: &str, album_id: &str, credits: [&str; 2]| {
            let by = credits.join(" & ");
            let mut song = song(id, "Steam", &by, "Kettle Songs", 198);
            song.song.album_id = Some(album_id.into());
            song.song.album_artist = Some(by);
            song.artists = (credits.iter())
                .map(|name| Credit {
                    id: format!("id of {name}"),
                    name: (*name).to_owned(),
                })
                .collect();
            song
        };
        let entries = || {
            vec![
                entry("Kettle Songs", "Old Name + Sample Trio", 9),
                entry("Kettle Songs", "Sample Trio Orchestra", 5),
                entry("Other Songs", "Sample Trio", 2),
            ]
        };
        let ids = |songs| {
            let top = found(TopKind::Albums, entries(), songs);
            let ids = top.entries.into_iter().map(|it| it.id);
            ids.collect::<Vec<_>>()
        };
        let one = || album("s1", "al1", ["New Name", "Sample Trio"]);
        assert_eq!(ids(vec![one()]), [Some("al1".to_owned()), None, None]);
        // Two that fit are none: which one was played nobody knows.
        let other = album("s2", "al2", ["Third Name", "Sample Trio"]);
        assert_eq!(ids(vec![one(), other]), [None, None, None]);
        // A guest on a song has no album by it.
        let mut guest = one();
        guest.song.album_artist = Some("New Name".into());
        assert_eq!(ids(vec![guest]), [None, None, None]);
    }

    fn known_as(mbid: &str, entry: TopEntry) -> TopEntry {
        TopEntry {
            mbid: Some(mbid.to_owned()),
            ..entry
        }
    }

    /// One of them can be the library's, and nobody listened to the two of them
    /// 70 times.
    #[test]
    fn two_artists_of_one_name_stay_two() {
        let mut echo = song("s1", "Steam", "Echo", "Kettle Songs", 198);
        echo.artists = vec![Credit {
            id: "a1".into(),
            name: "Echo".into(),
        }];
        let entries = || {
            vec![
                known_as("e-1", entry("Echo", "", 40)),
                known_as("e-2", entry("Echo", "", 30)),
                // Said without an id it is the first of that name.
                entry("ECHO", "", 5),
                known_as("E-2", entry("Echo", "", 1)),
            ]
        };
        let owned = found(TopKind::Artists, entries(), vec![echo.clone()]);
        assert_eq!(
            said(&owned),
            [
                (Some("a1"), "Echo", 45, Some("s1")),
                (None, "Echo", 31, None)
            ]
        );
        // The library knows which of them it has.
        let echoes = || vec![echo.clone()];
        let owned = found_with(TopKind::Artists, entries(), echoes(), &[("a1", "e-2")]);
        assert_eq!(
            said(&owned),
            [
                (None, "Echo", 40, None),
                (Some("a1"), "Echo", 36, Some("s1"))
            ]
        );
        // It is neither of them.
        let owned = found_with(TopKind::Artists, entries(), vec![echo], &[("a1", "e-9")]);
        assert_eq!(
            said(&owned),
            [
                (None, "Echo", 40, None),
                (None, "Echo", 31, None),
                (Some("a1"), "Echo", 5, Some("s1"))
            ]
        );
        let lacked = found(TopKind::Artists, entries(), Vec::new());
        assert_eq!(
            said(&lacked),
            [(None, "Echo", 45, None), (None, "Echo", 31, None)]
        );
    }

    /// Their song on a compilation of that name makes it no album of theirs.
    #[test]
    fn an_album_is_not_found_by_a_guest() {
        let mut one = song("s1", "Steam", "Sample Trio", "Greatest Hits", 198);
        one.song.album_id = Some("al1".into());
        one.song.album_artist = Some("Various Artists".into());
        let theirs = || vec![entry("Greatest Hits", "Sample Trio", 12)];
        let top = found(TopKind::Albums, theirs(), vec![one.clone()]);
        assert_eq!(said(&top), [(None, "Greatest Hits", 12, None)]);
        // An album that names no artist is its songs'.
        one.song.album_artist = Some(String::new());
        let top = found(TopKind::Albums, theirs(), vec![one]);
        assert_eq!(said(&top), [(Some("al1"), "Greatest Hits", 12, Some("s1"))]);
    }

    /// ListenBrainz knows each edition by an id of its own. The library has the
    /// album once, and its plays are the plays of both.
    #[test]
    fn two_editions_of_an_album_are_one_entry() {
        let mut one = song("s1", "Steam", "Sample Trio", "Kettle Songs", 198);
        one.song.album_id = Some("al1".into());
        one.song.album_artist = Some("Sample Trio".into());
        let entries = vec![
            known_as("r-1", entry("Kettle Songs", "Sample Trio", 60)),
            known_as("r-2", entry("Kettle Songs", "Sample Trio", 40)),
        ];
        let top = found_with(TopKind::Albums, entries, vec![one], &[("al1", "r-1")]);
        assert_eq!(said(&top), [(Some("al1"), "Kettle Songs", 100, Some("s1"))]);
    }

    /// The library need not have them for that: nobody listened to two albums.
    #[test]
    fn editions_and_recordings_the_library_lacks_are_one_entry_too() {
        for kind in [TopKind::Albums, TopKind::Songs] {
            let entries = vec![
                known_as("r-1", entry("Kettle Songs", "Sample Trio", 60)),
                known_as("r-2", entry("Kettle Songs", "Sample Trio", 40)),
            ];
            let top = found(kind, entries, Vec::new());
            assert_eq!(said(&top), [(None, "Kettle Songs", 100, None)], "{kind:?}");
        }
    }

    /// "I. Allegro" three times over is three works, and the library can have
    /// one of them.
    #[tokio::test]
    async fn works_that_share_a_title_are_not_added_up() {
        let server = ScriptedServer::start(|_| (200, "[]".to_owned())).await;
        let mut allegro = song("k550", "I. Allegro", "Composer", "Symphony", 500);
        allegro.recording_mbid = Some("m-1".into());
        let of = |album: &str, mbid: &str, plays| TopEntry {
            album: Some(album.to_owned()),
            ..known_as(mbid, entry("I. Allegro", "Composer", plays))
        };
        let entries = || {
            vec![
                of("Sonata", "m-2", 10),
                of("Symphony", "m-1", 8),
                of("Quartet", "m-3", 7),
                of("Quartet", "M-3", 1),
            ]
        };
        for (known, held) in [(vec![Arc::new(allegro)], Some("k550")), (Vec::new(), None)] {
            let api = Ok(songs_api_of(&server));
            let matcher = ListenMatcher::default();
            let (found, _) = look_for(api, TopKind::Songs, &entries(), &matcher, &known).await;
            assert_eq!(
                said(&ranked(TopKind::Songs, entries(), found)),
                [
                    (None, "I. Allegro", 10, None),
                    (held, "I. Allegro", 8, held),
                    (None, "I. Allegro", 8, None)
                ]
            );
        }
    }

    #[test]
    fn two_recordings_of_a_song_are_one_entry() {
        let steam = Arc::new(song("s1", "Steam", "Sample Trio", "Kettle Songs", 198));
        let entries = vec![
            entry("Green Tea", "Sample Trio", 9),
            known_as("r-1", entry("Steam", "Sample Trio", 7)),
            known_as("r-2", entry("Steam (2004)", "Sample Trio", 4)),
            entry("GREEN TEA", "Sample Trio", 1),
        ];
        let found = vec![
            None,
            Some(Found::song(&steam)),
            Some(Found::song(&steam)),
            None,
        ];
        assert_eq!(
            said(&ranked(TopKind::Songs, entries, found)),
            [
                (Some("s1"), "Steam", 11, Some("s1")),
                (None, "Green Tea", 10, None)
            ]
        );
    }

    /// A top entry has no length, and its release is often a single or a
    /// compilation: another album says nothing against an ordinary song whose
    /// credit is written another way. It does for a part of a work and for a
    /// concert.
    #[tokio::test]
    async fn a_top_song_from_another_release_is_the_librarys() {
        let server = ScriptedServer::start(|_| (200, "[]".to_owned())).await;
        for (artist, title, album, has, is_found) in [
            ("Ann feat. Ben", "Glow", "Hits of 1999", "Glow", true),
            (
                "Ann & Ben",
                "Glow",
                "Hits of 1999",
                "Glow (feat. Ben)",
                true,
            ),
            ("Ann", "Glow (feat. Ben)", "Glow (Single)", "Glow", true),
            ("Ann", "Don't Glow", "Hits of 1999", "Dont Glow", true),
            ("Ann", "I. Allegro", "Sonata No. 5", "I. Allegro", false),
            ("Ann", "Glow", "Live at the Pier", "Glow", false),
        ] {
            let known = [Arc::new(song("s1", has, "Ann", "Debut", 200))];
            let entries = [TopEntry {
                album: Some(album.to_owned()),
                ..known_as("guess", entry(title, artist, 9))
            }];
            let api = Ok(songs_api_of(&server));
            let matcher = ListenMatcher::default();
            let (found, _) = look_for(api, TopKind::Songs, &entries, &matcher, &known).await;
            assert_eq!(found[0].is_some(), is_found, "{artist}: {title}, {album}");
        }
    }
}
