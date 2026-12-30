//! What a log says about one of its plays: how often its song was played, when
//! first, and when last before it. The History view's cover pane shows it.

use chrono::Datelike;

use crate::types::history::{Day, EARLIEST_PLAY, Play, PlayTrack, local};

/// How many of the plays before it a play names.
const BEFORE: usize = 3;

/// One play among the log's others of the same song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayFacts {
    /// Every play of the song in the log, this one too.
    pub plays: usize,
    /// When the oldest was, in unix seconds.
    pub first: i64,
    /// The last ones before this, the latest first.
    pub before: Vec<i64>,
}

/// What `plays` (newest first) say about the one at `index`. Plays from before
/// [`EARLIEST_PLAY`] have no real date and are left out, as in the view.
pub fn play_facts(plays: &[Play], index: usize) -> Option<PlayFacts> {
    let this = plays.get(index)?;
    let mut facts = PlayFacts {
        plays: 0,
        first: this.at,
        before: Vec::with_capacity(BEFORE),
    };
    for (place, play) in plays.iter().enumerate() {
        if play.at < EARLIEST_PLAY {
            break;
        }
        if !same_song(&play.track, &this.track) {
            continue;
        }
        facts.plays += 1;
        facts.first = play.at;
        if place > index && facts.before.len() < BEFORE {
            facts.before.push(play.at);
        }
    }
    Some(facts)
}

/// A listen the library lacks has no id: its title and artist name the song.
fn same_song(a: &PlayTrack, b: &PlayTrack) -> bool {
    match (a, b) {
        (PlayTrack::Library(a), PlayTrack::Library(b)) => a == b,
        (PlayTrack::Unmatched(a), PlayTrack::Unmatched(b)) => {
            a.title == b.title && a.artist == b.artist
        }
        (PlayTrack::Library(_), PlayTrack::Unmatched(_))
        | (PlayTrack::Unmatched(_), PlayTrack::Library(_)) => false,
    }
}

/// A play's day and clock time, short: "Yesterday 15:55", "Dec 18 12:00", and
/// with its year when that is not `today`'s, "Dec 18, 2025 12:00".
pub fn moment_text(at: i64, today: Day) -> String {
    let (Some(time), Some(now)) = (local(at), today.date()) else {
        return String::new();
    };
    let date = time.date_naive();
    let format = match (now - date).num_days() {
        0 => "Today %H:%M",
        1 => "Yesterday %H:%M",
        _ if date.year() == today.year => "%b %-d %H:%M",
        _ => "%b %-d, %Y %H:%M",
    };
    time.format(format).to_string()
}

/// The local date of a play, as the other views' cover panes write theirs:
/// "2026-09-03".
pub fn date_text(at: i64) -> String {
    local(at).map_or_else(String::new, |time| time.format("%Y-%m-%d").to_string())
}

#[cfg(test)]
mod tests {
    use chrono::{Local, NaiveDate};

    use super::*;
    use crate::types::history::{ListenText, PlayId};

    fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
        NaiveDate::from_ymd_opt(year, month, day)
            .and_then(|d| d.and_hms_opt(hour, minute, 0))
            .and_then(|t| t.and_local_timezone(Local).earliest())
            .expect("a real local time")
            .timestamp()
    }

    /// Made-up plays, the newest first, each a minute before the last.
    fn log(songs: &[&str]) -> Vec<Play> {
        songs
            .iter()
            .zip(0..)
            .map(|(song, below)| Play {
                id: PlayId::Server(100 - below),
                at: at(2026, 12, 1, 12, 0) - below * 60,
                track: PlayTrack::Library((*song).to_owned()),
            })
            .collect()
    }

    #[test]
    fn a_play_knows_the_others_of_its_song() {
        let mut log = log(&["a", "b", "a", "a", "b", "a", "a"]);
        let facts = play_facts(&log, 2).expect("a play");
        assert_eq!((facts.plays, facts.first), (5, log[6].at));
        assert_eq!(facts.before, [log[3].at, log[5].at, log[6].at]);
        // Three at the most, and none after the play itself.
        assert_eq!(play_facts(&log, 0).expect("a play").before.len(), 3);
        assert!(play_facts(&log, 6).expect("a play").before.is_empty());
        assert_eq!(play_facts(&log, 7), None);
        // A play from a player without a clock is no first play.
        log[6].at = 0;
        let facts = play_facts(&log, 2).expect("a play");
        assert_eq!((facts.plays, facts.first), (4, log[5].at));
    }

    /// Two listens are one song by title and artist, whatever album they name,
    /// and never a library song's.
    #[test]
    fn listens_without_a_song_count_by_their_words() {
        let mut log = log(&["a", "a", "a", "a"]);
        let words = |title: &str, artist: &str, album: Option<&str>| {
            PlayTrack::Unmatched(ListenText {
                title: title.to_owned(),
                artist: artist.to_owned(),
                album: album.map(str::to_owned),
                ..ListenText::default()
            })
        };
        log[0].track = words("Tea", "Sample Trio", Some("Cups"));
        log[1].track = words("Tea", "Sample Trio", None);
        log[2].track = words("Tea", "The Examples", None);
        let facts = play_facts(&log, 0).expect("a play");
        assert_eq!((facts.plays, facts.first), (2, log[1].at));
    }

    #[test]
    fn a_moment_is_named_from_today() {
        let today = Day::new(2027, 1, 1);
        for (moment, says) in [
            (at(2027, 1, 1, 9, 50), "Today 09:50"),
            (at(2026, 12, 31, 15, 55), "Yesterday 15:55"),
            (at(2026, 12, 18, 12, 0), "Dec 18, 2026 12:00"),
        ] {
            assert_eq!(moment_text(moment, today), says);
        }
        let today = Day::new(2026, 12, 30);
        assert_eq!(moment_text(at(2026, 12, 8, 7, 3), today), "Dec 8 07:03");
        assert_eq!(date_text(at(2026, 9, 3, 23, 59)), "2026-09-03");
    }
}
