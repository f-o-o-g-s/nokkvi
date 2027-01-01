use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context, Result};
use futures::{StreamExt, TryStreamExt, stream};
use serde::Deserialize;

use crate::{
    services::api::{
        CONCURRENT_REQUESTS,
        client::ApiClient,
        pagination::{self, FULL_LOAD_PAGE_SIZE},
        parse,
        sort::{self, SortDomain},
    },
    types::{
        error::{NokkviError, ServerTrouble},
        filter::LibraryFilter,
        genre::GenreRef,
        history::{Credit, HistorySong},
        library_query::LibraryQuery,
        song::Song,
    },
};

/// Most album ids one [`SongsApiService::load_songs_of_albums`] request
/// names. Fifty keeps the request line near 2 KB even with 32-character ids,
/// far under the 8 KB a reverse proxy in front of Navidrome takes by default
/// (nginx, Apache).
pub(crate) const ALBUMS_PER_REQUEST: usize = 50;

/// Most song ids one [`SongsApiService::load_history_songs`] request names:
/// about 3.6 KB of request line at 32 characters an id, under the same 8 KB.
pub(crate) const HISTORY_SONGS_PER_REQUEST: usize = 100;

/// Most recordings one [`SongsApiService::load_songs_by_recording`] request
/// names: 5.4 KB of request line.
const RECORDINGS_PER_REQUEST: usize = 100;

/// Most texts one [`SongsApiService::search_songs_by_texts`] request searches
/// for. Each is a full-text search of its own on the server, about 6 ms in a
/// library of 18,000 songs.
const TEXTS_PER_REQUEST: usize = 25;

/// Most songs one lookup for a listen reads. A recording or an artist and
/// title name a handful of copies.
const LOOKUP_ROWS: usize = 2000;

/// After this many failures a search for texts ends: it is the server, not the
/// texts.
const MOST_FAILURES: usize = 3;

/// Whether the server takes several texts in one search
/// ([`SongsApiService::search_songs_by_texts`]), as far as is known. Clones
/// share it; one per session.
#[derive(Debug, Clone, Default)]
pub struct TextLists(Arc<AtomicBool>);

impl TextLists {
    /// It doesn't: search for one at a time from now on.
    pub fn refuse(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn are_refused(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// What [`SongsApiService::search_songs_by_texts`] brought.
#[derive(Debug, Default)]
pub struct TextSearch {
    pub songs: Vec<HistorySong>,
    /// The texts the server answered for.
    pub asked: Vec<String>,
    /// Why the others have no answer: the first failure. What was found beside
    /// it is in `songs`.
    pub failed: Option<anyhow::Error>,
}

#[derive(Clone)]
pub struct SongsApiService {
    client: ApiClient,
}

/// One native song's `hasCoverArt` flag (`SongsApiService::mark_own_covers`).
#[derive(Deserialize)]
struct HasCoverArt {
    #[serde(rename = "hasCoverArt", default)]
    has_cover_art: bool,
}

#[derive(Deserialize)]
struct HasCoverArtResponse {
    content: Option<Vec<HasCoverArt>>,
}

/// Native rows say only `hasCoverArt`, never a `coverArt` id, so a song whose
/// file carries its own art gets `mf-<id>`, the id Navidrome serves that art
/// under (`SongCover::own_cover`). A cover id the server sent itself is kept.
/// Shared by the `/api/song` parse and the playlist-tracks rows.
pub(crate) fn mark_own_cover(song: &mut Song, has_cover_art: bool) {
    if has_cover_art && song.cover_art.is_none() {
        song.cover_art = Some(format!("mf-{}", song.id));
    }
}

impl SongsApiService {
    pub fn new(client: ApiClient) -> Self {
        Self { client }
    }

    /// Load songs with sorting, filtering, and pagination.
    ///
    /// # Arguments
    /// * `query` — sort mode + order, title search or `LibraryFilter`
    ///   (artist / album / genre scope), and library scope.
    /// * `offset` — Optional starting index (defaults to 0).
    /// * `limit` — `Some(n)` issues a single page of `n` rows; `None` paginates
    ///   internally in `FULL_LOAD_PAGE_SIZE` chunks until the server reports a
    ///   short page or the cumulative count meets `X-Total-Count`. The latter
    ///   replaced the legacy `_end=50000` ceiling that silently truncated
    ///   libraries with more than 50_000 songs.
    pub async fn load_songs(
        &self,
        query: &LibraryQuery<'_>,
        offset: Option<usize>,
        limit: Option<usize>,
    ) -> Result<(Vec<Song>, usize)> {
        let offset_val = offset.unwrap_or(0) as u32;
        match limit {
            Some(l) => {
                self.load_songs_single_page(query, offset_val, l as u32)
                    .await
            }
            None => self.load_songs_all_pages(query, offset_val).await,
        }
    }

    /// Build the `_sort` / `_order` / `_start` / `_end` / filter / favorited
    /// / library_id params for a single Songs request. Shared between the
    /// single-page and paginated paths so the per-request shape stays in
    /// lockstep.
    ///
    /// `library_id_strings` must be a slice of `String` values that
    /// outlives the returned params vec. The caller owns the Vec — pushing
    /// `as_str()` borrows directly from the slice keeps the lifetime
    /// gymnastics off the helper signature.
    fn build_song_params<'a>(
        query: &LibraryQuery<'a>,
        start_str: &'a str,
        end_str: &'a str,
        library_id_strings: &'a [String],
    ) -> Vec<(&'a str, &'a str)> {
        let mut params: Vec<(&str, &str)> = vec![
            (
                "_sort",
                sort::map_sort_mode(SortDomain::Songs, query.sort_mode),
            ),
            (
                "_order",
                sort::resolve_order(SortDomain::Songs, query.sort_mode, query.sort_order),
            ),
            ("_start", start_str),
            ("_end", end_str),
        ];
        if let Some(f) = query.filter {
            match f {
                crate::types::filter::LibraryFilter::ArtistId { id, .. } => {
                    params.push(("artists_id", id));
                }
                crate::types::filter::LibraryFilter::GenreId { id, .. } => {
                    params.push(("genre_id", id));
                }
                crate::types::filter::LibraryFilter::AlbumId { id, .. } => {
                    params.push(("album_id", id));
                }
                // LibraryFilter::LibraryIds threaded through the orthogonal
                // `library_id_strings` slot — see callers, which fold both
                // the orthogonal `library_ids` argument and any
                // `LibraryFilter::LibraryIds` payload into a single owned
                // Vec<String> before invoking this helper.
                crate::types::filter::LibraryFilter::LibraryIds(_) => {}
            }
        } else if let Some(search) = query.search_query
            && !search.is_empty()
        {
            params.push(("title", search));
        }
        if query.sort_mode == "favorited" {
            params.push(("starred", "true"));
        }
        for s in library_id_strings {
            params.push(("library_id", s.as_str()));
        }
        params
    }

    /// Fold the orthogonal `library_ids` slice and any
    /// `LibraryFilter::LibraryIds` payload into a single owned
    /// `Vec<String>` so the borrows pushed into `build_song_params` outlive
    /// the params Vec. Shared by both the single-page and paginated paths —
    /// a thin delegate over the module-level [`collect_library_id_strings`]
    /// so the per-endpoint browse loaders (albums / artists / genres) reuse
    /// the exact same fold logic.
    fn collect_library_id_strings(query: &LibraryQuery<'_>) -> Vec<String> {
        collect_library_id_strings(query.library_ids, query.filter)
    }

    /// Single `/api/song` request, used when the caller specified an explicit
    /// `limit`. Mirrors the previous (pre-pagination-loop) single-call shape.
    async fn load_songs_single_page(
        &self,
        query: &LibraryQuery<'_>,
        offset: u32,
        limit: u32,
    ) -> Result<(Vec<Song>, usize)> {
        let range = pagination::paged_range(offset, Some(limit));
        let library_id_strings = Self::collect_library_id_strings(query);
        let params = Self::build_song_params(query, &range.start, &range.end, &library_id_strings);
        let response = self
            .client
            .get_with_headers("/api/song", &params)
            .await
            .context("Failed to fetch songs from API")?;
        Self::parse_response_with_total(&response.0, response.1)
    }

    /// Page through `/api/song` in `FULL_LOAD_PAGE_SIZE` chunks until the
    /// server returns a short page or the cumulative count meets the reported
    /// total. Used when the caller passes `limit = None` — i.e., "load every
    /// matching row". `starting_offset` is preserved relative to each
    /// per-page request so callers paginating from a non-zero base get
    /// consistent absolute indices on the wire.
    async fn load_songs_all_pages(
        &self,
        query: &LibraryQuery<'_>,
        starting_offset: u32,
    ) -> Result<(Vec<Song>, usize)> {
        // Outer-closure captures: the Fn signature on `fetch_all_pages` means
        // anything referenced from inside must be re-clonable across calls.
        // Clone-on-entry to owned types here keeps the inner `async move`
        // body straightforward — borrowing through the query into the closure
        // would require the query to outlive an opaque Future and forces
        // lifetime gymnastics we don't need.
        let client = self.client.clone();
        let sort_mode = query.sort_mode.to_string();
        let sort_order = query.sort_order.to_string();
        let search_query = query.search_query.map(str::to_string);
        let filter = query.filter.cloned();
        let library_ids: Vec<i32> = query.library_ids.to_vec();

        pagination::fetch_all_pages(FULL_LOAD_PAGE_SIZE, |start, end| {
            let client = client.clone();
            let sort_mode = sort_mode.clone();
            let sort_order = sort_order.clone();
            let search_query = search_query.clone();
            let filter = filter.clone();
            let library_ids = library_ids.clone();
            async move {
                let absolute_start = starting_offset.saturating_add(start);
                let absolute_end = starting_offset.saturating_add(end);
                let start_str = absolute_start.to_string();
                let end_str = absolute_end.to_string();
                let query = LibraryQuery {
                    sort_mode: &sort_mode,
                    sort_order: &sort_order,
                    search_query: search_query.as_deref(),
                    filter: filter.as_ref(),
                    library_ids: &library_ids,
                };
                let library_id_strings = Self::collect_library_id_strings(&query);
                let params =
                    Self::build_song_params(&query, &start_str, &end_str, &library_id_strings);
                let response = client
                    .get_with_headers("/api/song", &params)
                    .await
                    .context("Failed to fetch songs page from API")?;
                Self::parse_response_with_total(&response.0, response.1)
            }
        })
        .await
    }

    /// Load a single song by its ID
    pub async fn load_song_by_id(&self, song_id: &str) -> Result<Song> {
        let params = vec![("id", song_id), ("_start", "0"), ("_end", "1")];

        let response_text = self
            .client
            .get("/api/song", &params)
            .await
            .context("Failed to fetch song by ID from API")?;

        let songs = Self::parse_song_response(&response_text)?;
        songs
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("Song not found: {song_id}"))
    }

    /// The songs named by `ids` as the listening history keeps them, by id; one
    /// the server no longer has is left out. No library scope: a log lists
    /// what was played wherever it lives. The ids go [`HISTORY_SONGS_PER_REQUEST`]
    /// to a request, [`CONCURRENT_REQUESTS`] at once; one that fails fails the
    /// load.
    pub async fn load_history_songs(&self, ids: &[&str]) -> Result<HashMap<String, HistorySong>> {
        // Built up front, not in a `stream.map(closure)`: see
        // `instant_mix::resolve_mix` (rust-lang/rust#102211).
        let requests: Vec<_> = ids
            .chunks(HISTORY_SONGS_PER_REQUEST)
            .map(|batch| self.load_history_batch(batch))
            .collect();
        let batches: Vec<Vec<HistorySong>> = stream::iter(requests)
            .buffered(CONCURRENT_REQUESTS)
            .try_collect()
            .await?;
        Ok(batches
            .into_iter()
            .flatten()
            .map(|kept| (kept.song.id.clone(), kept))
            .collect())
    }

    /// One batch of [`Self::load_history_songs`]: `id` repeated, which
    /// Navidrome reads as `IN (...)`.
    async fn load_history_batch(&self, ids: &[&str]) -> Result<Vec<HistorySong>> {
        let end = ids.len().to_string();
        let mut params = vec![("_start", "0"), ("_end", end.as_str())];
        params.extend(ids.iter().map(|id| ("id", *id)));
        self.history_rows(&params).await
    }

    /// The songs a `/api/song` request answers with, as the history keeps
    /// them.
    async fn history_rows(&self, params: &[(&str, &str)]) -> Result<Vec<HistorySong>> {
        /// What a native row says that [`Song`] has no field for.
        #[derive(Deserialize)]
        struct Beside {
            #[serde(default)]
            missing: bool,
            #[serde(rename = "mbzRecordingID", default)]
            recording_mbid: Option<String>,
            #[serde(default)]
            participants: Option<Credited>,
            #[serde(default)]
            genres: Option<Vec<Named>>,
        }
        /// Who a song is by; its other participants are not counted.
        #[derive(Deserialize)]
        struct Credited {
            #[serde(default)]
            artist: Option<Vec<Named>>,
        }
        #[derive(Deserialize)]
        struct Named {
            #[serde(default)]
            id: String,
            #[serde(default)]
            name: String,
        }
        let credits = |named: Option<Vec<Named>>| {
            let named = named.unwrap_or_default().into_iter();
            named.map(|Named { id, name }| Credit { id, name })
        };
        let body = self
            .client
            .get("/api/song", params)
            .await
            .context("Failed to look up the songs of the play log")?;
        // The parsers' own words quote the answer, which is what was played.
        let unreadable = |_: anyhow::Error| {
            let length = body.len();
            anyhow::anyhow!("The songs of the play log came unreadable ({length} bytes)")
        };
        let songs = Self::parse_song_response(&body).map_err(unreadable)?;
        // The same rows again, lined up by position as `mark_own_covers` does.
        let beside: Vec<Beside> = serde_json::from_str(&body).map_err(|e| unreadable(e.into()))?;
        Ok(songs
            .into_iter()
            .zip(beside)
            .map(|(song, b)| {
                HistorySong::new(song, b.missing, b.recording_mbid).credited(
                    credits(b.participants.and_then(|all| all.artist)),
                    credits(b.genres),
                )
            })
            .collect())
    }

    /// The songs whose MusicBrainz recording id is one of `mbids` (lowercase),
    /// every copy of each. The column is indexed and, ending in "id", matched
    /// exactly, so a list of them is one `IN (...)`.
    pub async fn load_songs_by_recording(&self, mbids: &[String]) -> Result<Vec<HistorySong>> {
        // Built up front, as in `load_history_songs`.
        let requests: Vec<_> = mbids
            .chunks(RECORDINGS_PER_REQUEST)
            .map(|batch| self.lookup_rows("mbz_recording_id", batch))
            .collect();
        let batches: Vec<Vec<HistorySong>> = stream::iter(requests)
            .buffered(CONCURRENT_REQUESTS)
            .try_collect()
            .await?;
        Ok(batches.into_iter().flatten().collect())
    }

    /// The songs that have every word of one of `texts` in their title, artist
    /// or album: the server's own search, so a caller compares the names.
    ///
    /// Navidrome takes several texts in a request since 0.66; an older one
    /// answers a list with a server error and a stack trace in its log, and is
    /// asked for one at a time. `lists` remembers that. After any other failure
    /// that would be the same one again, many times over. `more` are searched
    /// for too where that costs a request at most.
    pub async fn search_songs_by_texts(
        &self,
        texts: &[String],
        more: &[String],
        lists: &TextLists,
    ) -> TextSearch {
        let mut search = TextSearch::default();
        if !lists.are_refused() {
            let all = [texts, more].concat();
            // The first request alone says which kind of server this is.
            let (first, rest) = all.split_at(all.len().min(TEXTS_PER_REQUEST));
            self.search_each(first, TEXTS_PER_REQUEST, &mut search)
                .await;
            match &search.failed {
                None => {
                    self.search_each(rest, TEXTS_PER_REQUEST, &mut search).await;
                    return search;
                }
                Some(e) if first.len() > 1 && ServerTrouble::is(e) => search.failed = None,
                Some(_) => return search,
            }
        }
        self.search_each(texts, 1, &mut search).await;
        // A server that answers none of them is in trouble of another kind.
        if !search.asked.is_empty() && !lists.are_refused() {
            tracing::debug!("The server takes no list of texts: searching one at a time");
            lists.refuse();
        }
        search
    }

    /// Search for `texts`, `per_request` of them at once, into `search`. An
    /// answer that fills [`LOOKUP_ROWS`] is cut, and nobody knows for which of
    /// its texts: those are searched for one by one.
    async fn search_each(&self, texts: &[String], per_request: usize, search: &mut TextSearch) {
        let mut cut = Vec::new();
        let mut failures = 0;
        {
            // Built up front, as in `load_history_songs`.
            let requests: Vec<_> = texts
                .chunks(per_request)
                .map(|batch| async move { (batch, self.lookup_rows("title", batch).await) })
                .collect();
            let mut answers = stream::iter(requests).buffered(CONCURRENT_REQUESTS);
            while let Some((batch, answer)) = answers.next().await {
                match answer {
                    Ok(rows) => {
                        if rows.len() >= LOOKUP_ROWS && batch.len() > 1 {
                            cut.extend_from_slice(batch);
                        } else {
                            search.asked.extend_from_slice(batch);
                        }
                        search.songs.extend(rows);
                    }
                    Err(e) => {
                        failures += 1;
                        let ends = NokkviError::is_unauthorized(&e) || failures >= MOST_FAILURES;
                        search.failed.get_or_insert(e);
                        if ends {
                            return;
                        }
                    }
                }
            }
        }
        if !cut.is_empty() {
            Box::pin(self.search_each(&cut, 1, search)).await;
        }
    }

    /// `/api/song` filtered by `filter` being any of `values`.
    async fn lookup_rows(&self, filter: &str, values: &[String]) -> Result<Vec<HistorySong>> {
        let end = LOOKUP_ROWS.to_string();
        let mut params = vec![("_start", "0"), ("_end", end.as_str())];
        params.extend(values.iter().map(|value| (filter, value.as_str())));
        self.history_rows(&params).await
    }

    /// Whether a song with this id exists on the server: an empty answer is
    /// `false`, a failed request an error.
    pub async fn song_exists(&self, song_id: &str) -> Result<bool> {
        let params = vec![("id", song_id), ("_start", "0"), ("_end", "1")];
        let response_text = self
            .client
            .get("/api/song", &params)
            .await
            .context("Failed to look up song by ID")?;
        Ok(!Self::parse_song_response(&response_text)?.is_empty())
    }

    /// Load every song of an album, by disc and track number.
    ///
    /// Pages through [`Self::load_songs`] like a genre does: an album can be
    /// any size ("[Unknown Album]" holds whatever has no album tag).
    pub async fn load_album_songs(&self, album_id: &str) -> Result<Vec<Song>> {
        let filter = LibraryFilter::AlbumId {
            id: album_id.to_owned(),
            title: String::new(),
        };
        // Navidrome expands the `album` sort to "order_album_name, album_id,
        // disc_number, track_number, order_artist_name, title". A raw
        // "disc_number,track_number" is dropped silently: its sanitizeSort
        // reads a comma-separated value as one field name.
        let query = LibraryQuery {
            sort_mode: "album",
            sort_order: "ASC",
            filter: Some(&filter),
            ..Default::default()
        };
        let (mut songs, _) = self
            .load_songs(&query, None, None)
            .await
            .context("Failed to fetch album songs from API")?;

        // Sort songs by disc number and track number
        songs.sort_by(|a, b| {
            let disc_a = a.disc.unwrap_or(1);
            let disc_b = b.disc.unwrap_or(1);
            if disc_a != disc_b {
                disc_a.cmp(&disc_b)
            } else {
                let track_a = a.track.unwrap_or(0);
                let track_b = b.track.unwrap_or(0);
                track_a.cmp(&track_b)
            }
        });

        Ok(songs)
    }

    /// Every song on `album_ids`, in Navidrome's album order (album name,
    /// album id, disc, track). The ids go [`ALBUMS_PER_REQUEST`] to a
    /// request, at most [`CONCURRENT_REQUESTS`] requests at once, each paged
    /// like [`Self::load_album_songs`]; the batches come back in the order of
    /// `album_ids`. A request that fails fails the whole load.
    pub async fn load_songs_of_albums(&self, album_ids: &[&str]) -> Result<Vec<Song>> {
        // Built up front, not in a `stream.map(closure)`: see
        // `instant_mix::resolve_mix` (rust-lang/rust#102211).
        let requests: Vec<_> = album_ids
            .chunks(ALBUMS_PER_REQUEST)
            .map(|batch| self.load_album_batch(batch))
            .collect();
        let batches: Vec<Vec<Song>> = stream::iter(requests)
            .buffered(CONCURRENT_REQUESTS)
            .try_collect()
            .await?;
        Ok(batches.concat())
    }

    /// One batch of [`Self::load_songs_of_albums`]: `album_id` repeated
    /// (Navidrome reads a repeated filter as `IN (...)`), sorted by album,
    /// paged through `/api/song`.
    async fn load_album_batch(&self, album_ids: &[&str]) -> Result<Vec<Song>> {
        let (songs, _) = pagination::fetch_all_pages(FULL_LOAD_PAGE_SIZE, |start, end| {
            let client = self.client.clone();
            async move {
                let (start, end) = (start.to_string(), end.to_string());
                let mut params = vec![
                    ("_sort", "album"),
                    ("_order", "ASC"),
                    ("_start", start.as_str()),
                    ("_end", end.as_str()),
                ];
                params.extend(album_ids.iter().map(|id| ("album_id", *id)));
                let (body, total) = client
                    .get_with_headers("/api/song", &params)
                    .await
                    .context("Failed to fetch album songs from API")?;
                Self::parse_response_with_total(&body, total)
            }
        })
        .await?;
        Ok(songs)
    }

    /// Load every song in a genre, in album order.
    ///
    /// Filters on the genre's tag id through [`Self::load_songs`], which
    /// pages through `/api/song` in `FULL_LOAD_PAGE_SIZE` chunks until
    /// exhausted. See [`Self::genre_songs_query`].
    pub async fn load_songs_by_genre(&self, genre: &GenreRef) -> Result<(Vec<Song>, usize)> {
        let filter = genre.songs_filter();
        self.load_songs(&Self::genre_songs_query(&filter), None, None)
            .await
            .context("Failed to fetch genre songs from API")
    }

    /// The query [`Self::load_songs_by_genre`] pages through: the genre's
    /// `genre_id` filter (an indexed join since Navidrome 0.64) sorted by
    /// album, with no library scope, so Navidrome limits it to the
    /// libraries the user can access.
    fn genre_songs_query(filter: &LibraryFilter) -> LibraryQuery<'_> {
        LibraryQuery {
            sort_mode: "album",
            sort_order: "ASC",
            filter: Some(filter),
            ..Default::default()
        }
    }

    /// Parse response that may be array or object with content
    fn parse_song_response(response_text: &str) -> Result<Vec<Song>> {
        #[derive(Deserialize)]
        struct SongResponse {
            content: Option<Vec<Song>>,
        }

        // Try parsing as array first
        if let Ok(mut songs) = serde_json::from_str::<Vec<Song>>(response_text) {
            Self::mark_own_covers::<Vec<HasCoverArt>>(response_text, &mut songs, Some);
            return Ok(songs);
        }

        // Try parsing as object with content array
        if let Ok(response) = serde_json::from_str::<SongResponse>(response_text)
            && let Some(mut songs) = response.content
        {
            Self::mark_own_covers::<HasCoverArtResponse>(response_text, &mut songs, |r| r.content);
            return Ok(songs);
        }

        Err(anyhow::anyhow!(
            "Failed to parse songs response: {}",
            parse::preview(response_text)
        ))
    }

    /// Native `/api/song` says only `hasCoverArt`, never a `coverArt` id, so
    /// a song whose file carries its own art gets `mf-<id>` here, the id
    /// Navidrome serves that art under (`SongCover::own_cover`). Reusing
    /// `cover_art` keeps the saved queue's bincode layout. A second, skimming
    /// pass reads the flags (serde skips every other key), lined up with the
    /// songs by position; a cover id the server sent itself is kept.
    fn mark_own_covers<R: serde::de::DeserializeOwned>(
        response_text: &str,
        songs: &mut [Song],
        flags_of: impl FnOnce(R) -> Option<Vec<HasCoverArt>>,
    ) {
        let Some(flags) = serde_json::from_str::<R>(response_text)
            .ok()
            .and_then(flags_of)
        else {
            return;
        };
        for (song, flag) in songs.iter_mut().zip(flags) {
            mark_own_cover(song, flag.has_cover_art);
        }
    }

    /// Parse response with total count from headers
    fn parse_response_with_total(
        response_text: &str,
        total_header: Option<u32>,
    ) -> Result<(Vec<Song>, usize)> {
        let songs = Self::parse_song_response(response_text)?;
        let total = total_header.map_or(songs.len(), |t| t as usize);
        Ok((songs, total))
    }
}

/// Fold the orthogonal `library_ids` slice and any
/// `LibraryFilter::LibraryIds` filter payload into a single owned
/// `Vec<String>` of `library_id` param values.
///
/// Shared across every browse loader (songs / albums / artists / genres):
/// the multi-library scope arrives two ways — as the orthogonal
/// `library_ids: &[i32]` argument and, on the future "show everything in
/// libraries X, Y" navigation surface, as a [`LibraryFilter::LibraryIds`]
/// payload. Both express the same `library_id IN (...)` server filter
/// (`reference-navidrome/persistence/sql_tags.go`), so they fold into one
/// repeat-per-id list. The owned `Vec<String>` outlives the borrows pushed
/// into each endpoint's params Vec. Endpoints without a filter slot (genres)
/// pass `None`.
pub(crate) fn collect_library_id_strings(
    library_ids: &[i32],
    filter: Option<&crate::types::filter::LibraryFilter>,
) -> Vec<String> {
    let mut strings: Vec<String> = library_ids.iter().map(|id| id.to_string()).collect();
    if let Some(crate::types::filter::LibraryFilter::LibraryIds(ids)) = filter {
        strings.extend(ids.iter().map(|id| id.to_string()));
    }
    strings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::api::test_server::ScriptedServer;

    /// Native `/api/song` sends `hasCoverArt` and no `coverArt`: a song whose
    /// file carries art is marked with its `mf-<id>` cover, in both response
    /// shapes; one without keeps no cover id (it shows the album's).
    #[test]
    fn native_songs_with_their_own_art_get_a_mediafile_cover() {
        let array = r#"[
            {"id": "s1", "title": "Red", "albumId": "a1", "hasCoverArt": true},
            {"id": "s2", "title": "Bare", "albumId": "a1", "hasCoverArt": false},
            {"id": "s3", "title": "Old", "albumId": "a1"}
        ]"#;
        let songs = SongsApiService::parse_song_response(array).expect("array shape");
        let covers: Vec<_> = songs.iter().map(|s| s.cover_art.as_deref()).collect();
        assert_eq!(covers, [Some("mf-s1"), None, None]);

        let object = r#"{"content": [{"id": "s4", "title": "Blue", "hasCoverArt": true}]}"#;
        let songs = SongsApiService::parse_song_response(object).expect("object shape");
        assert_eq!(songs[0].cover_art.as_deref(), Some("mf-s4"));
    }

    /// A cover id the server sent itself wins over `hasCoverArt`.
    #[test]
    fn a_sent_cover_id_is_kept() {
        let json = r#"[{"id": "s1", "title": "T", "coverArt": "al-a1_ff", "hasCoverArt": true}]"#;
        let songs = SongsApiService::parse_song_response(json).expect("parse");
        assert_eq!(songs[0].cover_art.as_deref(), Some("al-a1_ff"));
    }

    fn api(server: &ScriptedServer) -> SongsApiService {
        let url = url::Url::parse(&server.base_url).expect("server url");
        SongsApiService::new(ApiClient::new(url, "jwt".to_owned()))
    }

    fn asked(request: &crate::services::api::test_server::Recorded, name: &str) -> Vec<String> {
        url::form_urlencoded::parse(request.query.as_bytes())
            .filter_map(|(key, value)| (key == name).then(|| value.into_owned()))
            .collect()
    }

    #[tokio::test]
    async fn songs_are_looked_up_by_recording_a_hundred_to_a_request() {
        let server = ScriptedServer::start(|request| {
            let rows: Vec<_> = asked(request, "mbz_recording_id")
                .into_iter()
                .map(|id| {
                    serde_json::json!({
                        "id": format!("song-{id}"), "title": "T", "mbzRecordingID": id,
                        "missing": id == "r7",
                    })
                })
                .collect();
            (200, serde_json::Value::Array(rows).to_string())
        })
        .await;
        let mbids: Vec<String> = (0..101).map(|i| format!("r{i}")).collect();
        let found = api(&server)
            .load_songs_by_recording(&mbids)
            .await
            .expect("loads");
        assert_eq!(found.len(), 101);
        assert_eq!(server.requests().len(), 2);
        let gone: Vec<_> = found.iter().filter(|s| s.file_missing).collect();
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].recording_mbid.as_deref(), Some("r7"));
        assert!(
            api(&server)
                .load_songs_by_recording(&[])
                .await
                .expect("nothing to ask")
                .is_empty()
        );
        assert_eq!(server.requests().len(), 2, "nothing asked for nothing");
    }

    /// An artist comes once for every sub role, a composer is no artist of the
    /// song, and a server that lists nobody still names one.
    #[tokio::test]
    async fn a_history_song_names_its_artists_and_genres_once_each() {
        let server = ScriptedServer::start(|_| {
            let rows = serde_json::json!([
                {
                    "id": "s1", "title": "T", "artist": "Ann & Ben", "artistId": "ar1",
                    "genre": "Dub",
                    "participants": {
                        "artist": [
                            {"id": "ar1", "name": "Ann", "subRole": "vocals"},
                            {"id": "ar2", "name": "Ben"},
                            {"id": "ar1", "name": "Ann", "subRole": "guitar"},
                            {"id": "", "name": "Nobody"},
                        ],
                        "composer": [{"id": "ar3", "name": "Cid"}],
                    },
                    "genres": [{"id": "g1", "name": "Dub"}, {"id": "g2", "name": "Jazz"}],
                },
                {
                    "id": "s2", "title": "T", "artist": "Dee", "artistId": "ar4",
                    "genre": "Folk", "participants": {}, "genres": null,
                },
                {"id": "s3", "title": "T", "artist": ""},
            ]);
            (200, rows.to_string())
        })
        .await;
        let songs = (api(&server).load_history_songs(&["s1", "s2", "s3"]).await).expect("loads");
        let said = |credits: &[Credit]| -> Vec<String> {
            (credits.iter())
                .map(|credit| format!("{} {}", credit.id, credit.name))
                .collect()
        };
        let of = |id: &str| (said(&songs[id].artists), said(&songs[id].genres));
        let text = |all: &[&str]| all.iter().map(|one| (*one).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            of("s1"),
            (text(&["ar1 Ann", "ar2 Ben"]), text(&["g1 Dub", "g2 Jazz"]))
        );
        assert_eq!(of("s2"), (text(&["ar4 Dee"]), text(&["Folk Folk"])));
        assert_eq!(of("s3"), (Vec::new(), Vec::new()));
        assert_eq!(songs["s1"].before_log, None, "nothing here knows");
    }

    /// Navidrome before 0.66 answers a list of texts with a 500.
    #[tokio::test]
    async fn an_older_server_is_searched_one_text_at_a_time() {
        for lists in [true, false] {
            let server = ScriptedServer::start(move |request| {
                let texts = asked(request, "title");
                if texts.len() > 1 && !lists {
                    return (500, String::new());
                }
                let rows: Vec<_> = texts
                    .iter()
                    .map(|text| serde_json::json!({"id": text, "title": text}))
                    .collect();
                (200, serde_json::Value::Array(rows).to_string())
            })
            .await;
            let texts: Vec<String> = (0..30).map(|i| format!("text {i}")).collect();
            let more: Vec<String> = (0..5).map(|i| format!("more {i}")).collect();
            let found = api(&server)
                .search_songs_by_texts(&texts, &more, &TextLists::default())
                .await;
            assert!(found.failed.is_none());
            // One at a time, more texts would cost a request each.
            assert_eq!(found.songs.len(), if lists { 35 } else { 30 });
            assert_eq!(found.asked.len(), found.songs.len());
            let requests = server.requests().len();
            assert_eq!(requests, if lists { 2 } else { 31 });
        }
    }

    /// A search that breaks off is not sent again text by text, and neither its
    /// error nor that of an answer nobody can read has the titles or the address:
    /// it can end up in the log.
    #[tokio::test]
    async fn a_failed_search_says_nothing_of_what_was_searched() {
        let texts = ["made up title".to_owned(), "second song".to_owned()];
        // Nobody listens there any more.
        let gone = ScriptedServer::start(|_| (200, "[]".to_owned())).await;
        let (nobody, address) = (api(&gone), gone.base_url.clone());
        drop(gone);
        tokio::task::yield_now().await;
        let garbled = ScriptedServer::start(|_| {
            let row = r#"[{"id": "s1", "title": "made up title", "duration": "long"}]"#;
            (200, row.to_owned())
        })
        .await;
        for (api, address) in [(nobody, &address), (api(&garbled), &garbled.base_url)] {
            let lists = TextLists::default();
            let search = api.search_songs_by_texts(&texts, &[], &lists).await;
            let error = format!("{:#}", search.failed.expect("no answer"));
            let address = address.trim_start_matches("http://");
            for secret in ["made", "second", address] {
                assert!(!error.contains(secret), "{error}");
            }
        }
        assert_eq!(garbled.requests().len(), 1, "sent again one by one");
    }

    /// A rejected session is told at once, and not asked thirty times more.
    #[tokio::test]
    async fn a_rejected_session_ends_the_search() {
        let server = ScriptedServer::start(|_| (401, String::new())).await;
        let texts = ["one".to_owned(), "two".to_owned()];
        let search = api(&server)
            .search_songs_by_texts(&texts, &[], &TextLists::default())
            .await;
        let error = search.failed.expect("a 401");
        assert!(crate::types::error::NokkviError::is_unauthorized(&error));
        assert_eq!(server.requests().len(), 1);
    }

    /// Navidrome files everything untagged under one "[Unknown Album]", which
    /// can hold thousands of tracks. The request asked for the first 500 and
    /// the rest was missing wherever an album is opened, played or queued.
    #[tokio::test]
    async fn an_albums_songs_load_past_every_page() {
        const TRACKS: usize = FULL_LOAD_PAGE_SIZE as usize + 2;
        let server = ScriptedServer::start_with_headers(
            vec![("X-Total-Count".to_owned(), TRACKS.to_string())],
            |request| {
                let bound = |name| request.param(name).and_then(|v| v.parse::<usize>().ok());
                let (start, end) = (bound("_start").unwrap(), bound("_end").unwrap());
                let rows: Vec<_> = (start..end.min(TRACKS))
                    .map(|i| {
                        serde_json::json!({
                            "id": format!("s{i}"), "title": "T", "albumId": "unknown",
                            "discNumber": 1, "trackNumber": i + 1,
                        })
                    })
                    .collect();
                (200, serde_json::Value::Array(rows).to_string())
            },
        )
        .await;
        let url = url::Url::parse(&server.base_url).expect("server url");
        let client = ApiClient::new(url, "jwt".to_owned());

        let songs = SongsApiService::new(client)
            .load_album_songs("unknown")
            .await
            .expect("loads");

        assert_eq!(songs.len(), TRACKS);
        assert_eq!(songs.last().map(|s| s.id.as_str()), Some("s5001"));
        let requests = server.requests();
        assert_eq!(requests.len(), 2, "one per page");
        for request in &requests {
            assert_eq!(request.param("album_id").as_deref(), Some("unknown"));
            assert_eq!(request.param("_sort").as_deref(), Some("album"));
            assert_eq!(request.param("_order").as_deref(), Some("ASC"));
        }
    }

    /// A two-disc album plays disc 1 to its end, then disc 2, in whatever
    /// order the server's rows arrive; a track without a disc is on disc 1.
    #[tokio::test]
    async fn an_albums_discs_play_one_after_the_other() {
        let server = ScriptedServer::start(|_| {
            let row = |id: &str, disc: Option<u32>, track: u32| {
                serde_json::json!({
                    "id": id, "title": "T", "albumId": "al1",
                    "discNumber": disc, "trackNumber": track,
                })
            };
            let rows = [
                row("d2t1", Some(2), 1),
                row("d1t2", None, 2),
                row("d2t2", Some(2), 2),
                row("d1t1", Some(1), 1),
            ];
            (200, serde_json::json!(rows).to_string())
        })
        .await;
        let url = url::Url::parse(&server.base_url).expect("server url");

        let songs = SongsApiService::new(ApiClient::new(url, "jwt".to_owned()))
            .load_album_songs("al1")
            .await
            .expect("loads");

        let ids: Vec<&str> = songs.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["d1t1", "d1t2", "d2t1", "d2t2"]);
    }

    /// Empty `library_ids` slice + no `LibraryFilter::LibraryIds` means
    /// `collect_library_id_strings` produces an empty Vec, and
    /// `build_song_params` emits zero `library_id` params — Navidrome
    /// auto-scopes to the user's accessible libraries when the param
    /// is absent.
    #[test]
    fn empty_library_ids_emits_zero_library_id_params() {
        let query = LibraryQuery {
            sort_mode: "title",
            sort_order: "ASC",
            filter: None,
            library_ids: &[],
            ..Default::default()
        };
        let library_id_strings = SongsApiService::collect_library_id_strings(&query);
        assert!(library_id_strings.is_empty());

        let params = SongsApiService::build_song_params(&query, "0", "100", &library_id_strings);
        let library_id_count = params.iter().filter(|(k, _)| *k == "library_id").count();
        assert_eq!(library_id_count, 0);
    }

    /// Non-empty `library_ids` emits one `library_id` repeat per ID —
    /// matches Navidrome's react-admin `arrayFormat: 'none'` wire shape.
    #[test]
    fn nonempty_library_ids_emit_one_repeat_per_id() {
        let query = LibraryQuery {
            sort_mode: "title",
            sort_order: "ASC",
            filter: None,
            library_ids: &[1, 2, 3],
            ..Default::default()
        };
        let library_id_strings = SongsApiService::collect_library_id_strings(&query);
        assert_eq!(library_id_strings, vec!["1", "2", "3"]);

        let params = SongsApiService::build_song_params(&query, "0", "100", &library_id_strings);
        let library_id_values: Vec<&str> = params
            .iter()
            .filter(|(k, _)| *k == "library_id")
            .map(|(_, v)| *v)
            .collect();
        assert_eq!(library_id_values, vec!["1", "2", "3"]);
    }

    /// `LibraryFilter::LibraryIds` and the orthogonal `library_ids`
    /// argument are merged into a single set of repeats — both
    /// navigation surfaces are treated identically.
    #[test]
    fn library_filter_ids_and_orthogonal_arg_are_merged() {
        let filter = LibraryFilter::LibraryIds(vec![10, 20]);
        let query = LibraryQuery {
            sort_mode: "title",
            sort_order: "ASC",
            filter: Some(&filter),
            library_ids: &[1, 2],
            ..Default::default()
        };
        let library_id_strings = SongsApiService::collect_library_id_strings(&query);
        // Orthogonal arg first, then filter payload — order doesn't
        // matter to Navidrome (Squirrel's `Eq{}` is a SQL `IN (...)`)
        // but stable iteration order is nice for snapshot tests.
        assert_eq!(library_id_strings, vec!["1", "2", "10", "20"]);
    }

    /// `LibraryFilter::ArtistId` does NOT contribute to library_ids —
    /// only the dedicated `LibraryIds` variant does.
    #[test]
    fn library_filter_artist_id_does_not_contribute_library_ids() {
        let filter = LibraryFilter::ArtistId {
            id: "abc".to_string(),
            name: "Some Artist".to_string(),
        };
        let query = LibraryQuery {
            sort_mode: "title",
            sort_order: "ASC",
            filter: Some(&filter),
            library_ids: &[],
            ..Default::default()
        };
        let library_id_strings = SongsApiService::collect_library_id_strings(&query);
        assert!(library_id_strings.is_empty());

        let params = SongsApiService::build_song_params(&query, "0", "100", &library_id_strings);
        // ArtistId is still honored on its own param key.
        assert!(
            params
                .iter()
                .any(|(k, v)| *k == "artists_id" && *v == "abc")
        );
        assert_eq!(params.iter().filter(|(k, _)| *k == "library_id").count(), 0);
    }

    /// `genre_id` carries the genre's tag id, never its name: since Navidrome
    /// 0.64 the filter is an indexed `tag_id = ?` join, so a name returns
    /// zero rows with HTTP 200. Albums-side twin:
    /// `albums::tests::genre_filter_sends_tag_id_not_name`.
    #[test]
    fn genre_filter_sends_tag_id_not_name() {
        let filter = LibraryFilter::GenreId {
            id: "g-1".to_string(),
            name: "Trip-Hop".to_string(),
        };
        let query = LibraryQuery {
            sort_mode: "title",
            sort_order: "ASC",
            filter: Some(&filter),
            library_ids: &[],
            ..Default::default()
        };
        let library_id_strings = SongsApiService::collect_library_id_strings(&query);
        let params = SongsApiService::build_song_params(&query, "0", "100", &library_id_strings);
        assert!(params.contains(&("genre_id", "g-1")));
        assert!(!params.iter().any(|(_, v)| *v == "Trip-Hop"));
    }

    /// A genre's songs are fetched by its tag id (`genre_id`) in album order,
    /// never by its name: the bare `genre=<name>` key is an unindexed,
    /// exact-case `json_tree` match that misses the other casings the
    /// Genres row counts.
    #[test]
    fn genre_songs_query_filters_on_the_tag_id_in_album_order() {
        let genre = crate::types::genre::GenreRef::new("g-1", "Trip-Hop");
        let filter = genre.songs_filter();
        let query = SongsApiService::genre_songs_query(&filter);
        let library_id_strings = SongsApiService::collect_library_id_strings(&query);
        let params = SongsApiService::build_song_params(&query, "0", "100", &library_id_strings);
        assert!(params.contains(&("genre_id", "g-1")));
        assert!(params.contains(&("_sort", "album")));
        assert!(params.contains(&("_order", "ASC")));
        assert!(
            !params
                .iter()
                .any(|(k, v)| *k == "genre" || *v == "Trip-Hop")
        );
    }

    /// The module-level free fn (shared by albums / artists / genres) folds
    /// the orthogonal `library_ids` arg and any `LibraryFilter::LibraryIds`
    /// payload, ignores non-library filter variants, and handles the empty
    /// case — mirroring the `LibraryQuery`-bound delegate above so both
    /// paths stay in lockstep.
    #[test]
    fn collect_library_id_strings_merges_orthogonal_and_filter() {
        // Orthogonal arg + LibraryIds payload merge (arg first, then payload).
        assert_eq!(
            collect_library_id_strings(&[1, 2], Some(&LibraryFilter::LibraryIds(vec![10, 20]))),
            vec!["1", "2", "10", "20"]
        );

        // Empty arg + no filter → empty Vec (no library_id param emitted).
        assert!(collect_library_id_strings(&[], None).is_empty());

        // A non-library filter variant does NOT contribute library ids.
        assert_eq!(
            collect_library_id_strings(
                &[5],
                Some(&LibraryFilter::ArtistId {
                    id: "abc".to_string(),
                    name: "Some Artist".to_string(),
                })
            ),
            vec!["5"]
        );
    }
}
