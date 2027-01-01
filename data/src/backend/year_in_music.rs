//! A year only ListenBrainz knows, as a recap: its year in music, its lists
//! added up and looked up in the library as the Stats page does it.

use std::{collections::HashMap, sync::Arc};

use chrono::{Datelike, NaiveDate};

use super::{app_service::AppService, listened_stats::ListenedTop};
use crate::{
    services::{
        listenbrainz_history::{ListenMatcher, ListensError},
        listenbrainz_stats::{TopEntry, TopKind, YearInMusic},
    },
    types::{
        history::{Day, HistorySong, ListenText, Play, PlayId, PlayTrack},
        history_match,
        stats::{Bar, BarSpan, Recap, Stats},
    },
};

/// A [`Recap`] and the library songs whose covers it shows, by id.
#[derive(Debug, Clone, Default)]
pub struct ListenedYear {
    pub recap: Recap,
    pub songs: HashMap<String, Arc<HistorySong>>,
}

impl AppService {
    /// The recap of `year` from ListenBrainz; `None` where it has none (yet).
    /// `known` are songs at hand to find its names among.
    pub async fn listened_year(
        &self,
        year: i32,
        matcher: ListenMatcher,
        known: Vec<Arc<HistorySong>>,
    ) -> Result<Option<ListenedYear>, ListensError> {
        let client = self.own_listens_client().await?;
        let Some(mut listened) = client.year_in_music(year).await? else {
            return Ok(None);
        };
        let lists = take_lists(&mut listened);
        let [songs, artists, albums] =
            lists.map(|(kind, entries)| self.top_of(kind, entries, &matcher, &known));
        // One after another: a server older than 0.66 is asked name by name.
        let lists = [songs.await, artists.await, albums.await];
        Ok(Some(year_of(year, listened, lists)))
    }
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
            // A top song has no length, so another album would speak against
            // every one from a single or a best-of.
            album: song
                .album
                .clone()
                .filter(|album| history_match::is_told_by_album(&song.name, album)),
            guessed_mbid: song.mbid.clone(),
            ..ListenText::default()
        }),
    }
}

/// The lists of `listened`, in the order [`year_of`] wants them.
fn take_lists(listened: &mut YearInMusic) -> [(TopKind, Vec<TopEntry>); 3] {
    [
        (TopKind::Songs, std::mem::take(&mut listened.songs)),
        (TopKind::Artists, std::mem::take(&mut listened.artists)),
        (TopKind::Albums, std::mem::take(&mut listened.albums)),
    ]
}

/// `listened` as a recap, `lists` being its songs, artists and albums as the
/// library has them.
fn year_of(year: i32, listened: YearInMusic, lists: [ListenedTop; 3]) -> ListenedYear {
    let mut covers = HashMap::new();
    let [songs, artists, albums] = lists.map(|top| {
        covers.extend(top.songs);
        top.entries
    });
    ListenedYear {
        songs: covers,
        recap: Recap {
            year,
            stats: Stats {
                bars: months_of(year, &listened.days),
                span: BarSpan::Month,
                totals: listened.totals,
                songs,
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
        backend::listened_stats::{look_for, ranked},
        services::api::test_server::{ScriptedServer, songs_api_of},
        types::{
            history::Credit,
            stats::{Ranked, Totals, sample::song},
        },
    };

    fn entry(name: &str, artist: &str, plays: u32) -> TopEntry {
        TopEntry {
            name: name.to_owned(),
            artist: artist.to_owned(),
            plays,
            ..TopEntry::default()
        }
    }

    fn by_trio(id: &str, title: &str) -> HistorySong {
        let mut song = song(id, title, "Sample Trio", "Kettle Songs", 198);
        song.artists = vec![Credit {
            id: "a1".into(),
            name: "Sample Trio".into(),
        }];
        song
    }

    /// `listened` as the recap of 2025, with a library that has `known` at hand
    /// and `server`.
    async fn recap_of(
        mut listened: YearInMusic,
        known: Vec<HistorySong>,
        server: &ScriptedServer,
    ) -> ListenedYear {
        let matcher = ListenMatcher::default();
        let known: Vec<_> = known.into_iter().map(Arc::new).collect();
        let mut lists = Vec::new();
        for (kind, entries) in take_lists(&mut listened) {
            let api = Ok(songs_api_of(server));
            let (found, _) = look_for(api, kind, &entries, &matcher, &known).await;
            lists.push(ranked(kind, entries, found));
        }
        year_of(2025, listened, lists.try_into().expect("three lists"))
    }

    async fn empty_library() -> ScriptedServer {
        ScriptedServer::start(|_| (200, "[]".to_owned())).await
    }

    fn of(list: &[Ranked]) -> Vec<(&str, u32, Option<&str>)> {
        (list.iter())
            .map(|it| (it.name.as_str(), it.plays, it.cover_song.as_deref()))
            .collect()
    }

    /// Said once with an id and once without, it is one artist, as on the page.
    #[tokio::test]
    async fn one_artist_said_twice_adds_up() {
        let listened = YearInMusic {
            artists: vec![
                entry("Nobody Here", "", 30),
                TopEntry {
                    mbid: Some("m-1".to_owned()),
                    ..entry("Echo", "", 29)
                },
                entry("echo", "", 10),
            ],
            ..YearInMusic::default()
        };
        let year = recap_of(listened, Vec::new(), &empty_library().await).await;
        let artists = of(&year.recap.stats.artists);
        assert_eq!(artists, [("Echo", 39, None), ("Nobody Here", 30, None)]);
    }

    /// Their cover doesn't hang on one of their songs being among the year's: it
    /// comes from the songs at hand, or from the server.
    #[tokio::test]
    async fn an_artist_without_a_song_of_the_year_has_a_cover() {
        let server = ScriptedServer::start(|_| {
            let row = serde_json::json!([{"id": "s7", "title": "Fog", "artist": "Echo",
                "participants": {"artist": [{"id": "a7", "name": "Echo"}]}}]);
            (200, row.to_string())
        })
        .await;
        let listened = YearInMusic {
            songs: vec![entry("Elsewhere", "Nobody Here", 9)],
            artists: vec![entry("Sample Trio", "", 12), entry("Echo", "", 11)],
            ..YearInMusic::default()
        };
        let year = recap_of(listened, vec![by_trio("s4", "Steam")], &server).await;
        let artists = of(&year.recap.stats.artists);
        assert_eq!(
            artists,
            [("Sample Trio", 12, Some("s4")), ("Echo", 11, Some("s7"))]
        );
        assert!(year.songs.contains_key("s4") && year.songs.contains_key("s7"));
    }

    #[tokio::test]
    async fn a_listened_year_is_a_recap_with_the_covers_the_library_has() {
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

        let year = recap_of(
            listened,
            vec![by_trio("s4", "Steam")],
            &empty_library().await,
        )
        .await;

        let recap = &year.recap;
        assert_eq!((recap.year, recap.so_far, recap.since), (2025, false, None));
        assert_eq!(recap.stats.totals.plays, 42);
        assert_eq!(
            of(&recap.stats.songs),
            [
                ("Elsewhere", 9, None),
                ("Steam", 7, Some("s4")),
                ("Third", 3, None)
            ]
        );
        assert_eq!(
            of(&recap.stats.artists),
            [("Sample Trio", 12, Some("s4")), ("Nobody Here", 11, None)]
        );
        assert_eq!(
            of(&recap.stats.albums),
            [("Kettle Songs", 8, Some("s4")), ("Kettle Songs", 2, None)]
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
