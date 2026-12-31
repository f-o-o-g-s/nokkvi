//! Artists service — data loading and UI projection
//!
//! `ArtistsService` loads artists and their albums/songs via the Navidrome API,
//! projecting `Artist` models into `ArtistUIViewData` for the view layer.

use anyhow::Result;
use tracing::trace;

use crate::{
    backend::{auth::AuthGateway, lazy_authed_service::LazyAuthedService},
    services::api::artists::ArtistsApiService,
    types::{album::Album, artist::Artist, library_query::LibraryQuery, reactive::ReactiveInt},
};

/// UI-specific view data for artists
/// UI-projected data
#[derive(Debug, Clone, Default)]
pub struct ArtistUIViewData {
    pub id: String,
    pub name: String,
    pub album_count: u32,
    pub song_count: u32,
    pub is_starred: bool,
    pub image_url: Option<String>, // Large image URL (for detail view)
    pub artwork_url: Option<String>, // Mini artwork URL (for slot list slots)
    pub rating: Option<u32>,
    pub play_count: Option<u32>,
    pub play_date: Option<String>,
    pub size: Option<u64>,
    pub mbz_artist_id: Option<String>,
    pub biography: Option<String>,
    pub external_url: Option<String>,
    /// Navidrome 0.64 image info (default on older servers).
    pub image: crate::types::image_info::ImageInfo,
    /// Pre-lowercased search index — see `crate::utils::search::Searchable`.
    pub searchable_lower: String,
}

impl ArtistUIViewData {
    /// The outside poster link for the artist (`image_url`, picked by
    /// [`crate::types::artist::Artist::poster`]: large, else medium).
    pub fn poster(&self) -> Option<&str> {
        self.image_url.as_deref().filter(|link| !link.is_empty())
    }
}

impl crate::backend::Starable for ArtistUIViewData {
    fn entity_id(&self) -> &str {
        &self.id
    }
    fn set_starred(&mut self, starred: bool) {
        self.is_starred = starred;
    }
    fn display_label(&self) -> String {
        self.name.clone()
    }
}

impl crate::backend::Ratable for ArtistUIViewData {
    fn entity_id(&self) -> &str {
        &self.id
    }
    fn set_rating(&mut self, rating: Option<u32>) {
        self.rating = rating;
    }
    fn display_label(&self) -> String {
        self.name.clone()
    }
}

impl From<Artist> for ArtistUIViewData {
    fn from(a: Artist) -> Self {
        // One pick with the thumbnails (`Artist::poster`), so a row's panel
        // and its thumbnail show the same picture.
        let image_url = a.poster().map(str::to_owned);
        let artwork_url = a
            .small_image_url
            .clone()
            .or_else(|| a.medium_image_url.clone());
        let album_count = a.get_album_count();
        let song_count = a.get_song_count();
        let is_starred = a.is_starred();
        let searchable_lower = crate::utils::search::build_searchable_lower(&[&a.name]);
        Self {
            id: a.id,
            name: a.name,
            album_count,
            song_count,
            is_starred,
            image_url,
            artwork_url,
            rating: a.rating,
            play_count: a.play_count,
            play_date: a.play_date,
            size: a.size,
            mbz_artist_id: a.mbz_artist_id,
            biography: a.biography,
            external_url: a.external_url,
            image: a.image,
            searchable_lower,
        }
    }
}

impl crate::utils::search::Searchable for ArtistUIViewData {
    fn matches_query(&self, query_lower: &str) -> bool {
        self.searchable_lower.contains(query_lower)
    }
}

#[derive(Clone)]
pub struct ArtistsService {
    /// Lazily-initialized API service paired with its shared `AuthGateway`.
    /// Built on first `get_service()` call via `ArtistsApiService::new`.
    inner: LazyAuthedService<ArtistsApiService>,

    // Reactive properties
    pub total_count: ReactiveInt,
}

impl Default for ArtistsService {
    fn default() -> Self {
        Self::new()
    }
}

impl ArtistsService {
    pub fn new() -> Self {
        Self {
            inner: LazyAuthedService::new(ArtistsApiService::new),
            total_count: ReactiveInt::new(0),
        }
    }

    /// Associate an authentication gateway.
    pub fn with_auth(mut self, auth: AuthGateway) -> Self {
        self.inner = self.inner.with_auth(auth);
        self
    }

    /// Get the initialized API service, lazily creating it on first call.
    async fn get_service(&self) -> Result<&ArtistsApiService> {
        self.inner.get().await
    }

    /// Load a specific page of artists with explicit offset/limit, scoped to
    /// the given `library_ids` via the orthogonal Native API filter. An
    /// empty slice omits the param entirely (Navidrome auto-scopes to
    /// libraries the user can access).
    pub async fn load_raw_artists_page_with_libraries(
        &self,
        query: &LibraryQuery<'_>,
        album_artists_only: bool,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Artist>> {
        let service = self.get_service().await?;

        match service
            .load_artists(query, album_artists_only, Some(offset), Some(limit))
            .await
        {
            Ok((artists, total_count)) => {
                self.total_count.set(total_count as i32);
                trace!(
                    " ArtistsService.load_raw_artists_page_with_libraries: offset={}, limit={}, got={}, total={}",
                    offset,
                    limit,
                    artists.len(),
                    total_count
                );
                Ok(artists)
            }
            Err(e) => Err(e),
        }
    }

    /// Get total count (reactive property)
    pub fn get_total_count(&self) -> i32 {
        self.total_count.get()
    }

    /// Load albums for a specific artist
    pub async fn load_artist_albums(&self, artist_id: &str) -> Result<Vec<Album>> {
        let service = self.get_service().await?;
        service.load_artist_albums(artist_id).await
    }

    /// Every song on every album the artist's row lists (the albums
    /// `/api/album?artist_id=` returns: their own and the ones they appear
    /// on, whole, as the Artists view shows them), sorted by album name,
    /// disc and track.
    ///
    /// Two queries' worth of requests: the album list, then the albums'
    /// songs a batch at a time
    /// ([`crate::services::api::songs::SongsApiService::load_songs_of_albums`]).
    /// Until 2026-12-13 it asked album by album, one request after another,
    /// and an album the server failed dropped out with no log and no toast;
    /// now a failed request fails the load.
    pub async fn load_artist_songs(
        &self,
        artist_id: &str,
    ) -> Result<Vec<crate::types::song::Song>> {
        let albums = self.load_artist_albums(artist_id).await?;
        let songs_service = self
            .inner
            .build_authed(crate::services::api::songs::SongsApiService::new)
            .await?;
        let album_ids: Vec<&str> = albums.iter().map(|album| album.id.as_str()).collect();
        let mut songs = songs_service.load_songs_of_albums(&album_ids).await?;
        sort_artist_songs(&mut songs, &album_ids);
        Ok(songs)
    }
}

/// Sort an artist's songs by album name, disc and track. Albums that share
/// a name keep the album list's order (newest first) rather than taking
/// turns track by track.
fn sort_artist_songs(songs: &mut [crate::types::song::Song], album_ids: &[&str]) {
    let place: std::collections::HashMap<&str, usize> = album_ids
        .iter()
        .enumerate()
        .map(|(index, id)| (*id, index))
        .collect();
    songs.sort_by(|a, b| {
        let album_place = |song: &crate::types::song::Song| {
            song.album_id
                .as_deref()
                .and_then(|id| place.get(id).copied())
                .unwrap_or(usize::MAX)
        };
        a.album
            .cmp(&b.album)
            .then_with(|| album_place(a).cmp(&album_place(b)))
            .then_with(|| a.disc.unwrap_or(1).cmp(&b.disc.unwrap_or(1)))
            .then_with(|| a.track.unwrap_or(0).cmp(&b.track.unwrap_or(0)))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        services::api::test_server::{Recorded, ScriptedServer},
        types::error::NokkviError,
    };

    /// Every value of a repeated query parameter (`album_id`).
    fn values(request: &Recorded, name: &str) -> Vec<String> {
        url::form_urlencoded::parse(request.query.as_bytes())
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
            .collect()
    }

    /// Songs for the albums a `/api/song` request names: `tracks` per album,
    /// in Navidrome's album order.
    fn songs_of(request: &Recorded, tracks: u32) -> String {
        let rows: Vec<_> = values(request, "album_id")
            .iter()
            .flat_map(|album| {
                (1..=tracks).map(move |track| {
                    serde_json::json!({
                        "id": format!("{album}-t{track}"),
                        "title": "T",
                        "album": album_name(album),
                        "albumId": album,
                        "discNumber": 1,
                        "trackNumber": track,
                    })
                })
            })
            .collect();
        serde_json::Value::Array(rows).to_string()
    }

    /// Two albums share a name, as a reissue or a live album often does.
    fn album_name(album: &str) -> &'static str {
        match album {
            "a1" => "Beta",
            _ => "Alpha",
        }
    }

    async fn artists_service(server: &ScriptedServer) -> ArtistsService {
        let auth = AuthGateway::new().expect("auth gateway");
        auth.resume_session(
            server.base_url.clone(),
            "alice".to_owned(),
            "not-a-jwt".to_owned(),
            "u=alice&t=x&s=y".to_owned(),
        )
        .await
        .expect("resume");
        ArtistsService::new().with_auth(auth)
    }

    /// `albums` album rows, newest first (the list's `max_year DESC`).
    fn album_list(albums: &[&str]) -> String {
        let rows: Vec<_> = albums
            .iter()
            .map(|id| serde_json::json!({"id": id, "name": album_name(id)}))
            .collect();
        serde_json::Value::Array(rows).to_string()
    }

    /// An artist's songs take the album list and then one song request for
    /// all of its albums, not one request per album. They come sorted by
    /// album name, disc and track, and two albums with the same name stay
    /// apart (newest first, as the album list has them) instead of taking
    /// turns track by track.
    #[tokio::test]
    async fn an_artists_songs_come_in_one_request_after_the_album_list() {
        let server = ScriptedServer::start(|r| {
            if r.is("GET", "/api/album") {
                return (200, album_list(&["a1", "a3", "a2"]));
            }
            if r.is("GET", "/api/song") {
                return (200, songs_of(r, 2));
            }
            (404, "{}".to_owned())
        })
        .await;
        let artists = artists_service(&server).await;

        let songs = artists.load_artist_songs("ar1").await.expect("loads");

        let ids: Vec<&str> = songs.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["a3-t1", "a3-t2", "a2-t1", "a2-t2", "a1-t1", "a1-t2"]);
        let requests = server.requests();
        assert_eq!(requests.len(), 2, "the album list, then one song request");
        assert_eq!(requests[0].param("artist_id").as_deref(), Some("ar1"));
        assert_eq!(values(&requests[1], "album_id"), ["a1", "a3", "a2"]);
    }

    /// An artist with more albums than one request names asks for them a
    /// batch at a time and loses none.
    #[tokio::test]
    async fn a_long_discography_is_asked_for_a_batch_of_albums_at_a_time() {
        const ALBUMS: usize = 120;
        let album_ids: Vec<String> = (0..ALBUMS).map(|i| format!("x{i:03}")).collect();
        let list = {
            let refs: Vec<&str> = album_ids.iter().map(String::as_str).collect();
            album_list(&refs)
        };
        let server = ScriptedServer::start(move |r| {
            if r.is("GET", "/api/album") {
                return (200, list.clone());
            }
            if r.is("GET", "/api/song") {
                return (200, songs_of(r, 1));
            }
            (404, "{}".to_owned())
        })
        .await;
        let artists = artists_service(&server).await;

        let songs = artists.load_artist_songs("ar1").await.expect("loads");

        assert_eq!(songs.len(), ALBUMS);
        let requests = server.requests();
        let per_request: Vec<usize> = requests[1..]
            .iter()
            .map(|r| values(r, "album_id").len())
            .collect();
        assert_eq!(per_request, [50, 50, 20]);
    }

    /// A song request the server fails fails the whole load: the albums it
    /// named used to drop out of the play with no log and no toast. A
    /// rejected session stays a rejected session, so the UI drops to login.
    #[tokio::test]
    async fn a_failed_song_request_fails_the_artist() {
        for (status, unauthorized) in [(500, false), (401, true)] {
            let server = ScriptedServer::start(move |r| {
                if r.is("GET", "/api/album") {
                    return (200, album_list(&["a1", "a2"]));
                }
                (status, r#"{"error":"boom"}"#.to_owned())
            })
            .await;
            let artists = artists_service(&server).await;

            let error = artists
                .load_artist_songs("ar1")
                .await
                .expect_err("a failed album is no partial artist");
            assert_eq!(
                NokkviError::is_unauthorized(&error),
                unauthorized,
                "{status}: {error:#}"
            );
        }
    }
}
