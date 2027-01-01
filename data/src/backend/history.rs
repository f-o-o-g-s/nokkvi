//! The server's play log for the History view: what is kept on disk, the log
//! itself, and the songs it names.
//!
//! The log is read whole once per session and swapped for the kept copy, never
//! only added to: the server can give a deleted row's id to a new play, drops
//! a song's plays with the song, and can move plays to another song with ids
//! and count unchanged. Only the reads after that ask for what is new
//! ([`AppService::play_log_news`]). The songs are the slow part (a request per
//! hundred), and what the kept file saves.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result};
use futures::{StreamExt, stream};

use crate::{
    backend::app_service::AppService,
    services::{
        api::{
            CONCURRENT_REQUESTS,
            pagination::{self, FULL_LOAD_PAGE_SIZE},
            scrobble_log::{Scrobble, ScrobbleLogApi},
            songs::HISTORY_SONGS_PER_REQUEST,
        },
        history_store::KeptLog,
    },
    types::history::{HistorySong, Play, PlayId, PlayTrack},
};

/// How many of the newest rows a check for new plays reads first.
const NEWS_PAGE: u32 = 100;

/// What a check for new plays found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogNews {
    /// These rows came on top; the rest is as held.
    Added(Vec<Scrobble>),
    /// More changed than that: this is the log now.
    Replaced(Vec<Scrobble>),
}

impl AppService {
    /// The play log kept on disk for this account, if any.
    pub async fn kept_history(&self) -> Result<Option<KeptLog>> {
        let store = self.history_store().await?;
        tokio::task::spawn_blocking(move || store.load())
            .await
            .context("reading the kept play log")
    }

    /// Keep `log` on disk for this account.
    pub async fn keep_history(&self, log: KeptLog) -> Result<()> {
        let store = self.history_store().await?;
        tokio::task::spawn_blocking(move || store.save(&log))
            .await
            .context("keeping the play log")?
    }

    /// Delete this account's kept play log. Nothing this session still runs
    /// can write it again.
    pub async fn forget_history(&self) -> Result<()> {
        self.history_store().await?.delete_and_close()
    }

    /// The whole play log, newest first.
    pub async fn play_log(&self) -> Result<Vec<Scrobble>> {
        whole_log(&self.scrobble_log_api().await?).await
    }

    /// The log now, for one that `held` is the whole of so far; `None` when
    /// nothing changed.
    pub async fn play_log_news(&self, held: &[Play]) -> Result<Option<Vec<Play>>> {
        let top = held.iter().filter_map(row_id).max().unwrap_or(0);
        let news = log_news(&self.scrobble_log_api().await?, top, held.len()).await?;
        Ok(with_news(held, news))
    }

    /// The songs named by `ids`; one the server no longer has is left out.
    pub async fn history_songs(&self, ids: &[String]) -> Result<HashMap<String, Arc<HistorySong>>> {
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let songs = self.songs_api().await?.load_history_songs(&ids).await?;
        Ok(songs
            .into_iter()
            .map(|(id, song)| (id, Arc::new(song)))
            .collect())
    }

    /// [`Self::history_songs`] a request's worth at a time, each with an answer
    /// of its own: one that fails, or takes longer than `patience`, leaves the
    /// others standing.
    pub async fn history_songs_in_parts(
        &self,
        ids: &[String],
        patience: Duration,
    ) -> Vec<Result<HashMap<String, Arc<HistorySong>>>> {
        let parts: Vec<_> = (ids.chunks(HISTORY_SONGS_PER_REQUEST))
            .map(|part| async move {
                (tokio::time::timeout(patience, self.history_songs(part)).await)
                    .context("No answer about the songs of the play log")?
            })
            .collect();
        stream::iter(parts)
            .buffered(CONCURRENT_REQUESTS)
            .collect()
            .await
    }
}

async fn whole_log(api: &ScrobbleLogApi) -> Result<Vec<Scrobble>> {
    read_whole(|start, end| api.page(start, end)).await
}

async fn read_whole<F, Fut>(page: F) -> Result<Vec<Scrobble>>
where
    F: Fn(u32, u32) -> Fut,
    Fut: Future<Output = Result<(Vec<Scrobble>, usize)>>,
{
    let (rows, shrank) = read_through(&page).await?;
    if !shrank {
        return Ok(rows);
    }
    // Rows deleted between two pages (a scan that dropped a song) moved the
    // rest up, and the next page started past some of them.
    tracing::debug!("The play log lost rows while it was read; reading it again");
    Ok(read_through(&page).await?.0)
}

/// The log page by page, and whether the server had fewer rows at one page than
/// at the one before. The rows read can't tell: those deleted are among them.
async fn read_through<F, Fut>(page: &F) -> Result<(Vec<Scrobble>, bool)>
where
    F: Fn(u32, u32) -> Fut,
    Fut: Future<Output = Result<(Vec<Scrobble>, usize)>>,
{
    let (last, shrank) = (AtomicUsize::new(0), AtomicBool::new(false));
    let (mut rows, _) = pagination::fetch_all_pages(FULL_LOAD_PAGE_SIZE, |start, end| {
        let (last, shrank, answer) = (&last, &shrank, page(start, end));
        async move {
            let (rows, total) = answer.await?;
            if total < last.swap(total, Ordering::Relaxed) {
                shrank.store(true, Ordering::Relaxed);
            }
            Ok((rows, total))
        }
    })
    .await?;
    // A play that lands between two pages pushes a row onto the next one too.
    rows.sort_unstable_by_key(|row| std::cmp::Reverse(row.id));
    rows.dedup_by_key(|row| row.id);
    Ok((rows, shrank.into_inner()))
}

async fn log_news(api: &ScrobbleLogApi, top: i64, held: usize) -> Result<LogNews> {
    let (mut rows, total) = api.page(0, NEWS_PAGE).await?;
    let known = rows.iter().position(|row| row.id <= top);
    // The row that was on top still is where the new ones end, and nothing
    // left below it.
    if let Some(new) = known
        && rows[new].id == top
        && total == held + new
    {
        rows.truncate(new);
        return Ok(LogNews::Added(rows));
    }
    whole_log(api).await.map(LogNews::Replaced)
}

fn row_id(play: &Play) -> Option<i64> {
    match play.id {
        PlayId::Server(id) => Some(id),
        PlayId::Listen { .. } => None,
    }
}

fn with_news(held: &[Play], news: LogNews) -> Option<Vec<Play>> {
    match news {
        LogNews::Added(rows) if rows.is_empty() => None,
        LogNews::Added(rows) => {
            let mut plays = plays_of(rows);
            plays.extend_from_slice(held);
            newest_first(&mut plays);
            Some(plays)
        }
        LogNews::Replaced(rows) => Some(plays_of(rows)),
    }
}

/// Two of one second stand in the order they reached the server.
fn newest_first(plays: &mut [Play]) {
    plays.sort_by(|a, b| (b.at, &b.id).cmp(&(a.at, &a.id)));
}

/// The log's rows as plays, the newest first; two of one second in the order
/// they reached the server.
pub fn plays_of(rows: Vec<Scrobble>) -> Vec<Play> {
    let mut plays: Vec<Play> = rows
        .into_iter()
        .map(|row| Play {
            id: PlayId::Server(row.id),
            at: row.submission_time,
            track: PlayTrack::Library(row.media_file_id),
        })
        .collect();
    newest_first(&mut plays);
    plays
}

/// The server's rows `plays` came from ([`plays_of`]), to keep on disk.
pub fn rows_of(plays: &[Play]) -> Vec<Scrobble> {
    plays
        .iter()
        .filter_map(|play| match (&play.id, &play.track) {
            (PlayId::Server(id), PlayTrack::Library(song)) => Some(Scrobble {
                id: *id,
                media_file_id: song.clone(),
                submission_time: play.at,
            }),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::{
        services::api::{client::ApiClient, songs::SongsApiService, test_server::ScriptedServer},
        types::error::NokkviError,
    };

    /// A server whose log holds `ids`, answering `/api/scrobble` as Navidrome
    /// does: `_start`..`_end` of the rows, by id downwards when asked to.
    async fn log_server(ids: &[i64]) -> (ScriptedServer, ScrobbleLogApi) {
        let total = ids.len();
        let ids = Mutex::new(ids.to_vec());
        let server = ScriptedServer::start_with_headers(
            vec![("X-Total-Count".to_owned(), total.to_string())],
            move |request| {
                let bound = |name| request.param(name).unwrap().parse::<usize>().unwrap();
                let mut ids = ids.lock().unwrap().clone();
                if request.param("_sort").as_deref() == Some("id") {
                    ids.sort_unstable_by_key(|id| std::cmp::Reverse(*id));
                }
                let rows: Vec<_> = ids[bound("_start").min(total)..bound("_end").min(total)]
                    .iter()
                    .map(|id| {
                        serde_json::json!({
                            "id": id, "userId": "u1", "mediaFileId": format!("s{}", id % 3),
                            "submissionTime": 1_700_000_000 + id,
                        })
                    })
                    .collect();
                (200, serde_json::Value::Array(rows).to_string())
            },
        )
        .await;
        let api = ScrobbleLogApi::new(client(&server));
        (server, api)
    }

    fn client(server: &ScriptedServer) -> ApiClient {
        ApiClient::new(url::Url::parse(&server.base_url).unwrap(), "jwt".to_owned())
    }

    fn ids(rows: &[Scrobble]) -> Vec<i64> {
        rows.iter().map(|row| row.id).collect()
    }

    /// Navidrome puts the rows in no order unless asked, and a long log takes
    /// several pages.
    #[tokio::test]
    async fn the_whole_log_is_read_newest_row_first() {
        let held: Vec<i64> = (1..=i64::from(FULL_LOAD_PAGE_SIZE) + 3).collect();
        let (server, api) = log_server(&held).await;
        let rows = whole_log(&api).await.unwrap();
        assert_eq!(rows.len(), held.len());
        assert_eq!(rows[0].id, i64::from(FULL_LOAD_PAGE_SIZE) + 3);
        assert!(rows.is_sorted_by(|a, b| a.id > b.id));
        assert_eq!(server.requests().len(), 2);
    }

    /// A scan that drops a song deletes its plays: gone between two pages, they
    /// move the rest up, and the next page starts past plays that are there.
    #[tokio::test]
    async fn a_log_that_shrinks_while_it_is_read_is_read_again() {
        let all = i64::from(FULL_LOAD_PAGE_SIZE) + 10;
        let asked = AtomicUsize::new(0);
        let rows = read_whole(|start, end| {
            // The four newest leave after the first page.
            let gone = if asked.fetch_add(1, Ordering::Relaxed) == 0 {
                0
            } else {
                4
            };
            let log: Vec<Scrobble> = (1..=all - gone)
                .rev()
                .map(|id| Scrobble {
                    id,
                    media_file_id: "s".to_owned(),
                    submission_time: id,
                })
                .collect();
            let page = (log.iter().skip(start as usize))
                .take((end - start) as usize)
                .cloned()
                .collect();
            std::future::ready(Ok((page, log.len())))
        })
        .await
        .unwrap();
        assert_eq!(ids(&rows), (1..=all - 4).rev().collect::<Vec<_>>());
        assert_eq!(asked.into_inner(), 4, "two pages, twice");
    }

    #[tokio::test]
    async fn only_new_plays_are_read_while_the_rest_adds_up() {
        let (server, api) = log_server(&[1, 2, 5, 9, 11]).await;
        let LogNews::Added(new) = log_news(&api, 5, 3).await.unwrap() else {
            panic!("nothing but two new rows");
        };
        assert_eq!(ids(&new), [11, 9]);
        assert_eq!(
            log_news(&api, 11, 5).await.unwrap(),
            LogNews::Added(Vec::new())
        );
        assert_eq!(server.requests().len(), 2, "one page each");
    }

    /// Rows that left with their song, a reset log, an id used again: all
    /// change the count or the row on top.
    #[tokio::test]
    async fn a_log_that_lost_rows_is_read_whole_again() {
        let (_server, api) = log_server(&[2, 5, 9]).await;
        for (top, held) in [
            (5, 3),  // row 1 left as 9 came
            (7, 3),  // the row on top is gone
            (20, 9), // a server started over
        ] {
            let LogNews::Replaced(rows) = log_news(&api, top, held).await.unwrap() else {
                panic!("held {held} rows up to {top}");
            };
            assert_eq!(ids(&rows), [9, 5, 2]);
        }
    }

    #[tokio::test]
    async fn an_older_server_says_not_found_and_an_ended_session_unauthorized() {
        for (status, too_old, ended) in [(404, true, false), (401, false, true)] {
            let server = ScriptedServer::start(move |_| (status, String::new())).await;
            let e = whole_log(&ScrobbleLogApi::new(client(&server)))
                .await
                .expect_err("refused");
            assert_eq!(NokkviError::is_not_found(&e), too_old);
            assert_eq!(NokkviError::is_unauthorized(&e), ended);
        }
    }

    /// The time comes as unix seconds from 0.66 and may come as text.
    #[test]
    fn both_ways_to_write_a_time_are_read() {
        for time in [
            serde_json::json!(1_700_000_000),
            serde_json::json!("2023-11-14T22:13:20Z"),
            serde_json::json!("2023-11-14T15:13:20.5-07:00"),
        ] {
            let row = serde_json::json!({"id": 1, "mediaFileId": "s", "submissionTime": time});
            let row: Scrobble = serde_json::from_value(row).unwrap();
            assert_eq!(row.submission_time, 1_700_000_000);
        }
    }

    /// An offline player hands in an old play late: it has a new id and its
    /// place is where it was played.
    #[test]
    fn plays_are_ordered_by_when_they_were_played_and_make_the_same_rows_again() {
        let row = |id, at| Scrobble {
            id,
            media_file_id: format!("s{id}"),
            submission_time: at,
        };
        let rows = vec![row(9, 100), row(8, 300), row(7, 200), row(6, 200)];
        let plays = plays_of(rows.clone());
        let order: Vec<_> = plays.iter().map(|play| play.id.clone()).collect();
        assert_eq!(order, [8, 7, 6, 9].map(PlayId::Server));

        let mut back = rows_of(&plays);
        back.sort_unstable_by_key(|row| std::cmp::Reverse(row.id));
        assert_eq!(back, rows);
    }

    /// New rows go where they were played, not on top: a phone hands in what it
    /// played offline later.
    #[test]
    fn new_rows_join_the_held_ones_by_time() {
        let row = |id, at| Scrobble {
            id,
            media_file_id: format!("s{id}"),
            submission_time: at,
        };
        let held = plays_of(vec![row(3, 300), row(2, 200)]);
        assert_eq!(with_news(&held, LogNews::Added(Vec::new())), None);
        let added = LogNews::Added(vec![row(5, 250), row(4, 400)]);
        let ids: Vec<_> = (with_news(&held, added).unwrap().iter())
            .filter_map(row_id)
            .collect();
        assert_eq!(ids, [4, 3, 5, 2]);
        let reset = with_news(&held, LogNews::Replaced(vec![row(1, 500)])).unwrap();
        assert_eq!(reset.iter().filter_map(row_id).collect::<Vec<_>>(), [1]);
    }

    /// Answers come in the server's order and leave out unknown songs.
    #[tokio::test]
    async fn the_logs_songs_are_looked_up_by_id_a_hundred_at_a_time() {
        let server = ScriptedServer::start(|request| {
            let mut rows: Vec<_> = url::form_urlencoded::parse(request.query.as_bytes())
                .filter(|(key, value)| key == "id" && value != "s7")
                .map(|(_, id)| {
                    serde_json::json!({
                        "id": id, "title": format!("Song {id}"), "missing": id == "s2",
                        "mbzRecordingID": format!("mb-{id}"), "hasCoverArt": id == "s3",
                    })
                })
                .collect();
            rows.reverse();
            (200, serde_json::Value::Array(rows).to_string())
        })
        .await;
        let ids: Vec<String> = (0..250).map(|i| format!("s{i}")).collect();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let songs = SongsApiService::new(client(&server))
            .load_history_songs(&ids)
            .await
            .unwrap();

        assert_eq!(songs.len(), 249, "s7 is not in the library");
        assert!(!songs.contains_key("s7"));
        assert_eq!(songs["s249"].song.title, "Song s249");
        assert!(songs["s2"].file_missing && !songs["s1"].file_missing);
        assert_eq!(songs["s3"].recording_mbid.as_deref(), Some("mb-s3"));
        assert_eq!(songs["s3"].song.cover_art.as_deref(), Some("mf-s3"));
        let requests = server.requests();
        assert_eq!(requests.len(), 3);
        for request in requests {
            assert!(request.is("GET", "/api/song"));
            assert_eq!(
                request.param("library_id"),
                None,
                "a log knows no libraries"
            );
        }
    }
}
