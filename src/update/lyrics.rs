//! Lyrics resolve pipeline: debounced dispatch on song change, the
//! stale-guarded application of async results, and the next-track prefetch.
//! Handles both kinds of sheet — synced (a line cursor plus a glide) and
//! plain (untimed server lyrics that drift with playback).
//!
//! The chain itself (the user's own `.lrc` files → `getLyricsBySongId` →
//! cached LRCLIB downloads → the LRCLIB network fetch) lives on
//! `AppService::resolve_lyrics`; these handlers only decide *when* to run it
//! and land its results. Two hot-path guards keep the network honest:
//! a ~450 ms debounce (a skip storm never sends per-skip requests — the
//! epoch/id guard drops superseded windows before dispatch) and a Queue-view
//! gate (lyrics render only on Queue, so no off-surface third-party traffic).

use std::sync::Arc;

use iced::Task;
use nokkvi_data::{
    services::lyrics_source::ResolveOpts,
    types::{lyrics::LyricsIndex, player_settings::LyricsMode},
};

use crate::{
    Nokkvi,
    app_message::{LyricsLoaderMessage, Message},
};

/// Debounce window between a song change and the cold-path resolve dispatch
/// (mirrors Feishin's 500 ms song-change debounce).
const LYRICS_RESOLVE_DEBOUNCE_MS: u64 = 450;

/// Glide duration for a one-line advance (crossfade-tier settle).
pub(crate) const LYRICS_SETTLE_MS: u32 = 600;
/// Floor so a capped glide still reads as motion, not a flicker.
pub(crate) const LYRICS_MIN_GLIDE_MS: u32 = 80;
/// Index distance beyond which a retarget snaps instead of gliding — a jump of
/// more than this many slots is seek-sized. (Index-based deliberately: time
/// thresholds false-fire on this corpus, where 38% of ordinary line gaps
/// exceed 5s — ambient gaps are normal, not seeks.)
pub(crate) const LYRICS_SNAP_INDEX_DELTA: usize = 4;

/// Glide duration for a retarget to `new_active`: the settle time, capped
/// below the gap to the NEXT line so fast passages finish each glide before
/// the next line lands (no perpetual smear on dense lyrics).
pub(crate) fn lyrics_glide_duration(
    lines: &[nokkvi_data::types::lyrics::LrcLine],
    new_active: usize,
) -> u32 {
    let gap_to_next = lines
        .get(new_active + 1)
        .zip(lines.get(new_active))
        .map_or(u32::MAX, |(next, current)| {
            next.time_ms.saturating_sub(current.time_ms)
        });
    LYRICS_SETTLE_MS
        .min(gap_to_next.saturating_mul(4) / 5)
        .max(LYRICS_MIN_GLIDE_MS)
}

impl Nokkvi {
    /// The lyrics-store index finished building at boot.
    pub(crate) fn handle_lyrics_index_ready(&mut self, index: Arc<LyricsIndex>) -> Task<Message> {
        self.lyrics.index = Some(index);
        // Re-drive via the shared kick: it fires whenever the current track
        // has no rendered lyrics — including a no-match resolved before the
        // index landed. If the user is off the Queue view right now, the same
        // kick re-fires on Queue entry, so the second look is never lost.
        self.lyrics_kick_if_unresolved()
    }

    /// Whether a lyrics surface is on screen: the Queue view's artwork
    /// panel, Theater Mode's panel, or the pane layout's Lyrics panel, Now
    /// Playing, or its Browsing Art pane while that shows the playing song
    /// (a cover pane only while it has not left the lyrics off).
    /// Resolves, next-track prefetch and the backdrop blur run only while
    /// one is, so no network work happens off-surface. A queue that draws
    /// no artwork panel (in a pane beside other panes) is no surface, and
    /// neither is a Browsing Art pane following a library view: the sheet is
    /// asked for when the pane goes back to the playing song
    /// (`Nokkvi::artwork_subject_changed_task`).
    pub(crate) fn lyrics_surface_visible(&self) -> bool {
        // With the panes up, the one panel that draws them
        // (`lyrics_host`): the Lyrics panel, or a cover pane that has not
        // left them off.
        self.queue_artwork_on_screen() || self.theater.active || self.lyrics_host().is_some()
    }

    /// Whether the lyrics layer belongs on the now-playing cover for the
    /// current song: never in Off, always in On, and in Auto once the song's
    /// lyrics are known to exist (or Toggle Lyrics said so for this song).
    /// Also the player-bar button's lit state.
    pub(crate) fn lyrics_layer_wanted(&self) -> bool {
        self.lyrics_shown_for(self.queue_song_id())
    }

    /// The layer verdict for `song_id` under the current mode. Mid song change
    /// the queue's song is already the next one, so the outgoing sheet is
    /// judged by the song it was matched to.
    fn lyrics_shown_for(&self, song_id: Option<&str>) -> bool {
        match self.settings.lyrics_mode {
            LyricsMode::Off => false,
            LyricsMode::On => true,
            LyricsMode::Auto => self.lyrics.auto_shows(song_id),
        }
    }

    /// Whether the sheet held right now is on screen, judged for its own song.
    pub(crate) fn lyrics_sheet_on_screen(&self) -> bool {
        self.lyrics_shown_for(self.lyrics.matched_song_id.as_deref())
    }

    /// Toggle Lyrics (the player-bar button and its hotkey). Off and On flip
    /// the setting. Auto stays the setting: the press shows or hides the
    /// layer for the playing song only, and the next song is Auto's again.
    pub(crate) fn toggle_lyrics(&mut self) -> Task<Message> {
        let mode = match self.settings.lyrics_mode {
            LyricsMode::Auto => {
                if let Some(song_id) = self.queue_song_id().map(str::to_owned) {
                    // A split that waits for this song's lyrics is on show
                    // too: the press closes it.
                    let show = !self.lyrics_layer_wanted() && !self.theater_split_open();
                    self.lyrics.auto_override = Some(crate::state::AutoOverride { song_id, show });
                }
                return Task::none();
            }
            LyricsMode::Off => LyricsMode::On,
            LyricsMode::On => LyricsMode::Off,
        };
        // Flip the setting synchronously (the value the render reads —
        // observable in tests, where the async persist below never runs),
        // then persist + drive the surface.
        self.settings.lyrics_mode = mode;
        let persist = self.shell_task(
            move |shell| async move {
                let mgr = shell.settings().settings_manager();
                let mut mgr = mgr.lock().await;
                if let Err(e) = mgr.set_lyrics_mode(mode) {
                    tracing::warn!(error = %e, "failed to persist lyrics_mode");
                }
            },
            |()| Message::NoOp,
        );
        let drive = self.lyrics_mode_changed();
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        Task::batch([persist, drive])
    }

    /// Dispatch a resolve for the current song when lyrics are enabled, a
    /// lyrics surface is showing (`lyrics_surface_visible`), and the track has
    /// NO rendered lyrics — either never resolved (`matched_song_id` differs)
    /// or resolved to a no-match (empty doc). Re-driving landed no-matches is deliberate: a channel may
    /// have been unavailable at resolve time (store index building, extensions
    /// probe pending), and complete misses are LRU-cached backend-side, so a
    /// re-kick for a genuinely lyric-less track costs one cache hit. Callers:
    /// enter-Queue, enter-theater, index-ready, extensions-probe-landed.
    pub(crate) fn lyrics_kick_if_unresolved(&mut self) -> Task<Message> {
        if self.settings.lyrics_mode.is_active()
            && self.lyrics_surface_visible()
            && self.active_playback.is_queue()
            && let Some(current) = self.queue_song_id().map(str::to_owned)
            && (self.lyrics.matched_song_id.as_deref() != Some(current.as_str())
                || self.lyrics.doc.lines.is_empty())
        {
            return self.dispatch_lyrics_resolve(current);
        }
        Task::none()
    }

    /// Drive the lyrics surface after `settings.lyrics_mode` changed, for
    /// every writer: the player-bar toggle, the Settings row and a config.toml
    /// reload (both through `handle_player_settings_loaded`). A mode that looks
    /// lyrics up resolves the current track at once; Off clears the sheet and
    /// its clock, because with lyrics off a song change clears nothing, so the
    /// old sheet would come back over the next song.
    pub(crate) fn lyrics_mode_changed(&mut self) -> Task<Message> {
        // A Toggle Lyrics override belongs to the Auto it was made in.
        self.lyrics.auto_override = None;
        if self.settings.lyrics_mode.is_active() {
            return self.lyrics_kick_if_unresolved();
        }
        // A dissolve in flight belongs to the sheet just switched off.
        // `clear()` cannot drop it — every song change calls `park_outgoing`
        // and then `clear()`, so clearing there would kill the crossfade
        // dissolve it just parked.
        self.lyrics.outgoing = None;
        // Theater Mode's split is still to close: its words fade as it does.
        if self.theater_split_open() {
            self.lyrics.park_outgoing(
                crate::widgets::lyrics_viewport::lyrics_center_pos(),
                crate::state::SPLIT_DURATION.as_millis() as u32,
            );
        }
        self.lyrics.clear();
        self.release_lyrics_backdrop();
        Task::none()
    }

    /// Drop the lyrics backdrop and the frost and sharp cover it pinned on
    /// the GPU (`hold_lyrics_covers`). Off the lyrics surface the entry stays
    /// (a return re-shows the frost at once); with lyrics or Cover Blur off
    /// nothing draws it until a setting changes, and the next blur job
    /// rebuilds it then.
    pub(crate) fn release_lyrics_backdrop(&mut self) {
        self.artwork.lyrics_blurred = None;
    }

    /// Timer for the post-song-change debounce window. Pure delay; the
    /// receiving handler re-validates identity + epoch before any dispatch.
    pub(crate) fn lyrics_debounce_task(song_id: String, epoch: u64) -> Task<Message> {
        Task::perform(
            async move {
                tokio::time::sleep(std::time::Duration::from_millis(LYRICS_RESOLVE_DEBOUNCE_MS))
                    .await;
                (song_id, epoch)
            },
            |(song_id, epoch)| {
                Message::LyricsLoader(LyricsLoaderMessage::DebounceElapsed { song_id, epoch })
            },
        )
    }

    /// Gating options for the resolve chain, snapshotted at dispatch time.
    pub(super) fn lyrics_resolve_opts(&self) -> ResolveOpts {
        ResolveOpts {
            songlyrics_ext: self.supports_song_lyrics(),
            // Whether the extensions probe has responded at all — before it
            // lands, `songlyrics_ext == false` means "unknown", and the
            // backend's miss-cache completeness gate must not treat a resolve
            // that skipped the server channel as authoritative.
            ext_probe_landed: self.open_subsonic_extensions.is_some(),
            // The user's privacy gate for the direct third-party LRCLIB
            // channel (the server channel is their own Navidrome and always
            // participates while lyrics are enabled).
            fetch_online: self.settings.lyrics_fetch_online,
        }
    }

    /// Run the resolve chain for `song_id` (assumed current). The result lands
    /// as `Loaded` under the stale guard; a `None` resolve arrives as an empty
    /// doc, which the apply path records as "resolved, no match".
    pub(crate) fn dispatch_lyrics_resolve(&mut self, song_id: String) -> Task<Message> {
        // Bump the epoch so THIS resolve supersedes any earlier one still in
        // flight for the same song (the debounce cold-path and the index-ready
        // kick can both be live at once): the older result then fails the
        // stale-load guard instead of racing to overwrite. Without the bump
        // they share one epoch and whichever lands last wins — a slow no-match
        // could erase already-rendered lyrics mid-track.
        let epoch = self.lyrics.load_epoch.bump();
        let index = self.lyrics.index.clone();
        let opts = self.lyrics_resolve_opts();
        let sid = song_id.clone();
        self.shell_task(
            move |shell| async move {
                let qm_arc = shell.queue().queue_manager();
                let song = {
                    let qm = qm_arc.lock().await;
                    qm.get_current_song()
                };
                // The queue has moved on meanwhile: that song has a lookup of
                // its own, and this one never ran, so it found nothing out.
                let song = song.filter(|song| song.id == sid)?;
                Some(shell.resolve_lyrics(&song, index, opts).await)
            },
            move |answer| match answer {
                Some(doc) => Message::LyricsLoader(LyricsLoaderMessage::Loaded {
                    song_id,
                    doc: Box::new(doc.unwrap_or_default()),
                    epoch,
                }),
                None => Message::NoOp,
            },
        )
    }

    /// Prefetch the NEXT physical row's lyrics into `pending_next` so the
    /// transition promotes synchronously (no blank gap). Piggybacks the gapless
    /// prep edge (fires once per transition via `gapless_preparing`). Skipped in
    /// shuffle — the play order lives backend-side and the peek contract
    /// (`peek_next_song` → `transition`) is off-limits to side channels; the
    /// debounced cold path covers those transitions instead.
    pub(crate) fn lyrics_prefetch_next_task(&self) -> Task<Message> {
        if !self.settings.lyrics_mode.is_active()
            || !self.lyrics_surface_visible()
            || self.modes.random
            || self.lyrics.pending_next.is_some()
        {
            return Task::none();
        }
        let Some(current_id) = self.queue_song_id().map(str::to_owned) else {
            return Task::none();
        };
        let index = self.lyrics.index.clone();
        let opts = self.lyrics_resolve_opts();
        self.shell_task(
            move |shell| async move {
                let qm_arc = shell.queue().queue_manager();
                let next = {
                    let qm = qm_arc.lock().await;
                    qm.current_index()
                        .and_then(|idx| qm.rows().get(idx + 1).map(|row| row.song_id.clone()))
                        .and_then(|id| qm.get_song(&id).cloned())
                };
                match next {
                    Some(song) if song.id != current_id => {
                        let id = song.id.clone();
                        shell
                            .resolve_lyrics(&song, index, opts)
                            .await
                            .map(|doc| (id, doc))
                    }
                    _ => None,
                }
            },
            |result| match result {
                Some((song_id, doc)) => {
                    Message::LyricsLoader(LyricsLoaderMessage::PrefetchLoaded {
                        song_id,
                        doc: Box::new(doc),
                    })
                }
                None => Message::NoOp,
            },
        )
    }

    /// One mouse-wheel step over a plain lyrics sheet, as a LINE delta
    /// (positive = forward through the sheet).
    ///
    /// Stores the offset that produces the WANTED center rather than
    /// accumulating the raw delta: clamping at read time would let a long
    /// shove bank hidden overshoot past the end, so the next notch back would
    /// do nothing. Recomputed from the same inputs the frame tick uses, so the
    /// sheet lands exactly where the next frame draws it.
    pub(crate) fn handle_lyrics_wheel(&mut self, delta_lines: f32) {
        use crate::widgets::lyrics_viewport::{drift_center, drift_offset_for};

        // Only a plain sheet scrolls: a synced one follows its line cursor,
        // and an empty one has nothing to move. A non-finite delta (a driver
        // sending NaN) would poison the offset for the rest of the track.
        if self.lyrics.doc.synced || self.lyrics.doc.lines.is_empty() || !delta_lines.is_finite() {
            return;
        }

        let line_count = self.lyrics.doc.lines.len();
        let duration_ms = self.playback.duration.saturating_mul(1000);
        let max = line_count.saturating_sub(1) as f32;
        let position_ms = self.lyrics.position_ms;

        let current = drift_center(
            position_ms,
            duration_ms,
            line_count,
            self.lyrics.drift_offset,
        );
        let wanted = (current + delta_lines).clamp(0.0, max);
        // The exact inverse, so the next frame draws the sheet where the notch
        // asked — not the clamped drift, which falls short past the end.
        self.lyrics.drift_offset = drift_offset_for(position_ms, duration_ms, line_count, wanted);
    }

    /// Land pipeline results under the stale-load guard.
    pub(crate) fn handle_lyrics_loader(&mut self, msg: LyricsLoaderMessage) -> Task<Message> {
        match msg {
            LyricsLoaderMessage::DebounceElapsed { song_id, epoch } => {
                if self.settings.lyrics_mode.is_active()
                    && self.lyrics.load_epoch.accepts(epoch)
                    && self.queue_song_id() == Some(song_id.as_str())
                {
                    self.dispatch_lyrics_resolve(song_id)
                } else {
                    Task::none()
                }
            }
            LyricsLoaderMessage::Loaded {
                song_id,
                doc,
                epoch,
            } => {
                // Apply iff this resolve is still for the current track AND no
                // clear/promote superseded it while it was in flight.
                if self.lyrics.load_epoch.accepts(epoch)
                    && self.queue_song_id() == Some(song_id.as_str())
                {
                    // An EMPTY doc is the no-match: record the identity (so
                    // nothing re-fires for this track) with an empty doc, which
                    // renders as the empty state. Nothing is faked. A plain
                    // doc with lines is a real sheet and is kept.
                    self.lyrics.doc = if doc.is_renderable() {
                        *doc
                    } else {
                        Default::default()
                    };
                    self.lyrics.matched_song_id = Some(song_id);
                    // The song change zeroed the playhead and only the tick
                    // refreshes it — which cannot happen until this doc is
                    // matched, one tick from now. Seed it from the transport
                    // so a sheet resolved MID-track (a Lyrics toggle-on, an
                    // enter-Queue kick) renders in the right place on its
                    // first frame instead of starting at line 0 and jumping.
                    // Only when still zero: once the tick has run it carries
                    // exact milliseconds, and this is whole seconds.
                    if self.lyrics.position_ms == 0 {
                        self.lyrics.position_ms = self.playback.position.saturating_mul(1000);
                    }
                    // Only a synced sheet has a current line (a plain one
                    // gets `None`).
                    self.lyrics.active_index =
                        self.lyrics.doc.active_line_at(self.lyrics.position_ms);
                    // A doc landing mid-track snaps straight to its line — the
                    // user hasn't watched the column move yet, so there is
                    // nothing to glide from.
                    if let Some(active) = self.lyrics.active_index {
                        self.lyrics.retarget_scroll(active, active as f32, 0);
                    }
                }
                Task::none()
            }
            LyricsLoaderMessage::PrefetchLoaded { song_id, doc } => {
                // Park any real sheet (synced or plain), and only for a track
                // that isn't already current (a late prefetch for the
                // now-playing track is useless — the cold path already handled
                // it). An empty doc is a no-match and never parks.
                if doc.is_renderable() && self.queue_song_id() != Some(song_id.as_str()) {
                    self.lyrics.pending_next = Some((song_id, *doc));
                }
                Task::none()
            }
        }
    }
}

/// Working-image cap for the cover blur: the source downscales to at most
/// this before blurring (blur destroys the detail a bigger raster would
/// preserve, and the GPU upscale of a blurred image is visually lossless —
/// this keeps the CPU pass in the low tens of milliseconds even for
/// Original-resolution covers).
const LYRICS_BLUR_MAX_DIM: u32 = 800;

/// Decode → downscale → blur → RGBA handle. Runs on a blocking thread.
/// `None` = the bytes failed to decode (negative-cached by the caller).
fn blur_cover_bytes(bytes: &[u8], sigma: f32) -> Option<iced::widget::image::Handle> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = img.thumbnail(LYRICS_BLUR_MAX_DIM, LYRICS_BLUR_MAX_DIM);
    let blurred = img.fast_blur(sigma).to_rgba8();
    let (w, h) = blurred.dimensions();
    Some(iced::widget::image::Handle::from_rgba(
        w,
        h,
        blurred.into_raw(),
    ))
}

impl Nokkvi {
    /// Kick the cover-blur job for the lyrics backdrop when every gate holds:
    /// lyrics showing on the Queue or in Theater Mode, a non-`Off` blur level, the playing
    /// track's large cover cached as bytes, and no fresh blur / in-flight job
    /// for this exact `(album, source, level)`. Called from the 100 ms
    /// playback tick — idempotent, cheap when gated out.
    pub(crate) fn lyrics_blur_task(&mut self) -> Option<Task<Message>> {
        let level = self.settings.lyrics_backdrop_blur;
        let Some(sigma) = level.sigma() else {
            self.release_lyrics_backdrop();
            return None;
        };
        if !self.settings.lyrics_mode.is_active() {
            self.release_lyrics_backdrop();
            return None;
        }
        if !self.lyrics_surface_visible() {
            return None;
        }
        let album_id = self.current_queue_song_cover_key()?.to_string();
        let source = self.artwork.large_artwork.snapshot.get(&album_id)?;
        let source_id = source.id();
        if let Some(cached) = &self.artwork.lyrics_blurred
            && cached.album_id == album_id
            && cached.source_id == source_id
            && cached.level == level
        {
            // Fresh — or negative-cached (handle None) for this exact source.
            return None;
        }
        if self.artwork.lyrics_blur_pending.as_ref() == Some(&(album_id.clone(), level)) {
            return None;
        }
        // Only byte-backed handles can be re-decoded (every fetched cover is;
        // `from_rgba`/path handles have no compressed source to blur).
        let iced::widget::image::Handle::Bytes(_, bytes) = source else {
            return None;
        };
        let bytes = bytes.clone();
        self.artwork.lyrics_blur_pending = Some((album_id.clone(), level));
        Some(Task::perform(
            async move {
                tokio::task::spawn_blocking(move || blur_cover_bytes(&bytes, sigma))
                    .await
                    .ok()
                    .flatten()
            },
            move |handle| {
                Message::Artwork(crate::app_message::ArtworkMessage::LyricsBlurReady(
                    album_id.clone(),
                    level,
                    source_id,
                    handle,
                ))
            },
        ))
    }

    /// Store the finished blur (or its decode failure) and release the
    /// in-flight guard. A stale result — one matching neither the live
    /// pending job nor the current track — is dropped rather than stored, so
    /// a slow job from a skipped-past track can't overwrite a fresher cache
    /// entry (the view resolver additionally re-checks `(album, source,
    /// level)` on read). A stored frost goes on screen only once the renderer
    /// has answered `hold_lyrics_covers` for it.
    pub(crate) fn handle_lyrics_blur_ready(
        &mut self,
        album_id: String,
        level: nokkvi_data::types::player_settings::LyricsBackdropBlur,
        source_id: iced::advanced::image::Id,
        handle: Option<iced::widget::image::Handle>,
    ) -> Task<Message> {
        let matches_pending =
            self.artwork.lyrics_blur_pending.as_ref() == Some(&(album_id.clone(), level));
        if matches_pending {
            self.artwork.lyrics_blur_pending = None;
        }
        if !matches_pending && self.current_queue_song_cover_key() != Some(album_id.as_str()) {
            return Task::none();
        }
        let hold = handle.as_ref().map_or_else(Task::none, |frosted| {
            self.hold_lyrics_covers(&album_id, source_id, frosted)
        });
        self.artwork.lyrics_blurred = Some(crate::state::LyricsBlurredCover {
            album_id,
            source_id,
            level,
            handle,
            frosted_ready: false,
            allocations: Vec::new(),
        });
        hold
    }

    /// The covers a lyrics backdrop swaps between: the frost, and the sharp
    /// cover it was blurred from while that is still the album's cached large
    /// art (a refreshed cover is not the one the frost stands in for).
    pub(crate) fn lyrics_covers_to_hold(
        &self,
        album_id: &str,
        source_id: iced::advanced::image::Id,
        frosted: &iced::widget::image::Handle,
    ) -> Vec<iced::widget::image::Handle> {
        let sharp = self
            .artwork
            .large_artwork
            .snapshot
            .get(album_id)
            .filter(|sharp| sharp.id() == source_id);
        std::iter::once(frosted).chain(sharp).cloned().collect()
    }

    /// Ask the renderer to keep the frost and its sharp source on the GPU
    /// (see `LyricsBlurredCover::frosted_ready` and `allocations`), one
    /// request per cover so the frost never waits on the sharp one. Each
    /// answer always arrives: `collect` yields when the request ends, empty
    /// when no window could take it.
    fn hold_lyrics_covers(
        &self,
        album_id: &str,
        source_id: iced::advanced::image::Id,
        frosted: &iced::widget::image::Handle,
    ) -> Task<Message> {
        let frosted_id = frosted.id();
        Task::batch(
            self.lyrics_covers_to_hold(album_id, source_id, frosted)
                .into_iter()
                .map(|cover| {
                    let cover_id = cover.id();
                    iced::widget::image::allocate(cover)
                        .collect()
                        .map(move |answers| {
                            Message::Artwork(crate::app_message::ArtworkMessage::LyricsCoverHeld {
                                frosted: frosted_id,
                                cover: cover_id,
                                answer: answers.into_iter().next(),
                            })
                        })
                }),
        )
    }

    /// Store the renderer's answer to `hold_lyrics_covers` on the cached blur
    /// it was asked for: keep what it granted, and let the frost on screen
    /// once its own answer is in. An answer for a blur that has since been
    /// replaced is dropped, and its allocation with it.
    pub(crate) fn handle_lyrics_cover_held(
        &mut self,
        frosted: iced::advanced::image::Id,
        cover: iced::advanced::image::Id,
        answer: Option<Result<iced::widget::image::Allocation, iced::widget::image::Error>>,
    ) -> Task<Message> {
        let Some(cached) = self.artwork.lyrics_blurred.as_mut().filter(|cached| {
            cached
                .handle
                .as_ref()
                .is_some_and(|handle| handle.id() == frosted)
        }) else {
            return Task::none();
        };
        match answer {
            Some(Ok(allocation)) => cached.allocations.push(allocation),
            Some(Err(error)) => {
                tracing::debug!(
                    ?error,
                    "lyrics backdrop: the renderer could not hold a cover"
                );
            }
            None => {}
        }
        if cover == frosted {
            cached.frosted_ready = true;
        }
        Task::none()
    }
}
