//! Resolves a `SongSource` into `Vec<Song>` by dispatching to the appropriate
//! domain service or on-demand API constructor.
//!
//! Borrowed from `AppService` via `app.library_orchestrator()` — does not own
//! any state, holds short-lived references to existing services.
//!
//! Audit anchor: `monoliths-data.md` §2 lines 374-378 — recommends an
//! enum-dispatch shape over trait + ZST so each entity (Album/Artist/Genre/
//! Playlist/Preloaded) gets one resolve method and the verb side stays free
//! to compose them into the queue.
//!
//! The on-demand API construction goes through `AuthGateway::build_native_api`
//! (`resolve_genre`) and `AuthGateway::build_subsonic_api` (`resolve_playlist`)
//! — the same single paths the `native_api_factory!` / `subsonic_api_factory!`
//! macros in app_service.rs delegate to.

use std::collections::HashSet;

use anyhow::Result;
use futures::{FutureExt, Stream, StreamExt, future::BoxFuture, stream};

use crate::{
    backend::{albums::AlbumsService, artists::ArtistsService, auth::AuthGateway},
    services::api::{CONCURRENT_REQUESTS, playlists::PlaylistsApiService, songs::SongsApiService},
    types::{
        batch::{BatchItem, BatchPayload},
        error::NokkviError,
        genre::GenreRef,
        song::Song,
        song_source::SongSource,
        trawl::TrawlCrate,
    },
};

/// Error for a trawl resolve that produced nothing. When songs existed
/// before the filters ran, name the active filter(s) so the user knows what
/// to loosen; otherwise it's the generic empty-resolve failure.
fn empty_trawl_error(
    pre_filter_total: usize,
    min_length: crate::types::trawl::TrawlMinLength,
    max_length: crate::types::trawl::TrawlMaxLength,
    rating: crate::types::trawl::TrawlRatingFilter,
) -> anyhow::Error {
    let active = usize::from(min_length.secs().is_some())
        + usize::from(max_length.secs().is_some())
        + usize::from(rating.is_active());
    if pre_filter_total == 0 || active == 0 {
        anyhow::anyhow!("No songs found for the mix")
    } else if active > 1 {
        anyhow::anyhow!("Mix is empty — the active filters removed every song. Loosen them.")
    } else if min_length.secs().is_some() {
        anyhow::anyhow!(
            "Mix is empty — every song was under {}. Lower the minimum length.",
            min_length.threshold_label()
        )
    } else if max_length.secs().is_some() {
        anyhow::anyhow!(
            "Mix is empty — every song was over {}. Raise the maximum length.",
            max_length.threshold_label()
        )
    } else if rating == crate::types::trawl::TrawlRatingFilter::Unrated {
        anyhow::anyhow!("Mix is empty — every song already has a rating. Change the rating filter.")
    } else {
        anyhow::anyhow!(
            "Mix is empty — no song met \"{}\". Lower the rating filter.",
            rating.label()
        )
    }
}

pub struct LibraryOrchestrator<'a> {
    auth: &'a AuthGateway,
    albums: &'a AlbumsService,
    artists: &'a ArtistsService,
}

impl<'a> LibraryOrchestrator<'a> {
    pub(crate) fn new(
        auth: &'a AuthGateway,
        albums: &'a AlbumsService,
        artists: &'a ArtistsService,
    ) -> Self {
        Self {
            auth,
            albums,
            artists,
        }
    }

    /// The session gateway, for on-demand API construction.
    pub(crate) fn auth(&self) -> &'a AuthGateway {
        self.auth
    }

    /// Single dispatch entry point. Variants delegate to per-entity helpers below.
    pub async fn resolve(&self, source: SongSource) -> Result<Vec<Song>> {
        match source {
            SongSource::Album(id) => self.resolve_album(&id).await,
            SongSource::Artist(id) => self.resolve_artist(&id).await,
            SongSource::Genre(genre) => self.resolve_genre(&genre).await,
            SongSource::Playlist(id) => self.resolve_playlist(&id).await,
            SongSource::Preloaded(songs) => Ok(songs),
            SongSource::Batch(payload) => self.resolve_batch(payload).await,
        }
    }

    pub(crate) async fn resolve_album(&self, album_id: &str) -> Result<Vec<Song>> {
        self.albums.load_album_songs(album_id).await
    }

    pub(crate) async fn resolve_artist(&self, artist_id: &str) -> Result<Vec<Song>> {
        self.artists.load_artist_songs(artist_id).await
    }

    /// Fetches by the genre's tag id (`genre_id`; see gotchas/server-api.md
    /// "Genre identity"). Constructs `SongsApiService` on demand through the shared
    /// [`AuthGateway::build_native_api`] factory path.
    pub(crate) async fn resolve_genre(&self, genre: &GenreRef) -> Result<Vec<Song>> {
        Self::genre_songs(self.auth, genre).await
    }

    async fn genre_songs(auth: &AuthGateway, genre: &GenreRef) -> Result<Vec<Song>> {
        let songs_api = auth.build_native_api(SongsApiService::new).await?;
        let (songs, _) = songs_api.load_songs_by_genre(genre).await?;
        Ok(songs)
    }

    /// Constructs `PlaylistsApiService` on demand through the shared
    /// [`AuthGateway::build_subsonic_api`] path (the one
    /// `AppService::playlists_api()` takes).
    pub async fn resolve_playlist(&self, playlist_id: &str) -> Result<Vec<Song>> {
        Self::playlist_songs(self.auth, playlist_id).await
    }

    async fn playlist_songs(auth: &AuthGateway, playlist_id: &str) -> Result<Vec<Song>> {
        let playlists_api = auth.build_subsonic_api(PlaylistsApiService::new).await?;
        // The playlist-level attrs (OpenSubsonic readonly) matter to the
        // play-flow context lane, not to batch/entity resolution — drop
        // them here.
        let (songs, _attrs) = playlists_api.load_playlist_songs(playlist_id).await?;
        Ok(songs)
    }

    /// One batch item's songs: a song is itself, any other item takes the
    /// same per-entity load as its `resolve_*` (so the entity quirks, genre's
    /// tag-id filter and playlist's on-demand API construction, stay in one
    /// place). The one place a [`BatchItem`] turns into songs: a selection, a
    /// Trawl seed and an instant mix seed's own tracks all come here.
    ///
    /// Boxed, so a selection of thousands of songs holds thousands of tiny
    /// ready futures rather than as many copies of the largest resolve's
    /// state machine.
    pub(crate) fn resolve_item(&self, item: BatchItem) -> BoxFuture<'a, Result<Vec<Song>>> {
        let (albums, artists, auth) = (self.albums, self.artists, self.auth);
        match item {
            BatchItem::Song(song) => futures::future::ready(Ok(vec![*song])).boxed(),
            BatchItem::Album(id) => async move { albums.load_album_songs(&id).await }.boxed(),
            BatchItem::Artist(id) => async move { artists.load_artist_songs(&id).await }.boxed(),
            BatchItem::Genre(genre) => async move { Self::genre_songs(auth, &genre).await }.boxed(),
            BatchItem::Playlist(id) => async move { Self::playlist_songs(auth, &id).await }.boxed(),
        }
    }

    /// `items`' songs, at most [`CONCURRENT_REQUESTS`] items at once, each
    /// answer in the items' order (`buffered`, never `buffer_unordered`: a
    /// selection's order is the queue's). The futures are built up front
    /// (see `instant_mix::resolve_mix` for why). Dropping the stream
    /// cancels what is still in flight.
    fn resolve_in_order(
        &self,
        items: impl IntoIterator<Item = BatchItem>,
    ) -> impl Stream<Item = Result<Vec<Song>>> + Send + 'a {
        let resolutions: Vec<_> = items
            .into_iter()
            .map(|item| self.resolve_item(item))
            .collect();
        stream::iter(resolutions).buffered(CONCURRENT_REQUESTS)
    }

    /// Flatten + dedup a `BatchPayload` to `Vec<Song>`, the items asked
    /// about [`CONCURRENT_REQUESTS`] at a time in their order
    /// ([`Self::resolve_in_order`]).
    ///
    /// An item the server fails is skipped (one dead album must not cancel
    /// the rest; the skips are counted into one `warn!`), except a rejected
    /// session (`NokkviError::Unauthorized`), which every item would hit
    /// alike: it ends the resolution with that error, so the UI drops to
    /// login instead of toasting "No songs found". Empty result is a hard
    /// error.
    pub async fn resolve_batch(&self, batch: BatchPayload) -> Result<Vec<Song>> {
        let mut resolved = Vec::new();
        let mut seen = HashSet::new();
        let total = batch.items.len();
        let mut skipped = 0usize;

        let mut answers = self.resolve_in_order(batch.items);
        while let Some(songs_result) = answers.next().await {
            match songs_result {
                Ok(songs) => {
                    for song in songs {
                        if seen.insert(song.id.clone()) {
                            resolved.push(song);
                        }
                    }
                }
                Err(e) if NokkviError::is_unauthorized(&e) => return Err(e),
                Err(e) => {
                    skipped += 1;
                    tracing::debug!("Batch item resolution failed, skipping: {e:#}");
                }
            }
        }
        if skipped > 0 {
            tracing::warn!("{skipped} of {total} batch items failed to resolve and were skipped");
        }

        if resolved.is_empty() {
            Err(anyhow::anyhow!("No songs found in batch payload"))
        } else {
            Ok(resolved)
        }
    }

    /// Resolve a trawl crate into its blended track list.
    ///
    /// Per seed: fetch songs through [`Self::resolve_item`], four seeds at a
    /// time in crate order (a failed seed is skipped and a rejected session
    /// ends the mix, like [`Self::resolve_batch`]), apply the
    /// length and rating filters (hand-picked Song seeds exempt), sample
    /// artist and genre seeds down to
    /// [`crate::types::trawl::TRAWL_SEED_SAMPLE_CAP`], then merge everything
    /// with [`crate::types::trawl::blend_trawl`]. Empty output is a hard
    /// error, with dedicated copy when a single filter emptied the mix.
    pub async fn resolve_trawl(&self, mix: &TrawlCrate) -> Result<Vec<Song>> {
        use crate::types::trawl::{
            TRAWL_SEED_SAMPLE_CAP, blend_trawl, filter_max_length, filter_min_length,
            filter_rating, sample_cap,
        };

        if mix.is_empty() {
            return Err(anyhow::anyhow!("The crate is empty"));
        }

        let mut lists: Vec<(Vec<Song>, u8)> = Vec::new();
        let mut pre_filter_total = 0usize;
        let mut skipped = 0usize;

        let mut answers = self.resolve_in_order(mix.seeds.iter().map(|seed| seed.item.clone()));
        for seed in &mix.seeds {
            let Some(songs_result) = answers.next().await else {
                break;
            };
            match songs_result {
                Ok(mut songs) => {
                    pre_filter_total += songs.len();
                    // Hand-picked songs are exempt from the length and
                    // rating filters — the user meant them.
                    if !matches!(seed.item, BatchItem::Song(_)) {
                        songs = filter_min_length(songs, mix.min_length);
                        songs = filter_max_length(songs, mix.max_length);
                        songs = filter_rating(songs, mix.rating);
                    }
                    // Unbounded seeds get sampled so one genre can't swamp
                    // the mix; albums and playlists go in whole.
                    if matches!(seed.item, BatchItem::Artist(_) | BatchItem::Genre(_)) {
                        sample_cap(&mut songs, TRAWL_SEED_SAMPLE_CAP, &mut rand::rng());
                    }
                    lists.push((songs, seed.weight));
                }
                Err(e) if NokkviError::is_unauthorized(&e) => return Err(e),
                Err(e) => {
                    skipped += 1;
                    tracing::debug!("Trawl seed resolution failed, skipping: {e:#}");
                }
            }
        }
        if skipped > 0 {
            tracing::warn!(
                "{skipped} of {} Trawl seeds failed to resolve and were skipped",
                mix.seeds.len()
            );
        }

        let mut blended = blend_trawl(lists, mix.blend, &mut rand::rng());
        // Cap AFTER blending so the blend's character survives into the head
        // (Shuffle all thereby becomes a uniform sample).
        if let Some(cap) = mix.max_tracks.limit() {
            blended.truncate(cap);
        }
        if blended.is_empty() {
            Err(empty_trawl_error(
                pre_filter_total,
                mix.min_length,
                mix.max_length,
                mix.rating,
            ))
        } else {
            Ok(blended)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::song::Song;

    fn make_orchestrator_fixtures() -> (AuthGateway, AlbumsService, ArtistsService) {
        let auth = AuthGateway::new().expect("auth gateway");
        let albums = AlbumsService::new().with_auth(auth.clone());
        let artists = ArtistsService::new().with_auth(auth.clone());
        (auth, albums, artists)
    }

    #[tokio::test]
    async fn resolve_preloaded_returns_input_unchanged() {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        let input = vec![
            Song::test_default("a", "Song A"),
            Song::test_default("b", "Song B"),
            Song::test_default("c", "Song C"),
        ];
        let expected_ids: Vec<String> = input.iter().map(|s| s.id.clone()).collect();

        let out = orch
            .resolve(SongSource::Preloaded(input))
            .await
            .expect("preloaded resolve");
        let out_ids: Vec<String> = out.iter().map(|s| s.id.clone()).collect();
        assert_eq!(out_ids, expected_ids);
    }

    #[tokio::test]
    async fn resolve_preloaded_empty_returns_empty() {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        let out = orch
            .resolve(SongSource::Preloaded(Vec::new()))
            .await
            .expect("empty preloaded resolve");
        assert!(out.is_empty());
    }

    /// A logged-out resolve is an error that says so, for every source that
    /// asks the server: never an empty list.
    #[tokio::test]
    async fn resolving_while_logged_out_is_an_error() {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        for source in [
            SongSource::Album("al1".into()),
            SongSource::Artist("ar1".into()),
            SongSource::Genre(GenreRef::new("g-jazz", "Jazz")),
            SongSource::Playlist("pl1".into()),
        ] {
            let label = source.log_label();
            let err = orch.resolve(source).await.expect_err("logged out");
            assert!(
                format!("{err:#}").contains("uthenticate"),
                "{label}: {err:#}"
            );
        }
    }

    /// A server that answers each kind of entity with one song named after
    /// what it was asked for: a song request for album `al1` holds
    /// `album_id=al1`, artist `ar1`'s album list holds `al-of-ar1`.
    async fn one_song_per_entity_server() -> ScriptedServer {
        ScriptedServer::start(|r| {
            let song = |id: String| serde_json::json!({"id": id, "title": "T", "duration": 200});
            let asked = |name: &str| r.param(name).map(|value| format!("{name}={value}"));
            match r.path.as_str() {
                "/api/album" => {
                    let artist = r.param("artist_id").unwrap_or_default();
                    let albums =
                        serde_json::json!([{"id": format!("al-of-{artist}"), "name": "A"}]);
                    (200, albums.to_string())
                }
                "/api/song" => {
                    let found: Vec<_> = asked("album_id")
                        .or_else(|| asked("genre_id"))
                        .map(song)
                        .into_iter()
                        .collect();
                    (200, serde_json::Value::Array(found).to_string())
                }
                "/rest/getPlaylist" => {
                    let entry = song(format!("playlist={}", r.param("id").unwrap_or_default()));
                    let body = format!(r#""playlist":{{"id":"p","name":"P","entry":[{entry}]}}"#);
                    (200, crate::services::api::test_server::subsonic_ok(&body))
                }
                _ => (404, "{}".to_owned()),
            }
        })
        .await
    }

    /// The song ids `source` resolves to on [`one_song_per_entity_server`].
    async fn resolved_ids(source: SongSource) -> Vec<String> {
        let server = one_song_per_entity_server().await;
        let (auth, albums, artists) = resumed_fixtures(&server).await;
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);
        let songs = orch.resolve(source).await.expect("resolves");
        songs.into_iter().map(|song| song.id).collect()
    }

    /// Playing an album loads the songs of that album.
    #[tokio::test]
    async fn an_album_resolves_to_the_songs_of_that_album() {
        let ids = resolved_ids(SongSource::Album("al1".into())).await;
        assert_eq!(ids, ["album_id=al1"]);
    }

    /// Playing an artist loads the songs of that artist's albums.
    #[tokio::test]
    async fn an_artist_resolves_to_the_songs_of_their_albums() {
        let ids = resolved_ids(SongSource::Artist("ar1".into())).await;
        assert_eq!(ids, ["album_id=al-of-ar1"]);
    }

    /// Playing a genre asks by its tag id, never by its name.
    #[tokio::test]
    async fn a_genre_resolves_by_its_tag_id() {
        let ids = resolved_ids(SongSource::Genre(GenreRef::new("g-jazz", "Jazz"))).await;
        assert_eq!(ids, ["genre_id=g-jazz"]);
    }

    /// Playing a playlist asks for that playlist.
    #[tokio::test]
    async fn a_playlist_resolves_to_the_songs_of_that_playlist() {
        let ids = resolved_ids(SongSource::Playlist("pl1".into())).await;
        assert_eq!(ids, ["playlist=pl1"]);
    }

    /// Empty `BatchPayload` must hit the "no songs found" hard-error branch
    /// after the per-item loop yields nothing — mirrors today's
    /// `AppService::resolve_batch` empty-result contract.
    #[tokio::test]
    async fn resolve_batch_empty_payload_errors() {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        let err = orch
            .resolve_batch(BatchPayload::new())
            .await
            .expect_err("empty batch must error");
        assert!(
            err.to_string().contains("No songs found in batch payload"),
            "expected empty-batch error, got: {err}"
        );
    }

    /// Pre-resolved `BatchItem::Song` entries skip the network and dedup by id.
    /// Three input items with two duplicate ids → two unique resolved songs.
    #[tokio::test]
    async fn resolve_batch_dedups_song_items_by_id() {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        let payload = BatchPayload::new()
            .with_item(BatchItem::Song(Box::new(Song::test_default("a", "Song A"))))
            .with_item(BatchItem::Song(Box::new(Song::test_default("b", "Song B"))))
            .with_item(BatchItem::Song(Box::new(Song::test_default(
                "a",
                "Song A duplicate",
            ))));

        let out = orch
            .resolve_batch(payload)
            .await
            .expect("song-only batch resolves");
        let ids: Vec<String> = out.iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids, vec!["a".to_string(), "b".to_string()]);
    }

    /// A session the server has rejected: every item would fail the same
    /// way, so the first `Unauthorized` ends the whole resolution with that
    /// error (the UI drops to login) instead of being skipped into a
    /// "No songs found" toast.
    async fn rejected_session_fixtures() -> (AuthGateway, AlbumsService, ArtistsService) {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        let base_url =
            crate::services::api::subsonic::tests::one_shot_server("401 Unauthorized", "{}").await;
        auth.resume_session(base_url, "u".into(), "jwt".into(), "u=u".into())
            .await
            .expect("a resumed session seeds the API client");
        (auth, albums, artists)
    }

    #[tokio::test]
    async fn resolve_batch_aborts_on_a_rejected_session() {
        let (auth, albums, artists) = rejected_session_fixtures().await;
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        let payload = BatchPayload::new()
            .with_item(BatchItem::Album("al1".into()))
            .with_item(BatchItem::Song(Box::new(Song::test_default("a", "Song A"))));

        let err = orch
            .resolve_batch(payload)
            .await
            .expect_err("a rejected session must end the batch");
        assert!(
            matches!(
                err.downcast_ref::<crate::types::error::NokkviError>(),
                Some(crate::types::error::NokkviError::Unauthorized)
            ),
            "got: {err:#}"
        );
    }

    /// Any other failure (here: no server at all) is skipped, and the rest
    /// of the batch still resolves.
    #[tokio::test]
    async fn resolve_batch_skips_a_plain_failure_and_keeps_the_rest() {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        let payload = BatchPayload::new()
            .with_item(BatchItem::Album("nonexistent".into()))
            .with_item(BatchItem::Song(Box::new(Song::test_default("a", "Song A"))));

        let out = orch
            .resolve_batch(payload)
            .await
            .expect("the song item survives");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "a");
    }

    // ---- resolve_trawl ---------------------------------------------------

    use crate::types::trawl::{TrawlCrate, TrawlMinLength, TrawlSeed};

    #[tokio::test]
    async fn resolve_trawl_aborts_on_a_rejected_session() {
        let (auth, albums, artists) = rejected_session_fixtures().await;
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        let mut mix = TrawlCrate::default();
        mix.add(TrawlSeed::new(
            BatchItem::Album("al1".into()),
            "Ghost Album",
            "Nobody",
        ));
        mix.add(song_seed("a", 200));

        let err = orch
            .resolve_trawl(&mix)
            .await
            .expect_err("a rejected session must end the mix");
        assert!(
            matches!(
                err.downcast_ref::<crate::types::error::NokkviError>(),
                Some(crate::types::error::NokkviError::Unauthorized)
            ),
            "got: {err:#}"
        );
    }

    fn song_seed(id: &str, duration: u32) -> TrawlSeed {
        let mut song = Song::test_default(id, &format!("Song {id}"));
        song.duration = duration;
        TrawlSeed::new(BatchItem::Song(Box::new(song)), id, "Artist")
    }

    #[tokio::test]
    async fn resolve_trawl_empty_crate_errors() {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        let err = orch
            .resolve_trawl(&TrawlCrate::default())
            .await
            .expect_err("empty crate must error");
        assert!(
            err.to_string().contains("crate is empty"),
            "expected empty-crate error, got: {err}"
        );
    }

    /// Song seeds resolve offline; the default Interleave blend of singleton
    /// lists preserves crate order.
    #[tokio::test]
    async fn resolve_trawl_song_seeds_blend_in_crate_order() {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        let mut mix = TrawlCrate::default();
        mix.add(song_seed("a", 200));
        mix.add(song_seed("b", 200));
        mix.add(song_seed("c", 200));

        let out = orch
            .resolve_trawl(&mix)
            .await
            .expect("song-only crate resolves");
        let ids: Vec<String> = out.iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids, vec!["a".to_string(), "b".to_string(), "c".to_string()]);
    }

    /// Hand-picked song seeds bypass the min-length filter entirely.
    #[tokio::test]
    async fn resolve_trawl_song_seeds_exempt_from_min_length() {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        let mut mix = TrawlCrate {
            min_length: TrawlMinLength::S120,
            ..TrawlCrate::default()
        };
        mix.add(song_seed("skit", 24));

        let out = orch
            .resolve_trawl(&mix)
            .await
            .expect("hand-picked short song must survive");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "skit");
    }

    /// Failing seeds (unauthenticated album fetch) are skipped with a warn,
    /// not fatal — the surviving song seed still resolves.
    #[tokio::test]
    async fn resolve_trawl_skips_failing_seeds() {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        let mut mix = TrawlCrate::default();
        mix.add(TrawlSeed::new(
            BatchItem::Album("nonexistent".into()),
            "Ghost Album",
            "Nobody",
        ));
        mix.add(song_seed("a", 200));

        let out = orch.resolve_trawl(&mix).await.expect("song seed survives");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "a");
    }

    /// All seeds failing → generic empty error (nothing was filtered away).
    #[tokio::test]
    async fn resolve_trawl_all_seeds_failing_errors_generic() {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        let mut mix = TrawlCrate::default();
        mix.add(TrawlSeed::new(
            BatchItem::Album("nonexistent".into()),
            "Ghost Album",
            "Nobody",
        ));

        let err = orch.resolve_trawl(&mix).await.expect_err("must error");
        assert!(
            err.to_string().contains("No songs found for the mix"),
            "expected generic empty error, got: {err}"
        );
    }

    /// The max-tracks cap truncates the blended output — Interleave order
    /// survives into the head (one per seed, crate order).
    #[tokio::test]
    async fn resolve_trawl_caps_total_tracks_after_blending() {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);

        let mut mix = TrawlCrate {
            max_tracks: crate::types::trawl::TrawlMaxTracks::T25,
            ..TrawlCrate::default()
        };
        for i in 0..30 {
            mix.add(song_seed(&format!("s{i}"), 200));
        }

        let out = orch.resolve_trawl(&mix).await.expect("resolves");
        assert_eq!(out.len(), 25, "capped after blend");
        let ids: Vec<String> = out.iter().map(|s| s.id.clone()).collect();
        let expected: Vec<String> = (0..25).map(|i| format!("s{i}")).collect();
        assert_eq!(
            ids, expected,
            "blend order survives into the truncated head"
        );
    }

    #[test]
    fn empty_trawl_error_names_the_active_filters() {
        use crate::types::trawl::{TrawlMaxLength, TrawlRatingFilter};

        let min_only = empty_trawl_error(
            12,
            TrawlMinLength::S60,
            TrawlMaxLength::Off,
            TrawlRatingFilter::Off,
        );
        assert!(
            min_only.to_string().contains("under 1:00"),
            "min-length case names the threshold, got: {min_only}"
        );
        let max_only = empty_trawl_error(
            12,
            TrawlMinLength::Off,
            TrawlMaxLength::S480,
            TrawlRatingFilter::Off,
        );
        assert!(
            max_only.to_string().contains("over 8:00"),
            "max-length case names the threshold, got: {max_only}"
        );
        let rating_only = empty_trawl_error(
            12,
            TrawlMinLength::Off,
            TrawlMaxLength::Off,
            TrawlRatingFilter::R4,
        );
        assert!(
            rating_only.to_string().contains("4 stars and up"),
            "rating-only case names the filter, got: {rating_only}"
        );
        let unrated_only = empty_trawl_error(
            12,
            TrawlMinLength::Off,
            TrawlMaxLength::Off,
            TrawlRatingFilter::Unrated,
        );
        assert!(
            unrated_only.to_string().contains("already has a rating"),
            "unrated-only case says why nothing survived, got: {unrated_only}"
        );
        let combo = empty_trawl_error(
            12,
            TrawlMinLength::S60,
            TrawlMaxLength::S480,
            TrawlRatingFilter::Off,
        );
        assert!(
            combo.to_string().contains("the active filters"),
            "multi-filter case collapses honestly, got: {combo}"
        );
        let unrated_combo = empty_trawl_error(
            12,
            TrawlMinLength::S60,
            TrawlMaxLength::Off,
            TrawlRatingFilter::Unrated,
        );
        assert!(
            unrated_combo.to_string().contains("the active filters"),
            "Unrated must count as active in the filter tally, got: {unrated_combo}"
        );
        let generic = empty_trawl_error(
            0,
            TrawlMinLength::S60,
            TrawlMaxLength::S480,
            TrawlRatingFilter::R4,
        );
        assert!(generic.to_string().contains("No songs found for the mix"));
        let all_off = empty_trawl_error(
            12,
            TrawlMinLength::Off,
            TrawlMaxLength::Off,
            TrawlRatingFilter::Off,
        );
        assert!(
            all_off.to_string().contains("No songs found for the mix"),
            "filters off cannot blame the filters"
        );
    }

    // ---- bounded, ordered resolution -------------------------------------

    use std::time::Duration;

    use crate::services::api::{CONCURRENT_REQUESTS, test_server::ScriptedServer};

    /// A server whose every album holds one song, `<album id>-s`, and whose
    /// album `al0` answers last.
    async fn one_song_albums_server() -> ScriptedServer {
        ScriptedServer::start_concurrent(
            |r| {
                if r.param("album_id").as_deref() == Some("al0") {
                    Duration::from_millis(150)
                } else {
                    Duration::from_millis(30)
                }
            },
            |r| {
                let album = r.param("album_id").unwrap_or_default();
                let song = serde_json::json!([{
                    "id": format!("{album}-s"), "title": "T", "albumId": album,
                    "duration": 200,
                }]);
                (200, song.to_string())
            },
        )
        .await
    }

    async fn resumed_fixtures(
        server: &ScriptedServer,
    ) -> (AuthGateway, AlbumsService, ArtistsService) {
        let (auth, albums, artists) = make_orchestrator_fixtures();
        auth.resume_session(
            server.base_url.clone(),
            "u".into(),
            "jwt".into(),
            "u=u".into(),
        )
        .await
        .expect("a resumed session seeds the API client");
        (auth, albums, artists)
    }

    /// More than one request at once (not one after another), never more
    /// than [`CONCURRENT_REQUESTS`]. Not an exact count: on a loaded test
    /// runner the short requests can finish before the last of a group is
    /// read.
    fn assert_overlapped_and_bounded(server: &ScriptedServer) {
        let most = server.max_in_flight();
        assert!(
            (2..=CONCURRENT_REQUESTS).contains(&most),
            "{most} requests at once"
        );
    }

    fn album_ids(range: std::ops::Range<usize>) -> Vec<String> {
        range.map(|i| format!("al{i}")).collect()
    }

    /// A selection's items are asked about four at a time, not one after
    /// another, and their songs still come in the selection's order (it is
    /// the queue's order), even when the first album answers last.
    #[tokio::test]
    async fn resolve_batch_asks_four_items_at_a_time_and_keeps_their_order() {
        let server = one_song_albums_server().await;
        let (auth, albums, artists) = resumed_fixtures(&server).await;
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);
        let mut payload = BatchPayload::new().with_item(BatchItem::Song(Box::new(
            Song::test_default("first", "First"),
        )));
        for id in album_ids(0..8) {
            payload = payload.with_item(BatchItem::Album(id));
        }
        payload = payload.with_item(BatchItem::Song(Box::new(Song::test_default(
            "last", "Last",
        ))));

        let out = orch.resolve_batch(payload).await.expect("resolves");

        let ids: Vec<&str> = out.iter().map(|s| s.id.as_str()).collect();
        let mut expected = vec!["first".to_owned()];
        expected.extend(album_ids(0..8).iter().map(|id| format!("{id}-s")));
        expected.push("last".to_owned());
        assert_eq!(ids, expected);
        assert_overlapped_and_bounded(&server);
    }

    /// A Trawl crate's seeds are asked about the same way: four at a time,
    /// blended in the crate's order.
    #[tokio::test]
    async fn resolve_trawl_asks_four_seeds_at_a_time_in_crate_order() {
        let server = one_song_albums_server().await;
        let (auth, albums, artists) = resumed_fixtures(&server).await;
        let orch = LibraryOrchestrator::new(&auth, &albums, &artists);
        let mut mix = TrawlCrate::default();
        for id in album_ids(0..6) {
            mix.add(TrawlSeed::new(BatchItem::Album(id.clone()), &id, "Artist"));
        }

        let out = orch.resolve_trawl(&mix).await.expect("resolves");

        let ids: Vec<&str> = out.iter().map(|s| s.id.as_str()).collect();
        let expected: Vec<String> = album_ids(0..6).iter().map(|id| format!("{id}-s")).collect();
        assert_eq!(ids, expected);
        assert_overlapped_and_bounded(&server);
    }
}
