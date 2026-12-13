//! What is playing: the one answer for every feature that names the playing
//! item (a key, a verb, a menu entry, MPRIS, the status reply).
//!
//! The scrobbler's tracker (`ScrobbleState::tracked_song_id`) keeps the last
//! queue song through a station on purpose, with its listening time, so a
//! reader that took it for "what plays" named the queue's resting song over
//! a playing station: Find Similar, Copy Track Info, Shift+C and `status`
//! each had to remember the radio check, and six fixes through 2026-12-01
//! were that one omission. [`Nokkvi::playing`] makes the check once.

use nokkvi_data::backend::queue::QueueSongUIViewData;

use crate::{
    Nokkvi,
    state::{ActivePlayback, RadioPlaybackState},
};

/// What plays now: a queue song, a station, or nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Playing<'a> {
    /// The queue's current song, playing, paused or stopped.
    Song(PlayingSong<'a>),
    /// A station, while radio mode is on.
    Station(&'a RadioPlaybackState),
    /// No station, and the queue names no song.
    Nothing,
}

/// The queue's current song: its id and the row that holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlayingSong<'a> {
    pub(crate) song_id: &'a str,
    /// The queue row that plays (the song can be queued twice). `None` until
    /// a tick has named one.
    pub(crate) entry_id: Option<u64>,
}

impl<'a> Playing<'a> {
    /// The queue song, when one plays.
    pub(crate) fn song(self) -> Option<PlayingSong<'a>> {
        match self {
            Self::Song(song) => Some(song),
            Self::Station(_) | Self::Nothing => None,
        }
    }

    /// The queue song's id, when one plays.
    pub(crate) fn song_id(self) -> Option<&'a str> {
        self.song().map(|song| song.song_id)
    }

    /// The station, while one plays.
    pub(crate) fn station(self) -> Option<&'a RadioPlaybackState> {
        match self {
            Self::Station(radio) => Some(radio),
            Self::Song(_) | Self::Nothing => None,
        }
    }
}

impl PlayingSong<'_> {
    /// Where this song sits in `rows` (the queue's rows, or the ones a search
    /// shows): by its row's entry id, and by its song id where no tick has
    /// named a row yet or the rows predate it (a queue just replaced, before
    /// its reload). The one rule for "the playing row": the sort's re-centre
    /// and Shift+C both take it.
    pub(crate) fn position_in<'r>(
        &self,
        rows: impl IntoIterator<Item = &'r QueueSongUIViewData> + Copy,
    ) -> Option<usize> {
        self.entry_id
            .and_then(|entry_id| rows.into_iter().position(|row| row.entry_id == entry_id))
            .or_else(|| rows.into_iter().position(|row| row.id == self.song_id))
    }
}

/// The title and artist of what plays, as the player bar, MPRIS and Discord
/// show them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlayingText<'a> {
    pub(crate) title: &'a str,
    /// Empty where nothing names one (a station's stream without an artist).
    pub(crate) artist: &'a str,
}

impl PlayingText<'_> {
    /// "Artist — Title", or the title alone where there is no artist.
    pub(crate) fn line(&self) -> String {
        if self.artist.is_empty() {
            self.title.to_owned()
        } else {
            format!("{} — {}", self.artist, self.title)
        }
    }
}

impl Nokkvi {
    /// What plays now. Every feature that names the playing item asks this,
    /// never the scrobble tracker, which keeps the last queue song while a
    /// station plays.
    pub(crate) fn playing(&self) -> Playing<'_> {
        match &self.active_playback {
            ActivePlayback::Radio(radio) => Playing::Station(radio),
            ActivePlayback::Queue => self.queue_song().map_or(Playing::Nothing, Playing::Song),
        }
    }

    /// The song the queue rests on, whatever plays: a station included. For
    /// what is about the queue itself (the Queue view's own cover and playing
    /// row, its lyrics); a feature that names the playing item asks
    /// [`Self::playing`].
    pub(crate) fn queue_song(&self) -> Option<PlayingSong<'_>> {
        self.scrobble
            .tracked_song_id
            .as_deref()
            .map(|song_id| PlayingSong {
                song_id,
                entry_id: self.queue_current.entry_id,
            })
    }

    /// [`Self::queue_song`]'s id.
    pub(crate) fn queue_song_id(&self) -> Option<&str> {
        self.queue_song().map(|song| song.song_id)
    }

    /// The queue's row for `song` ([`PlayingSong::position_in`]), for the
    /// fields the tick does not carry: its ids, its star, its cover.
    pub(crate) fn queue_row(&self, song: PlayingSong<'_>) -> Option<&QueueSongUIViewData> {
        song.position_in(&self.library.queue_songs)
            .and_then(|index| self.library.queue_songs.get(index))
    }

    /// The title and artist of what plays: a station's stream names them in
    /// its ICY metadata, the station's name standing in for a stream that
    /// names no track (a blank one is `None`, `set_radio_metadata`); a queue
    /// song's come from the tick, as the player bar shows them.
    pub(crate) fn playing_text(&self) -> PlayingText<'_> {
        match self.playing() {
            Playing::Station(radio) => PlayingText {
                title: radio.icy_title.as_deref().unwrap_or(&radio.station.name),
                artist: radio.icy_artist.as_deref().unwrap_or_default(),
            },
            Playing::Song(_) | Playing::Nothing => PlayingText {
                title: &self.playback.title,
                artist: &self.playback.artist,
            },
        }
    }
}
