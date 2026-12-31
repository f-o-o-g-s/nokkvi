//! A made-up log for tests, and what it adds up to.

use std::{collections::HashMap, sync::Arc};

use chrono::{Local, NaiveDate};

use super::{Period, PlaysInput, Recap, Stats, recap as recap_of, work_out};
use crate::types::{
    history::{Credit, Day, HistorySong, Play, PlayId, PlayTrack},
    song::Song,
};

/// The day the samples are read on.
pub const TODAY: Day = Day::new(2026, 12, 30);

/// Every song of the samples: id, title, artist, album, genre, length.
const SONGS: [(&str, &str, &str, &str, &str, u32); 8] = [
    (
        "s1",
        "Night Bus",
        "The Examples",
        "Demo Tape",
        "Ambient",
        241,
    ),
    (
        "s2",
        "Last Stop",
        "The Examples",
        "Demo Tape",
        "Ambient",
        187,
    ),
    (
        "s3",
        "Green Tea",
        "Sample Trio",
        "Kettle Songs",
        "Jazz",
        324,
    ),
    ("s4", "Steam", "Sample Trio", "Kettle Songs", "Jazz", 198),
    ("s5", "Red Shed", "Placeholder", "Colours", "Techno", 402),
    ("s6", "Blue Fence", "Placeholder", "Colours", "Techno", 365),
    ("s7", "Lorem", "Ipsum Choir", "Dolor", "Choral", 512),
    (
        "s8",
        "Paper Boat",
        "Mock Quartet",
        "Test Pressing",
        "Folk",
        156,
    ),
];

/// `day` at `hour`:`minute` on the local clock, in unix seconds.
pub fn at(day: Day, hour: u32, minute: u32) -> i64 {
    NaiveDate::from_ymd_opt(day.year, day.month, day.day)
        .and_then(|date| date.and_hms_opt(hour, minute, 0))
        .and_then(|time| time.and_local_timezone(Local).earliest())
        .map_or(0, |time| time.timestamp())
}

/// A song none of whose plays came before the log.
pub fn song(id: &str, title: &str, artist: &str, album: &str, seconds: u32) -> HistorySong {
    let song = Song {
        id: id.to_owned(),
        title: title.to_owned(),
        artist: artist.to_owned(),
        artist_id: Some(format!("artist {artist}")),
        album: album.to_owned(),
        album_id: Some(format!("album {album}")),
        duration: seconds,
        ..Song::default()
    };
    HistorySong {
        before_log: Some(0),
        ..HistorySong::new(song, false, None)
    }
}

/// A log of `plays` (when, and a song's id) in any order.
pub fn log_of(
    plays: impl IntoIterator<Item = (i64, String)>,
    songs: Vec<HistorySong>,
) -> PlaysInput {
    let mut plays: Vec<_> = plays.into_iter().collect();
    plays.sort();
    let mut log: Vec<Play> = (plays.into_iter().zip(1..))
        .map(|((at, song), id)| Play {
            id: PlayId::Server(id),
            at,
            track: PlayTrack::Library(song),
        })
        .collect();
    log.reverse();
    PlaysInput {
        plays: Arc::new(log),
        songs: (songs.into_iter())
            .map(|song| (song.song.id.clone(), Arc::new(song)))
            .collect::<HashMap<_, _>>(),
        songs_missing: 0,
    }
}

/// The made-up plays: from the middle of November 2025 on, a few on most days,
/// each month with a favourite of its own, and a song of the last artist only
/// from September 2026 on.
pub fn input() -> PlaysInput {
    let songs = SONGS.map(|(id, title, artist, album, genre, seconds)| {
        let mut song = song(id, title, artist, album, seconds);
        song.genres.push(Credit {
            id: format!("genre {genre}"),
            name: genre.to_owned(),
        });
        song
    });
    let mut plays = Vec::new();
    let mut day = Day::new(2025, 11, 15);
    let mut n = 0_u32;
    while day <= TODAY {
        n += 1;
        // A day without music now and then.
        if n % 23 != 0 {
            for play in 0..1 + n % 5 {
                let favourite = play % 2 == 0;
                let known = if day >= Day::new(2026, 9, 1) { 8 } else { 7 };
                let song = if favourite { day.month } else { n + play } % known;
                let hour = (7 + play * 3 + n % 4) % 24;
                plays.push((at(day, hour, n % 60), format!("s{}", song + 1)));
            }
        }
        day = super::period::plus(day, 1);
    }
    log_of(plays, songs.into())
}

/// 2026 of [`input`].
pub fn stats() -> Stats {
    work_out(&input(), Period::Year(2026), TODAY)
}

/// The recap of the same year.
pub fn recap() -> Recap {
    recap_of(&input(), 2026, TODAY).unwrap_or_default()
}
