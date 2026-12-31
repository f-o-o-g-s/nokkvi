//! Albums service — data loading, on-demand artwork fetching, and UI projection
//!
//! `AlbumsService` loads albums via the Navidrome API and projects `Album`
//! models into `AlbumUIViewData` for the view layer. Artwork is fetched
//! on-demand from Navidrome (no client-side persistent cache); UI Handle
//! maps in `ArtworkState` provide session-scoped render caching.

use std::sync::Arc;

use anyhow::Result;
use tokio::sync::Semaphore;
use tracing::trace;

use crate::{
    backend::{auth::AuthGateway, lazy_authed_service::LazyAuthedService},
    services::api::albums::AlbumsApiService,
    types::{
        album::{Album, AlbumInfo},
        library_query::LibraryQuery,
        reactive::ReactiveInt,
    },
    utils::url_redaction::redact_subsonic_url,
};

/// A `200 OK` response whose body is not an image — e.g. Navidrome answers a
/// `getCoverArt` failure with a Subsonic JSON error doc (code 70, since we pass
/// `f=json`). This is DETERMINISTIC: retrying re-fetches the identical body, so
/// `fetch_artwork_by_url_with_retry` fails fast on it (1 request) instead of
/// burning all 3 attempts, while genuinely-transient errors (429 throttle,
/// timeout, empty body) stay retryable.
#[derive(Debug, thiserror::Error)]
#[error("artwork response was not an image (content-type={content_type}): {snippet}")]
struct NonImageResponse {
    content_type: String,
    snippet: String,
}

/// True if `err` is a DETERMINISTIC "no image at this id" failure — a Navidrome
/// code-70 / non-image 200 body (see [`NonImageResponse`]) — as opposed to a
/// TRANSIENT error (HTTP 429 throttle, timeout, empty body) that a retry or a
/// later prefetch revisit could resolve. The UI artwork negative cache keys off
/// this so a transient drop is never negatively cached (which would otherwise
/// permanently blank a thumbnail that actually has art).
pub fn is_missing_artwork(err: &anyhow::Error) -> bool {
    err.downcast_ref::<NonImageResponse>().is_some()
}

/// UI-specific view data for albums
/// UI-projected data
#[derive(Debug, Clone, Default)]
pub struct AlbumUIViewData {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub artist_id: String,
    pub song_count: u32,
    pub artwork_url: String,
    /// This release's year. `None` for an undated album: the server sends 0.
    pub year: Option<u32>,
    pub genre: Option<String>,
    pub genres: Option<String>,
    pub duration: Option<f64>,
    pub is_starred: bool,
    pub play_count: Option<u32>,
    pub created_at: Option<String>,
    pub play_date: Option<String>,
    pub rating: Option<u32>,
    pub compilation: Option<bool>,
    pub size: Option<u64>,
    pub updated_at: Option<String>,
    pub mbz_album_id: Option<String>,
    pub release_type: Option<String>,
    pub comment: Option<String>,
    /// The notes Navidrome's agents fetched for the album, as plain text
    /// (the native row's `description`). `None` until some client has asked
    /// the server about the album: see [`AlbumInfo`].
    pub notes: Option<String>,
    /// The agents' page for the album (the native row's `externalUrl`),
    /// filled together with the notes.
    pub external_url: Option<String>,
    pub tags: Vec<(String, String)>,
    pub participants: Vec<(String, String)>,
    /// Ids of the album's album artists (the `albumartist` participants, else
    /// `albumArtistId`); empty when the server names none. Tells an artist's
    /// own albums from the ones they only appear on.
    pub album_artist_ids: Vec<String>,
    /// The album's MusicBrainz release types, normalized (`releasetype` tag,
    /// else `mbzAlbumType`); a tagger's junk values are dropped.
    pub release_types: Vec<crate::types::discography::ReleaseType>,
    /// The `albumversion` tag ("Deluxe Edition").
    pub version: Option<String>,
    /// The `recordlabel` tag's values.
    pub record_label: Option<String>,
    /// The `explicitstatus` tag marks the album explicit.
    pub explicit: bool,
    /// Raw release date string from Navidrome (ISO 8601, e.g. "2023-11-05")
    pub release_date: Option<String>,
    /// Raw original date string (e.g. "1973-03-24" for a remaster's original release)
    pub original_date: Option<String>,
    /// Original release year (Feishin uses max_original_year). `None` when
    /// the tags carry no original date: the server sends 0 then.
    pub original_year: Option<u32>,
    /// Navidrome 0.64 image info (default on older servers).
    pub image: crate::types::image_info::ImageInfo,
    /// Pre-lowercased search index — built once at construction so the filter
    /// loop avoids per-keystroke `to_lowercase()` allocations. See
    /// `crate::utils::search::Searchable`.
    pub searchable_lower: String,
}

impl AlbumUIViewData {
    /// Convert an `Album` model into UI view data, building the artwork URL.
    pub fn from_album(album: &Album, server_url: &str, subsonic_credential: &str) -> Self {
        let art_id = album.cover_art.as_deref().unwrap_or(&album.id);
        // Carry the album's artwork version (its image hash on Navidrome
        // 0.64+, else `updated_at`) so that when the server-side cover
        // changes, the grid thumbnail URL changes too — the version-aware
        // prefetch dedup then treats it as a genuine miss and re-fetches
        // (N17).
        //
        // Art the server marked absent (Navidrome 0.64+) gets no URL at all:
        // every prefetch path skips an empty URL, so nothing requests the
        // server's placeholder and the row keeps nokkvi's own empty state.
        let artwork_url = if album.image.image_absent {
            String::new()
        } else {
            crate::utils::artwork_url::build_cover_art_url_with_timestamp(
                art_id,
                server_url,
                subsonic_credential,
                Some(crate::utils::artwork_url::THUMBNAIL_SIZE),
                crate::types::image_info::artwork_version(
                    &album.image,
                    album.updated_at.as_deref(),
                )
                .as_deref(),
            )
        };
        // Build genres display string: "Black Metal • Heavy Metal • Rock"
        let genres = album.genres.as_ref().map(|g| {
            g.iter()
                .map(|genre| genre.name.as_str())
                .collect::<Vec<_>>()
                .join(" \u{2022} ")
        });

        // Flatten tags HashMap into sorted (key, value) pairs for the Tags section
        let tags = Self::flatten_album_tags(album.tags.as_ref());

        // Flatten participants into sorted (role, names) pairs
        let participants = crate::backend::flatten_participants(album.participants.as_ref());

        let album_artist_ids = Self::album_artist_ids(album);
        let release_types = crate::types::discography::release_types(
            album.tags.as_ref(),
            album.mbz_album_type.as_deref(),
        );
        let version =
            crate::types::discography::first_tag_value(album.tags.as_ref(), "albumversion");
        let record_label =
            crate::types::discography::joined_tag_values(album.tags.as_ref(), "recordlabel");
        let explicit = crate::types::discography::is_explicit(album.tags.as_ref());

        let name = album.name.clone();
        let artist = album.display_artist().to_string();
        let searchable_lower = crate::utils::search::build_searchable_lower(&[&name, &artist]);

        Self {
            id: album.id.clone(),
            name,
            artist,
            artist_id: album
                .album_artist_id
                .clone()
                .or_else(|| album.artist_id.clone())
                .unwrap_or_default(),
            artwork_url,
            song_count: album.song_count.unwrap_or(0),
            year: known_year([album.year, album.max_year]),
            genre: album.genre.clone(),
            genres,
            duration: album.duration,
            is_starred: album.is_starred(),
            play_count: album.play_count,
            created_at: album.created_at.clone(),
            play_date: album.play_date.clone(),
            rating: album.rating,
            compilation: album.compilation,
            size: album.size,
            updated_at: album.updated_at.clone(),
            mbz_album_id: album.mbz_album_id.clone(),
            release_type: album.mbz_album_type.clone(),
            comment: album.comment.clone(),
            notes: crate::types::album::plain_notes(album.description.as_deref()),
            external_url: album
                .external_url
                .clone()
                .filter(|url| !url.trim().is_empty()),
            tags,
            participants,
            album_artist_ids,
            release_types,
            version,
            record_label,
            explicit,
            release_date: album.release_date.clone(),
            original_date: album.original_date.clone(),
            original_year: known_year([album.max_original_year]),
            image: album.image.clone(),
            searchable_lower,
        }
    }

    /// The album's date as the artwork panel shows it: the original release
    /// date when the tags carry one, else this release's date, else the
    /// year. An original date from another year than this release gets the
    /// release year in brackets ("Jun 29, 1994 (2024)" for a reissue). The
    /// bracket is judged by the date shown, so a release date never has its
    /// own year repeated. `None` for an undated album.
    pub fn date_line(&self) -> Option<String> {
        use crate::utils::formatters::format_release_date;

        fn present(date: Option<&String>) -> Option<&str> {
            date.map(|date| date.trim()).filter(|date| !date.is_empty())
        }
        let beside_release_year =
            |shown: String, original_year: Option<u32>| match (original_year, self.year) {
                (Some(original), Some(release)) if original != release => {
                    format!("{shown} ({release})")
                }
                _ => shown,
            };

        if let Some(original) = present(self.original_date.as_ref()) {
            // The date's own year; the tracks' latest original year only
            // when the date does not start with one.
            let year = leading_year(original).or(self.original_year);
            Some(beside_release_year(format_release_date(original), year))
        } else if let Some(release) = present(self.release_date.as_ref()) {
            Some(format_release_date(release))
        } else if let Some(original) = self.original_year {
            Some(beside_release_year(original.to_string(), Some(original)))
        } else {
            self.year.map(|year| year.to_string())
        }
    }

    /// The notes and the page to show for this album, each from the row when
    /// it has one, else from the `getAlbumInfo2` answer fetched this session.
    /// The row is empty until some client has asked. Once it is filled it
    /// wins: the fetch returns what the row's columns held, and a refresh the
    /// fetch queued reaches the row through the reload the server's
    /// broadcast triggers.
    ///
    /// The page is for opening (`xdg-open`), so only an http(s) link is
    /// offered, from the row and from the fetched answer alike.
    pub fn notes_and_link<'a>(
        &'a self,
        fetched: Option<&'a AlbumInfo>,
    ) -> (Option<&'a str>, Option<&'a str>) {
        let web = |url: Option<&'a String>| {
            url.map(String::as_str)
                .filter(|url| crate::utils::server_url::has_http_scheme(url))
        };
        let notes = self
            .notes
            .as_deref()
            .or_else(|| fetched.and_then(|info| info.notes.as_deref()));
        let link = web(self.external_url.as_ref())
            .or_else(|| web(fetched.and_then(|info| info.external_url.as_ref())));
        (notes, link)
    }

    /// The ids of the album's album artists: its `albumartist` participants,
    /// or `albumArtistId` alone when the server sent no participants.
    fn album_artist_ids(album: &Album) -> Vec<String> {
        let from_participants: Vec<String> = album
            .participants
            .as_ref()
            .and_then(|roles| roles.get("albumartist"))
            .map(|artists| {
                artists
                    .iter()
                    .map(|artist| artist.id.clone())
                    .filter(|id| !id.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if !from_participants.is_empty() {
            return from_participants;
        }
        album
            .album_artist_id
            .iter()
            .filter(|id| !id.is_empty())
            .cloned()
            .collect()
    }

    /// Flatten album tags HashMap into sorted (label, value) pairs for display.
    /// Filters out keys already shown as dedicated fields.
    fn flatten_album_tags(
        tags: Option<&std::collections::HashMap<String, Vec<String>>>,
    ) -> Vec<(String, String)> {
        let Some(map) = tags else {
            return Vec::new();
        };

        // Keys already displayed as dedicated fields — skip them
        // Also skip keys that Feishin extracts into dedicated fields
        const SKIP_KEYS: &[&str] = &[
            "genre",
            "artist",
            "albumartist",
            "album",
            "date",
            "comment",
            "recordlabel",
            "releasetype",
            "albumversion",
        ];

        let mut pairs: Vec<(String, String)> = map
            .iter()
            .filter(|(k, _)| !SKIP_KEYS.contains(&k.to_lowercase().as_str()))
            .map(|(k, v)| {
                // Title-case the key for display
                let label = k
                    .split('_')
                    .flat_map(|word| word.split(' '))
                    .filter(|w| !w.is_empty())
                    .map(|word| {
                        let mut chars = word.chars();
                        match chars.next() {
                            Some(c) => {
                                let upper: String = c.to_uppercase().collect();
                                format!("{upper}{}", chars.collect::<String>())
                            }
                            None => String::new(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                let value = v.join(" \u{2022} ");
                (label, value)
            })
            .collect();

        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        pairs
    }
}

/// The first of `years` the server knows. Navidrome sends 0 for a year it
/// has no tag for (an album with no original date has `maxOriginalYear: 0`):
/// that is no year, never the year 0.
fn known_year<const N: usize>(years: [Option<u32>; N]) -> Option<u32> {
    years.into_iter().flatten().find(|year| *year > 0)
}

/// The year a date string starts with ("1994-06-29", "1996").
fn leading_year(date: &str) -> Option<u32> {
    known_year([date.get(..4).and_then(|year| year.parse().ok())])
}

impl crate::backend::Starable for AlbumUIViewData {
    fn entity_id(&self) -> &str {
        &self.id
    }
    fn set_starred(&mut self, starred: bool) {
        self.is_starred = starred;
    }
    fn display_label(&self) -> String {
        format!("{} - {}", self.name, self.artist)
    }
}

impl crate::backend::Ratable for AlbumUIViewData {
    fn entity_id(&self) -> &str {
        &self.id
    }
    fn set_rating(&mut self, rating: Option<u32>) {
        self.rating = rating;
    }
    fn display_label(&self) -> String {
        format!("{} - {}", self.name, self.artist)
    }
}

impl crate::utils::search::Searchable for AlbumUIViewData {
    fn matches_query(&self, query_lower: &str) -> bool {
        self.searchable_lower.contains(query_lower)
    }
}

/// Cap on simultaneously in-flight `getCoverArt` requests issued by this
/// process. Sized well below Navidrome's default throttle (`max(2, NumCPU/2)`
/// in-flight + 100 backlog) so a worst-case settle from a 25-slot viewport
/// (~250 fetches in a single tick) drains as a queue on our side instead of
/// flooding Navidrome's backlog and tripping HTTP 429s. Leaves ~85+ backlog
/// slots free for other clients/instances. The retry layer above this is
/// kept as belt-and-braces for genuine transient failures.
const ARTWORK_CONCURRENCY_LIMIT: usize = 16;

/// Cap on bytes buffered from an arbitrary EXTERNAL image URL (a radio
/// stream's ICY now-playing art). A station's `StreamUrl` points at an
/// untrusted host, so the body read is chunk-capped to bound the buffer; with
/// the artwork client's connect/read timeouts this bounds a hostile or slow
/// host.
const MAX_EXTERNAL_IMAGE_BYTES: usize = 4 * 1024 * 1024;

/// Concurrency cap for untrusted EXTERNAL image fetches (radio ICY art), kept
/// SEPARATE from [`ARTWORK_CONCURRENCY_LIMIT`] so a hostile/slow station can
/// never starve the credentialed `getCoverArt` cover-art permits.
const EXTERNAL_IMAGE_CONCURRENCY_LIMIT: usize = 3;

/// Overall wall-clock deadline for one untrusted external image fetch. ICY
/// now-playing art is small, so this never cuts a legitimate fetch, but it
/// stops a slow-drip host from holding a permit/connection indefinitely (the
/// shared client's `read_timeout` is inactivity-based, not total elapsed).
const EXTERNAL_IMAGE_FETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Blocked IPv4 ranges for the SSRF guard: the std-classified loopback /
/// private / link-local / unspecified / broadcast addresses, plus three ranges
/// std does not yet expose as stable but that still resolve to local/internal
/// infrastructure — CGNAT/shared `100.64.0.0/10`, benchmarking `198.18.0.0/15`,
/// and the limited broadcast `255.255.255.255` (covered by `is_broadcast`).
fn ipv4_is_blocked(ip: std::net::Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || (o[0] == 100 && (o[1] & 0xc0) == 0x40) // 100.64.0.0/10 (CGNAT / shared)
        || (o[0] == 198 && (o[1] & 0xfe) == 18) //   198.18.0.0/15 (benchmarking)
}

/// Basic SSRF guard for the untrusted external-image path: refuse a URL whose
/// host is a literal private / loopback / link-local / unspecified IP, the
/// reserved `localhost` name, or that is unparseable. Other domains are
/// deliberately NOT resolved (avoids DNS lookups + TOCTOU); the residual is a
/// blind, no-credential, no-feedback GET to a public host, which is no worse
/// than what any webpage's `<img src>` already permits. This blocks the
/// realistic direct `http://127.0.0.1/…` / `http://localhost/…` /
/// `http://192.168.x/…` case a malicious radio station could put in its ICY
/// `StreamUrl`, including the IPv4-mapped-IPv6 (`[::ffff:127.0.0.1]`) alternate
/// encoding the kernel routes back to IPv4. The fetch client re-runs this guard
/// on every redirect hop (see [`AlbumsService::new`]), so a public host can't
/// `302` past it.
///
/// `pub(crate)` so the lyrics LRCLIB fetch (`services::lyrics_source`) reuses
/// the same guard + redirect policy rather than duplicating it.
pub(crate) fn external_host_is_blocked(url_str: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url_str) else {
        return true;
    };
    match parsed.host() {
        Some(url::Host::Ipv4(ip)) => ipv4_is_blocked(ip),
        Some(url::Host::Ipv6(ip)) => {
            // Native IPv6 loopback/unspecified/ULA/link-local first — checked
            // before the embedded-IPv4 fold so `::1`/`::` aren't misread as the
            // IPv4 `0.0.0.1`/`0.0.0.0`.
            if ip.is_loopback() || ip.is_unspecified() {
                return true;
            }
            let seg = ip.segments();
            if (seg[0] & 0xfe00) == 0xfc00  // unique-local  fc00::/7
                || (seg[0] & 0xffc0) == 0xfe80
            // link-local    fe80::/10
            {
                return true;
            }
            // An embedded-IPv4 address — IPv4-mapped (`::ffff:a.b.c.d`) OR the
            // deprecated IPv4-compatible (`::a.b.c.d`) form — is routed to IPv4
            // by the kernel, so a private/loopback literal in either encoding
            // must be blocked. `to_ipv4()` covers both (it returns `None` for a
            // genuine global IPv6, which then falls through to "allowed").
            match ip.to_ipv4() {
                Some(v4) => ipv4_is_blocked(v4),
                None => false,
            }
        }
        // A domain is allowed (deliberately unresolved — see above) EXCEPT the
        // reserved `localhost` / `*.localhost` names (RFC 6761): they denote the
        // loopback interface with no DNS, the most realistic direct-loopback
        // form, so the comment's stated guarantee actually holds.
        Some(url::Host::Domain(d)) => {
            let d = d.trim_end_matches('.').to_ascii_lowercase();
            d == "localhost" || d.ends_with(".localhost")
        }
        None => true,
    }
}

/// Shared base builder for both artwork HTTP clients. Carries the common
/// user-agent and the connect/read timeouts that bound a stalled socket so a
/// flaky host can't pin a concurrency permit indefinitely (`read_timeout` fires
/// on inactivity, not total elapsed, so a slow-but-progressing large cover still
/// completes). Both the credentialed `getCoverArt` client and the untrusted
/// external-image client start from this so their stall behavior can't drift
/// apart; the external client then layers its per-hop SSRF redirect policy on
/// top.
///
/// `pub(crate)` so the lyrics LRCLIB fetch reuses the same user-agent + stall
/// timeouts as a base for its own redirect-guarded client.
pub(crate) fn artwork_client_base() -> reqwest::ClientBuilder {
    crate::utils::http::client_base().read_timeout(std::time::Duration::from_secs(20))
}

#[derive(Clone)]
pub struct AlbumsService {
    /// Lazily-initialized API service paired with its shared `AuthGateway`.
    /// Built on first `get_service()` call via `AlbumsApiService::new`.
    inner: LazyAuthedService<AlbumsApiService>,

    // Reactive properties
    pub total_count: ReactiveInt,

    /// Bare HTTP client for `getCoverArt`. No on-disk cache — every fetch goes
    /// straight to Navidrome (which has its own `ImageCacheSize` cache). Session-
    /// scoped Handle reuse is provided by the UI's `album_art` / `large_artwork`
    /// maps in `ArtworkState`.
    artwork_client: Arc<reqwest::Client>,

    /// Per-process gate that bounds concurrent in-flight artwork fetches —
    /// see [`ARTWORK_CONCURRENCY_LIMIT`].
    artwork_semaphore: Arc<Semaphore>,

    /// Separate gate for untrusted EXTERNAL image fetches (radio ICY art) so
    /// they can never consume the credentialed cover-art permits —
    /// see [`EXTERNAL_IMAGE_CONCURRENCY_LIMIT`].
    external_image_semaphore: Arc<Semaphore>,

    /// Dedicated HTTP client for the untrusted external-image path. Identical
    /// timeouts to [`Self::artwork_client`] but with a redirect policy that
    /// re-runs [`external_host_is_blocked`] on EVERY hop, so a public host can't
    /// `302` the fetch to a private/loopback target the entry guard already
    /// approved. Kept off the credentialed `getCoverArt` client.
    external_image_client: Arc<reqwest::Client>,
}

impl Default for AlbumsService {
    fn default() -> Self {
        Self::new()
    }
}

impl AlbumsService {
    pub fn new() -> Self {
        Self {
            inner: LazyAuthedService::new(AlbumsApiService::new),
            total_count: ReactiveInt::new(0),
            artwork_client: Arc::new(
                artwork_client_base()
                    // Every getCoverArt URL carries the /rest credential.
                    .redirect(crate::utils::redirects::server_only())
                    .build()
                    .expect("Failed to build artwork HTTP client"),
            ),
            artwork_semaphore: Arc::new(Semaphore::new(ARTWORK_CONCURRENCY_LIMIT)),
            external_image_semaphore: Arc::new(Semaphore::new(EXTERNAL_IMAGE_CONCURRENCY_LIMIT)),
            external_image_client: Arc::new(
                artwork_client_base()
                    // The entry guard in `fetch_external_image_capped` only sees
                    // the original URL; without this, reqwest's default policy
                    // would transparently follow a `302` from a public host to
                    // `http://127.0.0.1/…`, re-introducing the SSRF the guard
                    // exists to stop. Re-check every hop, and cap the chain.
                    .redirect(crate::utils::redirects::public_hosts_only(
                        "external image",
                        external_host_is_blocked,
                    ))
                    .build()
                    .expect("Failed to build external-image HTTP client"),
            ),
        }
    }

    /// Fetch album artwork from Navidrome, given a fully-built URL. No client
    /// cache — every call goes to the server. Returns the raw image bytes.
    ///
    /// Acquires a permit from `artwork_semaphore` for the lifetime of the
    /// request so a viewport-wide settle (~25 slots × up to 10 fetches each)
    /// queues on our side rather than flooding Navidrome's `getCoverArt`
    /// backlog cap.
    ///
    /// Treats a zero-byte success body as an error. Navidrome's
    /// `getCoverArt` throttle middleware can return `200 OK` with an empty
    /// body when a backlog cap is exceeded (or when the server rejects a
    /// burst of concurrent requests); without this check we'd happily
    /// cache an empty `image::Handle` and never retry, leaving a few
    /// permanently-blank thumbnails after large expansions.
    pub async fn fetch_artwork_by_url(&self, url: &str) -> Result<Vec<u8>> {
        if url.is_empty() {
            return Err(anyhow::anyhow!("empty artwork url"));
        }

        let _permit = self
            .artwork_semaphore
            .acquire()
            .await
            .map_err(|e| anyhow::anyhow!("artwork semaphore closed: {e}"))?;

        let response = self
            .artwork_client
            .get(url)
            .send()
            .await
            // `reqwest::Error`'s `Display`/`Debug` embed the full request URL —
            // including the Subsonic credential (`s=`/`t=` or `apiKey=`) — and that text is baked
            // permanently into the `anyhow` message string here, so it must be
            // stripped at construction (no downstream redaction can recover it).
            .map_err(|e| anyhow::anyhow!("artwork fetch failed: {}", e.without_url()))?;

        if !response.status().is_success() {
            return Err(anyhow::anyhow!(
                "artwork fetch returned {}",
                response.status()
            ));
        }
        let status = response.status();

        // Capture the content type before `bytes()` consumes the response.
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_ascii_lowercase);

        let bytes = response
            .bytes()
            .await
            // Unlike the send() path above, a body-read (`Decode`-kind) error carries
            // no URL in reqwest, so this `without_url()` is a no-op kept for symmetry /
            // defense-in-depth; the load-bearing strip is the send() error above.
            .map_err(|e| anyhow::anyhow!("artwork body read failed: {}", e.without_url()))?;

        if bytes.is_empty() {
            return Err(anyhow::anyhow!("artwork fetch returned 0 bytes"));
        }

        // Navidrome answers a `getCoverArt` failure with `200 OK` + a JSON error
        // body (we pass `f=json`), e.g. `{"subsonic-response":{"status":"failed",
        // "error":{"code":70,"message":"Artwork not found"}}}` — not image bytes.
        // Caching those hands every consumer (MPRIS shells, our own UI) an
        // undecodable `.jpg`, so reject anything that isn't a real image.
        if !Self::response_is_image(content_type.as_deref(), &bytes) {
            // A dead credential answers the same way (HTTP 200 and a code-40
            // or 44 envelope) and is not "no artwork": negative-caching it
            // would blank every cover for the session. It surfaces as
            // `Unauthorized`, which nothing caches and the retry stops at.
            let text = String::from_utf8_lossy(&bytes);
            if let Err(e) = crate::services::api::subsonic::check_subsonic_response_status(
                status,
                &text,
                "cover art",
            ) && crate::types::error::NokkviError::is_unauthorized(&e)
            {
                return Err(e);
            }
            return Err(NonImageResponse {
                content_type: content_type.as_deref().unwrap_or("<none>").to_string(),
                snippet: String::from_utf8_lossy(&bytes[..bytes.len().min(180)]).into_owned(),
            }
            .into());
        }

        // What covers cost, for the `square=true` (always PNG) decision. The
        // size label is parsed out of the URL; the URL itself carries the
        // Subsonic credential and must never reach the log. One line per cover
        // made it three quarters of a normal session's log, so it is trace:
        // `RUST_LOG=nokkvi_data::backend::albums=trace` brings it back.
        trace!(
            "artwork fetched: size={} bytes={} type={}",
            artwork_size_label(url),
            bytes.len(),
            content_type.as_deref().unwrap_or("<none>")
        );

        Ok(bytes.to_vec())
    }

    /// Fetch an image from an ARBITRARY external URL (a radio stream's ICY
    /// `StreamUrl` now-playing art), hardened for untrusted hosts:
    /// - the host must NOT be a literal private/loopback/link-local IP nor the
    ///   `localhost` name (a basic SSRF guard — [`external_host_is_blocked`]),
    ///   re-checked on every redirect hop by [`Self::external_image_client`];
    ///   other domains are not resolved here, so the residual is a blind,
    ///   unauthenticated, no-feedback GET to a public host, no worse than a
    ///   webpage's `<img src>`;
    /// - its own [`EXTERNAL_IMAGE_CONCURRENCY_LIMIT`] semaphore, so it can never
    ///   starve the credentialed `getCoverArt` permits;
    /// - an overall [`EXTERNAL_IMAGE_FETCH_TIMEOUT`] deadline plus the client's
    ///   connect/read timeouts, so a slow-drip host can't pin the connection;
    /// - a hard byte cap ([`MAX_EXTERNAL_IMAGE_BYTES`]) read in chunks (aborted
    ///   past the cap, never buffered whole);
    /// - image validation (content-type or magic bytes) before returning.
    pub async fn fetch_external_image_capped(&self, url: &str) -> Result<Vec<u8>> {
        if url.is_empty() {
            return Err(anyhow::anyhow!("empty external image url"));
        }
        if external_host_is_blocked(url) {
            return Err(anyhow::anyhow!(
                "external image host is private/loopback/unparseable — refused"
            ));
        }

        let _permit = self
            .external_image_semaphore
            .acquire()
            .await
            .map_err(|e| anyhow::anyhow!("external image semaphore closed: {e}"))?;

        // Bound the whole request (connect + headers + full body) so a host
        // that drips bytes slower than the inactivity read_timeout still can't
        // hold a permit/connection indefinitely.
        tokio::time::timeout(EXTERNAL_IMAGE_FETCH_TIMEOUT, async {
            let mut response = self
                .external_image_client
                .get(url)
                .send()
                .await
                .map_err(|e| anyhow::anyhow!("external image fetch failed: {}", e.without_url()))?;

            if !response.status().is_success() {
                return Err(anyhow::anyhow!(
                    "external image fetch returned {}",
                    response.status()
                ));
            }

            // Capture the content type before the body is consumed.
            let content_type = response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_ascii_lowercase);

            // Read in chunks so an oversized/hostile body is aborted, not buffered.
            let mut bytes: Vec<u8> = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|e| {
                anyhow::anyhow!("external image body read failed: {}", e.without_url())
            })? {
                if bytes.len() + chunk.len() > MAX_EXTERNAL_IMAGE_BYTES {
                    return Err(anyhow::anyhow!(
                        "external image exceeds {MAX_EXTERNAL_IMAGE_BYTES} byte cap"
                    ));
                }
                bytes.extend_from_slice(&chunk);
            }

            if bytes.is_empty() {
                return Err(anyhow::anyhow!("external image fetch returned 0 bytes"));
            }
            if !Self::response_is_image(content_type.as_deref(), &bytes) {
                return Err(anyhow::anyhow!("external url did not return an image"));
            }
            Ok(bytes)
        })
        .await
        .map_err(|_| {
            anyhow::anyhow!("external image fetch timed out after {EXTERNAL_IMAGE_FETCH_TIMEOUT:?}")
        })?
    }

    /// Guard against caching Subsonic error documents as artwork. Navidrome
    /// returns `getCoverArt` failures as `200 OK` with a JSON/XML body (we
    /// request `f=json`); those must never reach the image cache. Accept when
    /// the server labels the payload `image/*`, or when the bytes carry a known
    /// image signature — so a real cover with an odd/missing content-type still
    /// passes, while a JSON/XML/text error (neither `image/*` nor image magic)
    /// is rejected.
    fn response_is_image(content_type: Option<&str>, bytes: &[u8]) -> bool {
        let labelled_image = content_type.is_some_and(|ct| ct.starts_with("image/"));
        labelled_image || Self::has_image_magic(bytes)
    }

    /// Magic-byte sniff for the raster formats Navidrome serves as cover art
    /// (JPEG, PNG, GIF, TIFF, plus container-based WebP and AVIF/HEIC). BMP is
    /// omitted deliberately: its 2-byte "BM" signature is weak enough to match
    /// non-image bodies, and a correctly-typed image/bmp response is still
    /// accepted via the content-type branch of response_is_image.
    fn has_image_magic(bytes: &[u8]) -> bool {
        const SIGNATURES: &[&[u8]] = &[
            b"\xFF\xD8\xFF",      // JPEG
            b"\x89PNG\r\n\x1a\n", // PNG
            b"GIF87a",            // GIF
            b"GIF89a",
            b"II*\x00", // TIFF (little-endian)
            b"MM\x00*", // TIFF (big-endian)
        ];
        if SIGNATURES.iter().any(|sig| bytes.starts_with(sig)) {
            return true;
        }
        // Brands that sit past the first bytes: `RIFF????WEBP` (WebP) and
        // `????ftyp…` (AVIF/HEIC, ISO base media file format).
        if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            return true;
        }
        if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
            return true;
        }
        false
    }

    /// Convenience wrapper: build the URL from `art_id`/`size`/`updated_at` and
    /// dispatch to [`Self::fetch_artwork_by_url`]. Used when callers don't already have
    /// the URL constructed.
    pub async fn fetch_album_artwork(
        &self,
        art_id: &str,
        size: Option<u32>,
        updated_at: Option<&str>,
    ) -> Result<Vec<u8>> {
        let (server_url, subsonic_credential) = self.get_server_config().await;
        if server_url.is_empty() || subsonic_credential.is_empty() {
            return Err(anyhow::anyhow!("missing server config"));
        }
        let url = crate::utils::artwork_url::build_cover_art_url_with_timestamp(
            art_id,
            &server_url,
            &subsonic_credential,
            size,
            updated_at,
        );
        self.fetch_artwork_by_url(&url).await
    }

    /// Burst-tolerant variant of [`Self::fetch_artwork_by_url`]: up to 3 attempts
    /// with 100 ms / 200 ms backoff. Single retry implementation shared by
    /// every artwork-fetch caller — `fetch_album_artwork_with_retry`,
    /// `expansion_album_artwork_tasks`, and the collage path all funnel
    /// through here. Required because Navidrome's `getCoverArt` throttle
    /// middleware caps in-flight requests at `max(2, NumCPU/2)` with a
    /// 100-request backlog and rejects overflow with HTTP 429;
    /// `fetch_artwork_by_url` surfaces that as an error, and without retry
    /// the dropped request would leave a permanently-blank thumbnail until
    /// the slot was revisited.
    pub async fn fetch_artwork_by_url_with_retry(&self, url: &str) -> Result<Vec<u8>> {
        const MAX_ATTEMPTS: u32 = 3;
        let mut last_err: Option<anyhow::Error> = None;
        for attempt in 0..MAX_ATTEMPTS {
            if attempt > 0 {
                let backoff = 100u64 << (attempt - 1);
                tokio::time::sleep(std::time::Duration::from_millis(backoff)).await;
            }
            match self.fetch_artwork_by_url(url).await {
                Ok(bytes) => return Ok(bytes),
                Err(e) => {
                    // A non-image body is deterministic — every attempt re-fetches
                    // the same error doc — and so is a rejected credential. Fail
                    // fast (1 request) instead of 3, while keeping transient
                    // errors (429/timeout/empty body) retryable.
                    if e.downcast_ref::<NonImageResponse>().is_some()
                        || crate::types::error::NokkviError::is_unauthorized(&e)
                    {
                        return Err(e);
                    }
                    last_err = Some(e);
                }
            }
        }
        let err = last_err.unwrap_or_else(|| anyhow::anyhow!("artwork fetch failed"));
        tracing::warn!(
            "Artwork fetch gave up after {} attempts for {}: {:?}",
            MAX_ATTEMPTS,
            redact_subsonic_url(url),
            err
        );
        Err(err)
    }

    /// Convenience wrapper for callers that have an `art_id` rather than a
    /// pre-built URL — builds the URL once and delegates to
    /// [`Self::fetch_artwork_by_url_with_retry`] (no per-attempt URL rebuild).
    pub async fn fetch_album_artwork_with_retry(
        &self,
        art_id: &str,
        size: Option<u32>,
        updated_at: Option<&str>,
    ) -> Result<Vec<u8>> {
        let (server_url, subsonic_credential) = self.get_server_config().await;
        if server_url.is_empty() || subsonic_credential.is_empty() {
            return Err(anyhow::anyhow!("missing server config"));
        }
        let url = crate::utils::artwork_url::build_cover_art_url_with_timestamp(
            art_id,
            &server_url,
            &subsonic_credential,
            size,
            updated_at,
        );
        self.fetch_artwork_by_url_with_retry(&url).await
    }

    /// Associate an authentication gateway.
    ///
    /// Stores the `AuthGateway` reference. The inner `AlbumsApiService` is
    /// lazily initialized on first API call via [`Self::get_service()`].
    pub fn with_auth(mut self, auth: AuthGateway) -> Self {
        self.inner = self.inner.with_auth(auth);
        self
    }

    /// Get the initialized API service, lazily creating it on first call.
    async fn get_service(&self) -> Result<&AlbumsApiService> {
        self.inner.get().await
    }

    /// Load a specific page of albums with explicit offset/limit, scoped to
    /// the given `library_ids` via the orthogonal Native API filter. An
    /// empty slice omits the param entirely (Navidrome auto-scopes to
    /// libraries the user can access).
    pub async fn load_raw_albums_page_with_libraries(
        &self,
        query: &LibraryQuery<'_>,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<Album>> {
        let service = self.get_service().await?;

        match service.load_albums(query, Some(offset), Some(limit)).await {
            Ok((mut albums, total_count)) => {
                // Populate display_artist_cached to eliminate repeated .to_string() allocations during scrolling
                for album in &mut albums {
                    album.display_artist_cached = album.display_artist().to_string();
                }

                // Set the total_count reactive property
                self.total_count.set(total_count as i32);
                trace!(
                    " AlbumsService.load_raw_albums_page_with_libraries: offset={}, limit={}, got={}, total={}",
                    offset,
                    limit,
                    albums.len(),
                    total_count
                );
                Ok(albums)
            }
            Err(e) => Err(e),
        }
    }

    /// Get total count (reactive property)
    pub fn get_total_count(&self) -> i32 {
        self.total_count.get()
    }

    /// Get server configuration for artwork URLs
    pub async fn get_server_config(&self) -> (String, String) {
        self.inner.server_config().await
    }

    /// Load all songs for an album
    /// Returns `Vec<Song>` for adding to queue
    pub async fn load_album_songs(&self, album_id: &str) -> Result<Vec<crate::types::song::Song>> {
        let songs_service = self
            .inner
            .build_authed(crate::services::api::songs::SongsApiService::new)
            .await?;
        songs_service.load_album_songs(album_id).await
    }
}

/// The requested cover size for the byte-count log line: the digits of the
/// `&size=` parameter that `build_cover_art_url_with_timestamp` places
/// directly before `&square=`, `orig` when there is none, `external` for a
/// URL that isn't `getCoverArt`. It reads that one parameter only: the rest
/// of the URL carries the Subsonic credential and is never logged.
fn artwork_size_label(url: &str) -> String {
    if !url.contains("/rest/getCoverArt?") {
        return "external".to_owned();
    }
    let head = url.rfind("&square=").map_or(url, |i| &url[..i]);
    match head.rfind("&size=").map(|i| &head[i + "&size=".len()..]) {
        Some(digits) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
            digits.to_owned()
        }
        _ => "orig".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The size label reads only the builder's own `&size=` parameter (the
    /// one directly before `&square=`), never a look-alike inside the
    /// credential, which sits earlier in the URL.
    #[test]
    fn artwork_size_label_reads_only_the_size_parameter() {
        use crate::utils::artwork_url::build_cover_art_url_with_timestamp as build;
        let cred = "u=a&size=77x&s=size=1&t=deadbeef";
        assert_eq!(
            artwork_size_label(&build("al-1", "http://srv", cred, Some(80), None)),
            "80"
        );
        assert_eq!(
            artwork_size_label(&build("al-1", "http://srv", cred, Some(1500), Some("T"))),
            "1500"
        );
        assert_eq!(
            artwork_size_label(&build("al-1", "http://srv", cred, None, None)),
            "orig",
            "no size parameter even though the credential has look-alikes"
        );
        assert_eq!(
            artwork_size_label(&build(
                "al-1",
                "http://srv",
                "u=me&s=x&t=size=9",
                None,
                None
            )),
            "orig"
        );
        assert_eq!(
            artwork_size_label("https://images.example/artist.jpg?size=300"),
            "external"
        );
    }

    fn album_from_json(value: serde_json::Value) -> Album {
        serde_json::from_value(value).expect("valid album json")
    }

    fn view_from_json(value: serde_json::Value) -> AlbumUIViewData {
        AlbumUIViewData::from_album(&album_from_json(value), "http://srv", "u=x")
    }

    /// Navidrome fills `description` / `externalUrl` on the native row once a
    /// client has asked `getAlbumInfo2`; the row then carries the notes on
    /// every later load, as plain text.
    #[test]
    fn the_native_rows_notes_and_page_reach_the_view_data() {
        let filled = view_from_json(serde_json::json!({
            "id": "al1",
            "name": "Born Like This",
            "description": "The sixth album. <a href=\"https://example.org/a\">More</a>",
            "externalUrl": "https://www.last.fm/music/MF+DOOM/Born+Like+This",
        }));
        assert_eq!(
            filled.notes.as_deref(),
            Some("The sixth album. More (https://example.org/a)")
        );
        assert_eq!(
            filled.external_url.as_deref(),
            Some("https://www.last.fm/music/MF+DOOM/Born+Like+This")
        );

        let unasked = view_from_json(serde_json::json!({ "id": "al2", "name": "Unasked" }));
        assert_eq!((unasked.notes, unasked.external_url), (None, None));

        let blank = view_from_json(serde_json::json!({
            "id": "al3", "name": "Blank", "description": "  ", "externalUrl": "",
        }));
        assert_eq!((blank.notes, blank.external_url), (None, None));
    }

    /// The case album notes exist for: a native row Navidrome had not filled
    /// yet shows the answer fetched this session.
    #[test]
    fn the_fetched_answer_fills_an_unfilled_row() {
        let row = view_from_json(serde_json::json!({ "id": "al1", "name": "A" }));
        let fetched = AlbumInfo {
            notes: Some("fetched notes".to_string()),
            external_url: Some("https://www.last.fm/music/A/A".to_string()),
        };
        assert_eq!(
            row.notes_and_link(Some(&fetched)),
            (Some("fetched notes"), Some("https://www.last.fm/music/A/A"))
        );
        assert_eq!(row.notes_and_link(None), (None, None));
    }

    /// A filled row is never older than the fetched answer, so it wins field
    /// by field; the fetched answer still fills the field the row lacks.
    #[test]
    fn a_filled_row_wins_field_by_field() {
        let row = view_from_json(serde_json::json!({
            "id": "al1", "name": "A", "description": "row notes",
        }));
        let fetched = AlbumInfo {
            notes: Some("fetched notes".to_string()),
            external_url: Some("https://www.last.fm/music/A/A".to_string()),
        };
        assert_eq!(
            row.notes_and_link(Some(&fetched)),
            (Some("row notes"), Some("https://www.last.fm/music/A/A"))
        );
    }

    // The date fields below are the shapes Navidrome 0.64.2 sent for real
    // albums: it writes 0 for a year it does not know.

    /// An album with no original-date tag: Navidrome sends `maxOriginalYear:
    /// 0`. That is no year, so the release date stands alone; it once read
    /// "2003 (2003)" (Hail To The Thief).
    #[test]
    fn a_release_date_without_an_original_date_shows_once() {
        let album = view_from_json(serde_json::json!({
            "id": "al1", "name": "Hail To The Thief",
            "date": "2003", "releaseDate": "2003",
            "minYear": 2003, "maxYear": 2003,
            "minOriginalYear": 0, "maxOriginalYear": 0,
        }));
        assert_eq!(album.date_line().as_deref(), Some("2003"));
        assert_eq!(album.original_year, None, "0 is no year");

        let full = view_from_json(serde_json::json!({
            "id": "al2", "name": "A Full Release Date",
            "releaseDate": "2025-06-20", "maxYear": 2025, "maxOriginalYear": 0,
        }));
        assert_eq!(full.date_line().as_deref(), Some("Jun 20, 2025"));
    }

    /// With neither date tag the year stands in; the unknown original year
    /// once came first and read "0 (2021)" (Cosmic Vibes).
    #[test]
    fn an_album_with_only_a_year_shows_that_year() {
        let album = view_from_json(serde_json::json!({
            "id": "al1", "name": "Cosmic Vibes", "date": "2021",
            "minYear": 2021, "maxYear": 2021,
            "minOriginalYear": 0, "maxOriginalYear": 0,
        }));
        assert_eq!(album.date_line().as_deref(), Some("2021"));
    }

    /// An undated album has no date line, and no year 0 for the rows and Get
    /// Info to print.
    #[test]
    fn an_undated_album_has_no_date_and_no_year() {
        let album = view_from_json(serde_json::json!({
            "id": "al1", "name": "Untagged",
            "minYear": 0, "maxYear": 0, "minOriginalYear": 0, "maxOriginalYear": 0,
        }));
        assert_eq!(album.date_line(), None);
        assert_eq!((album.year, album.original_year), (None, None));
        let bare = view_from_json(serde_json::json!({ "id": "al2", "name": "Bare" }));
        assert_eq!(bare.date_line(), None);
    }

    /// A reissue shows when the music first came out, then this release's
    /// year in brackets; an album released once shows its date alone.
    #[test]
    fn an_original_date_from_another_year_names_the_release_year() {
        let reissue = view_from_json(serde_json::json!({
            "id": "al1", "name": "Acid Mt. Fuji",
            "date": "2024-09-06", "originalDate": "1994-06-29", "releaseDate": "2024",
            "minYear": 2024, "maxYear": 2024,
            "minOriginalYear": 1994, "maxOriginalYear": 1994,
        }));
        assert_eq!(reissue.date_line().as_deref(), Some("Jun 29, 1994 (2024)"));

        let year_only = view_from_json(serde_json::json!({
            "id": "al2", "name": "Adventures in Foam",
            "originalDate": "1996", "releaseDate": "2025",
            "maxYear": 2025, "maxOriginalYear": 1996,
        }));
        assert_eq!(year_only.date_line().as_deref(), Some("1996 (2025)"));

        let once = view_from_json(serde_json::json!({
            "id": "al3", "name": "Born Like This",
            "date": "2009-03-24", "originalDate": "2009-03-23", "releaseDate": "2009",
            "maxYear": 2009, "maxOriginalYear": 2009,
        }));
        assert_eq!(once.date_line().as_deref(), Some("Mar 23, 2009"));
    }

    /// The bracket is this release's year beside an ORIGINAL date. It is
    /// judged by the date shown, so a release date never gets its own year
    /// repeated, whatever original year the tracks carry.
    #[test]
    fn the_release_year_is_judged_against_the_date_shown() {
        let release_only = view_from_json(serde_json::json!({
            "id": "al1", "name": "A",
            "releaseDate": "2025-05-01", "maxYear": 2025, "maxOriginalYear": 2023,
        }));
        assert_eq!(release_only.date_line().as_deref(), Some("May 1, 2025"));

        // The original date's own year decides, not the tracks' latest one.
        let mixed = view_from_json(serde_json::json!({
            "id": "al2", "name": "B",
            "originalDate": "2020-01-10", "maxYear": 2020, "maxOriginalYear": 2024,
        }));
        assert_eq!(mixed.date_line().as_deref(), Some("Jan 10, 2020"));

        // No date tags at all: the original year, then the release year.
        let years = view_from_json(serde_json::json!({
            "id": "al3", "name": "C", "maxYear": 1997, "maxOriginalYear": 1992,
        }));
        assert_eq!(years.date_line().as_deref(), Some("1992 (1997)"));
    }

    /// The link is handed to `xdg-open`, so only a web link is offered: a
    /// row's link that is not one falls through to the fetched answer's.
    #[test]
    fn only_a_web_link_is_offered() {
        let row = view_from_json(serde_json::json!({
            "id": "al1", "name": "A", "description": "notes",
            "externalUrl": "file:///etc/passwd",
        }));
        assert_eq!(row.notes_and_link(None), (Some("notes"), None));
        let scripted = AlbumInfo {
            notes: None,
            external_url: Some("javascript:alert(1)".to_string()),
        };
        assert_eq!(row.notes_and_link(Some(&scripted)), (Some("notes"), None));
        let web = AlbumInfo {
            notes: None,
            external_url: Some("HTTPS://example.org/a".to_string()),
        };
        assert_eq!(
            row.notes_and_link(Some(&web)),
            (Some("notes"), Some("HTTPS://example.org/a"))
        );
    }

    #[test]
    fn external_host_guard_blocks_private_and_loopback_ips() {
        // Loopback / private / link-local / unspecified IPv4 + IPv6 are refused.
        for blocked in [
            "http://127.0.0.1/cover.jpg",
            "http://10.0.0.5/a.png",
            "http://192.168.1.1/a.png",
            "https://172.16.0.1/a.png",
            "http://169.254.1.1/a.png",
            "http://0.0.0.0/a.png",
            "http://[::1]/a.png",
            "http://[fc00::1]/a.png",
            "http://[fe80::1]/a.png",
            "not a url",
            // The reserved loopback name and its subdomains (RFC 6761).
            "http://localhost/a.png",
            "http://localhost:9100/metrics",
            "http://anything.localhost/a.png",
            // IPv4-mapped IPv6 — the kernel routes these back to IPv4, so the
            // mapped loopback / private / link-local forms must be blocked too.
            "http://[::ffff:127.0.0.1]/a.png",
            "http://[::ffff:10.0.0.1]/a.png",
            "http://[::ffff:a9fe:a9fe]/a.png", // 169.254.169.254 (cloud metadata)
            // Deprecated IPv4-compatible IPv6 (`::a.b.c.d`) — also routed to IPv4.
            "http://[::127.0.0.1]/a.png",
            "http://[::10.0.0.1]/a.png",
            // Ranges std doesn't expose as stable: CGNAT, benchmarking, broadcast.
            "http://100.64.0.1/a.png",
            "http://198.18.0.1/a.png",
            "http://255.255.255.255/a.png",
        ] {
            assert!(external_host_is_blocked(blocked), "should block: {blocked}");
        }
    }

    #[test]
    fn external_host_guard_allows_public_hosts() {
        // Public domains and public IP literals are allowed (domains unresolved).
        for allowed in [
            "https://art.example.com/nowplaying.jpg",
            "http://cdn.somastation.fm/cover.png",
            "https://8.8.8.8/a.png",
            // Just outside the blocked literal ranges — must stay allowed.
            "http://100.63.255.255/a.png", // one below 100.64.0.0/10
            "http://198.20.0.1/a.png",     // one above 198.18.0.0/15
            "https://notlocalhost.example/a.png",
        ] {
            assert!(
                !external_host_is_blocked(allowed),
                "should allow: {allowed}"
            );
        }
    }

    /// The UI negative cache keys off `is_missing_artwork`: a deterministic
    /// non-image body (Navidrome code-70) is negative-cacheable, but a transient
    /// error (429 throttle, timeout, empty body) must NOT be — caching the latter
    /// would permanently blank a thumbnail that actually has art.
    #[test]
    fn is_missing_artwork_distinguishes_deterministic_from_transient() {
        let missing: anyhow::Error = NonImageResponse {
            content_type: "application/json".to_string(),
            snippet: "{\"subsonic-response\":{\"status\":\"failed\"}}".to_string(),
        }
        .into();
        assert!(
            is_missing_artwork(&missing),
            "a code-70 non-image body is a deterministic miss"
        );

        for transient in [
            anyhow::anyhow!("artwork fetch returned 429"),
            anyhow::anyhow!("artwork fetch failed: timeout"),
            anyhow::anyhow!("artwork fetch returned 0 bytes"),
        ] {
            assert!(
                !is_missing_artwork(&transient),
                "transient errors must not be treated as a deterministic miss: {transient}"
            );
        }
    }

    /// A dead credential answers `getCoverArt` with HTTP 200 and a code-40
    /// envelope, like every `/rest` failure. That is not "no artwork": it must
    /// not satisfy `is_missing_artwork` (the negative cache would blank every
    /// cover for the session), and it reads as `Unauthorized`.
    #[tokio::test]
    async fn a_rejected_credential_on_cover_art_is_unauthorized_not_missing() {
        use crate::services::api::subsonic::tests::{FAILED_ENVELOPE, one_shot_server};
        let base = one_shot_server("200 OK", FAILED_ENVELOPE).await;
        let err = AlbumsService::new()
            .fetch_artwork_by_url(&format!(
                "{base}/rest/getCoverArt?id=al-1&u=x&size=80&square=true"
            ))
            .await
            .expect_err("a failed envelope is not an image");
        assert!(!is_missing_artwork(&err), "{err:#}");
        assert!(
            crate::types::error::NokkviError::is_unauthorized(&err),
            "{err:#}"
        );
    }

    /// A cover URL carries the /rest credential, so the cover client never
    /// follows a redirect to another host.
    #[tokio::test]
    async fn the_cover_client_never_follows_a_redirect_off_the_server() {
        let (redirecting, elsewhere) =
            crate::services::api::test_server::redirect_to_another_host().await;
        let url = format!(
            "{}/rest/getCoverArt?id=al-1&apiKey=nds_SECRET&f=json",
            redirecting.base_url
        );

        let result = AlbumsService::new().fetch_artwork_by_url(&url).await;

        assert!(result.is_err());
        assert!(
            elsewhere.requests().is_empty(),
            "{:?}",
            elsewhere.requests()
        );
    }

    /// Regression guard for the leak that surfaced in a user's MPRIS "art fetch
    /// failed" WARN: a transport failure on the REAL artwork path must not carry
    /// the Subsonic credential (`s=`/`t=` or `apiKey=`) into the returned error (it is logged at
    /// WARN level and ships in bug-report logs). Unlike the `without_url()` unit
    /// test in `utils::url_redaction`, this exercises the actual call site, so it
    /// fails if a future edit drops the strip at `fetch_artwork_by_url`.
    #[tokio::test]
    async fn fetch_artwork_by_url_error_omits_subsonic_credential() {
        // Bind :0 then drop it, so the port is guaranteed closed (connection
        // refused) without colliding with a real listener under parallel runs.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let port = listener.local_addr().expect("local addr").port();
        drop(listener);
        let url = format!(
            "http://127.0.0.1:{port}/rest/getCoverArt\
             ?id=al-1&u=demo&s=SALT_SECRET&t=TOKEN_SECRET&f=json"
        );

        let err = AlbumsService::new()
            .fetch_artwork_by_url(&url)
            .await
            .expect_err("a connection to a closed port must fail");

        let rendered = format!("{err:?}");
        for needle in ["SALT_SECRET", "TOKEN_SECRET"] {
            assert!(
                !rendered.contains(needle),
                "credential leaked from fetch_artwork_by_url error: {rendered}"
            );
        }
    }

    /// The grid thumbnail URL must embed the album's `updated_at` as the
    /// `_u=` cache-buster so a server-side cover change becomes a genuine
    /// prefetch miss (N17). Previously `from_album` built the URL with no
    /// timestamp, so `_u=` was always empty and the passive mini path never
    /// re-fetched a changed cover for the rest of the session.
    #[test]
    fn from_album_thumbnail_includes_updated_at_cache_buster() {
        let album = album_from_json(serde_json::json!({
            "id": "al-1",
            "name": "Test Album",
            "updatedAt": "2026-05-30T00:00:00Z",
        }));

        let view = AlbumUIViewData::from_album(&album, "http://srv", "u=x");

        assert!(
            view.artwork_url.contains("_u=2026-05-30T00:00:00Z"),
            "thumbnail URL must carry the updated_at cache-buster, got: {}",
            view.artwork_url
        );
    }

    /// When `updated_at` is absent the URL still builds (with an empty
    /// `_u=`), matching the historical no-timestamp shape — no regression
    /// for servers that don't expose the field.
    #[test]
    fn from_album_thumbnail_empty_cache_buster_when_no_updated_at() {
        let album = album_from_json(serde_json::json!({
            "id": "al-2",
            "name": "No Timestamp",
        }));

        let view = AlbumUIViewData::from_album(&album, "http://srv", "u=x");

        assert!(view.artwork_url.contains("id=al-2"));
        assert!(view.artwork_url.ends_with("_u="));
    }
}
