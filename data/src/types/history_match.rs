//! Finds the library song a ListenBrainz listen was of. Pure: it is built from
//! the songs at hand and asks nobody; [`SongIndex::wanted_recordings`],
//! [`SongIndex::wanted_texts`] and [`SongIndex::wanted_more`] say what a lookup
//! on the server should ask for (`services::listenbrainz_history::ListenMatcher`).
//!
//! What a listen says of itself goes before what others made of it:
//!
//! 1. the recording id its player sent,
//! 2. its artist and title, past case, accents and punctuation,
//! 3. the recording Last.fm or ListenBrainz took it for. They drop "(Live)" and
//!    "(Harbour Mix)", so a song that can't be the listen's is refused: another
//!    length, or another version,
//! 4. its title with one artist in common, past guests,
//! 5. a title that goes on a little longer, of the same length.
//!
//! A wrong song is worse than a listen in its own words: when two different
//! songs fit equally well, none is taken. Nor is the only one of its name when the
//! listen's album is another and more than that speaks against it
//! ([`Said::is_of_another`]): a title many works have, a concert, another id and
//! length. An ordinary song is taken from any album: best-of copies, remasters and
//! imports without a length are most of what there is.

use std::{
    cell::OnceCell,
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

pub(crate) use crate::types::history_names::{is_told_by_album, names_a_part};
use crate::types::{
    history::{HistorySong, ListenText},
    history_names::{
        Name, Version, artists, first_artist, fold, guests, is_live_album, loose_title, name,
        names_no_song, own_words, plain_title,
    },
    lyrics::normalize::{casefold, reduce},
};

/// Most texts [`SongIndex::wanted_more`] names: one request.
const MORE_TEXTS: usize = 25;

/// Two lengths this close, in seconds, are of one recording when the names
/// agree too.
const SAME_LENGTH: u32 = 2;

/// How far a remaster's length is from the song's at most: a fade that ends a
/// little sooner or later.
const REMASTER_LENGTH: u32 = 5;

/// What the index keeps of a song.
#[derive(Debug, Clone)]
struct Entry {
    id: String,
    title: String,
    /// Folded, to choose between copies of one song.
    album: String,
    on_live_album: bool,
    name: Name,
    artists: Vec<String>,
    guests: Vec<String>,
    version: Version,
    recording: Option<String>,
    /// Seconds; 0 when the server doesn't know.
    length: u32,
    file_missing: bool,
}

/// The songs a listen can be matched to.
#[derive(Debug, Clone, Default)]
pub struct SongIndex {
    songs: Vec<Entry>,
    held: HashSet<String>,
    by_recording: HashMap<String, Vec<usize>>,
    by_name: HashMap<Name, Vec<usize>>,
    by_loose_title: HashMap<String, Vec<usize>>,
    by_artist: HashMap<String, Vec<usize>>,
    /// What the server was asked for already, so a song it lacks is asked
    /// after once.
    asked_recordings: HashSet<String>,
    asked_texts: HashSet<String>,
}

/// A listen's words, each folded once for all the steps that compare them, and
/// only when one does: most listens the library lacks are done with after two
/// lookups.
struct Said<'a> {
    listen: &'a ListenText,
    sent: Option<String>,
    guess: Option<String>,
    loose_title: String,
    album: OnceCell<Option<String>>,
    version: OnceCell<Version>,
    on_live_album: OnceCell<bool>,
    names_a_part: OnceCell<bool>,
}

impl<'a> Said<'a> {
    fn new(listen: &'a ListenText) -> Self {
        Self {
            listen,
            sent: listen.recording_mbid.as_deref().and_then(recording_key),
            guess: listen.guessed_mbid.as_deref().and_then(recording_key),
            loose_title: loose_title(&listen.title),
            album: OnceCell::new(),
            version: OnceCell::new(),
            on_live_album: OnceCell::new(),
            names_a_part: OnceCell::new(),
        }
    }

    fn album(&self) -> Option<&str> {
        let album = || (self.listen.album.as_deref().map(fold)).filter(|album| !album.is_empty());
        self.album.get_or_init(album).as_deref()
    }

    /// An "Untitled" or an "Intro": the title alone names no song.
    fn names_no_song(&self) -> bool {
        names_no_song(&self.loose_title)
    }

    fn version(&self) -> &Version {
        (self.version).get_or_init(|| Version::of(&self.listen.title))
    }

    /// Whether the listen can't have been of `song`.
    fn rules_out(&self, song: &Entry) -> bool {
        !lengths_agree(self.listen.length.unwrap_or(0), song.length)
            || self.version().contradicts(&song.version)
            || self.is_of_another(song)
    }

    /// Whether `song` is another recording of that name: the listen is of
    /// another album, and its name is not enough then. A length the same to the
    /// second still says that it is the one.
    fn is_of_another(&self, song: &Entry) -> bool {
        if self.is_on_album_like(song) {
            return false;
        }
        let (id, another_album) = (song.recording.as_ref(), self.is_on_another_album(song));
        let is_known_as = |said: &Option<String>| said.is_some() && said.as_ref() == id;
        let is_guessed = is_known_as(&self.guess);
        let names_a_part = || *(self.names_a_part).get_or_init(|| names_a_part(&self.listen.title));
        if names_a_part() {
            let has_other_id = id.is_some() && (self.sent.is_some() || self.guess.is_some());
            return !is_guessed && (has_other_id || another_album && !self.is_as_long_as(song));
        }
        if !another_album {
            return false;
        }
        let off_by = (self.listen.length)
            .filter(|_| song.length > 0)
            .map(|length| length.abs_diff(song.length));
        let has_other_id = id.is_some() && self.sent.is_some() && !is_known_as(&self.sent);
        if has_other_id && off_by.is_some_and(|off_by| off_by > REMASTER_LENGTH) {
            return true;
        }
        self.is_of_another_concert(song, is_guessed) && !self.is_as_long_as(song)
    }

    /// Whether one of the two is of a concert the other is not of, going by the
    /// albums. A guess names the studio song for a live take, and between two
    /// live ones it can tell.
    fn is_of_another_concert(&self, song: &Entry, is_guessed: bool) -> bool {
        let version = self.version();
        let live = *(self.on_live_album)
            .get_or_init(|| self.listen.album.as_deref().is_some_and(is_live_album));
        if version.is_named() {
            // "(Live at the Pier)": the titles were compared.
            return false;
        }
        match (live, song.on_live_album) {
            (true, true) => !is_guessed,
            (true, false) | (false, true) => !version.is_live(),
            (false, false) => false,
        }
    }

    fn is_on_another_album(&self, song: &Entry) -> bool {
        self.album().is_some() && !song.album.is_empty() && !self.is_on_album_like(song)
    }

    fn is_on_album_of(&self, song: &Entry) -> bool {
        self.album() == Some(&*song.album)
    }

    /// Past what one of the two adds to the album's name: "(Deluxe)", "Music
    /// From the Motion Picture".
    fn is_on_album_like(&self, song: &Entry) -> bool {
        let starts = |long: &str, short: &str| {
            long.strip_prefix(short)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        };
        self.album().is_some_and(|album| {
            !song.album.is_empty() && (starts(album, &song.album) || starts(&song.album, album))
        })
    }

    fn is_as_long_as(&self, song: &Entry) -> bool {
        self.listen
            .length
            .is_some_and(|length| song.length > 0 && length.abs_diff(song.length) <= SAME_LENGTH)
    }

    fn is_written_as(&self, song: &Entry) -> bool {
        casefold(&self.listen.title) == casefold(&song.title)
    }

    /// Whether only the length could tell that `song` is the one, and there is
    /// none: the listen is of another album.
    fn is_from_elsewhere(&self, song: &Entry) -> bool {
        let lengths_known = self.listen.length.is_some() && song.length > 0;
        self.album().is_some() && !self.is_on_album_like(song) && !lengths_known
    }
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
            let recording = kept.recording_mbid.as_deref().and_then(recording_key);
            if let Some(recording) = recording.clone() {
                self.by_recording.entry(recording).or_default().push(at);
            }
            let artists = artists(&song.artist);
            for artist in &artists {
                self.by_artist.entry(artist.clone()).or_default().push(at);
            }
            self.by_loose_title
                .entry(loose_title(&song.title))
                .or_default()
                .push(at);
            self.by_name.entry(name.clone()).or_default().push(at);
            self.songs.push(Entry {
                id: song.id.clone(),
                title: song.title.clone(),
                album: fold(&song.album),
                on_live_album: is_live_album(&song.album),
                name,
                artists,
                guests: guests(&song.title),
                version: Version::of(&song.title),
                recording,
                length: song.duration,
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
        let said = Said::new(listen);
        let found = self
            .sent(&said)
            .or_else(|| self.named(&said))
            .or_else(|| self.guessed(&said))
            .or_else(|| self.loosely_named(&said))
            .or_else(|| self.nearly_named(&said))?;
        Some(&self.songs[found].id)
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
            .filter_map(|listen| {
                let sent = listen.recording_mbid.as_deref().and_then(recording_key);
                sent.or_else(|| recording_key(listen.guessed_mbid.as_deref()?))
            })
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

    /// Other words for the listens [`Self::wanted_texts`] searches for, where
    /// the library may write the name another way: whose mix it is without the
    /// title, or the title with the album for the artist. One request's worth,
    /// the most promising first; what is left out is named by a later call.
    pub fn wanted_more<'a>(
        &self,
        listens: impl IntoIterator<Item = &'a ListenText>,
    ) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut wanted: Vec<(u8, String)> = listens
            .into_iter()
            .filter_map(|listen| Some((other_words(listen)?, listen)))
            .filter(|((_, words), _)| !self.asked_texts.contains(words))
            .filter(|(_, listen)| self.find(listen).is_none())
            .map(|(wanted, _)| wanted)
            .filter(|(_, words)| seen.insert(words.clone()))
            .collect();
        wanted.sort_by_key(|(rank, _)| *rank);
        wanted.truncate(MORE_TEXTS);
        wanted.into_iter().map(|(_, words)| words).collect()
    }

    /// The server answered for these recording ids.
    pub fn asked_recordings(&mut self, ids: impl IntoIterator<Item = String>) {
        self.asked_recordings.extend(ids);
    }

    /// The server answered for these texts.
    pub fn asked_texts(&mut self, texts: impl IntoIterator<Item = String>) {
        self.asked_texts.extend(texts);
    }

    /// Leave of `texts` those the server was not asked for yet, each once.
    pub fn retain_unasked(&self, texts: &mut Vec<String>) {
        let mut seen = HashSet::new();
        texts.retain(|text| !self.asked_texts.contains(text) && seen.insert(text.clone()));
    }

    /// Ask again for what the server lacked: the library changed.
    pub fn forget_misses(&mut self) {
        self.asked_recordings.clear();
        self.asked_texts.clear();
    }

    /// By the id the listen's player sent, from the file it played.
    fn sent(&self, said: &Said<'_>) -> Option<usize> {
        self.best(self.by_recording.get(said.sent.as_ref()?)?, said)
    }

    /// By the listen's own artist and title.
    fn named(&self, said: &Said<'_>) -> Option<usize> {
        let named = name(&said.listen.artist, &said.listen.title);
        self.only_one(self.by_name.get(&named)?.clone(), said)
    }

    /// By the recording others took the listen for.
    fn guessed(&self, said: &Said<'_>) -> Option<usize> {
        let mut fits = self.by_recording.get(said.guess.as_ref()?)?.clone();
        fits.retain(|&at| !said.rules_out(&self.songs[at]));
        self.best(&fits, said)
    }

    /// By the title and one artist of the listen's.
    fn loosely_named(&self, said: &Said<'_>) -> Option<usize> {
        let titled = self.by_loose_title.get(&said.loose_title)?;
        let credit = fold(&said.listen.artist);
        let credited = artists(&said.listen.artist);
        let with = [credited.clone(), guests(&said.listen.title)].concat();
        let mut fits = titled.clone();
        fits.retain(|&at| {
            let song = &self.songs[at];
            let on_album = said.is_on_album_like(song);
            let shares_artist = song.artists.iter().any(|artist| credited.contains(artist))
                // "Sample" and "MC SAMPLE", with the same album to say so.
                || on_album && share_a_word(&song.name.0, &credit);
            shares_artist
                && !said.is_from_elsewhere(song)
                && (on_album || !are_strangers(&with, &[&song.artists[..], &song.guests].concat()))
        });
        self.only_one(fits, said)
    }

    /// By a title that is the start of the other one, for a song of the same
    /// artist, version and length: "Day/Night Song" and "Day Night".
    fn nearly_named(&self, said: &Said<'_>) -> Option<usize> {
        said.listen.length?;
        let mut fits: Vec<usize> = artists(&said.listen.artist)
            .iter()
            .filter_map(|artist| self.by_artist.get(artist))
            .flatten()
            .copied()
            .filter(|&at| {
                let song = &self.songs[at];
                said.is_as_long_as(song) && goes_on(&said.listen.title, &song.title)
            })
            .collect();
        fits.sort_unstable();
        fits.dedup();
        self.only_one(fits, said)
    }

    /// The song `fits` are copies of. Where they are several songs, the album,
    /// the length and then the very spelling have to tell.
    fn only_one(&self, mut fits: Vec<usize>, said: &Said<'_>) -> Option<usize> {
        fits.retain(|&at| !said.rules_out(&self.songs[at]));
        if said.names_no_song() {
            fits.retain(|&at| {
                let song = &self.songs[at];
                let length_known = said.listen.length.is_some() && song.length > 0;
                said.is_on_album_of(song) && (!length_known || said.is_as_long_as(song))
            });
        }
        let tells: [&dyn Fn(&Entry) -> bool; 3] = [
            &|song| said.is_on_album_of(song),
            &|song| said.is_as_long_as(song),
            &|song| said.is_written_as(song),
        ];
        for tell in tells {
            if self.are_one_song(&fits, said) {
                break;
            }
            let told: Vec<_> = (fits.iter().copied())
                .filter(|&at| tell(&self.songs[at]))
                .collect();
            if !told.is_empty() {
                fits = told;
            }
        }
        (self.are_one_song(&fits, said))
            .then(|| self.best(&fits, said))
            .flatten()
    }

    fn are_one_song(&self, songs: &[usize], said: &Said<'_>) -> bool {
        songs.iter().enumerate().all(|(n, &a)| {
            songs[..n].iter().all(|&b| {
                let (a, b) = (&self.songs[a], &self.songs[b]);
                let names_agree = a.name == b.name && lengths_agree(a.length, b.length);
                let as_long = a.length > 0 && a.length.abs_diff(b.length) <= SAME_LENGTH;
                a.recording.is_some() && a.recording == b.recording
                    || !said.names_no_song() && (names_agree || as_long)
            })
        })
    }

    /// Of several copies of a song: one that can be played, then the one from
    /// the listen's album, of its length, written as it is, then the first.
    fn best(&self, candidates: &[usize], said: &Said<'_>) -> Option<usize> {
        candidates.iter().copied().max_by_key(|&at| {
            let song = &self.songs[at];
            (
                !song.file_missing,
                said.is_on_album_of(song),
                said.is_as_long_as(song),
                said.is_written_as(song),
                Reverse(at),
            )
        })
    }
}

fn recording_key(id: &str) -> Option<String> {
    let id = id.trim();
    (!id.is_empty()).then(|| id.to_ascii_lowercase())
}

/// Whether two lengths can be of one recording. Players and tags are a few
/// seconds apart at times; 0 is unknown.
fn lengths_agree(a: u32, b: u32) -> bool {
    a == 0 || b == 0 || a.abs_diff(b) <= (a.max(b) / 20).max(10)
}

/// Whether two folded artist credits have a word in common that says something.
fn share_a_word(a: &str, b: &str) -> bool {
    a.split(' ')
        .filter(|word| word.chars().count() > 2 && !matches!(*word, "the" | "and" | "feat"))
        .any(|word| b.split(' ').any(|other| other == word))
}

/// Whether each names an artist the other doesn't: the same title with another
/// guest is another recording. The whole credit comes first in both.
fn are_strangers(a: &[String], b: &[String]) -> bool {
    let lacks = |a: &[String], b: &[String]| {
        let single = if a.len() > 1 { &a[1..] } else { a };
        single.iter().any(|artist| !b.contains(artist))
    };
    lacks(a, b) && lacks(b, a)
}

/// Whether one title is the other and a few words more, with the same notes in
/// brackets. One word more or less says little beside a title of one word, and
/// a number more is the next part of a work.
fn goes_on(a: &str, b: &str) -> bool {
    let ((a, a_notes), (b, b_notes)) = (own_words(a), own_words(b));
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    a_notes == b_notes
        && short.len() > 1
        && long.starts_with(&short)
        && !long[short.len()..]
            .iter()
            .any(|word| word.contains(char::is_numeric) || word.chars().all(|c| "ivx".contains(c)))
}

/// What to search the server's songs for: every word has to be in the song's
/// title, artist or album, so guests and "Remastered 2011" are left out, and
/// "and" too: the library may write `&`, which no search finds by "and".
fn search_words(listen: &ListenText) -> String {
    words_of(&[&plain_title(&listen.title), &first_artist(&listen.artist)])
}

/// What the names of an album and its artist, or of an artist alone, are
/// compared by.
pub(crate) fn name_key(name: &str) -> String {
    fold(name)
}

/// What to search the server's songs for to find those of an artist, or of
/// their `album`.
pub(crate) fn words_for(artist: &str, album: Option<&str>) -> String {
    words_of(&[album.unwrap_or_default(), artist])
}

/// Another way to search for `listen`, and how promising it is, 0 the most.
fn other_words(listen: &ListenText) -> Option<(u8, String)> {
    let artist = first_artist(&listen.artist);
    if let Some(version) = Version::of(&listen.title).search_words() {
        return Some((0, words_of(&[&version, &artist])));
    }
    let album = listen.album.as_deref()?;
    let one_artist = artist == listen.artist.to_lowercase();
    let words = words_of(&[&plain_title(&listen.title), album]);
    (!words.is_empty()).then_some((if one_artist { 2 } else { 1 }, words))
}

fn words_of(texts: &[&str]) -> String {
    let words: Vec<_> = texts.iter().map(|text| reduce(text)).collect();
    words
        .iter()
        .flat_map(|text| text.split_whitespace())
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

    fn long(length: u32, mut song: HistorySong) -> HistorySong {
        song.song.duration = length;
        song
    }

    fn listen(artist: &str, title: &str) -> ListenText {
        ListenText {
            title: title.to_owned(),
            artist: artist.to_owned(),
            ..ListenText::default()
        }
    }

    fn on(album: &str, listen: ListenText) -> ListenText {
        ListenText {
            album: Some(album.to_owned()),
            ..listen
        }
    }

    fn lasting(length: u32, listen: ListenText) -> ListenText {
        ListenText {
            length: Some(length),
            ..listen
        }
    }

    fn taken_for(mbid: &str, listen: ListenText) -> ListenText {
        ListenText {
            guessed_mbid: Some(mbid.to_owned()),
            ..listen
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

    /// What Last.fm or ListenBrainz made of a listen comes after its words.
    #[test]
    fn the_listens_own_name_wins_over_a_guess() {
        let index = SongIndex::new(&[
            song("plain", "The Examples", "Night Bus", "One", Some("rec-1")),
            song("live", "The Examples", "Night Bus (Live)", "Two", None),
            song("other", "The Examples", "Nachtbus", "Three", Some("rec-3")),
        ]);
        let live = taken_for("rec-1", listen("The Examples", "Night Bus (Live)"));
        assert_eq!(index.find(&live), Some("live"));
        let translated = taken_for("REC-3", listen("The Examples", "Night Coach"));
        assert_eq!(index.find(&translated), Some("other"));
        let both = taken_for("rec-3", listen("The Examples", "Night Bus"));
        assert_eq!(index.find(&both), Some("plain"));
    }

    #[test]
    fn a_guess_at_another_version_or_length_is_refused() {
        let index = SongIndex::new(&[
            long(200, song("plain", "A", "Night Bus", "One", Some("rec-1"))),
            long(
                300,
                song("mix", "A", "Tide (North Mix)", "Two", Some("rec-2")),
            ),
        ]);
        let found = |mbid, l| index.find(&taken_for(mbid, l)).map(str::to_owned);
        for title in ["The Night Bus (Live)", "The Night Bus - Demo"] {
            assert_eq!(found("rec-1", listen("A", title)), None, "{title}");
        }
        assert_eq!(found("rec-2", listen("A", "Tides")), None);
        assert_eq!(found("rec-2", listen("A", "Tides (South Mix)")), None);
        assert!(found("rec-2", listen("A", "Tides (North Remix)")).is_some());
        let plain = |length| found("rec-1", lasting(length, listen("A", "The Night Bus")));
        assert_eq!(plain(189), None);
        assert!(plain(190).is_some() && plain(210).is_some());
        assert_eq!(plain(211), None);
    }

    #[test]
    fn a_long_song_may_be_off_by_a_twentieth_and_a_short_one_by_ten_seconds() {
        let index = SongIndex::new(&[
            long(1000, song("s1", "A", "Long Tide", "One", None)),
            long(60, song("s2", "A", "Short Tide", "One", None)),
        ]);
        let found = |title, length| index.find(&lasting(length, listen("A", title)));
        assert_eq!(found("Long Tide", 950), Some("s1"));
        assert_eq!(found("Long Tide", 949), None);
        assert_eq!(found("Short Tide", 70), Some("s2"));
        assert_eq!(found("Short Tide", 71), None);
    }

    #[test]
    fn accents_do_not_count() {
        let index = SongIndex::new(&[song("s1", "Söngvar Þór", "Ný Bræði", "One", None)]);
        for (artist, title) in [
            ("Songvar Thor", "Ny Braedi"),
            ("SÖNGVAR ÞÓR", "NÝ BRÆÐI"),
            ("So\u{308}ngvar Þo\u{301}r", "Ny\u{301} Bræði"),
        ] {
            assert_eq!(index.find(&listen(artist, title)), Some("s1"), "{title}");
        }
    }

    #[test]
    fn one_artist_in_common_is_enough_while_nothing_speaks_against_it() {
        let index = SongIndex::new(&[
            long(263, song("s1", "The Examples", "Four1", "Red Box", None)),
            long(
                322,
                song("s2", "ILoveTea", "Monday feat. Duck", "Tea", None),
            ),
        ]);
        let found = |l| index.find(&l).map(str::to_owned);
        let joint = || listen("The Examples & Mike Sample", "Four1");
        assert!(found(joint()).is_some());
        assert!(found(on("Red Box", joint())).is_some());
        assert!(found(on("Red Box (Deluxe)", joint())).is_some());
        assert!(found(lasting(262, on("Blue Box", joint()))).is_some());
        assert_eq!(
            found(on("Blue Box", joint())),
            None,
            "another album, and no length to say it is the same recording"
        );
        assert_eq!(found(lasting(200, joint())), None);
        for credit in ["I LOVE TEA/Duck", "Duck, I Love Tea", "I Love Tea x Duck"] {
            assert!(found(listen(credit, "Monday")).is_some(), "{credit}");
        }
        assert_eq!(
            found(lasting(
                322,
                listen("I Love Tea", "Monday (feat. Somebody Else)")
            )),
            None,
            "another guest"
        );
        assert_eq!(found(listen("Mike Sample", "Four1")), None);
    }

    #[test]
    fn an_artist_by_half_the_name_needs_the_album() {
        let index = SongIndex::new(&[song("s1", "MC SAMPLE", "Cells", "Born", None)]);
        let sample = || listen("Sample", "Cells");
        assert_eq!(index.find(&on("Born", sample())), Some("s1"));
        assert_eq!(index.find(&sample()), None);
        assert_eq!(index.find(&on("Born", listen("The Other", "Cells"))), None);
    }

    #[test]
    fn a_title_that_goes_on_needs_the_length_and_the_same_notes() {
        let index = SongIndex::new(&[
            long(
                100,
                song("mix", "A", "Day Night (Harbour mix)", "One", None),
            ),
            long(292, song("plain", "A", "Day/Night Song", "Two", None)),
            long(200, song("word", "A", "Phoenix Roller", "Two", None)),
            long(150, song("part", "A", "Long Way Down 2", "Two", None)),
            long(170, song("note", "A", "So Near Now (Onward)", "Two", None)),
        ]);
        let found = |title, length| {
            let l = lasting(length, listen("A", title));
            index.find(&l).map(str::to_owned)
        };
        let mix = "Day/Night Song (Harbour Mix)";
        assert_eq!(found(mix, 100).as_deref(), Some("mix"));
        assert_eq!(found(mix, 105), None);
        assert_eq!(index.find(&listen("A", mix)), None, "no length");
        assert_eq!(found("Phoenix", 200), None, "one word is too little");
        assert_eq!(found("Long Way Down", 150), None, "the next part");
        assert_eq!(found("So Near", 170), None, "a note of its own");
    }

    #[test]
    fn of_two_songs_that_fit_equally_none_is_taken() {
        let index = SongIndex::new(&[
            long(240, song("studio", "A", "Tide", "One", Some("r1"))),
            long(300, song("later", "A", "Tide", "Two", Some("r2"))),
        ]);
        let found = |l| index.find(&l).map(str::to_owned);
        assert_eq!(found(listen("A", "Tide")), None);
        let tide = || listen("A", "Tide");
        assert_eq!(found(on("Two", tide())).as_deref(), Some("later"));
        assert_eq!(found(lasting(299, tide())).as_deref(), Some("later"));
        assert_eq!(found(taken_for("r2", tide())).as_deref(), Some("later"));

        // Lengths apart, yet a listen's can be of either.
        let index = SongIndex::new(&[
            long(200, song("studio", "A", "Tide", "One", None)),
            long(211, song("later", "A", "Tide", "Two", None)),
        ]);
        let found = |l| index.find(&l).map(str::to_owned);
        assert_eq!(found(lasting(205, tide())), None);
        assert_eq!(found(lasting(210, tide())).as_deref(), Some("later"));
        assert_eq!(
            found(on("Two", lasting(205, tide()))).as_deref(),
            Some("later")
        );
    }

    #[test]
    fn names_that_fold_alike_go_by_how_they_are_written() {
        let index = SongIndex::new(&[
            long(199, song("asks", "A", "In the Rain?", "Wall", None)),
            long(257, song("says", "A", "In the Rain", "Wall", None)),
        ]);
        let found = |title| index.find(&on("Wall", listen("A", title)));
        assert_eq!(found("In the Rain"), Some("says"));
        assert_eq!(found("in the rain?"), Some("asks"));
    }

    #[test]
    fn a_title_that_names_no_song_goes_by_album_and_length() {
        let index = SongIndex::new(&[
            long(61, song("short", "A", "[untitled]", "One", None)),
            long(64, song("longer", "A", "[untitled]", "One", None)),
            long(30, song("intro", "A", "Intro", "Two", None)),
        ]);
        let untitled = || listen("A", "Untitled");
        let found = |l| index.find(&l).map(str::to_owned);
        assert_eq!(found(untitled()), None);
        assert_eq!(found(on("One", untitled())), None);
        assert_eq!(found(lasting(61, untitled())), None, "of any album");
        let whole = lasting(65, on("One", untitled()));
        assert_eq!(found(whole).as_deref(), Some("longer"));
        assert_eq!(
            found(on("Two", listen("A", "Intro"))).as_deref(),
            Some("intro")
        );
        assert_eq!(found(on("Three", listen("A", "Intro"))), None);
        assert_eq!(found(lasting(35, on("Two", listen("A", "Intro")))), None);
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

    /// A listen without an id of its own is asked after by the guess.
    #[test]
    fn a_guess_is_looked_up_like_an_id_and_a_refused_one_by_name() {
        let live = [taken_for("r1", listen("A", "Tide (Live)"))];
        let mut index = SongIndex::default();
        assert_eq!(index.wanted_recordings(&live), ["r1"]);
        index.extend(&[song("plain", "A", "Tide", "One", Some("r1"))]);
        assert!(index.wanted_recordings(&live).is_empty());
        assert_eq!(index.wanted_texts(&live), ["tide live a"]);
    }

    /// Streaming services write "Tide - Remastered 2011". A search wants every
    /// word of it in the library's own title, where those two seldom are.
    #[test]
    fn a_remaster_is_searched_for_by_the_songs_own_title() {
        let titles = [
            ("Tide - Remastered 2011", "tide a", "tide box"),
            ("Ebb (2009 Remaster) [feat. C]", "ebb a", "ebb box"),
            ("Flow (Album Version)", "flow a", "flow box"),
            // Another recording keeps its note.
            ("Surf (Live)", "surf live a", "surf live box"),
            ("Foam - Part 2", "foam part 2 a", "foam part 2 box"),
        ];
        for (title, by_artist, by_album) in titles {
            let listens = [on("Box", listen("A", title))];
            let index = SongIndex::default();
            assert_eq!(index.wanted_texts(&listens), [by_artist], "{title}");
            assert_eq!(index.wanted_more(&listens), [by_album], "{title}");
        }
    }

    #[test]
    fn other_words_are_a_versions_own_name_or_the_album() {
        let mut index = SongIndex::new(&[song("s1", "A", "Known", "One", None)]);
        let listens = [
            on("Born", listen("B", "Cells")),
            on("Red Box", listen("B & C", "Four1")),
            on("Box", listen("The Bs", "Day/Night Song (Harbour Mix)")),
            on("Box", listen("B", "Tide (Live)")),
            on("One", listen("A", "Known")),
            listen("B", "No Album"),
        ];
        let more = index.wanted_more(&listens);
        assert_eq!(
            more,
            [
                "harbour the bs",
                "four1 red box",
                "cells born",
                "tide live box"
            ]
        );
        index.asked_texts(more);
        assert!(index.wanted_more(&listens).is_empty());

        let many: Vec<_> = (0..60)
            .map(|n| on("Box", listen("B", &format!("Song {n}"))))
            .collect();
        let first = index.wanted_more(&many);
        assert_eq!(first.len(), 25, "one request");
        index.asked_texts(first);
        assert_eq!(index.wanted_more(&many)[0], "song 25 box", "then the next");
    }

    /// "I. Allegro" is on many albums of one composer, a "Main Title" on every
    /// score of one: the same name alone says nothing there.
    #[test]
    fn a_title_many_works_have_is_no_song_of_another_album() {
        let index = SongIndex::new(&[
            long(
                500,
                song(
                    "k550",
                    "Mozart",
                    "I. Allegro",
                    "Symphony No. 40",
                    Some("m1"),
                ),
            ),
            long(
                320,
                song("sw", "Composer", "Main Title", "Far Stars", Some("f1")),
            ),
            song("untagged", "Salieri", "II. Andante con moto", "One", None),
        ]);
        let found = |l| index.find(&l).map(str::to_owned);
        let allegro = || listen("Mozart", "I. Allegro");
        let sonata = || on("Piano Sonata No. 5", allegro());
        let by_player = |mbid: &str, l: ListenText| ListenText {
            recording_mbid: Some(mbid.to_owned()),
            ..l
        };
        assert_eq!(found(sonata()), None, "an import without a length");
        assert_eq!(found(lasting(490, sonata())), None);
        assert_eq!(found(by_player("m2", lasting(490, sonata()))), None);
        assert_eq!(found(by_player("m2", lasting(500, sonata()))), None);
        assert_eq!(found(taken_for("m2", allegro())), None, "no album said");
        let score = by_player("f2", on("Sharks", listen("Composer", "Main Title")));
        assert_eq!(found(score), None);
        assert_eq!(
            found(on("Two", listen("Salieri", "II. Andante con moto"))),
            None
        );

        // Its own album, its id or its very length say that it is the one.
        assert!(found(allegro()).is_some());
        assert!(found(on("Symphony No. 40 (Deluxe)", allegro())).is_some());
        assert!(found(by_player("m2", on("Symphony No. 40", allegro()))).is_some());
        assert!(found(taken_for("M1", on("Best of Mozart", allegro()))).is_some());
        assert!(found(lasting(501, on("Best of Mozart", allegro()))).is_some());
    }

    /// An album says "live" where its titles don't.
    #[test]
    fn a_song_of_a_live_album_is_not_the_studio_one() {
        let studio = SongIndex::new(&[long(240, song("s", "A", "Tide", "Debut", Some("r1")))]);
        let live = SongIndex::new(&[long(
            240,
            song("l", "A", "Tide", "Live at the Pier", Some("r2")),
        )]);
        let tide = || listen("A", "Tide");
        for album in [
            "Live at the Pier",
            "Pier (Live)",
            "A Live",
            "MTV Unplugged",
            "Ao Vivo em Lisboa",
            "Live 1975",
        ] {
            assert_eq!(studio.find(&on(album, tide())), None, "{album}");
            assert_eq!(studio.find(&lasting(245, on(album, tide()))), None);
            // ListenBrainz takes it for the studio song all the same.
            assert_eq!(studio.find(&taken_for("r1", on(album, tide()))), None);
            assert_eq!(studio.find(&lasting(241, on(album, tide()))), Some("s"));
        }
        for album in ["Debut", "Best Of", "Live at the Mill"] {
            assert_eq!(live.find(&on(album, tide())), None, "{album}");
        }
        assert_eq!(live.find(&on("Live at the Pier", tide())), Some("l"));
        assert_eq!(live.find(&tide()), Some("l"), "nothing speaks against it");
        let mill = || on("Live at the Mill", tide());
        assert_eq!(live.find(&taken_for("r2", mill())), Some("l"));

        // A title that says so itself is a live take on any album.
        let noted = SongIndex::new(&[song("n", "A", "Tide (Live)", "Live at the Pier", None)]);
        let noted = |album| noted.find(&on(album, listen("A", "Tide (Live)"))).is_some();
        assert!(noted("Best Of") && !noted("Live at the Mill"));
    }

    /// The other side: most listens are of another album than the library's
    /// copy, or come without a length, and are of that song all the same.
    #[test]
    fn an_ordinary_song_is_found_from_any_album() {
        let index = SongIndex::new(&[long(240, song("s", "A", "Tide", "Debut", Some("r1")))]);
        for album in [
            "Best Of",
            "Now That's Music 12",
            "Live Through This",
            "Where We Live",
            "Long Live",
            "Liveliness",
            "The Remixes and Covers",
        ] {
            let tide = || on(album, listen("A", "Tide"));
            let found = |l| index.find(&l).is_some();
            assert!(found(tide()), "{album}, an import");
            assert!(found(taken_for("r9", tide())), "{album}, a wrong guess");
            assert!(found(lasting(252, tide())), "{album}, a longer fade");
            let by_player = |length| ListenText {
                recording_mbid: Some("r2".to_owned()),
                length,
                ..tide()
            };
            assert!(found(by_player(None)), "{album}, by another id");
            assert!(found(by_player(Some(245))), "{album}, a remaster");
            assert!(!found(by_player(Some(246))), "{album}, another recording");
        }
        let own = ListenText {
            recording_mbid: Some("r2".to_owned()),
            length: Some(250),
            ..on("Debut (2009 Remaster)", listen("A", "Tide"))
        };
        assert!(index.find(&own).is_some(), "its own album, tagged anew");
    }

    #[test]
    fn another_key_is_another_piece() {
        let index = SongIndex::new(&[
            song("c", "Pianist", "Prelude in C minor", "P", None),
            song("e", "Pianist", "Prelude in E major", "P", None),
            song("f", "Pianist", "Prelude in F-sharp minor", "P", None),
        ]);
        let found = |title| index.find(&on("P", listen("Pianist", title)));
        assert_eq!(found("Prelude in C minor"), Some("c"));
        for title in [
            "Prelude in C# minor",
            "Prelude in C♯ minor",
            "Prelude in E♭ major",
        ] {
            assert_eq!(found(title), None, "{title}");
        }
        assert_eq!(found("Prelude in F♯ minor"), Some("f"));
        assert_eq!(found("Prelude in F# minor"), Some("f"));
    }

    /// A guess names the plain song for a live take in any language.
    #[test]
    fn live_is_understood_in_other_languages() {
        let index = SongIndex::new(&[long(200, song("s", "B", "Cais", "Um", Some("g1")))]);
        let found = |title| index.find(&taken_for("g1", listen("B", title)));
        for title in [
            "Cais (Ao Vivo)",
            "Cais (Ao Vivo no Rio)",
            "Cais - En Vivo",
            "Cais [En Directo]",
            "Cais (En Concert)",
            "Cais (Dal Vivo)",
            "海 (ライブ)",
            "海 (ライブバージョン)",
            "Море (концертная версия)",
        ] {
            assert_eq!(found(title), None, "{title}");
        }
        for title in ["Quay", "海", "Vivo", "Quay (Alive)"] {
            assert_eq!(found(title), Some("s"), "{title}");
        }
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
