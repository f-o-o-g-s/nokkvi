//! A year only ListenBrainz knows, as a recap: its year in music, with the
//! library songs of its most played for their covers.

use std::{collections::HashMap, sync::Arc};

use chrono::{Datelike, NaiveDate};
use tracing::debug;

use super::app_service::AppService;
use crate::{
    services::{
        api::songs::SongsApiService,
        listenbrainz_history::{ListenMatcher, ListensError},
        listenbrainz_stats::{TopEntry, YearInMusic},
    },
    types::{
        history::{Day, HistorySong, ListenText, Play, PlayId, PlayTrack},
        stats::{Bar, Ranked, Recap, Stats},
    },
};

/// How many of the most played songs are looked for in the library.
const LOOKED_FOR: usize = 25;

/// A [`Recap`] and the library songs whose covers it shows, by id.
#[derive(Debug, Clone, Default)]
pub struct ListenedYear {
    pub recap: Recap,
    pub songs: HashMap<String, Arc<HistorySong>>,
}

impl AppService {
    /// The recap of `year` from ListenBrainz; `None` where it has none (yet).
    /// `known` are songs at hand to match its songs with.
    pub async fn listened_year(
        &self,
        year: i32,
        matcher: ListenMatcher,
        known: Vec<Arc<HistorySong>>,
    ) -> Result<Option<ListenedYear>, ListensError> {
        let client = self.own_listens_client().await?;
        let Some(listened) = client.year_in_music(year).await? else {
            return Ok(None);
        };
        let songs = songs_of_the_year(self.songs_api().await, &listened.songs, &matcher, &known);
        let found = songs.await;
        Ok(Some(year_of(year, listened, &found)))
    }
}

/// The library's songs of the first [`LOOKED_FOR`] of `entries`.
async fn songs_of_the_year(
    api: anyhow::Result<SongsApiService>,
    entries: &[TopEntry],
    matcher: &ListenMatcher,
    known: &[Arc<HistorySong>],
) -> Vec<Option<Arc<HistorySong>>> {
    matcher.learn(known);
    let plays: Vec<Play> = entries.iter().take(LOOKED_FOR).map(as_play).collect();
    let (songs, failed) = matcher.songs_of(api.as_ref().ok(), plays).await;
    if failed.is_some() || api.is_err() {
        // Without them the year has fewer covers, and is a year. Not the error:
        // a request's address has the names in it.
        debug!(" [RECAP] Not every song was looked up");
    }
    songs
}

/// A song of the year as the listen [`ListenMatcher`] looks for.
pub(super) fn as_play(song: &TopEntry) -> Play {
    Play {
        id: PlayId::Listen {
            at: 0,
            msid: String::new(),
        },
        at: 0,
        track: PlayTrack::Unmatched(ListenText {
            title: song.name.clone(),
            artist: song.artist.clone(),
            guessed_mbid: song.mbid.clone(),
            ..ListenText::default()
        }),
    }
}

/// `listened` as a recap, `found` being the library's songs of its first ones.
fn year_of(year: i32, listened: YearInMusic, found: &[Option<Arc<HistorySong>>]) -> ListenedYear {
    let songs = || found.iter().flatten();
    let is = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();

    let ranked = |entry: TopEntry, song: Option<&Arc<HistorySong>>| Ranked {
        cover_song: song.map(|song| song.song.id.clone()),
        name: entry.name,
        by: entry.artist,
        plays: entry.plays,
        ..Ranked::default()
    };
    let artists = (listened.artists.into_iter())
        .map(|artist| {
            let of = songs()
                .find(|song| (song.artists.iter()).any(|credit| is(&credit.name, &artist.name)));
            ranked(artist, of)
        })
        .collect();
    let albums = (listened.albums.into_iter())
        .map(|album| {
            // Many albums share a name: its artist has to be right too.
            let of = songs().find(|song| {
                let by = song.song.album_artist.as_ref().unwrap_or(&song.song.artist);
                is(&song.song.album, &album.name) && is(by, &album.artist)
            });
            Ranked {
                id: of.and_then(|song| song.song.album_id.clone()),
                ..ranked(album, of)
            }
        })
        .collect();
    let found_songs = found
        .iter()
        .map(Option::as_ref)
        .chain(std::iter::repeat(None));
    let most_played = (listened.songs.into_iter().zip(found_songs))
        .map(|(song, found)| ranked(song, found))
        .collect();

    ListenedYear {
        songs: (songs())
            .map(|song| (song.song.id.clone(), Arc::clone(song)))
            .collect(),
        recap: Recap {
            year,
            stats: Stats {
                bars: months_of(year, &listened.days),
                totals: listened.totals,
                songs: most_played,
                artists,
                albums,
                days: listened.days,
                ..Stats::default()
            },
            ..Recap::default()
        },
    }
}

fn months_of(year: i32, days: &[(Day, u32)]) -> Vec<Bar> {
    (1..=12)
        .map(|month| {
            let last = NaiveDate::from_ymd_opt(year, month, 1)
                .map_or(31, |first| u32::from(first.num_days_in_month()));
            Bar {
                from: Day::new(year, month, 1),
                to: Day::new(year, month, last),
                plays: (days.iter())
                    .filter(|(day, _)| day.month == month)
                    .map(|(_, plays)| plays)
                    .sum(),
                seconds: 0,
                top_album: None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        services::api::test_server::{ScriptedServer, songs_api_of},
        types::stats::{Totals, sample::song},
    };

    fn entry(name: &str, artist: &str, plays: u32) -> TopEntry {
        TopEntry {
            name: name.to_owned(),
            artist: artist.to_owned(),
            mbid: None,
            plays,
        }
    }

    /// The History's listens can have named a song before: no answer brings it
    /// again, and it has a cover all the same.
    #[tokio::test]
    async fn a_song_looked_up_before_is_found_again() {
        let server = ScriptedServer::start(|_| {
            let row = serde_json::json!([{"id": "s4", "title": "Steam", "artist": "Sample Trio"}]);
            (200, row.to_string())
        })
        .await;
        let matcher = ListenMatcher::default();
        let entries = [
            entry("Steam", "Sample Trio", 7),
            entry("Elsewhere", "Nobody Here", 3),
        ];
        for look in ["first", "second"] {
            let api = Ok(songs_api_of(&server));
            let found = songs_of_the_year(api, &entries, &matcher, &[]).await;
            let ids: Vec<_> = (found.iter())
                .map(|song| Some(song.as_ref()?.song.id.as_str()))
                .collect();
            assert_eq!(ids, [Some("s4"), None], "the {look} look");
        }
        assert_eq!(server.requests().len(), 1, "looked up once");
        // Offline what is at hand still counts.
        let api = Err(anyhow::anyhow!("no session"));
        let found = songs_of_the_year(api, &entries, &matcher, &[]).await;
        assert!(found[0].is_some());
    }

    #[test]
    fn a_listened_year_is_a_recap_with_the_covers_the_library_has() {
        let mut steam = song("s4", "Steam", "Sample Trio", "Kettle Songs", 198);
        steam.artists = vec![crate::types::history::Credit {
            id: "a1".into(),
            name: "Sample Trio".into(),
        }];
        let listened = YearInMusic {
            totals: Totals {
                plays: 42,
                ..Totals::default()
            },
            songs: vec![
                entry("Elsewhere", "Nobody Here", 9),
                entry("Steam", "Sample Trio", 7),
                entry("Third", "Nobody Here", 3),
            ],
            artists: vec![entry("SAMPLE TRIO", "", 12), entry("Nobody Here", "", 11)],
            albums: vec![
                entry("Kettle songs", "Sample Trio", 8),
                entry("Kettle Songs", "Nobody Here", 2),
            ],
            days: vec![
                (Day::new(2025, 2, 3), 5),
                (Day::new(2025, 2, 28), 6),
                (Day::new(2025, 12, 31), 31),
            ],
        };

        let year = year_of(2025, listened, &[None, Some(Arc::new(steam))]);

        let recap = &year.recap;
        assert_eq!((recap.year, recap.so_far, recap.since), (2025, false, None));
        assert_eq!(recap.stats.totals.plays, 42);
        let of = |list: &[Ranked]| -> Vec<(String, u32, Option<String>)> {
            (list.iter())
                .map(|it| (it.name.clone(), it.plays, it.cover_song.clone()))
                .collect()
        };
        let cover = || Some("s4".to_owned());
        assert_eq!(
            of(&recap.stats.songs),
            [
                ("Elsewhere".into(), 9, None),
                ("Steam".into(), 7, cover()),
                ("Third".into(), 3, None)
            ]
        );
        assert_eq!(
            of(&recap.stats.artists),
            [
                ("SAMPLE TRIO".into(), 12, cover()),
                ("Nobody Here".into(), 11, None)
            ]
        );
        assert_eq!(
            of(&recap.stats.albums),
            [
                ("Kettle songs".into(), 8, cover()),
                ("Kettle Songs".into(), 2, None)
            ]
        );
        // An album's cover is asked for by the album.
        assert_eq!(
            recap.stats.albums[0].id.as_deref(),
            Some("album Kettle Songs")
        );
        let plays: Vec<u32> = recap.stats.bars.iter().map(|bar| bar.plays).collect();
        assert_eq!(plays, [0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0, 31]);
        assert_eq!(recap.stats.bars[1].to, Day::new(2025, 2, 28));
        assert_eq!(year.songs.keys().collect::<Vec<_>>(), ["s4"]);
        // It has no hours and no album of a month: those plates stay away.
        assert!(recap.stats.hours.is_none() && recap.months.is_empty());
    }
}
