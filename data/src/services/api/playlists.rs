//! Playlists API Service
//!
//! Handles playlist-related API calls to Navidrome server.

use std::collections::HashSet;

use anyhow::{Context, Result};
use tracing::debug;

use crate::{
    services::api::{
        client::ApiClient,
        pagination, parse,
        sort::{self, SortDomain},
        subsonic,
    },
    types::playlist::Playlist,
};

/// Inner payload of the Subsonic `getPlaylist` envelope
/// ([`subsonic::SubsonicEnvelope`]).
#[derive(Debug, serde::Deserialize)]
struct PlaylistInner {
    playlist: Option<SubsonicPlaylistWithSongs>,
}

#[derive(Debug, serde::Deserialize)]
struct SubsonicPlaylistWithSongs {
    entry: Option<serde_json::Value>, // Can be array or single object
    /// OpenSubsonic `readonly` (0.61+, lowercase key —
    /// `reference-navidrome/server/subsonic/responses/responses.go:324`).
    readonly: Option<bool>,
}

/// Playlist-level attributes captured from the Subsonic `getPlaylist`
/// envelope alongside the songs — threaded into the play-flow context so
/// surfaces that never see the native list (Harbour play, session restore)
/// still get a smartness signal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SubsonicPlaylistAttrs {
    /// OpenSubsonic `readonly`: `true` for smart playlists AND for regular
    /// playlists not owned by the requesting user
    /// (`reference-navidrome/server/subsonic/playlists.go:160-177`) — a
    /// CONSERVATIVE guard signal, never proof-of-smart. `None` on pre-0.61
    /// servers (key absent).
    pub readonly: Option<bool>,
}

/// A native playlist-track row read for its album id alone. The collage
/// needs nothing else, and serde skips the rest of the row without building
/// it: a `Song` or a `serde_json::Value` tree per row is what made the
/// collage read of a 10,000-song playlist cost hundreds of MB.
#[derive(Debug, serde::Deserialize)]
struct AlbumIdRow {
    #[serde(rename = "albumId")]
    album_id: Option<String>,
    /// The track's file is gone from the library. `getPlaylist` leaves such
    /// a track out; the native rows keep it, and its album has no cover (the
    /// server answers with its placeholder disc).
    #[serde(default)]
    missing: bool,
}

/// Covers a playlist's collage shows at most.
const COLLAGE_ALBUM_LIMIT: usize = 9;
/// Tracks the collage read asks for first. A mixed playlist has nine albums
/// well inside it; one built from whole albums reads on.
const COLLAGE_FIRST_WINDOW: u32 = 50;
/// Each further window is this many times the one before, so a playlist
/// whose albums run long is still read in a handful of requests.
const COLLAGE_WINDOW_GROWTH: u32 = 4;
/// Windows the collage read asks for at most (over a million tracks). Bounds
/// the loop against a server that ignores the paging and answers every
/// request with a full window.
const COLLAGE_MAX_WINDOWS: u32 = 8;

#[derive(Clone)]
pub struct PlaylistsApiService {
    client: ApiClient,
    server_url: String,
    subsonic_credential: String,
}

impl PlaylistsApiService {
    /// Create with a pre-authenticated ApiClient.
    pub fn new(client: ApiClient, server_url: String, subsonic_credential: String) -> Self {
        Self {
            client,
            server_url,
            subsonic_credential,
        }
    }

    /// Library-aware playlist loader.
    ///
    /// `library_ids` is accepted for signature symmetry with the other
    /// browse endpoints but intentionally NOT forwarded — Navidrome's
    /// `/api/playlist` filter map registers only `q` + `smart`
    /// (`reference-navidrome/persistence/playlist_repository.go:48-60`),
    /// so it ignores a `library_id` filter. The list is every playlist the
    /// user may see, whatever libraries are switched on.
    ///
    /// Errors like the paged album, artist and song loaders: a request the
    /// server rejects or fails (a 401 is `NokkviError::Unauthorized`) or a
    /// body that doesn't parse.
    pub async fn load_playlists_with_libraries(
        &self,
        sort_mode: &str,
        sort_order: &str,
        search_query: Option<&str>,
        library_ids: &[i32],
    ) -> Result<(Vec<Playlist>, u32)> {
        // Left out of the request: Navidrome ignores it here (see above).
        let _ = library_ids;
        // For random view, we load by name and shuffle client-side
        let (is_random, actual_sort_mode) = sort::resolve_random_sort_mode(sort_mode);

        // Map viewType to API sort parameter
        let sort_param = sort::map_sort_mode(SortDomain::Playlists, actual_sort_mode);
        let order_param = sort::resolve_order(SortDomain::Playlists, actual_sort_mode, sort_order);

        let params = Self::build_playlist_params(sort_param, order_param, search_query);

        // The native read is the Playlists view and every playlist picker.
        // A request the server rejects or fails, or a body that doesn't
        // parse, is an error the caller shows (a 401 drops to login;
        // anything else toasts and keeps the rows), never an empty list.
        let (response_text, _) = self
            .client
            .get_with_headers("/api/playlist", &params)
            .await
            .context("Failed to fetch playlists")?;
        let playlists: Vec<Playlist> =
            parse::parse_json_with_preview(&response_text, "playlists JSON response")?;

        // Central draft filtering — the single-point fix for draft leakage.
        // Every caller lane (Playlists view, Harbour shelf, whole-library
        // search, Trawl seeds, all add-target pickers, batch dialog)
        // inherits it here, so a "nokkvi draft (safe to ignore)" workspace
        // row can never render anywhere. Strict-parse `is_draft()` means a
        // user comment merely starting with the prefix is NOT filtered.
        // The orphan sweep uses the raw (unfiltered) variant instead.
        let mut playlists = filter_draft_rows(playlists);

        // Client-side shuffle for random view
        if is_random {
            sort::apply_random_shuffle(&mut playlists);
            if let Some(first) = playlists.first() {
                debug!(" Random sort - First playlist: {}", first.name);
            }
        }

        let total_count = playlists.len() as u32;

        debug!(" PlaylistsService: Loaded {} playlists", total_count);

        Ok((playlists, total_count))
    }

    /// Every playlist the user may see, by name: what a name check, a picker
    /// or a lookup by id reads. The Playlists view's own rows won't do, since
    /// a search narrows them.
    pub async fn load_all_playlists(&self) -> Result<Vec<Playlist>> {
        let (playlists, _) = self
            .load_playlists_with_libraries("name", "ASC", None, &[])
            .await?;
        Ok(playlists)
    }

    /// The RAW (unfiltered) list — the orphan sweep's loader: it must SEE
    /// draft rows to delete them, so it bypasses `filter_draft_rows`.
    /// Every other consumer goes through
    /// [`Self::load_playlists_with_libraries`]; keep it that way.
    pub async fn load_playlists_with_libraries_raw(&self) -> Result<Vec<Playlist>> {
        let params = Self::build_playlist_params("name", "ASC", None);
        let (response_text, _) = self
            .client
            .get_with_headers("/api/playlist", &params)
            .await?;
        Ok(parse::parse_json_or_default(
            &response_text,
            "playlists JSON response (raw)",
        ))
    }

    /// Build the `_sort` / `_order` / search params for an `/api/playlist`
    /// browse request. Extracted (mirroring `SongsApiService::
    /// build_song_params`) so the wire shape is pinned by tests — playlists
    /// search on `q` (not `name`/`title`) and NEVER send `library_id`; see
    /// [`Self::load_playlists_with_libraries`] for the Navidrome citation.
    fn build_playlist_params<'a>(
        sort_param: &'a str,
        order_param: &'a str,
        search_query: Option<&'a str>,
    ) -> Vec<(&'a str, &'a str)> {
        let mut params = vec![
            ("_sort", sort_param),
            ("_order", order_param),
            ("_start", "0"),
            ("_end", pagination::NO_LIMIT_END_STR),
        ];

        // Add search query if provided (playlists use "q" parameter)
        if let Some(query) = search_query
            && !query.is_empty()
        {
            params.push(("q", query));
        }
        params
    }

    /// Load songs from a playlist (for playback, expansion and the editor),
    /// plus the playlist-level attributes ([`SubsonicPlaylistAttrs`] —
    /// OpenSubsonic `readonly`) captured from the same envelope.
    ///
    /// Status-checked: a failed response is an error (a rejected token is
    /// `NokkviError::Unauthorized`), never an empty playlist that would play
    /// nothing or seed the editor with a buffer whose Save wipes the tracks.
    pub async fn load_playlist_songs(
        &self,
        playlist_id: &str,
    ) -> Result<(Vec<crate::types::song::Song>, SubsonicPlaylistAttrs)> {
        let inner: PlaylistInner = subsonic::subsonic_get_envelope_checked(
            &self.client.http_client(),
            &self.server_url,
            "getPlaylist",
            &self.subsonic_credential,
            &[("id", playlist_id)],
            "Subsonic playlist",
        )
        .await?;
        let (songs, attrs) = playlist_songs_from(inner)?;

        debug!(
            " PlaylistsService: Loaded {} songs from playlist {}",
            songs.len(),
            playlist_id
        );

        Ok((songs, attrs))
    }

    /// The ids of the songs a playlist holds, for the check before songs are
    /// added to it. Like [`Self::load_playlist_songs`], a failed response is
    /// an error, never an empty playlist: the check must not read a failure
    /// as "none of these are there yet" and add without asking.
    pub async fn playlist_song_ids(&self, playlist_id: &str) -> Result<HashSet<String>> {
        let inner: PlaylistInner = subsonic::subsonic_get_envelope_checked(
            &self.client.http_client(),
            &self.server_url,
            "getPlaylist",
            &self.subsonic_credential,
            &[("id", playlist_id)],
            "Subsonic playlist",
        )
        .await?;
        let (songs, _) = playlist_songs_from(inner)?;
        Ok(songs.into_iter().map(|song| song.id).collect())
    }

    /// The first nine distinct album ids of a playlist, in track order, for
    /// its artwork collage. Status-checked like every read; the collage
    /// callers show no art on `Err`.
    ///
    /// Reads `/api/playlist/:id/tracks` a window at a time and stops at the
    /// ninth album or the playlist's end, instead of one whole `getPlaylist`:
    /// the Playlists view asks this for every playlist at once, and whole
    /// track lists (a smart playlist can hold the library) cost 259 MB of
    /// heap in two seconds on a 36-playlist server. Like `getPlaylist`, the
    /// first window makes the server re-evaluate a smart playlist (see
    /// [`Self::load_playlist_tracks_page`]), and a track whose file is
    /// missing is left out (the native rows mark it; `getPlaylist` never
    /// sent it).
    pub async fn load_playlist_albums(&self, playlist_id: &str) -> Result<Vec<String>> {
        let endpoint = format!("/api/playlist/{playlist_id}/tracks");
        let mut album_ids: Vec<String> = Vec::new();
        let mut start = 0u32;
        let mut window = COLLAGE_FIRST_WINDOW;

        for _ in 0..COLLAGE_MAX_WINDOWS {
            let end = start.saturating_add(window);
            let (start_str, end_str) = (start.to_string(), end.to_string());
            let (body, _total) = self
                .client
                .get_with_headers(
                    &endpoint,
                    &[
                        ("_start", start_str.as_str()),
                        ("_end", end_str.as_str()),
                        // Track order, as the web UI asks for it.
                        ("_sort", "id"),
                        ("_order", "ASC"),
                    ],
                )
                .await?;
            let rows: Vec<AlbumIdRow> = serde_json::from_str(&body)
                .context("Failed to parse playlist tracks for the collage")?;
            let read = rows.len();

            let present = rows.into_iter().filter(|row| !row.missing);
            for album_id in present.filter_map(|row| row.album_id) {
                if !album_ids.contains(&album_id) {
                    album_ids.push(album_id);
                    if album_ids.len() >= COLLAGE_ALBUM_LIMIT {
                        return Ok(album_ids);
                    }
                }
            }
            // Only a full window has more behind it: a short one is the
            // playlist's end, a longer one a server that ignored the window
            // and sent everything.
            if u32::try_from(read) != Ok(window) {
                break;
            }
            start = end;
            window = window.saturating_mul(COLLAGE_WINDOW_GROWTH);
        }

        Ok(album_ids)
    }

    // =========================================================================
    // Mutation Methods — Navidrome Native REST API (/api/playlist)
    // =========================================================================

    /// Create a new playlist with the given name, visibility, and optional songs.
    ///
    /// Uses Navidrome native API: POST /api/playlist + POST /api/playlist/:id/tracks
    pub async fn create_playlist(
        &self,
        name: &str,
        comment: &str,
        song_ids: &[String],
        public: bool,
    ) -> Result<String> {
        // Step 1: Create the playlist (name + comment + visibility in one POST,
        // the same body shape create_smart_playlist uses — the native endpoint
        // accepts comment, so a create never has to backfill it separately).
        let body = serde_json::json!({ "name": name, "comment": comment, "public": public });
        let response = self.client.post_json("/api/playlist", &body).await?;

        // Parse the playlist ID from response
        let response_json: serde_json::Value =
            serde_json::from_str(&response).context("Failed to parse create playlist response")?;
        let playlist_id = response_json
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("No playlist ID in create response"))?
            .to_string();

        // Step 2: If we have songs, add them to the newly created playlist
        if !song_ids.is_empty() {
            let tracks_body = serde_json::json!({ "ids": song_ids });
            self.client
                .post_json(&format!("/api/playlist/{playlist_id}/tracks"), &tracks_body)
                .await?;
        }

        Ok(playlist_id)
    }

    /// Update a playlist's metadata. A `None` field is left unchanged.
    ///
    /// Navidrome's `PUT /api/playlist/:id` is a FULL REPLACE of name / comment /
    /// public, NOT a partial merge: the REST layer binds the JSON body into a
    /// fresh `model.Playlist`, so any key absent from the body arrives as a Go
    /// zero value (`""` / `false`), and `updatePlaylistEntity` → `updateMetadata`
    /// then write all three columns unconditionally (reference-navidrome
    /// `core/playlists/rest_adapter.go:99-128` + `playlists.go:231`). Sending a
    /// subset therefore CLEARS the omitted fields server-side — a rename-only
    /// PUT would wipe the comment and silently flip the playlist private.
    ///
    /// To offer true "nil-means-unchanged" semantics we re-read the current
    /// record and overlay only the provided (`Some`) fields, then always send
    /// the full `(name, comment, public)` triple. Re-reading also means an
    /// unspecified field round-trips the server's *current* value, so a
    /// concurrent change to a field this edit did not touch is preserved rather
    /// than reverted to a stale local copy.
    ///
    /// Uses Navidrome native API: GET + PUT /api/playlist/:id
    pub async fn update_playlist(
        &self,
        playlist_id: &str,
        name: Option<&str>,
        comment: Option<&str>,
        public: Option<bool>,
    ) -> Result<()> {
        let current = self.get_playlist(playlist_id).await?;
        let (name, comment, public) = merge_playlist_update(&current, name, comment, public);
        // Read-merge the rules too when the target is smart: Navidrome
        // v0.61.0 full-replaces `Rules` on ANY PUT (`current.Rules =
        // entity.Rules` unconditionally — the #5542 sent-columns diff only
        // landed in 0.62.0), so a `{name, comment, public}` rename PUT
        // would silently wipe the rules and convert the smart playlist to
        // an empty regular one. Harmless on 0.62+ (`rulesEqual` ⇒ not
        // rulesChanged); load-bearing on the ruled ≥0.61.0 floor.
        let rules = if current.is_smart() {
            current.rules.as_ref()
        } else {
            None
        };
        let body = build_update_playlist_body(name, comment, public, rules);
        self.client
            .put_json(&format!("/api/playlist/{playlist_id}"), &body)
            .await?;
        Ok(())
    }

    /// Fetch a single playlist's current metadata.
    ///
    /// Uses Navidrome native API: GET /api/playlist/:id. Public: the rules
    /// session's pencil JIT-fetch and the draft preview lane call it from
    /// UI-side `shell_task` closures.
    pub async fn get_playlist(&self, playlist_id: &str) -> Result<Playlist> {
        let body = self
            .client
            .get(&format!("/api/playlist/{playlist_id}"), &[])
            .await?;
        serde_json::from_str(&body).context("Failed to deserialize playlist metadata")
    }

    /// Fetch a single playlist's current `updatedAt` token.
    ///
    /// Used by the editor save path as an optimistic-concurrency guard: it
    /// re-reads the server's current `updatedAt` just before a destructive
    /// full-overwrite so a concurrent server-side edit can be detected and the
    /// overwrite refused. Returns an empty string when the field is absent.
    ///
    /// Uses Navidrome native API: GET /api/playlist/:id
    pub async fn get_playlist_updated_at(&self, playlist_id: &str) -> Result<String> {
        Ok(self.get_playlist(playlist_id).await?.updated_at)
    }

    /// Delete a playlist.
    ///
    /// Uses Navidrome native API: DELETE /api/playlist/:id
    pub async fn delete_playlist(&self, playlist_id: &str) -> Result<()> {
        self.client
            .delete(&format!("/api/playlist/{playlist_id}"))
            .await
    }

    /// Upload a custom cover image for a playlist. Navidrome stores it
    /// server-side and serves it back through `getCoverArt?id=pl-<id>` at any
    /// size, taking precedence over the generated mosaic. Requires
    /// `EnableArtworkUpload` (default true) or admin, plus playlist
    /// ownership — a refusal surfaces as [`NokkviError::Forbidden`].
    ///
    /// Uses Navidrome native API: POST /api/playlist/:id/image
    /// (`multipart/form-data`, one part named `image`).
    ///
    /// [`NokkviError::Forbidden`]: crate::types::error::NokkviError::Forbidden
    pub async fn upload_image(
        &self,
        playlist_id: &str,
        bytes: Vec<u8>,
        filename: &str,
    ) -> Result<()> {
        self.client
            .post_multipart(
                &format!("/api/playlist/{playlist_id}/image"),
                "image",
                bytes,
                filename,
            )
            .await?;
        Ok(())
    }

    /// Delete a playlist's custom cover image, reverting `getCoverArt` to the
    /// automatic artwork (sidecar / external URL / generated mosaic).
    ///
    /// Uses Navidrome native API: DELETE /api/playlist/:id/image
    pub async fn delete_image(&self, playlist_id: &str) -> Result<()> {
        self.client
            .delete(&format!("/api/playlist/{playlist_id}/image"))
            .await
    }

    /// Create a smart playlist: POST /api/playlist with a `rules` criteria
    /// body. Content-Type must be exactly "application/json" — Navidrome
    /// string-compares it and falls into the M3U importer otherwise
    /// (`server/nativeapi/native_api.go`); reqwest's `.json()` emits exactly
    /// that. Owner is forced to the authenticated user; server-managed
    /// fields (path/sync/evaluatedAt) are cleared server-side, and creation
    /// nils EvaluatedAt so the first page-0 read evaluates fresh (0.61+).
    /// NEVER called with an empty root conjunction — validation gates every
    /// caller (test-pinned in M5).
    pub async fn create_smart_playlist(
        &self,
        name: &str,
        comment: &str,
        public: bool,
        rules: &serde_json::Value,
    ) -> Result<String> {
        let body = serde_json::json!({
            "name": name,
            "comment": comment,
            "public": public,
            "rules": rules,
        });
        let response = self.client.post_json("/api/playlist", &body).await?;
        let response_json: serde_json::Value = serde_json::from_str(&response)
            .context("Failed to parse create smart playlist response")?;
        response_json
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| anyhow::anyhow!("No playlist ID in create response"))
    }

    /// PUT /api/playlist/:id with the FULL state {name, comment, public}
    /// (+ `rules` when given, + `sync` when given — the file-backed detach,
    /// a 0.62+ capability). Full-state PUT lets 0.62+ servers diff on sent
    /// columns: unchanged rules keep the stored result; changed rules take
    /// the applyContentUpdate path. Used for preview PUTs on capable
    /// servers and for every finalize save (the draft's marker comment is
    /// cleared in this same atomic body — never a two-step clear).
    pub async fn put_playlist_full(
        &self,
        playlist_id: &str,
        name: &str,
        comment: &str,
        public: bool,
        rules: Option<&serde_json::Value>,
        sync: Option<bool>,
    ) -> Result<()> {
        let mut body = build_update_playlist_body(name, comment, public, rules);
        if let Some(sync) = sync
            && let Some(map) = body.as_object_mut()
        {
            map.insert("sync".to_owned(), serde_json::Value::Bool(sync));
        }
        self.client
            .put_json(&format!("/api/playlist/{playlist_id}"), &body)
            .await?;
        Ok(())
    }

    /// GET /api/playlist/:id/tracks?_start={start}&_end={end}.
    ///
    /// `start == 0` is the ONLY read that triggers the owner-side smart
    /// refresh (`server/nativeapi/playlists.go` gates on `_start==0`);
    /// `start > 0` pages serve rows from the SAME completed evaluation —
    /// exactly what a results pane wants when scrolling past page one. Goes
    /// through `get_with_headers` because `X-Total-Count` IS the evaluated
    /// match count. Never sent with an `Accept: audio/x-mpegurl` header
    /// (that Accept exports M3U instead).
    ///
    /// WIRE SHAPE: rows are PlaylistTrack objects, NOT songs
    /// (`model/playlist.go`: {ID, MediaFileID, PlaylistID, embedded
    /// MediaFile}). Go's JSON field-conflict rule makes the emitted `id`
    /// the playlist-POSITION id ("1","2",…) — the real song id is ONLY in
    /// `mediaFileId`. Each row parses via [`NativePlaylistTrackRow::remap`]:
    /// capture both ids, remap the object's `id` to `mediaFileId`, THEN
    /// deserialize to Song. A naive `Vec<Song>` parse silently corrupts every
    /// id-keyed consumer (artwork prefetch, Get Info, Enter-to-play).
    pub async fn load_playlist_tracks_page(
        &self,
        playlist_id: &str,
        start: u32,
        end: u32,
    ) -> Result<(Vec<crate::types::song::Song>, Option<u32>)> {
        let start_str = start.to_string();
        let end_str = end.to_string();
        let (body, total) = self
            .client
            .get_with_headers(
                &format!("/api/playlist/{playlist_id}/tracks"),
                &[("_start", start_str.as_str()), ("_end", end_str.as_str())],
            )
            .await?;
        let rows: Vec<serde_json::Value> =
            serde_json::from_str(&body).context("Failed to parse playlist tracks response")?;
        let songs = rows
            .into_iter()
            .map(|row| NativePlaylistTrackRow::remap(row).map(|r| r.song))
            .collect::<Result<Vec<_>>>()?;
        Ok((songs, total))
    }

    /// Remove the song shown as the `shown`th (1-based) of a playlist's
    /// songs. `false` when that place holds another song by now: the playlist
    /// changed, and nothing was removed.
    ///
    /// The place in the list nokkvi shows is not the position the server
    /// removes by: `getPlaylist` leaves out songs whose file is missing, and
    /// the stored positions count them. So the row is read natively first,
    /// under the same filter (`missing=false`), and removed by the position
    /// it carries. Navidrome's own fix for this (its #6461, in 0.65) covers only the
    /// Subsonic `updatePlaylist`.
    pub async fn remove_shown_playlist_song(
        &self,
        playlist_id: &str,
        song_id: &str,
        shown: u32,
    ) -> Result<bool> {
        let (start, end) = (shown.saturating_sub(1).to_string(), shown.to_string());
        let (body, _total) = self
            .client
            .get_with_headers(
                &format!("/api/playlist/{playlist_id}/tracks"),
                &[
                    ("_start", start.as_str()),
                    ("_end", end.as_str()),
                    ("_sort", "id"),
                    ("_order", "ASC"),
                    ("missing", "false"),
                ],
            )
            .await?;
        let rows: Vec<serde_json::Value> =
            serde_json::from_str(&body).context("Failed to parse the playlist track to remove")?;
        let Some(row) = rows.into_iter().next() else {
            return Ok(false);
        };
        let row = NativePlaylistTrackRow::remap(row)?;
        if row.song.id != song_id {
            return Ok(false);
        }
        match self
            .remove_playlist_track_at(playlist_id, row.position)
            .await
        {
            Ok(()) => Ok(true),
            // The server's answer to a position that is gone, not a failure.
            Err(e) if format!("{e:#}").contains("status 404") => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Remove ONE track from a playlist by its stored 1-based position (a
    /// native track row's `id`), never by its place in a list on show: see
    /// [`Self::remove_shown_playlist_song`].
    ///
    /// The position id goes in the `id` QUERY parameter of
    /// `DELETE /api/playlist/:playlistId/tracks` — the per-id PATH form
    /// (`/tracks/{id}`) is FORBIDDEN in nokkvi code: Navidrome ignores the
    /// path segment and returns a silent 200 no-op. Always single-id, so a
    /// stale position hits the server's `len(ids)==1` ErrNotFound branch
    /// (`server/nativeapi/playlists.go` deleteFromPlaylist) and 404s
    /// instead of deleting silently. A 200 whose echoed id is
    /// missing/mismatched is treated as failure.
    async fn remove_playlist_track_at(&self, playlist_id: &str, position: u32) -> Result<()> {
        let (endpoint, position_str) = remove_track_params(playlist_id, position);
        let body = self
            .client
            .delete_with_params(&endpoint, &[("id", position_str.as_str())])
            .await?;
        if !removal_echo_confirms(&body, position) {
            anyhow::bail!(
                "playlist track removal not confirmed by the server \
                 (echo mismatch for position {position}): {body}"
            );
        }
        Ok(())
    }

    /// Add songs to an existing playlist (append).
    ///
    /// Uses Navidrome native API: POST /api/playlist/:id/tracks
    pub async fn add_songs_to_playlist(
        &self,
        playlist_id: &str,
        song_ids: &[String],
    ) -> Result<()> {
        let body = serde_json::json!({ "ids": song_ids });
        self.client
            .post_json(&format!("/api/playlist/{playlist_id}/tracks"), &body)
            .await?;
        Ok(())
    }

    /// Replace all tracks in a playlist with the given song IDs.
    ///
    /// Uses Subsonic `createPlaylist` overwrite: calling with an existing
    /// `playlistId` fully replaces the track list in a single API call.
    pub async fn replace_playlist_tracks(
        &self,
        playlist_id: &str,
        song_ids: &[String],
    ) -> Result<()> {
        // Build params: playlistId + one songId per track (order-preserving)
        let mut params: Vec<(&str, &str)> = vec![("playlistId", playlist_id)];
        for id in song_ids {
            params.push(("songId", id.as_str()));
        }

        subsonic::subsonic_post_ok(
            &self.client.http_client(),
            &self.server_url,
            "createPlaylist",
            &self.subsonic_credential,
            &params,
            "Replace playlist tracks",
        )
        .await
    }
}

/// Drop nokkvi draft-workspace rows (strict marker parse — see
/// [`DraftMarker::parse`]) from a playlist listing. Applied centrally inside
/// [`PlaylistsApiService::load_playlists_with_libraries`] so every consumer
/// lane inherits it; pure so it unit-tests transport-free.
///
/// [`DraftMarker::parse`]: crate::types::playlist::DraftMarker::parse
fn filter_draft_rows(playlists: Vec<Playlist>) -> Vec<Playlist> {
    playlists.into_iter().filter(|p| !p.is_draft()).collect()
}

/// The quick-add-site variant: `(id, name, is_smart)` triples over the FULL
/// (pre-filter) list. Quick Add must SEE smart rows to
/// refuse a smart default-playlist with the right toast; its dialog rows
/// are the filtered projection of these triples.
pub fn playlist_add_target_triples(playlists: &[Playlist]) -> Vec<(String, String, bool)> {
    playlists
        .iter()
        .map(|p| (p.id.clone(), p.name.clone(), p.is_smart()))
        .collect()
}

/// How long a foreign draft must sit untouched before the sweep may take
/// it (every draft write refreshes the marker `ts`, so an actively
/// previewing session never ages out).
pub const DRAFT_SWEEP_MIN_AGE_SECS: u64 = 15 * 60;

/// Select the draft-workspace rows the startup orphan sweep should delete.
/// Pure (pid-liveness injected) so both arms unit-test transport-free:
///
/// - **(a) stale-foreign:** marker `ts` older than 15 minutes AND the
///   marker's pid not alive — same-box parallel sessions are protected by
///   the live-pid check (the pid field is load-bearing, not decorative).
/// - **(b) own-orphan:** the marker's pid is OUR pid and no live rules
///   session owns that draft id — the 401 case, where teardown couldn't
///   authorize a DELETE; age-exempt (our pid + no owning session is proof
///   of orphanhood).
///
/// Only strict-parsed markers WITH rules are candidates; malformed markers
/// are never selected (nor filtered — the M1 pin's sweep half).
pub fn select_sweepable_drafts(
    rows: &[Playlist],
    own_pid: u32,
    live_draft_id: Option<&str>,
    now_ts: u64,
    pid_alive: impl Fn(u32) -> bool,
) -> Vec<String> {
    rows.iter()
        .filter(|p| p.rules.as_ref().is_some_and(|r| !r.is_null()))
        .filter_map(|p| {
            let marker = crate::types::playlist::DraftMarker::parse(&p.comment)?;
            let own = marker.pid == own_pid;
            if own {
                // Arm (b): our own orphan — unless a live session owns it.
                if Some(p.id.as_str()) == live_draft_id {
                    return None;
                }
                return Some(p.id.clone());
            }
            // Arm (a): stale AND dead.
            let age = now_ts.saturating_sub(marker.ts);
            if age >= DRAFT_SWEEP_MIN_AGE_SECS && !pid_alive(marker.pid) {
                return Some(p.id.clone());
            }
            None
        })
        .collect()
}

/// Case-insensitive, trimmed duplicate-name lookup: returns the index of
/// the first existing name that matches `candidate`. ONE comparison shared
/// by three surfaces — the create-dialog warning, the rules-session name
/// diagnostic, and the `.nsp` import collision check. Warn-only consumers:
/// a duplicate name is legal server-side, so this never blocks.
pub fn duplicate_playlist_name<'a, I>(candidate: &str, existing: I) -> Option<usize>
where
    I: IntoIterator<Item = &'a str>,
{
    let needle = candidate.trim().to_lowercase();
    if needle.is_empty() {
        return None;
    }
    existing
        .into_iter()
        .position(|name| name.trim().to_lowercase() == needle)
}

/// One remapped row of the native `/api/playlist/{id}/tracks` response.
/// See [`PlaylistsApiService::load_playlist_tracks_page`] for the wire
/// shape this guards against.
pub struct NativePlaylistTrackRow {
    /// The 1-based playlist POSITION id the wire emitted as `id`.
    pub position: u32,
    /// The song, with its `id` remapped to the real `mediaFileId`.
    pub song: crate::types::song::Song,
}

impl NativePlaylistTrackRow {
    /// Capture `id` (position) + `mediaFileId`, remap the object's `id` to
    /// the media-file id, then deserialize to `Song` and key its own cover
    /// from `hasCoverArt` (`songs::mark_own_cover`).
    fn remap(mut row: serde_json::Value) -> Result<Self> {
        let obj = row
            .as_object_mut()
            .context("playlist track row is not an object")?;
        let position = obj
            .get("id")
            .and_then(|v| match v {
                serde_json::Value::String(s) => s.parse::<u32>().ok(),
                serde_json::Value::Number(n) => n.as_u64().map(|n| n as u32),
                _ => None,
            })
            .context("playlist track row has no position id")?;
        let media_file_id = obj
            .get("mediaFileId")
            .and_then(|v| v.as_str())
            .context("playlist track row has no mediaFileId")?
            .to_owned();
        let has_cover_art = obj
            .get("hasCoverArt")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or_default();
        obj.insert("id".to_owned(), serde_json::Value::String(media_file_id));
        let mut song: crate::types::song::Song = serde_json::from_value(row)
            .context("Failed to deserialize playlist track row as Song")?;
        super::songs::mark_own_cover(&mut song, has_cover_art);
        Ok(Self { position, song })
    }
}

/// Build the wire shape for the single-track removal: `(endpoint,
/// position-id string)`. Pure so the query-param-vs-path-form tripwire
/// unit-tests transport-free (the way `build_playlist_params` is tested).
fn remove_track_params(playlist_id: &str, position: u32) -> (String, String) {
    (
        format!("/api/playlist/{playlist_id}/tracks"),
        position.to_string(),
    )
}

/// Check the DELETE response echo. For a single id Navidrome answers
/// `{"id":"<position>"}` (`writeDeleteManyResponse`, singular form for
/// `len(ids)==1`); the plural `{"ids":["<position>"]}` is accepted
/// defensively. Anything else — empty body, null, wrong id — is a failed
/// confirmation (the silent-no-op tripwire).
fn removal_echo_confirms(body: &str, position: u32) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else {
        return false;
    };
    let expect = position.to_string();
    if v.get("id").and_then(|x| x.as_str()) == Some(expect.as_str()) {
        return true;
    }
    v.get("ids")
        .and_then(|x| x.as_array())
        .is_some_and(|ids| ids.len() == 1 && ids[0].as_str() == Some(expect.as_str()))
}

/// Overlay the caller's provided (`Some`) fields onto the current server
/// record; a `None` field keeps the server's current value. This is how
/// [`PlaylistsApiService::update_playlist`] offers "nil-means-unchanged"
/// semantics on top of Navidrome's full-replace PUT.
fn merge_playlist_update<'a>(
    current: &'a Playlist,
    name: Option<&'a str>,
    comment: Option<&'a str>,
    public: Option<bool>,
) -> (&'a str, &'a str, bool) {
    (
        name.unwrap_or(current.name.as_str()),
        comment.unwrap_or(current.comment.as_str()),
        public.unwrap_or(current.public),
    )
}

/// Build the PUT body for `update_playlist` — ALWAYS the full
/// `(name, comment, public)` triple. Navidrome zero-fills any omitted key
/// (see [`PlaylistsApiService::update_playlist`]), so emitting a subset would
/// clear the missing fields server-side. `rules` rides along verbatim when
/// the current record is smart (the 0.61 rename-wipes-rules guard — see the
/// caller); regular playlists never send the key.
fn build_update_playlist_body(
    name: &str,
    comment: &str,
    public: bool,
    rules: Option<&serde_json::Value>,
) -> serde_json::Value {
    let mut body = serde_json::json!({ "name": name, "comment": comment, "public": public });
    if let Some(rules) = rules
        && let Some(map) = body.as_object_mut()
    {
        map.insert("rules".to_owned(), rules.clone());
    }
    body
}

/// Parse a single Subsonic `getPlaylist` entry into a `Song`.
///
/// Subsonic uses different field names than the Navidrome native API
/// (`track` vs `trackNumber`, `channelCount` vs `channels`, `samplingRate`
/// vs `sampleRate`, `userRating` vs `rating`). The canonical `Song` struct
/// declares `#[serde(alias = ...)]` for the Subsonic spellings, so a single
/// `serde_json::from_value` call deserializes both shapes.
/// The songs and playlist-level attributes of a `getPlaylist` payload.
/// Missing playlist/entry keys yield an empty list: a playlist with zero
/// entries must not error.
fn playlist_songs_from(
    inner: PlaylistInner,
) -> Result<(Vec<crate::types::song::Song>, SubsonicPlaylistAttrs)> {
    let mut songs = Vec::new();
    let mut attrs = SubsonicPlaylistAttrs::default();
    if let Some(playlist) = inner.playlist {
        attrs.readonly = playlist.readonly;
        if let Some(entry_value) = playlist.entry {
            // Subsonic returns a single object instead of a one-element
            // array; `deserialize_one_or_many` absorbs that quirk.
            let entries: Vec<serde_json::Value> = subsonic::deserialize_one_or_many(entry_value)?;
            for entry in entries {
                songs.push(parse_subsonic_song_entry(entry)?);
            }
        }
    }
    Ok((songs, attrs))
}

fn parse_subsonic_song_entry(entry: serde_json::Value) -> Result<crate::types::song::Song> {
    serde_json::from_value::<crate::types::song::Song>(entry)
        .context("Failed to deserialize Subsonic playlist song entry")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{
        services::api::{
            subsonic::tests::{FAILED_ENVELOPE, NOT_FOUND_ENVELOPE, one_shot_server},
            test_server::{ScriptedServer, subsonic_ok},
        },
        types::error::NokkviError,
    };

    fn service_at(base_url: &str) -> PlaylistsApiService {
        let url = url::Url::parse(base_url).expect("one-shot server url");
        PlaylistsApiService::new(
            ApiClient::new(url, String::new()),
            base_url.to_string(),
            "u=x".into(),
        )
    }

    const EMPTY_PLAYLIST: &str = r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlist":{"id":"pl1","name":"Empty"}}}"#;

    /// The native `/api/playlist` read is the Playlists view and every
    /// playlist picker. A request the server rejects or fails must be an
    /// error the caller can show (a 401 drops to login; anything else toasts
    /// and keeps the rows), never an empty list. A real empty answer is
    /// still the empty state.
    #[tokio::test]
    async fn load_playlists_turns_a_failed_native_request_into_an_error() {
        let err = service_at(&one_shot_server("401 Unauthorized", "{}").await)
            .load_playlists_with_libraries("name", "ASC", None, &[])
            .await
            .expect_err("a rejected session must be an error");
        assert!(
            matches!(
                err.downcast_ref::<NokkviError>(),
                Some(NokkviError::Unauthorized)
            ),
            "got: {err:#}"
        );

        let err = service_at(&one_shot_server("500 Internal Server Error", "boom").await)
            .load_playlists_with_libraries("name", "ASC", None, &[])
            .await
            .expect_err("a server failure must be an error");
        assert!(
            err.downcast_ref::<NokkviError>().is_none(),
            "a plain failure is not a dead session: {err:#}"
        );

        let (playlists, total) = service_at(&one_shot_server("200 OK", "[]").await)
            .load_playlists_with_libraries("name", "ASC", None, &[])
            .await
            .expect("no playlists is not an error");
        assert!(playlists.is_empty());
        assert_eq!(total, 0);
    }

    /// Playing, expanding or editing a playlist reads its tracks here. A
    /// failed envelope must be an error: read as an empty playlist it plays
    /// nothing, shows no rows, or opens the editor on an empty buffer whose
    /// next Save would overwrite the real tracks.
    #[tokio::test]
    async fn load_playlist_songs_turns_a_failed_envelope_into_an_error() {
        let err = service_at(&one_shot_server("200 OK", NOT_FOUND_ENVELOPE).await)
            .load_playlist_songs("pl1")
            .await
            .expect_err("a failed envelope must be an error");
        assert!(
            format!("{err:#}").contains("data not found"),
            "got: {err:#}"
        );

        let err = service_at(&one_shot_server("200 OK", FAILED_ENVELOPE).await)
            .load_playlist_songs("pl1")
            .await
            .expect_err("a rejected token must be an error");
        assert!(
            matches!(
                err.downcast_ref::<NokkviError>(),
                Some(NokkviError::Unauthorized)
            ),
            "got: {err:#}"
        );

        let (songs, _) = service_at(&one_shot_server("200 OK", EMPTY_PLAYLIST).await)
            .load_playlist_songs("pl1")
            .await
            .expect("a playlist with no entries is not an error");
        assert!(songs.is_empty());
    }

    /// The collage read is status-checked like every other read, so a failed
    /// request is an error its callers can tell from a playlist with no songs.
    #[tokio::test]
    async fn load_playlist_albums_turns_a_failed_request_into_an_error() {
        service_at(&one_shot_server("500 Internal Server Error", "boom").await)
            .load_playlist_albums("pl1")
            .await
            .expect_err("a failed request must be an error");

        let ids = service_at(&one_shot_server("200 OK", "[]").await)
            .load_playlist_albums("pl1")
            .await
            .expect("a playlist with no tracks is not an error");
        assert!(ids.is_empty());
    }

    /// Answer one request per body, in order, each on its own connection,
    /// and record every request line. Returns the base URL and the lines.
    async fn scripted_server(
        bodies: Vec<String>,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind ephemeral port");
        let addr = listener.local_addr().expect("local addr");
        let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = lines.clone();
        tokio::spawn(async move {
            for body in bodies {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let mut request = Vec::new();
                let mut chunk = [0u8; 4096];
                while let Ok(read) = socket.read(&mut chunk).await
                    && read > 0
                {
                    request.extend_from_slice(&chunk[..read]);
                    if request.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&request);
                seen.lock()
                    .expect("request lines")
                    .push(text.lines().next().unwrap_or_default().to_owned());
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        (format!("http://{addr}"), lines)
    }

    /// `count` native playlist-track rows starting at position `first`, the
    /// row at position `p` on album `album_of(p)`. Rows carry the fields a
    /// real one does around the album id (position `id`, `mediaFileId`, a
    /// nested object), which the collage read must skip over.
    fn track_rows(first: u32, count: u32, album_of: impl Fn(u32) -> String) -> String {
        let rows: Vec<serde_json::Value> = (first..first + count)
            .map(|p| {
                json!({
                    "id": p.to_string(),
                    "mediaFileId": format!("s{p}"),
                    "playlistId": "pl1",
                    "title": format!("Song {p}"),
                    "albumId": album_of(p),
                    "participants": { "artist": [{ "id": "ar1", "name": "A" }] },
                })
            })
            .collect();
        serde_json::Value::Array(rows).to_string()
    }

    /// The collage shows at most nine covers, so it reads the playlist's first
    /// tracks, not all of them: one whole `getPlaylist` per playlist cost
    /// 259 MB at once on a library with a 10,571-song smart playlist.
    #[tokio::test]
    async fn load_playlist_albums_reads_the_first_tracks_only() {
        // 50 tracks cycling over 12 albums: nine distinct inside the window.
        let (url, lines) =
            scripted_server(vec![track_rows(1, 50, |p| format!("al{}", (p - 1) % 12))]).await;

        let ids = service_at(&url)
            .load_playlist_albums("pl1")
            .await
            .expect("collage album ids");

        let expected: Vec<String> = (0..9).map(|n| format!("al{n}")).collect();
        assert_eq!(
            ids, expected,
            "the first nine distinct albums, in track order"
        );
        let lines = lines.lock().expect("request lines");
        assert_eq!(lines.len(), 1, "one request: {lines:?}");
        assert!(
            lines[0].starts_with("GET /api/playlist/pl1/tracks?"),
            "the paged native read, got: {}",
            lines[0]
        );
        assert!(
            lines[0].contains("_start=0") && lines[0].contains("_end=50"),
            "a bounded window, got: {}",
            lines[0]
        );
    }

    /// A playlist built from whole albums has fewer than nine in its first
    /// window: the read goes on, a larger window each time, until it has nine.
    #[tokio::test]
    async fn load_playlist_albums_reads_on_while_albums_run_long() {
        // Tracks 1-50 sit on 4 albums; 51-250 bring 20 more.
        let (url, lines) = scripted_server(vec![
            track_rows(1, 50, |p| format!("al{}", (p - 1) / 13)),
            track_rows(51, 200, |p| format!("al{}", 4 + (p - 51) / 10)),
        ])
        .await;

        let ids = service_at(&url)
            .load_playlist_albums("pl1")
            .await
            .expect("collage album ids");

        let expected: Vec<String> = (0..9).map(|n| format!("al{n}")).collect();
        assert_eq!(ids, expected);
        let lines = lines.lock().expect("request lines");
        assert_eq!(lines.len(), 2, "two windows: {lines:?}");
        assert!(
            lines[1].contains("_start=50") && lines[1].contains("_end=250"),
            "the second window starts where the first ended, got: {}",
            lines[1]
        );
    }

    /// A window that comes back short is the playlist's end: the read stops
    /// with the albums it has, however few.
    #[tokio::test]
    async fn load_playlist_albums_stops_where_the_playlist_ends() {
        let (url, lines) =
            scripted_server(vec![track_rows(1, 20, |p| format!("al{}", (p - 1) / 7))]).await;

        let ids = service_at(&url)
            .load_playlist_albums("pl1")
            .await
            .expect("collage album ids");

        assert_eq!(ids, vec!["al0", "al1", "al2"]);
        assert_eq!(lines.lock().expect("request lines").len(), 1);
    }

    /// A track whose file is gone from the library still has its row in the
    /// native answer, marked `missing`; `getPlaylist` leaves it out. Its
    /// album has no cover to show (the server answers with its placeholder
    /// disc), so the collage skips it as it did when it read `getPlaylist`.
    #[tokio::test]
    async fn load_playlist_albums_skips_tracks_whose_file_is_missing() {
        let rows = json!([
            { "id": "1", "mediaFileId": "s1", "albumId": "gone", "missing": true },
            { "id": "2", "mediaFileId": "s2", "albumId": "gone", "missing": true },
            { "id": "3", "mediaFileId": "s3", "albumId": "al1", "missing": false },
            { "id": "4", "mediaFileId": "s4", "albumId": "al2" },
        ]);
        let (url, _) = scripted_server(vec![rows.to_string()]).await;

        let ids = service_at(&url)
            .load_playlist_albums("pl1")
            .await
            .expect("collage album ids");

        assert_eq!(ids, vec!["al1", "al2"]);
    }

    /// A server that ignores the window and answers with every track has
    /// nothing more to send: it is asked once, not once per window.
    #[tokio::test]
    async fn load_playlist_albums_asks_once_when_the_window_is_ignored() {
        let (url, lines) =
            scripted_server(vec![track_rows(1, 80, |p| format!("al{}", (p - 1) / 20))]).await;

        let ids = service_at(&url)
            .load_playlist_albums("pl1")
            .await
            .expect("collage album ids");

        assert_eq!(ids, vec!["al0", "al1", "al2", "al3"]);
        assert_eq!(lines.lock().expect("request lines").len(), 1);
    }

    /// The typed envelope navigation shared by `load_playlist_songs` and
    /// `load_playlist_albums`: envelope → playlist → entry, with the
    /// one-or-many quirk absorbed by `deserialize_one_or_many`.
    #[test]
    fn playlist_envelope_extracts_entries_for_array_and_single_object() {
        let array_body = r#"{
            "subsonic-response": {
                "status": "ok",
                "playlist": {
                    "id": "p1",
                    "name": "Mix",
                    "entry": [
                        { "id": "s1", "albumId": "a1" },
                        { "id": "s2", "albumId": "a2" }
                    ]
                }
            }
        }"#;
        let parsed: subsonic::SubsonicEnvelope<PlaylistInner> =
            serde_json::from_str(array_body).expect("array-entry envelope must parse");
        let entry = parsed
            .response
            .playlist
            .expect("playlist key present")
            .entry
            .expect("entry key present");
        let entries: Vec<serde_json::Value> =
            subsonic::deserialize_one_or_many(entry).expect("array fan-out");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["id"], "s1");
        assert_eq!(entries[1]["albumId"], "a2");

        // Subsonic's XML→JSON bridge collapses a one-element collection
        // to a bare object — the single-object variant must also extract.
        let single_body = r#"{
            "subsonic-response": {
                "status": "ok",
                "playlist": {
                    "id": "p1",
                    "name": "Mix",
                    "entry": { "id": "s1", "albumId": "a1" }
                }
            }
        }"#;
        let parsed: subsonic::SubsonicEnvelope<PlaylistInner> =
            serde_json::from_str(single_body).expect("single-entry envelope must parse");
        let entry = parsed
            .response
            .playlist
            .expect("playlist key present")
            .entry
            .expect("entry key present");
        let entries: Vec<serde_json::Value> =
            subsonic::deserialize_one_or_many(entry).expect("single-object fan-out");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["albumId"], "a1");
    }

    /// Real-shape Subsonic `getPlaylist` entry — uses Subsonic field names
    /// (`track`, `channelCount`, `samplingRate`, `userRating`) which differ
    /// from the canonical Navidrome native names.
    #[test]
    fn parses_subsonic_entry_with_subsonic_field_names() {
        let entry = json!({
            "id": "song-1",
            "title": "Karma Police",
            "artist": "Radiohead",
            "album": "OK Computer",
            "albumId": "album-1",
            "duration": 263,
            "track": 6,
            "discNumber": 1,
            "year": 1997,
            "bitRate": 320,
            "channelCount": 2,
            "samplingRate": 44100,
            "userRating": 4,
            "suffix": "flac",
            "path": "radiohead/ok-computer/06-karma-police.flac",
            "size": 30_000_000_u64,
            "starred": "2024-01-15T12:00:00Z"
        });

        let song = parse_subsonic_song_entry(entry).expect("should parse Subsonic entry");

        assert_eq!(song.id, "song-1");
        assert_eq!(song.title, "Karma Police");
        assert_eq!(
            song.track,
            Some(6),
            "Subsonic `track` must populate Song.track"
        );
        assert_eq!(
            song.channels,
            Some(2),
            "Subsonic `channelCount` must populate Song.channels"
        );
        assert_eq!(
            song.sample_rate,
            Some(44100),
            "Subsonic `samplingRate` must populate Song.sample_rate"
        );
        assert_eq!(
            song.rating,
            Some(4),
            "Subsonic `userRating` must populate Song.rating"
        );
        assert!(song.starred, "non-empty `starred` string must be true");
    }

    /// Empty `starred` string is how Subsonic encodes "not starred" for some
    /// shapes — the canonical `deserialize_starred` returns false for empty
    /// strings, and the playlist parser must agree.
    #[test]
    fn empty_starred_string_is_not_starred() {
        let entry = json!({
            "id": "song-2",
            "title": "No Surprises",
            "artist": "Radiohead",
            "album": "OK Computer",
            "duration": 229,
            "starred": ""
        });

        let song = parse_subsonic_song_entry(entry).expect("should parse entry");
        assert!(
            !song.starred,
            "empty `starred` string must deserialize to false (matches deserialize_starred)"
        );
    }

    /// When Navidrome includes `tags` / `participants` on a playlist entry
    /// (info-modal data), the parser must surface them — the previous
    /// hand-rolled parser hard-coded both to `None`.
    #[test]
    fn tags_and_participants_round_trip_when_present() {
        let entry = json!({
            "id": "song-3",
            "title": "Lucky",
            "artist": "Radiohead",
            "album": "OK Computer",
            "duration": 259,
            "starred": false,
            "tags": {
                "barcode": ["724385522925"],
                "isrc": ["GBAYE9700116"]
            },
            "participants": {
                "composer": [
                    { "id": "p1", "name": "Thom Yorke", "subRole": null }
                ],
                "producer": [
                    { "id": "p2", "name": "Nigel Godrich" }
                ]
            }
        });

        let song = parse_subsonic_song_entry(entry).expect("should parse entry");

        let tags = song.tags.as_ref().expect("tags must be present");
        assert_eq!(
            tags.get("barcode").map(|v| v.as_slice()),
            Some(&["724385522925".to_string()][..])
        );
        assert_eq!(
            tags.get("isrc").map(|v| v.as_slice()),
            Some(&["GBAYE9700116".to_string()][..])
        );

        let participants = song
            .participants
            .as_ref()
            .expect("participants must be present");
        let composers = participants
            .get("composer")
            .expect("composer participants must be present");
        assert_eq!(composers.len(), 1);
        assert_eq!(composers[0].name, "Thom Yorke");
        let producers = participants
            .get("producer")
            .expect("producer participants must be present");
        assert_eq!(producers.len(), 1);
        assert_eq!(producers[0].name, "Nigel Godrich");
    }

    // ---- update_playlist body + merge: Navidrome full-replace contract ----
    //
    // Navidrome's PUT zero-fills any omitted key, so a partial body would CLEAR
    // the missing fields. We instead read-merge: overlay the dirty fields onto
    // the current record and always send the full triple.

    fn playlist_with(name: &str, comment: &str, public: bool) -> Playlist {
        serde_json::from_value(json!({
            "id": "p1",
            "name": name,
            "comment": comment,
            "public": public,
            "updatedAt": "2026-06-06T00:00:00Z",
        }))
        .expect("playlist fixture must deserialize")
    }

    #[test]
    fn build_body_always_sends_full_triple() {
        // The body MUST always carry all three fields — a subset would let
        // Navidrome zero-fill (clear) the omitted name/comment/public.
        let body = build_update_playlist_body("n", "c", true, None);
        let obj = body.as_object().expect("body must be a JSON object");
        assert_eq!(
            obj.len(),
            3,
            "a regular playlist's body is exactly name + comment + public"
        );
        assert_eq!(body["name"], "n");
        assert_eq!(body["comment"], "c");
        assert_eq!(body["public"], json!(true));
    }

    #[test]
    fn merge_rename_keeps_current_comment_and_public() {
        // Regression for the reported data loss: a rename (name = Some, comment
        // and public = None) must PRESERVE the server's current comment and
        // public — never wipe the comment or flip the playlist private.
        let current = playlist_with("Old Name", "keep me", true);
        let (name, comment, public) = merge_playlist_update(&current, Some("New Name"), None, None);
        assert_eq!(name, "New Name");
        assert_eq!(comment, "keep me", "a rename must not clear the comment");
        assert!(public, "a rename must not flip the playlist private");
    }

    #[test]
    fn merge_comment_edit_keeps_current_name() {
        // The mirror case: editing only the comment must preserve the name.
        let current = playlist_with("Keep Name", "old comment", false);
        let (name, comment, public) =
            merge_playlist_update(&current, None, Some("new comment"), None);
        assert_eq!(name, "Keep Name", "a comment edit must not clear the name");
        assert_eq!(comment, "new comment");
        assert!(
            !public,
            "an unspecified public flag must round-trip the current value"
        );
    }

    #[test]
    fn merge_overlays_all_provided_fields() {
        let current = playlist_with("Old", "old c", false);
        let (name, comment, public) =
            merge_playlist_update(&current, Some("New"), Some("new c"), Some(true));
        assert_eq!(name, "New");
        assert_eq!(comment, "new c");
        assert!(public);
    }

    /// Pin the `/api/playlist` browse wire shape: full-set load, search on
    /// `q` — NOT `name`/`title`, which are the other endpoints' search keys.
    #[test]
    fn browse_params_pin_wire_shape_with_q_search() {
        let params = PlaylistsApiService::build_playlist_params("name", "ASC", Some("road"));
        assert_eq!(
            params,
            vec![
                ("_sort", "name"),
                ("_order", "ASC"),
                ("_start", "0"),
                ("_end", pagination::NO_LIMIT_END_STR),
                ("q", "road"),
            ]
        );
    }

    /// `/api/playlist` registers only `q` + `smart` filters
    /// (`reference-navidrome/persistence/playlist_repository.go:48-60`) and
    /// the playlist table has no `library_id` column. The builder's
    /// signature deliberately has no library input, so forwarding one
    /// requires a signature change that breaks this test's call site at
    /// compile time; the assert pins the exact base-only shape.
    #[test]
    fn browse_params_never_emit_library_id() {
        let params = PlaylistsApiService::build_playlist_params("name", "ASC", None);
        assert_eq!(
            params,
            vec![
                ("_sort", "name"),
                ("_order", "ASC"),
                ("_start", "0"),
                ("_end", pagination::NO_LIMIT_END_STR),
            ]
        );
    }

    /// Build a minimal `Playlist` fixture for the helper tests below.
    fn fixture_playlist(id: &str, name: &str, comment: &str, smart: bool) -> Playlist {
        let mut v = serde_json::json!({ "id": id, "name": name, "comment": comment });
        if smart && let Some(map) = v.as_object_mut() {
            map.insert(
                "rules".to_owned(),
                serde_json::json!({ "all": [ { "is": { "loved": true } } ] }),
            );
        }
        serde_json::from_value(v).expect("fixture must deserialize")
    }

    /// The central draft filter drops rows whose comment strict-parses as a
    /// draft marker — and ONLY those. A prefix-only comment survives (the
    /// vanishing-real-playlist hazard the strict grammar exists to prevent).
    #[test]
    fn filter_draft_rows_drops_strict_markers_only() {
        let rows = vec![
            fixture_playlist("p1", "Road Trip", "", false),
            fixture_playlist(
                "p2",
                "nokkvi draft (safe to ignore)",
                "nokkvi-draft/1 pid=4242 ts=1752800000",
                true,
            ),
            // Malformed marker: prefix present, fields unparseable — NOT
            // filtered (and M5 pins it is not swept either).
            fixture_playlist("p3", "My notes", "nokkvi-draft/my notes", false),
            fixture_playlist("p4", "Loved", "", true),
        ];
        let kept = filter_draft_rows(rows);
        let ids: Vec<&str> = kept.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, vec!["p1", "p3", "p4"]);
    }

    /// The quick-add variant keeps smart rows visible (flagged): Quick
    /// Add must SEE a smart default to refuse it with the right toast.
    #[test]
    fn playlist_add_target_triples_keep_smart_rows_flagged() {
        let rows = vec![
            fixture_playlist("p1", "Road Trip", "", false),
            fixture_playlist("sp1", "Never Played", "", true),
        ];
        assert_eq!(
            playlist_add_target_triples(&rows),
            vec![
                ("p1".to_owned(), "Road Trip".to_owned(), false),
                ("sp1".to_owned(), "Never Played".to_owned(), true),
            ]
        );
    }

    /// Duplicate-name detection trims and case-folds; an all-whitespace
    /// candidate never matches (empty names are a separate Error lane).
    #[test]
    fn duplicate_playlist_name_trims_and_case_folds() {
        let existing = ["Road Trip", "Evening Chill"];
        assert_eq!(
            duplicate_playlist_name("  road trip ", existing.iter().copied()),
            Some(0)
        );
        assert_eq!(
            duplicate_playlist_name("EVENING CHILL", existing.iter().copied()),
            Some(1)
        );
        assert_eq!(
            duplicate_playlist_name("Fresh Name", existing.iter().copied()),
            None
        );
        assert_eq!(
            duplicate_playlist_name("   ", existing.iter().copied()),
            None
        );
    }

    /// Wire-pin: the update PUT body includes the current rules verbatim
    /// when the target is smart — the 0.61 rename-wipes-rules guard. A
    /// regular playlist's body must NOT carry the key (sending `rules`
    /// where none existed would convert it server-side).
    #[test]
    fn update_body_carries_rules_for_smart_current_only() {
        let rules = serde_json::json!({ "all": [ { "is": { "loved": true } } ] });
        let with_rules = build_update_playlist_body("Mix", "c", true, Some(&rules));
        assert_eq!(with_rules["name"], "Mix");
        assert_eq!(with_rules["comment"], "c");
        assert_eq!(with_rules["public"], true);
        assert_eq!(with_rules["rules"], rules);

        let without = build_update_playlist_body("Mix", "c", true, None);
        assert!(without.get("rules").is_none());
    }

    /// The orphan sweep's selector matrix: arm (a) takes stale-AND-dead
    /// foreign markers only; arm (b) takes own-pid markers with no owning
    /// live session (age-exempt); malformed markers and marker-less rows
    /// are NEVER selected.
    #[test]
    fn sweep_selector_arms_matrix() {
        let now = 2_000_000u64;
        let fresh_ts = now - 60; // 1 min old
        let stale_ts = now - 3600; // 1 h old
        let draft = |id: &str, pid: u32, ts: u64| {
            let mut p = fixture_playlist(id, "nokkvi draft (safe to ignore)", "", true);
            p.comment = crate::types::playlist::DraftMarker::format(1, pid, ts);
            p
        };
        let rows = vec![
            draft("own-live", 42, fresh_ts),           // ours, owned by session
            draft("own-orphan", 42, fresh_ts),         // ours, no session → (b)
            draft("foreign-stale-dead", 7, stale_ts),  // (a)
            draft("foreign-stale-alive", 8, stale_ts), // alive pid → keep
            draft("foreign-fresh-dead", 9, fresh_ts),  // too fresh → keep
            {
                // Malformed marker: prefix present, unparseable — never
                // selected.
                let mut p = fixture_playlist("malformed", "x", "nokkvi-draft/notes", true);
                p.comment = "nokkvi-draft/notes".to_owned();
                p
            },
            {
                // Strict marker but NO rules — not a draft candidate.
                let mut p = fixture_playlist("no-rules", "x", "", false);
                p.comment = crate::types::playlist::DraftMarker::format(1, 7, stale_ts);
                p
            },
        ];
        let alive = |pid: u32| pid == 8 || pid == 42;
        let selected = select_sweepable_drafts(&rows, 42, Some("own-live"), now, alive);
        assert_eq!(
            selected,
            vec!["own-orphan".to_owned(), "foreign-stale-dead".to_owned()],
            "exactly arm (b) + arm (a) rows are taken"
        );

        // With no live session, our fresh drafts are all orphans.
        let selected = select_sweepable_drafts(&rows, 42, None, now, alive);
        assert!(selected.contains(&"own-live".to_owned()));
    }

    /// The native tracks-row remap tripwire: a row carrying both the
    /// position `id` ("1") and the real song id in `mediaFileId` must come
    /// out as a Song whose id IS the media-file id, with the position
    /// retained on the row. A naive Vec<Song> parse would silently key
    /// every consumer (artwork, Get Info, Enter-to-play) on positions.
    #[test]
    fn native_track_row_remaps_media_file_id() {
        let row = json!({
            "id": "1",
            "mediaFileId": "abc123",
            "playlistId": "pl-1",
            "title": "Karma Police",
            "artist": "Radiohead",
            "album": "OK Computer",
            "albumId": "album-1",
            "duration": 263.2
        });
        let remapped = NativePlaylistTrackRow::remap(row).expect("fixture must remap");
        assert_eq!(remapped.position, 1, "the wire id is the position");
        assert_eq!(
            remapped.song.id, "abc123",
            "the song id must be the mediaFileId, never the position"
        );
        assert_eq!(remapped.song.title, "Karma Police");
    }

    /// A tracks row says only `hasCoverArt`, like native `/api/song`: a file
    /// with its own art gets the `mf-<mediaFileId>` key Track Artwork shows
    /// (the rules preview reads these rows), one without keeps no cover id.
    #[test]
    fn native_track_row_marks_its_own_cover() {
        let row = |has_cover_art: bool| {
            json!({
                "id": "1",
                "mediaFileId": "abc123",
                "title": "Karma Police",
                "albumId": "album-1",
                "hasCoverArt": has_cover_art
            })
        };
        let with_art = NativePlaylistTrackRow::remap(row(true)).expect("fixture must remap");
        assert_eq!(with_art.song.cover_art.as_deref(), Some("mf-abc123"));
        let without = NativePlaylistTrackRow::remap(row(false)).expect("fixture must remap");
        assert_eq!(without.song.cover_art, None);
    }

    // ---- What the playlist writes send ----

    /// A server that holds one playlist, `stored`, and answers every write
    /// with its id.
    async fn server_holding(stored: serde_json::Value) -> ScriptedServer {
        ScriptedServer::start(move |request| {
            let body = if request.method == "GET" {
                stored.to_string()
            } else {
                r#"{"id":"pl1"}"#.to_owned()
            };
            (200, body)
        })
        .await
    }

    fn song_ids() -> Vec<String> {
        ["c", "a", "b", "a"].map(str::to_owned).to_vec()
    }

    /// New Playlist sends the name, the comment and the visibility picked,
    /// then every song in order (one listed twice, twice) to the playlist the
    /// server made.
    #[tokio::test]
    async fn a_new_playlist_keeps_its_visibility_and_every_song() {
        for public in [false, true] {
            let server = server_holding(json!({})).await;
            let id = service_at(&server.base_url)
                .create_playlist("Mix", "for the road", &song_ids(), public)
                .await
                .expect("created");
            assert_eq!(id, "pl1");

            let sent = server.requests();
            assert_eq!(sent.len(), 2);
            assert!(sent[0].is("POST", "/api/playlist"), "{:?}", sent[0]);
            assert_eq!(
                sent[0].json(),
                json!({ "name": "Mix", "comment": "for the road", "public": public })
            );
            assert!(sent[1].is("POST", "/api/playlist/pl1/tracks"));
            assert_eq!(sent[1].json(), json!({ "ids": ["c", "a", "b", "a"] }));
        }
    }

    #[tokio::test]
    async fn a_new_smart_playlist_sends_its_rules() {
        let server = server_holding(json!({})).await;
        let rules = json!({ "all": [ { "is": { "loved": true } } ] });
        let id = service_at(&server.base_url)
            .create_smart_playlist("Loved", "c", false, &rules)
            .await
            .expect("created");
        assert_eq!(id, "pl1");

        let sent = server.requests();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].is("POST", "/api/playlist"));
        assert_eq!(
            sent[0].json(),
            json!({ "name": "Loved", "comment": "c", "public": false, "rules": rules })
        );
    }

    /// Navidrome replaces the whole record, so a rename sends back the
    /// comment and the visibility it has now: left out, it would lose the
    /// comment and turn private.
    #[tokio::test]
    async fn a_rename_sends_the_comment_and_visibility_it_has_now() {
        let server = server_holding(
            json!({ "id": "pl1", "name": "Old", "comment": "keep", "public": true }),
        )
        .await;
        service_at(&server.base_url)
            .update_playlist("pl1", Some("New"), None, None)
            .await
            .expect("renamed");

        let sent = server.requests();
        assert_eq!(sent.len(), 2, "a read, then the write");
        assert!(sent[1].is("PUT", "/api/playlist/pl1"), "{:?}", sent[1]);
        assert_eq!(
            sent[1].json(),
            json!({ "name": "New", "comment": "keep", "public": true })
        );
    }

    /// The same for a smart playlist's rules: without them Navidrome 0.61
    /// turns it into an empty regular playlist.
    #[tokio::test]
    async fn a_smart_playlists_rename_sends_its_rules_back() {
        let rules = json!({ "all": [ { "is": { "loved": true } } ] });
        let server = server_holding(
            json!({ "id": "pl1", "name": "Old", "comment": "", "public": false, "rules": rules }),
        )
        .await;
        service_at(&server.base_url)
            .update_playlist("pl1", Some("New"), None, None)
            .await
            .expect("renamed");
        assert_eq!(server.requests()[1].json()["rules"], rules);
    }

    /// A rules save sends the full state, and `sync` only when Auto-Sync was
    /// changed: the key alone detaches a playlist from its file.
    #[tokio::test]
    async fn put_full_body_carries_sync_only_when_requested() {
        let server = server_holding(json!({})).await;
        let rules = json!({ "all": [ { "is": { "loved": true } } ] });
        for sync in [None, Some(false), Some(true)] {
            service_at(&server.base_url)
                .put_playlist_full("pl1", "Mix", "c", false, Some(&rules), sync)
                .await
                .expect("saved");
        }

        let sent = server.requests();
        assert_eq!(sent.len(), 3);
        for (request, sync) in sent.iter().zip([None, Some(false), Some(true)]) {
            assert!(request.is("PUT", "/api/playlist/pl1"), "{request:?}");
            let mut body = request.json();
            let sent_sync = body.as_object_mut().and_then(|o| o.remove("sync"));
            assert_eq!(sent_sync, sync.map(serde_json::Value::Bool));
            assert_eq!(
                body,
                json!({ "name": "Mix", "comment": "c", "public": false, "rules": rules })
            );
        }
    }

    /// Add to Playlist appends every song, in order.
    #[tokio::test]
    async fn adding_to_a_playlist_sends_every_song() {
        let server = server_holding(json!({})).await;
        service_at(&server.base_url)
            .add_songs_to_playlist("pl1", &song_ids())
            .await
            .expect("added");

        let sent = server.requests();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].is("POST", "/api/playlist/pl1/tracks"));
        assert_eq!(sent[0].json(), json!({ "ids": ["c", "a", "b", "a"] }));
    }

    /// Saving a playlist's order overwrites its tracks with this list, so a
    /// song left out is a song lost.
    #[tokio::test]
    async fn overwriting_a_playlist_sends_every_song_in_order() {
        let server = ScriptedServer::start(|_| (200, subsonic_ok(""))).await;
        service_at(&server.base_url)
            .replace_playlist_tracks("pl1", &song_ids())
            .await
            .expect("written");

        let sent = server.requests();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].is("POST", "/rest/createPlaylist"));
        assert_eq!(sent[0].form("playlistId").as_deref(), Some("pl1"));
        let ids: Vec<String> = url::form_urlencoded::parse(sent[0].body.as_bytes())
            .filter(|(key, _)| key == "songId")
            .map(|(_, value)| value.into_owned())
            .collect();
        assert_eq!(ids, song_ids());
    }

    #[tokio::test]
    async fn deleting_a_playlist_deletes_that_one() {
        let server = server_holding(json!({})).await;
        service_at(&server.base_url)
            .delete_playlist("pl1")
            .await
            .expect("deleted");
        let sent = server.requests();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].is("DELETE", "/api/playlist/pl1"), "{:?}", sent[0]);
    }

    /// Navidrome answers a removal it ignored with 200 and without the id
    /// back; only the echoed id means the track is gone.
    #[tokio::test]
    async fn a_removal_the_server_ignored_is_an_error() {
        for (echo, removed) in [(r#"{"id":"3"}"#, true), ("{}", false)] {
            let server = ScriptedServer::start(move |_| (200, echo.to_owned())).await;
            let answer = service_at(&server.base_url)
                .remove_playlist_track_at("pl1", 3)
                .await;
            assert_eq!(answer.is_ok(), removed, "{echo}: {answer:?}");

            let sent = server.requests();
            assert!(sent[0].is("DELETE", "/api/playlist/pl1/tracks"));
            assert_eq!(sent[0].param("id").as_deref(), Some("3"));
        }
    }

    /// A song whose file is missing is left out of the list on show, but the
    /// server still counts it: the second song shown can be stored third.
    #[tokio::test]
    async fn a_song_is_removed_by_the_position_the_server_stores() {
        let server = ScriptedServer::start(|request| {
            let body = if request.method == "GET" {
                json!([{ "id": "3", "mediaFileId": "c", "title": "C" }])
            } else {
                json!({ "id": "3" })
            };
            (200, body.to_string())
        })
        .await;
        let removed = service_at(&server.base_url)
            .remove_shown_playlist_song("pl1", "c", 2)
            .await
            .expect("removed");
        assert!(removed);

        let sent = server.requests();
        assert_eq!(sent.len(), 2);
        assert!(sent[0].is("GET", "/api/playlist/pl1/tracks"));
        for (key, value) in [
            ("_start", "1"),
            ("_end", "2"),
            ("_sort", "id"),
            ("_order", "ASC"),
            ("missing", "false"),
        ] {
            assert_eq!(sent[0].param(key).as_deref(), Some(value), "{key}");
        }
        assert!(sent[1].is("DELETE", "/api/playlist/pl1/tracks"));
        assert_eq!(sent[1].param("id").as_deref(), Some("3"));
    }

    /// Another song in that place, or none: the playlist changed since it
    /// was shown, so nothing is removed.
    #[tokio::test]
    async fn a_song_that_moved_is_not_removed() {
        for rows in [
            json!([{ "id": "2", "mediaFileId": "b", "title": "B" }]),
            json!([]),
        ] {
            let body = rows.to_string();
            let server = ScriptedServer::start(move |_| (200, body.clone())).await;
            let removed = service_at(&server.base_url)
                .remove_shown_playlist_song("pl1", "c", 2)
                .await
                .expect("an answer");
            assert!(!removed, "{rows}");
            let sent = server.requests();
            assert!(sent.iter().all(|r| r.method == "GET"), "{sent:?}");
        }
    }

    // ---- What the playlist reads give back ----

    /// The rules editor's unsaved drafts live on the server as playlists;
    /// none may show in a list.
    #[tokio::test]
    async fn a_draft_on_the_server_is_not_listed() {
        let server = ScriptedServer::start(|_| {
            let rows = json!([
                { "id": "pl1", "name": "Mix", "comment": "" },
                {
                    "id": "draft", "name": "nokkvi draft (safe to ignore)",
                    "comment": crate::types::playlist::DraftMarker::format(1, 42, 1_752_800_000),
                    "rules": { "all": [ { "is": { "loved": true } } ] },
                },
            ]);
            (200, rows.to_string())
        })
        .await;
        let (listed, total) = service_at(&server.base_url)
            .load_playlists_with_libraries("name", "ASC", None, &[])
            .await
            .expect("loads");
        let ids: Vec<&str> = listed.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["pl1"]);
        assert_eq!(total, 1);
    }

    /// A playlist opens and plays with every song it has, in its order.
    #[tokio::test]
    async fn a_playlist_loads_with_its_songs() {
        let server = ScriptedServer::start(|_| {
            let entries = r#""playlist":{"id":"pl1","readonly":true,"entry":[{"id":"b","title":"B"},{"id":"a","title":"A"}]}"#;
            (200, subsonic_ok(entries))
        })
        .await;
        let (songs, attrs) = service_at(&server.base_url)
            .load_playlist_songs("pl1")
            .await
            .expect("loads");
        let ids: Vec<&str> = songs.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["b", "a"]);
        assert_eq!(attrs.readonly, Some(true));

        let sent = server.requests();
        assert!(sent[0].is("POST", "/rest/getPlaylist"), "{:?}", sent[0]);
        assert_eq!(sent[0].form("id").as_deref(), Some("pl1"));
    }

    /// The single-track removal wire shape: position id rides the `id`
    /// QUERY parameter — the endpoint carries NO trailing id segment. The
    /// path form (`/tracks/{id}`) is a silent server-side no-op, so this
    /// pin is the tripwire against regressing into it.
    #[test]
    fn remove_track_wire_shape_is_query_param_not_path() {
        let (endpoint, position) = remove_track_params("pl-1", 3);
        assert_eq!(endpoint, "/api/playlist/pl-1/tracks");
        assert!(
            !endpoint.contains("/tracks/"),
            "the per-id path form is forbidden — Navidrome silently no-ops it"
        );
        assert_eq!(position, "3");
    }

    /// The echo check accepts the server's singular single-id form (and the
    /// plural defensively) and fails everything else — empty body, null,
    /// mismatched id — so a 200 no-op can never read as success.
    #[test]
    fn removal_echo_check_matrix() {
        assert!(removal_echo_confirms(r#"{"id":"3"}"#, 3));
        assert!(removal_echo_confirms(r#"{"ids":["3"]}"#, 3));
        for bad in [
            "",
            "null",
            "{}",
            r#"{"id":"4"}"#,
            r#"{"id":null}"#,
            r#"{"ids":[]}"#,
            r#"{"ids":["3","4"]}"#,
            r#"{"ids":null}"#,
        ] {
            assert!(
                !removal_echo_confirms(bad, 3),
                "must reject echo body: {bad:?}"
            );
        }
    }

    /// OpenSubsonic `readonly` parse off the Subsonic playlist envelope:
    /// present-true, present-false, and pre-0.61 absent forms.
    #[test]
    fn subsonic_playlist_readonly_parses_all_forms() {
        let parse = |body: &str| -> Option<bool> {
            let parsed: subsonic::SubsonicEnvelope<PlaylistInner> =
                serde_json::from_str(body).expect("envelope must parse");
            parsed
                .response
                .playlist
                .expect("playlist key present")
                .readonly
        };
        let with = |ro: &str| {
            format!(
                r#"{{ "subsonic-response": {{ "status": "ok",
                     "playlist": {{ "id": "p1", "name": "Mix"{ro} }} }} }}"#
            )
        };
        assert_eq!(parse(&with(r#", "readonly": true"#)), Some(true));
        assert_eq!(parse(&with(r#", "readonly": false"#)), Some(false));
        assert_eq!(parse(&with("")), None);
    }
}
