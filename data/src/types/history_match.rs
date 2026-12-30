//! Finds the library song a ListenBrainz listen was of: by MusicBrainz
//! recording id first, then by folded artist and title. Pure: it is built from
//! the songs at hand and asks nobody; [`SongIndex::wanted_recordings`] and
//! [`SongIndex::wanted_texts`] say what a lookup on the server should ask for
//! (`services::listenbrainz_history::ListenMatcher`).
//!
//! The name match has two steps, as the lyrics store's has. The first folds
//! case and punctuation only, so `Song` and `Song (Live)` stay two songs. The
//! second drops guest artists, which one tagger writes into the title, another
//! into the artist and a third not at all; it answers only while every song
//! under the loose name is the same one.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

use crate::types::{
    history::{HistorySong, ListenText},
    lyrics::normalize::{casefold, primary_artist, reduce},
};

/// Artist and title, folded for comparing.
type Name = (String, String);

/// What the index keeps of a song.
#[derive(Debug, Clone)]
struct Entry {
    id: String,
    /// Folded, to choose between copies of one song.
    album: String,
    name: Name,
    file_missing: bool,
}

/// The songs a listen can be matched to.
#[derive(Debug, Clone, Default)]
pub struct SongIndex {
    songs: Vec<Entry>,
    held: HashSet<String>,
    by_recording: HashMap<String, Vec<usize>>,
    by_name: HashMap<Name, Vec<usize>>,
    by_loose_name: HashMap<Name, Vec<usize>>,
    /// What the server was asked for already, so a song it lacks is asked
    /// after once.
    asked_recordings: HashSet<String>,
    asked_texts: HashSet<String>,
}

impl SongIndex {
    pub fn new<'a>(songs: impl IntoIterator<Item = &'a HistorySong>) -> Self {
        let mut index = Self::default();
        index.extend(songs);
        index
    }

    /// Add more songs, as lookups bring them in. One held already is left as
    /// it is.
    pub fn extend<'a>(&mut self, songs: impl IntoIterator<Item = &'a HistorySong>) {
        for kept in songs {
            let song = &kept.song;
            if !self.held.insert(song.id.clone()) {
                continue;
            }
            let at = self.songs.len();
            let name = name(&song.artist, &song.title);
            if let Some(recording) = kept.recording_mbid.as_deref().and_then(recording_key) {
                self.by_recording.entry(recording).or_default().push(at);
            }
            self.by_loose_name
                .entry(loose_name(&song.artist, &song.title))
                .or_default()
                .push(at);
            self.by_name.entry(name.clone()).or_default().push(at);
            self.songs.push(Entry {
                id: song.id.clone(),
                album: fold(&song.album),
                name,
                file_missing: kept.file_missing,
            });
        }
    }

    /// How many songs it holds.
    pub fn len(&self) -> usize {
        self.songs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.songs.is_empty()
    }

    /// The id of the library song `listen` was of.
    pub fn find(&self, listen: &ListenText) -> Option<&str> {
        let candidates = self
            .recording(listen)
            .or_else(|| self.by_name.get(&name(&listen.artist, &listen.title)))
            .or_else(|| self.loose(listen))?;
        self.best(candidates, listen.album.as_deref())
    }

    /// The recording ids of `listens` that no song here has and the server
    /// was not asked for yet, each once.
    pub fn wanted_recordings<'a>(
        &self,
        listens: impl IntoIterator<Item = &'a ListenText>,
    ) -> Vec<String> {
        let mut seen = HashSet::new();
        listens
            .into_iter()
            .filter_map(|listen| recording_key(listen.recording_mbid.as_deref()?))
            .filter(|id| !self.by_recording.contains_key(id) && !self.asked_recordings.contains(id))
            .filter(|id| seen.insert(id.clone()))
            .collect()
    }

    /// The words to search the server for, one text for each of `listens` that
    /// matches nothing here and was not searched for yet. Ask after the
    /// recordings: most listens are found by those.
    pub fn wanted_texts<'a>(
        &self,
        listens: impl IntoIterator<Item = &'a ListenText>,
    ) -> Vec<String> {
        let mut seen = HashSet::new();
        listens
            .into_iter()
            .filter(|listen| self.find(listen).is_none())
            .map(search_words)
            .filter(|words| !words.is_empty() && !self.asked_texts.contains(words))
            .filter(|words| seen.insert(words.clone()))
            .collect()
    }

    /// The server answered for these recording ids.
    pub fn asked_recordings(&mut self, ids: impl IntoIterator<Item = String>) {
        self.asked_recordings.extend(ids);
    }

    /// The server answered for these texts.
    pub fn asked_texts(&mut self, texts: impl IntoIterator<Item = String>) {
        self.asked_texts.extend(texts);
    }

    /// Ask again for what the server lacked: the library changed.
    pub fn forget_misses(&mut self) {
        self.asked_recordings.clear();
        self.asked_texts.clear();
    }

    fn recording(&self, listen: &ListenText) -> Option<&Vec<usize>> {
        self.by_recording
            .get(&recording_key(listen.recording_mbid.as_deref()?)?)
    }

    /// The songs under the loose name, when they are one song: a wrong title
    /// in the log is worse than a listen in its own words.
    fn loose(&self, listen: &ListenText) -> Option<&Vec<usize>> {
        let found = self
            .by_loose_name
            .get(&loose_name(&listen.artist, &listen.title))?;
        let mut names = found.iter().map(|&at| &self.songs[at].name);
        let first = names.next()?;
        names.all(|name| name == first).then_some(found)
    }

    /// Of several copies of a song: one that can be played, then the one from
    /// the listen's album, then the first.
    fn best(&self, candidates: &[usize], album: Option<&str>) -> Option<&str> {
        let album = album.map(fold);
        candidates
            .iter()
            .map(|&at| (at, &self.songs[at]))
            .max_by_key(|(at, song)| {
                (
                    !song.file_missing,
                    album.as_ref().is_some_and(|album| *album == song.album),
                    Reverse(*at),
                )
            })
            .map(|(_, song)| song.id.as_str())
    }
}

fn recording_key(id: &str) -> Option<String> {
    let id = id.trim();
    (!id.is_empty()).then(|| id.to_ascii_lowercase())
}

/// Case, punctuation and `&` folded away. A name of punctuation alone ("()",
/// "!!!") keeps it, or every such name would be the same one.
fn fold(text: &str) -> String {
    let reduced = reduce(text);
    if reduced.is_empty() {
        casefold(text.trim())
    } else {
        reduced
    }
}

fn name(artist: &str, title: &str) -> Name {
    (fold(artist), fold(title))
}

fn loose_name(artist: &str, title: &str) -> Name {
    (fold(&first_artist(artist)), fold(&without_guests(title)))
}

/// The artist before any guests: Navidrome joins several with a bullet.
fn first_artist(artist: &str) -> String {
    let first = artist.split(" • ").next().unwrap_or(artist);
    let primary = primary_artist(first);
    if primary.is_empty() {
        first.to_owned()
    } else {
        primary
    }
}

/// `title` in lowercase without its guests: a "(feat. ...)" in brackets, or a
/// bare "feat. ..." up to the end. Whatever else is in brackets stays, since a
/// live take is another recording.
fn without_guests(title: &str) -> String {
    const BRACKETED: [(&str, char); 4] =
        [("(feat", ')'), ("(ft", ')'), ("[feat", ']'), ("[ft", ']')];
    const BARE: [&str; 3] = [" feat. ", " ft. ", " featuring "];
    let lower = title.to_lowercase();
    let bracketed = BRACKETED.iter().find_map(|&(open, close)| {
        // At the start it is the title itself.
        let from = lower.find(open).filter(|&at| at > 0)?;
        let to = from + lower[from..].find(close)? + close.len_utf8();
        Some(format!("{}{}", &lower[..from], &lower[to..]))
    });
    if let Some(title) = bracketed {
        return title;
    }
    let bare = BARE
        .iter()
        .filter_map(|marker| lower.find(marker))
        .filter(|&at| at > 0 && !lower[at..].contains(['(', '[']))
        .min();
    match bare {
        Some(at) => lower[..at].to_owned(),
        None => lower,
    }
}

/// What to search the server's songs for: every word has to be in the song's
/// title, artist or album, so guests are left out, and "and" too: the library
/// may write `&`, which no search finds by "and".
fn search_words(listen: &ListenText) -> String {
    let words = format!(
        "{} {}",
        reduce(&without_guests(&listen.title)),
        reduce(&first_artist(&listen.artist))
    );
    words
        .split_whitespace()
        .filter(|word| *word != "and")
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::song::Song;

    fn song(id: &str, artist: &str, title: &str, album: &str, mbid: Option<&str>) -> HistorySong {
        let song = Song {
            id: id.to_owned(),
            title: title.to_owned(),
            artist: artist.to_owned(),
            album: album.to_owned(),
            ..Song::default()
        };
        HistorySong::new(song, false, mbid.map(str::to_owned))
    }

    fn listen(artist: &str, title: &str) -> ListenText {
        ListenText {
            title: title.to_owned(),
            artist: artist.to_owned(),
            album: None,
            recording_mbid: None,
        }
    }

    fn recorded(artist: &str, title: &str, mbid: &str) -> ListenText {
        ListenText {
            recording_mbid: Some(mbid.to_owned()),
            ..listen(artist, title)
        }
    }

    /// The live take has the listen's own name; the id still names the other.
    #[test]
    fn the_recording_id_wins_over_the_name() {
        let index = SongIndex::new(&[
            song(
                "by-name",
                "The Examples",
                "Night Bus",
                "Demo",
                Some("rec-1"),
            ),
            song("by-id", "Examples, The", "Nachtbus", "Demo", Some("REC-2")),
        ]);
        let found = |l| index.find(&l).map(str::to_owned);
        assert_eq!(
            found(recorded("The Examples", "Night Bus", "rec-2")).as_deref(),
            Some("by-id")
        );
        assert_eq!(
            found(recorded("The Examples", "Night Bus", "rec-9")).as_deref(),
            Some("by-name"),
            "an id the library lacks falls back to the name"
        );
        assert_eq!(found(recorded("Nobody", "Nothing", "")), None);
    }

    #[test]
    fn names_match_past_case_and_punctuation_only() {
        let index = SongIndex::new(&[
            song("s1", "Salt & Paper", "Don’t Wait", "One", None),
            song("s2", "The Examples", "Night Bus (Live)", "Two", None),
        ]);
        let found = |artist, title| index.find(&listen(artist, title)).map(str::to_owned);
        assert_eq!(found("salt and paper", "Don't wait").as_deref(), Some("s1"));
        assert_eq!(
            found("The Examples", "Night Bus"),
            None,
            "a live take is another recording"
        );
        assert_eq!(found("Other Band", "Don't Wait"), None, "a cover");
    }

    #[test]
    fn names_of_punctuation_alone_stay_apart() {
        let index = SongIndex::new(&[
            song("dots", "The Examples", "...", "One", None),
            song("marks", "The Examples", "?!", "One", None),
        ]);
        assert_eq!(index.find(&listen("The Examples", "?!")), Some("marks"));
        assert_eq!(index.find(&listen("The Examples", "()")), None);
    }

    #[test]
    fn guests_are_looked_past_while_one_song_answers() {
        let mut index = SongIndex::new(&[song(
            "s1",
            "The Examples • Guest One",
            "Night Bus",
            "One",
            None,
        )]);
        for (artist, title) in [
            ("The Examples", "Night Bus (feat. Guest One)"),
            ("The Examples feat. Guest One", "Night Bus"),
            ("The Examples", "Night Bus - feat. Guest One"),
        ] {
            assert_eq!(index.find(&listen(artist, title)), Some("s1"), "{title}");
        }
        for live in [
            "Night Bus (feat. Guest One) [Live]",
            "Night Bus feat. Guest One (Live)",
        ] {
            assert_eq!(index.find(&listen("The Examples", live)), None, "{live}");
        }
        index.extend(&[song(
            "s2",
            "The Examples",
            "Night Bus (feat. Guest Two)",
            "Two",
            None,
        )]);
        assert_eq!(
            index.find(&listen("The Examples feat. Guest Three", "Night Bus")),
            None,
            "two different songs under the loose name"
        );
    }

    #[test]
    fn of_several_copies_the_playable_one_from_the_listens_album_is_taken() {
        let mut gone = song("gone", "A", "T", "Best Of", Some("r"));
        gone.file_missing = true;
        let index = SongIndex::new(&[
            gone,
            song("first", "A", "T", "Debut", Some("r")),
            song("second", "A", "T", "Best Of", Some("r")),
        ]);
        let on = |album: Option<&str>| {
            let listen = ListenText {
                album: album.map(str::to_owned),
                ..recorded("A", "T", "r")
            };
            index.find(&listen).map(str::to_owned)
        };
        assert_eq!(on(Some("best of")).as_deref(), Some("second"));
        assert_eq!(on(Some("Elsewhere")).as_deref(), Some("first"));
        assert_eq!(on(None).as_deref(), Some("first"));
    }

    #[test]
    fn a_lookup_asks_for_each_unknown_thing_once() {
        let mut index = SongIndex::new(&[song("s1", "A", "Known", "One", Some("r1"))]);
        let listens = [
            recorded("A", "Known", "R1"),
            recorded("A", "Known", "r2"),
            recorded("B", "New & Old (feat. C)", "r2"),
            listen("B", "New & Old"),
            listen("A", "Known"),
        ];
        assert_eq!(index.wanted_recordings(&listens), ["r2"]);
        assert_eq!(index.wanted_texts(&listens), ["new old b"]);

        index.asked_recordings(["r2".to_owned()]);
        index.asked_texts(["new old b".to_owned()]);
        assert!(index.wanted_recordings(&listens).is_empty());
        assert!(index.wanted_texts(&listens).is_empty());

        index.forget_misses();
        assert_eq!(index.wanted_recordings(&listens), ["r2"]);
        assert_eq!(index.wanted_texts(&listens), ["new old b"]);
    }

    /// A song that comes back in a second answer is not a second copy.
    #[test]
    fn a_song_is_held_once() {
        let one = song("s1", "A", "T", "One", None);
        let mut index = SongIndex::new([&one]);
        index.extend([&one]);
        assert_eq!(index.len(), 1);
        assert!(!index.is_empty());
    }
}
