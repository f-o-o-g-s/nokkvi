//! Shared component handler utilities.
//!
//! This module contains only shared helpers used by the per-view handler files
//! (`albums.rs`, `artists.rs`, `songs.rs`, `genres.rs`, `playlists.rs`, `queue.rs`, `player_bar.rs`).
//! The canonical artwork-prefetch helpers live in the [`artwork_prefetch`]
//! submodule and are re-exported here, so callers keep using `components::<fn>`.
//!
//! ## Handler Invariants
//!
//! These helpers translate bubbled-up page actions into app-level Tasks.
//! They must remain thin routing layers:
//!
//! - **No viewport math** — use `slot_list.indices_to_prefetch()`, and `common.get_center_item_index()` for the focused row
//! - **No async orchestration** — delegate to `AppService` methods
//! - **No cache inspection loops** — use `prefetch_album_artwork_tasks()` or similar helpers
//! - **Handlers schedule tasks only** — they don't define "how", just "what"
//!
//! If you find yourself writing a `for` loop or an `async move { ... }` block with
//! multi-step logic, stop and extract it to the appropriate layer:
//! - Viewport logic → `SlotListView`
//! - Playback orchestration → `AppService`
//! - Artwork prefetching → the `artwork_prefetch` submodule (re-exported here)
use iced::Task;
use nokkvi_data::{
    types::{ItemKind, OneShotShuffle, error::NokkviError},
    utils::noun::Noun,
};
use tracing::{debug, error, info};

use crate::{
    Nokkvi, View,
    app_message::{FindMessage, HotkeyMessage, Message, NavigationMessage},
    views,
    widgets::{SlotListPageState, view_header::SortMode},
};

mod artwork_prefetch;
pub(crate) mod cover_job;
pub(crate) mod custom_artwork;
mod playing;
mod row_activation;
mod row_menu;
// Canonical artwork-prefetch helpers live in the `artwork_prefetch` submodule
// (the one path-reached unit here); re-exported so call sites keep using
// `components::<fn>` unchanged.
// `should_refetch` is the canonical membership+version+negative-cache gate;
// besides its callers inside `artwork_prefetch`, the playlist custom-cover
// prefetch (`update/playlist_artwork.rs`) routes through it too.
pub(crate) use artwork_prefetch::should_refetch;
pub(crate) use playing::{Playing, PlayingSong, PlayingText};
pub(crate) use row_activation::{ReplaceWith, RowItems};

/// The prologue a queue play runs ([`Nokkvi::queue_play_task`] and its
/// siblings): every play runs `guard_play_action` first.
#[derive(Debug, Clone, Copy)]
enum PlayPrologue {
    /// The play replaces the queue: `enter_new_playback_context` too.
    Replace,
    /// Append & Play keeps the queue: only its Playing From header goes.
    Append,
}

/// Drop iced keyboard focus everywhere by focusing a sentinel Id no widget
/// owns — `operation::focus` unfocuses every non-matching focusable. The
/// single home of the `"__unfocus_all__"` literal (a typo'd copy would still
/// compile AND still unfocus, so scattered copies are undetectable drift).
pub(crate) fn unfocus_all<M: Send + 'static>() -> Task<M> {
    iced::widget::operation::focus("__unfocus_all__")
}

/// The Remove Duplicates toast, shared by the playlist editor and the queue:
/// `Removed 1 duplicate` / `Removed 3 duplicates`.
pub(super) fn duplicates_removed_text(count: usize) -> String {
    format!("Removed {}", Noun::DUPLICATE.count(count))
}

/// The queue-add toast, counting the songs the add resolved to (a whole
/// playlist or album is one batch item): `Added 1 song to queue`.
pub(crate) fn songs_added_text(count: usize) -> String {
    format!("Added {} to queue", Noun::SONG.count(count))
}

/// The end of an add's toast where the library lacks some of the songs: `, 1 isn't
/// in your library`.
pub(crate) fn lacked_text(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => ", 1 isn't in your library".to_owned(),
        _ => format!(", {count} aren't in your library"),
    }
}

/// The drag-drop insert toast; `at` is the 0-based drop slot, shown 1-based:
/// `Inserted 3 songs at position 5`.
pub(crate) fn songs_inserted_text(count: usize, at: usize) -> String {
    format!(
        "Inserted {} at position {}",
        Noun::SONG.count(count),
        at + 1
    )
}

/// An error toast, then `next`: a failed write that also has to undo its
/// optimistic update, or a load that ended short.
pub(crate) fn error_toast_then(text: String, next: Message) -> Message {
    Message::Toast(crate::app_message::ToastMessage::PushThen(
        nokkvi_data::types::toast::Toast::new(text, nokkvi_data::types::toast::ToastLevel::Error),
        Box::new(next),
    ))
}

// The pure planning half of `prefetch_album_artwork_tasks`, for the handler
// tests (production calls go through the task builder).
pub(super) use artwork_prefetch::{
    ArtworkGate, album_prefetch_entry, artist_mini_task, children_on_show,
    expansion_album_artwork_tasks, expansion_child_album_ids, prefetch_album_artwork_tasks,
    prefetch_quad_album_artwork_tasks, prefetch_song_artwork_tasks,
    quad_album_artwork_tasks_for_ids, queue_row_artwork_tasks, song_cover_entry, song_cover_tasks,
};
#[cfg(test)]
pub(super) use artwork_prefetch::{
    passive_artwork_version, plan_album_artwork_fetches, plan_queue_row_minis, shrink_poster,
};

/// Map an `anyhow::Error` chain to [`Message::SessionExpired`] when its
/// underlying cause is [`NokkviError::Unauthorized`] — the canonical
/// "JWT expired, drop to login" signal. Returns `None` for any other error,
/// so callers fall through to their normal error-toast path.
///
/// Pair partner of `subsonic_post_ok` / `ApiClient::{get,post_json,put_json,
/// delete}`, which route HTTP 401 → `NokkviError::Unauthorized` at the API
/// boundary (the Subsonic side also maps a rejected token's code 40/44
/// envelope). This helper consolidates the inverse: catching the typed error
/// inside `Result<_, anyhow::Error>` results bubbled back to UI handlers.
pub(crate) fn session_expired_message(e: &anyhow::Error) -> Option<Message> {
    NokkviError::is_unauthorized(e).then_some(Message::SessionExpired)
}

/// Map a failed playlist-list fetch (the Save Queue and Add to Playlist
/// pickers): a rejected session drops to login, anything else logs at this
/// boundary and toasts. `purpose` names the picker in the log line.
pub(crate) fn playlists_fetch_failed_message(e: &anyhow::Error, purpose: &str) -> Message {
    session_expired_message(e).unwrap_or_else(|| {
        error!("Failed to fetch playlists {purpose}: {e}");
        Message::Toast(crate::app_message::ToastMessage::Push(
            nokkvi_data::types::toast::Toast::new(
                format!("Failed to load playlists: {e}"),
                nokkvi_data::types::toast::ToastLevel::Error,
            ),
        ))
    })
}

/// Bundled params for a paginated library fetch (Albums, Artists, Songs).
///
/// Built once at the call site from the page's common state via
/// [`PaginatedFetch::from_common`], then moved into the spawned
/// `shell_task` closure. Owned values (no lifetimes) so the struct can
/// cross the `'static` boundary.
pub(crate) struct PaginatedFetch {
    pub view_str: &'static str,
    pub sort_order: &'static str,
    pub search_query: Option<String>,
    pub filter: Option<nokkvi_data::types::filter::LibraryFilter>,
    pub offset: usize,
    pub page_size: usize,
}

impl PaginatedFetch {
    pub(crate) fn from_common(
        common: &SlotListPageState,
        sort_to_api: fn(SortMode) -> &'static str,
        offset: usize,
        page_size: usize,
    ) -> Self {
        let view_str = sort_to_api(common.current_sort_mode);
        let sort_order = if common.sort_ascending { "ASC" } else { "DESC" };
        let search_query = (!common.search_query.is_empty()).then(|| common.search_query.clone());
        let filter = common.active_filter.clone();
        Self {
            view_str,
            sort_order,
            search_query,
            filter,
            offset,
            page_size,
        }
    }

    /// The request shape for this fetch, scoped to `library_ids`.
    pub(crate) fn query<'a>(
        &'a self,
        library_ids: &'a [i32],
    ) -> nokkvi_data::types::library_query::LibraryQuery<'a> {
        nokkvi_data::types::library_query::LibraryQuery {
            sort_mode: self.view_str,
            sort_order: self.sort_order,
            search_query: self.search_query.as_deref(),
            filter: self.filter.as_ref(),
            library_ids,
        }
    }
}

/// Result type for the combined "resolve song IDs + fetch playlist list" async task.
/// Pairs: `(playlist_id, playlist_name)` list + resolved song IDs.
type PlaylistSongResolveResult = Result<(Vec<(String, String, bool)>, Vec<String>), anyhow::Error>;

/// A press on one of the Now Playing card's stars, resolved
/// ([`Nokkvi::card_rating_change`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CardRatingChange {
    /// The song's rating before the press, 0 for none (or where no list
    /// holds the song any more).
    pub(crate) current: u32,
    pub(crate) new: u32,
    /// The song still plays: the stars fill under the pointer, no toast.
    pub(crate) plays: bool,
    /// Its title, for the toast where it no longer plays.
    pub(crate) name: String,
}

impl Nokkvi {
    // ── Helper methods for deduplicating component handler patterns ──

    /// Play SFX for view-level message events.
    ///
    /// Call at the top of each `handle_*` function with two booleans indicating
    /// whether the incoming message is a slot list-navigation or expand/collapse event.
    pub(crate) fn play_view_sfx(&self, is_nav: bool, is_expand: bool) {
        if is_nav {
            self.sfx_engine.play(nokkvi_data::audio::SfxType::Tab);
        }
        if is_expand {
            self.sfx_engine
                .play(nokkvi_data::audio::SfxType::ExpandCollapse);
        }
    }

    /// Pre-play hook for every Play* handler: transition radio playback back to
    /// queue mode so the upcoming queue play leaves the app in queue mode.
    /// Every call is a new play attempt, so a play calls it once:
    /// [`Self::queue_play_task`] runs it for every queue-replacing play, and
    /// [`Self::queue_append_play_task`] for an Append & Play (which keeps the
    /// queue).
    ///
    /// Nothing blocks a play any more: the playlist editor
    /// (`View::PlaylistEditor`) owns a track buffer fully decoupled from the
    /// live queue, so a play cannot disturb an edit session.
    ///
    /// Play actions that **replace queue contents** (album/artist/genre/
    /// playlist/song/batch/roulette) go through [`Self::queue_play_task`],
    /// which also calls [`Self::enter_new_playback_context`]. Play actions
    /// that only advance the playback pointer within the existing queue
    /// (`PlaySong` inside the queue view) must NOT — doing so clears the
    /// loaded-playlist header.
    pub(crate) fn guard_play_action(&mut self) {
        // Every call is a new play attempt: a failure of an older one must
        // not hand radio mode back over it.
        self.playback.play_attempt.bump();
        self.forget_waiting_plays();
        // A play the user started wins over a resume waiting for an Autoplay
        // batch.
        self.forget_autoplay_resume();
        // Never blocks: blocking would prevent ever resuming queue playback
        // while a radio stream is active. The engine stop is handled by the
        // play action that follows, which is why the station is remembered:
        // a play that fails before reaching the engine leaves it streaming
        // (see `queue_play_task`).
        if let crate::state::ActivePlayback::Radio(radio) =
            std::mem::take(&mut self.active_playback)
        {
            self.playback.station_left_for_play = Some(crate::state::StationLeftForPlay {
                attempt: self.playback.play_attempt.current(),
                radio,
            });
            self.show_item_before_its_tick();
        }
    }

    /// Reset state tied to the *previous* playback context.
    ///
    /// Run by the queue-replacing plays' prologue ([`Self::queue_play_task`]
    /// and its siblings). Not by an Append & Play, which keeps the queue and
    /// whatever is still filling it, and not by `QueueAction::PlaySong`, which
    /// only moves the current-track pointer and must keep the loaded-playlist
    /// header.
    pub(crate) fn enter_new_playback_context(&mut self) {
        self.cancel_progressive_queue_load();
        self.clear_active_playlist();
    }

    /// Stop a running Songs progressive load: its remaining pages belong to
    /// the queue being replaced. Bumping the shared generation stops the
    /// chain's next page AND drops a page already in flight before it is
    /// appended; clearing the target drops the header's "X of Y" count.
    /// Every queue replacement runs this (via
    /// [`Self::enter_new_playback_context`], clear queue, server pull).
    pub(crate) fn cancel_progressive_queue_load(&mut self) {
        self.library.queue_loading_target = None;
        self.library.progressive_queue_generation.bump();
    }

    /// Clear the active playlist context and persist the change.
    ///
    /// Single point of control — replaces the repeated two-line pattern
    /// `self.active_playlist_info = None; self.persist_active_playlist_info();`
    /// that was duplicated across 12+ call sites.
    pub(crate) fn clear_active_playlist(&mut self) {
        self.drop_active_playlist_context();
        self.persist_active_playlist_info();
    }

    /// Drop the in-memory playlist context without persisting the change.
    /// Logout uses this directly: the persisted context stays in redb so the
    /// next login restores it alongside the restored queue.
    pub(crate) fn drop_active_playlist_context(&mut self) {
        self.active_playlist_info = None;
        // Drop any stale strip expansion so it never carries into the next
        // playlist (or shows over an empty context).
        self.queue_page.collapse_playlist_strip();
        // The strip quad identity belongs to the context — drop it with the
        // context so the next playlist's `handle_queue_loaded` re-freezes it
        // from its own queue head.
        self.strip_quad_album_ids.clear();
    }

    /// Persist the current `active_playlist_info` state to redb.
    ///
    /// Call after every mutation of `self.active_playlist_info` so the
    /// playlist context bar survives application restarts.
    pub(crate) fn persist_active_playlist_info(&self) {
        let record = self
            .active_playlist_info
            .as_ref()
            .map(crate::state::ActivePlaylistContext::to_record);
        self.shell_spawn("persist_active_playlist", move |shell| async move {
            shell.settings().set_active_playlist(record).await
        });
    }

    /// Persist a column visibility toggle for any view whose column enum implements `ColumnPersist`.
    /// Replaces the 7 per-view `persist_*_column_visibility` helpers.
    pub(crate) fn persist_column_visibility<C: nokkvi_data::services::settings::ColumnPersist>(
        &self,
        col: C,
        value: bool,
    ) -> Task<Message> {
        self.shell_spawn("persist_column_visibility", move |shell| async move {
            shell.settings().set_column_visibility(col, value).await
        });
        Task::none()
    }

    /// A queue-replacing play: the play prologue
    /// ([`Self::guard_play_action`] + [`Self::enter_new_playback_context`]),
    /// the backend call, then `on_ok` or the `failure` toast. A play that
    /// fails before reaching the engine leaves the station the guard switched
    /// away from still streaming; the task checks the engine and, when that
    /// station is still its source, hands radio mode back
    /// ([`Self::queue_play_failure_message`]).
    pub(crate) fn queue_play_task<F, Fut>(
        &mut self,
        play: F,
        on_ok: impl FnOnce() -> Message + Send + 'static,
        failure: String,
    ) -> Task<Message>
    where
        F: FnOnce(nokkvi_data::backend::app_service::AppService) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<()>> + Send,
    {
        self.queue_play_task_with(|_| (), move |shell, ()| play(shell), on_ok, failure)
    }

    /// [`Self::queue_play_task`] with a step between the prologue and the
    /// task: `prepare` runs once the prologue has reset the previous context
    /// and hands `play` what it computed. For the plays whose pre-play state
    /// the prologue would otherwise erase: the Playing From header a playlist
    /// play sets (`enter_new_playback_context` clears it). Every
    /// queue-replacing play goes through one of the two
    /// (`the_play_prologue_is_not_copied`); a play that appends (Append &
    /// Play) goes through [`Self::queue_append_play_task`].
    pub(crate) fn queue_play_task_with<P, F, Fut>(
        &mut self,
        prepare: impl FnOnce(&mut Self) -> P,
        play: F,
        on_ok: impl FnOnce() -> Message + Send + 'static,
        failure: String,
    ) -> Task<Message>
    where
        P: Send + 'static,
        F: FnOnce(nokkvi_data::backend::app_service::AppService, P) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<()>> + Send,
    {
        self.queue_play_task_inner(
            PlayPrologue::Replace,
            prepare,
            play,
            move |()| on_ok(),
            failure,
            std::convert::identity,
        )
    }

    /// An Append & Play (Enter / Click Behavior): a play that keeps the
    /// queue, so its prologue is the guard alone ([`PlayPrologue::Append`]:
    /// a running Songs load keeps filling the queue), with the attempt
    /// bookkeeping and the radio hand-back on failure every queue play has.
    /// `on_ok` gets what the play answered (the batch appends count the
    /// songs they added). The row route's append
    /// (`Nokkvi::activate_row_task`) is its one caller.
    pub(crate) fn queue_append_play_task<T, F, Fut>(
        &mut self,
        play: F,
        on_ok: impl FnOnce(T) -> Message + Send + 'static,
        failure: String,
    ) -> Task<Message>
    where
        T: Send + 'static,
        F: FnOnce(nokkvi_data::backend::app_service::AppService) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<T>> + Send,
    {
        self.queue_play_task_inner(
            PlayPrologue::Append,
            |_| (),
            move |shell, ()| play(shell),
            on_ok,
            failure,
            std::convert::identity,
        )
    }

    /// [`Self::queue_play_task`] for a caller that must hear back however
    /// the play ends: every outcome (`on_ok`'s message, the failure toast,
    /// the radio hand-back, a session expiry) reaches the root through
    /// `settle`, which wraps it in the caller's own completion message.
    /// An Instant Mix's landing clears its busy flag that way; through the
    /// plain builder a failed play would leave Harbour's row on "Building…".
    pub(crate) fn queue_play_task_settled<F, Fut>(
        &mut self,
        play: F,
        on_ok: impl FnOnce() -> Message + Send + 'static,
        failure: String,
        settle: impl FnOnce(Message) -> Message + Send + 'static,
    ) -> Task<Message>
    where
        F: FnOnce(nokkvi_data::backend::app_service::AppService) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<()>> + Send,
    {
        self.queue_play_task_inner(
            PlayPrologue::Replace,
            |_| (),
            move |shell, ()| play(shell),
            move |()| on_ok(),
            failure,
            settle,
        )
    }

    /// The one body of the queue play builders: the prologue, the play, and
    /// the outcome message handed through `settle`.
    fn queue_play_task_inner<P, T, F, Fut>(
        &mut self,
        prologue: PlayPrologue,
        prepare: impl FnOnce(&mut Self) -> P,
        play: F,
        on_ok: impl FnOnce(T) -> Message + Send + 'static,
        failure: String,
        settle: impl FnOnce(Message) -> Message + Send + 'static,
    ) -> Task<Message>
    where
        P: Send + 'static,
        T: Send + 'static,
        F: FnOnce(nokkvi_data::backend::app_service::AppService, P) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<T>> + Send,
    {
        self.guard_play_action();
        match prologue {
            PlayPrologue::Replace => self.enter_new_playback_context(),
            // The queue stays, and so does a Songs load still filling it;
            // the Playing From header goes, since the queue no longer
            // matches the playlist it names.
            PlayPrologue::Append => self.clear_active_playlist(),
        }
        let prepared = prepare(self);
        let attempt = self.playback.play_attempt.current();
        // Only the play whose own guard left the station may bring it back:
        // if an earlier play left it, that play may still be resolving, and
        // its outcome decides.
        let left_station_url = self
            .playback
            .station_left_for_play
            .as_ref()
            .filter(|left| left.attempt == attempt)
            .map(|left| left.radio.station.stream_url.clone());
        self.shell_task(
            move |shell| async move {
                let result = play(shell.clone(), prepared).await;
                let station_still_on = match (result.is_err(), left_station_url) {
                    (true, Some(url)) => shell.engine_source_is(&url).await,
                    _ => false,
                };
                (result, station_still_on)
            },
            move |(result, station_still_on)| {
                settle(match result {
                    Ok(value) => on_ok(value),
                    Err(e) => Self::queue_play_failure_message(
                        &e,
                        &failure,
                        station_still_on.then_some(attempt),
                    ),
                })
            },
        )
    }

    /// Persist view preferences (sort mode + sort order) and return a load task.
    /// Used by albums, artists, songs, genres, playlists for both SortModeChanged and SortOrderChanged.
    pub(crate) fn persist_view_prefs<F, Fut>(
        &self,
        task_name: &'static str,
        sort_mode: crate::widgets::view_header::SortMode,
        ascending: bool,
        load_msg: Message,
        persist_fn: F,
    ) -> Task<Message>
    where
        F: FnOnce(
                nokkvi_data::backend::app_service::AppService,
                crate::widgets::view_header::SortMode,
                bool,
            ) -> Fut
            + Send
            + 'static,
        Fut: std::future::Future<Output = anyhow::Result<()>> + Send,
    {
        self.shell_spawn(task_name, move |shell| async move {
            persist_fn(shell, sort_mode, ascending).await
        });
        Task::done(load_msg)
    }

    /// Execute an async action on the shell, mapping success to `success_msg` and failure to `NoOp`.
    /// This is the foundational primitive — most shell-based actions route through here.
    ///
    /// # Usage
    /// ```ignore
    /// self.shell_action_task(
    ///     move |shell| async move { shell.play_genre(&name).await },
    ///     Message::Navigation(NavigationMessage::QueueAfterPlay),
    ///     "play genre",
    /// )
    /// ```
    pub(crate) fn shell_action_task<F, Fut>(
        &self,
        action_fn: F,
        success_msg: Message,
        error_ctx: &'static str,
    ) -> Task<Message>
    where
        F: FnOnce(nokkvi_data::backend::app_service::AppService) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<()>> + Send,
    {
        self.shell_task(action_fn, move |result| match result {
            Ok(()) => success_msg,
            Err(e) => {
                if let Some(msg) = session_expired_message(&e) {
                    return msg;
                }
                error!(" Failed to {}: {}", error_ctx, e);
                Message::Toast(crate::app_message::ToastMessage::Push(
                    nokkvi_data::types::toast::Toast::new(
                        format!("Failed to {error_ctx}: {e}"),
                        nokkvi_data::types::toast::ToastLevel::Error,
                    ),
                ))
            }
        })
    }

    /// Load expansion children on the shell (album tracks, artist albums,
    /// genre albums, playlist tracks), mapping success through
    /// `into_loaded_msg` and failure through the shared session-expired
    /// check and error-toast tail. The four `Expand*` handler arms route
    /// through here so the Ok→`*Loaded` / Err→(`SessionExpired` | `error!`
    /// and toast) shape lives at one site.
    ///
    /// Per-view artwork/collage side tasks stay at the call sites (they differ
    /// per view and need `&mut self` before the closures capture).
    pub(crate) fn expand_load_children_task<F, Fut, C>(
        &self,
        load_fn: F,
        into_loaded_msg: impl FnOnce(C) -> Message + Send + 'static,
        error_ctx: &'static str,
    ) -> Task<Message>
    where
        F: FnOnce(nokkvi_data::backend::app_service::AppService) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<C, anyhow::Error>> + Send,
        C: Send + 'static,
    {
        self.shell_task(load_fn, move |result| match result {
            Ok(children) => into_loaded_msg(children),
            Err(e) => {
                if let Some(msg) = session_expired_message(&e) {
                    return msg;
                }
                error!(" Failed to {}: {}", error_ctx, e);
                Message::Toast(crate::app_message::ToastMessage::Push(
                    nokkvi_data::types::toast::Toast::new(
                        format!("Failed to {error_ctx}: {e}"),
                        nokkvi_data::types::toast::ToastLevel::Error,
                    ),
                ))
            }
        })
    }

    /// Append the expansion-children mini-artwork prefetch fan-out to a
    /// page-update task. Shared tail of the Artists and Genres handlers:
    /// returns `cmd_task` untouched when no children were newly loaded (or
    /// pre-login), otherwise batches the version-gated 80px fetches behind it.
    pub(crate) fn append_expansion_album_prefetch(
        &mut self,
        cmd_task: Task<Message>,
        album_ids: Vec<(String, Option<String>, String)>,
    ) -> Task<Message> {
        if album_ids.is_empty() {
            return cmd_task;
        }
        let Some(shell) = &self.app_service else {
            return cmd_task;
        };
        let gate = ArtworkGate::new(&self.artwork);
        let (queued, prefetch) =
            expansion_album_artwork_tasks(&gate, shell.albums().clone(), album_ids);
        drop(gate);
        self.claim_minis(queued);
        if prefetch.is_empty() {
            cmd_task
        } else {
            let mut tasks = vec![cmd_task];
            tasks.extend(prefetch);
            Task::batch(tasks)
        }
    }

    /// Execute an async action on the shell, showing a success toast and reloading
    /// the queue on success. Used for add-to-queue operations from expanded views.
    pub(crate) fn shell_fire_and_forget_task<F, Fut>(
        &self,
        action_fn: F,
        success_label: String,
        error_ctx: &'static str,
    ) -> Task<Message>
    where
        F: FnOnce(nokkvi_data::backend::app_service::AppService) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<()>> + Send,
    {
        self.shell_labeled_queue_task(action_fn, move |()| success_label, error_ctx)
    }

    /// [`Self::shell_fire_and_forget_task`] whose success toast is built from
    /// what the action returns (the batch adds answer how many songs they
    /// queued).
    pub(crate) fn shell_labeled_queue_task<F, Fut, T>(
        &self,
        action_fn: F,
        success_label: impl FnOnce(T) -> String + Send + 'static,
        error_ctx: &'static str,
    ) -> Task<Message>
    where
        F: FnOnce(nokkvi_data::backend::app_service::AppService) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<T>> + Send,
        T: Send + 'static,
    {
        self.shell_task(action_fn, move |result| {
            Self::labeled_queue_message(result, success_label, error_ctx)
        })
    }

    /// What [`Self::shell_labeled_queue_task`] answers: the success toast with
    /// a queue load after it, or the failure's.
    fn labeled_queue_message<T>(
        result: anyhow::Result<T>,
        success_label: impl FnOnce(T) -> String,
        error_ctx: &'static str,
    ) -> Message {
        match result {
            Ok(value) => {
                let success_label = success_label(value);
                info!(" {}", success_label);
                Message::Toast(crate::app_message::ToastMessage::PushThen(
                    nokkvi_data::types::toast::Toast::new(
                        success_label,
                        nokkvi_data::types::toast::ToastLevel::Success,
                    ),
                    Box::new(Message::LoadQueue),
                ))
            }
            Err(e) => {
                if let Some(msg) = session_expired_message(&e) {
                    return msg;
                }
                error!(" Failed to {}: {}", error_ctx, e);
                Message::Toast(crate::app_message::ToastMessage::Push(
                    nokkvi_data::types::toast::Toast::new(
                        format!("Failed to {error_ctx}: {e}"),
                        nokkvi_data::types::toast::ToastLevel::Error,
                    ),
                ))
            }
        }
    }

    /// The answer of songs dropped into the queue at `at` from another pane.
    pub(crate) fn queue_insert_message(
        result: anyhow::Result<usize>,
        at: usize,
        success_label: impl FnOnce(usize) -> String,
    ) -> Message {
        let nothing = !matches!(result, Ok(count) if count > 0);
        let answer = Self::labeled_queue_message(result, success_label, "insert into the queue");
        if nothing {
            Message::QueueLoader(crate::app_message::QueueLoaderMessage::DropBroughtNothing {
                at,
                then: Box::new(answer),
            })
        } else {
            answer
        }
    }

    /// Execute a radio API mutation, showing a success toast and reloading
    /// the station list on success. DRYs the create/edit/delete radio handlers.
    pub(crate) fn radio_mutation_task<F, Fut>(
        &self,
        api_fn: F,
        success_label: impl Into<String> + Send + 'static,
        error_ctx: &'static str,
    ) -> Task<Message>
    where
        F: FnOnce(nokkvi_data::services::api::radios::RadiosApiService) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<()>> + Send,
    {
        let success_label = success_label.into();
        self.shell_task(
            move |shell| async move {
                let service = shell.radios_api().await?;
                api_fn(service).await
            },
            move |result: Result<(), anyhow::Error>| match result {
                Ok(()) => Message::Toast(crate::app_message::ToastMessage::PushThen(
                    nokkvi_data::types::toast::Toast::new(
                        success_label,
                        nokkvi_data::types::toast::ToastLevel::Success,
                    ),
                    Box::new(Message::LoadRadioStations),
                )),
                Err(e) => {
                    if let Some(msg) = session_expired_message(&e) {
                        return msg;
                    }
                    tracing::error!(" Failed to {}: {e}", error_ctx);
                    Message::Toast(crate::app_message::ToastMessage::Push(
                        nokkvi_data::types::toast::Toast::new(
                            format!("Failed to {error_ctx}: {e}"),
                            nokkvi_data::types::toast::ToastLevel::Error,
                        ),
                    ))
                }
            },
        )
    }

    /// Run a library view's common action (`XAction::Common`): the same
    /// for Albums, Artists, Genres, Playlists and Songs, given the view's
    /// reload message and how it saves its sort.
    pub(crate) fn handle_common_view_action<F, Fut>(
        &self,
        common_action: views::CommonViewAction,
        reload_msg: Message,
        persist_name: &'static str,
        sort_mode: crate::widgets::view_header::SortMode,
        sort_ascending: bool,
        persist_fn: F,
    ) -> Task<Message>
    where
        F: FnOnce(
                nokkvi_data::backend::app_service::AppService,
                crate::widgets::view_header::SortMode,
                bool,
            ) -> Fut
            + Send
            + 'static
            + Clone,
        Fut: std::future::Future<Output = anyhow::Result<()>> + Send,
    {
        match common_action {
            views::CommonViewAction::SearchChanged => Task::done(reload_msg),
            views::CommonViewAction::SortModeChanged(new_sort_mode) => {
                let pf = persist_fn;
                self.persist_view_prefs(persist_name, new_sort_mode, sort_ascending, reload_msg, pf)
            }
            views::CommonViewAction::SortOrderChanged(ascending) => {
                let pf = persist_fn;
                self.persist_view_prefs(persist_name, sort_mode, ascending, reload_msg, pf)
            }
            views::CommonViewAction::RefreshViewData => {
                // Return the reload message to bust the cache and refetch from source
                Task::done(reload_msg)
            }
            views::CommonViewAction::CenterOnPlaying => Task::done(Message::Hotkey(
                crate::app_message::HotkeyMessage::CenterOnPlaying,
            )),
            views::CommonViewAction::NavigateAndFilter(view, filter) => {
                if self.jump_lands_in_browsing_pane(view) {
                    return Task::done(Message::Navigation(NavigationMessage::NavigateAndFilter {
                        view,
                        filter,
                        for_browsing_pane: true,
                    }));
                }
                Task::done(Message::Navigation(NavigationMessage::NavigateAndFilter {
                    view,
                    filter,
                    for_browsing_pane: false,
                }))
            }
            views::CommonViewAction::NavigateAndExpandAlbum(album_id) => {
                if self.jump_lands_in_browsing_pane(crate::View::Albums) {
                    return Task::done(Message::Navigation(NavigationMessage::Expand(
                        crate::state::PendingExpand::Album {
                            album_id,
                            for_browsing_pane: true,
                        },
                    )));
                }
                Task::done(Message::Navigation(NavigationMessage::Expand(
                    crate::state::PendingExpand::Album {
                        album_id,
                        for_browsing_pane: false,
                    },
                )))
            }
            views::CommonViewAction::NavigateAndExpandArtist(artist_id) => {
                if self.jump_lands_in_browsing_pane(crate::View::Artists) {
                    return Task::done(Message::Navigation(NavigationMessage::Expand(
                        crate::state::PendingExpand::Artist {
                            artist_id,
                            for_browsing_pane: true,
                        },
                    )));
                }
                Task::done(Message::Navigation(NavigationMessage::Expand(
                    crate::state::PendingExpand::Artist {
                        artist_id,
                        for_browsing_pane: false,
                    },
                )))
            }
            views::CommonViewAction::NavigateAndExpandGenre(genre_name) => {
                if self.jump_lands_in_browsing_pane(crate::View::Genres) {
                    return Task::done(Message::Navigation(NavigationMessage::Expand(
                        crate::state::PendingExpand::Genre {
                            genre_name,
                            for_browsing_pane: true,
                        },
                    )));
                }
                Task::done(Message::Navigation(NavigationMessage::Expand(
                    crate::state::PendingExpand::Genre {
                        genre_name,
                        for_browsing_pane: false,
                    },
                )))
            }
        }
    }

    /// Look up an item by id and return its rating, defaulting to 0 on miss.
    ///
    /// Used by every `SetRating` handler to read the item's current rating
    /// before dispatching the optimistic update + API call — the optimistic
    /// revert needs the prior value if the API errors. Defaulting to 0 on
    /// miss matches the original inline behavior (`.unwrap_or(0)`).
    ///
    /// Generic over `T` and the rating accessor closure so the same helper
    /// serves AlbumUIViewData, ArtistUIViewData, SongUIViewData,
    /// QueueSongUIViewData, etc. — the per-entity rating field name
    /// (`a.rating`, `s.rating`) stays at the call site.
    pub(crate) fn find_current_rating<T>(
        items: &[T],
        id: &str,
        get_id: impl Fn(&T) -> &str,
        get_rating: impl Fn(&T) -> Option<u32>,
    ) -> u32 {
        items
            .iter()
            .find(|item| get_id(item) == id)
            .and_then(get_rating)
            .unwrap_or(0)
    }

    /// Star or unstar an item via the Subsonic API.
    /// Optimistic local state updates should be done inline at the call site before calling this.
    /// On failure, emits a revert message to restore the original starred state.
    pub(crate) fn star_item_task(
        &mut self,
        id: String,
        kind: ItemKind,
        star: bool,
    ) -> Task<Message> {
        let revert_id = id.clone();
        debug!(
            " {} {} {}",
            if star { "Starring" } else { "Unstarring" },
            kind,
            id
        );
        let item_id = id.clone();
        let write = self.shell_task(
            move |shell| async move {
                let auth_vm = shell.auth().clone();
                let client = auth_vm
                    .get_client()
                    .await
                    .ok_or_else(|| anyhow::anyhow!("No API client available"))?;
                let (server_url, subsonic_credential) = auth_vm.server_config().await;
                if star {
                    nokkvi_data::services::api::star::star_item(
                        &client.http_client(),
                        &server_url,
                        &subsonic_credential,
                        &id,
                        kind.api_str(),
                    )
                    .await
                } else {
                    nokkvi_data::services::api::star::unstar_item(
                        &client.http_client(),
                        &server_url,
                        &subsonic_credential,
                        &id,
                        kind.api_str(),
                    )
                    .await
                }
            },
            move |result| Self::star_result_message(result, revert_id, kind, star),
        );
        self.counting_change(kind, &item_id, write)
    }

    /// Map a star / unstar call's outcome: a failure toasts the error and
    /// reverts the optimistic update (or expires the session), a success
    /// replays the event the server no longer echoes to nokkvi
    /// ([`LibraryChange::for_annotation`]).
    /// A song's confirmed love goes to `SongLoved` instead, which rates it
    /// five stars and replays the same event. A playlist's goes to
    /// `PlaylistAnnotated`, which reloads the list only under a sort the
    /// star or rating can reorder.
    ///
    /// [`LibraryChange::for_annotation`]: crate::services::navidrome_sse::LibraryChange::for_annotation
    pub(crate) fn star_result_message(
        result: anyhow::Result<()>,
        id: String,
        kind: ItemKind,
        star: bool,
    ) -> Message {
        match result {
            Ok(()) if star && kind == ItemKind::Song => {
                Message::Hotkey(HotkeyMessage::SongLoved(id))
            }
            Ok(()) if kind == ItemKind::Playlist => {
                Message::Hotkey(HotkeyMessage::PlaylistAnnotated(id))
            }
            Ok(()) => Message::LibraryChanged(
                crate::services::navidrome_sse::LibraryChange::for_annotation(kind, id),
            ),
            Err(e) => {
                if let Some(msg) = session_expired_message(&e) {
                    return msg;
                }
                // The API error already names the action ("Failed to star
                // song: HTTP 500 …").
                error!(" {} ({} {})", e, kind, id);
                // Say so (the optimistic "★ Starred" toast is already up),
                // then revert by emitting the original starred state.
                error_toast_then(e.to_string(), Self::starred_flag_message(id, kind, !star))
            }
        }
    }

    /// The message that sets an item's starred flag locally: the user's own
    /// change (the optimistic update), and the restore after the server
    /// refused it. It never rates; a song's love rates once the server has
    /// taken it (`star_result_message`).
    pub(crate) fn starred_flag_message(id: String, kind: ItemKind, starred: bool) -> Message {
        use HotkeyMessage::{
            AlbumStarredStatusUpdated, ArtistStarredStatusUpdated, PlaylistStarredStatusUpdated,
            SongStarredStatusUpdated,
        };
        Message::Hotkey(match kind {
            ItemKind::Album => AlbumStarredStatusUpdated(id, starred),
            ItemKind::Artist => ArtistStarredStatusUpdated(id, starred),
            ItemKind::Song => SongStarredStatusUpdated(id, starred),
            ItemKind::Playlist => PlaylistStarredStatusUpdated(id, starred),
        })
    }

    /// Toggle a star on any item, applying an optimistic UI update that reverts on API failure.
    pub(crate) fn toggle_star_with_revert_task(
        &mut self,
        id: String,
        kind: ItemKind,
        star: bool,
    ) -> Task<Message> {
        let optimistic_msg = Self::starred_flag_message(id.clone(), kind, star);
        Task::batch(vec![
            Task::done(optimistic_msg),
            self.star_item_task(id, kind, star),
        ])
    }

    /// Build the appropriate rating-updated message for a given item kind.
    /// Used to revert optimistic rating updates on API failure.
    pub(crate) fn rating_revert_message(id: String, kind: ItemKind, rating: u32) -> Message {
        use HotkeyMessage::{
            AlbumRatingUpdated, ArtistRatingUpdated, PlaylistRatingUpdated, SongRatingUpdated,
        };
        Message::Hotkey(match kind {
            ItemKind::Album => AlbumRatingUpdated(id, rating),
            ItemKind::Artist => ArtistRatingUpdated(id, rating),
            ItemKind::Song => SongRatingUpdated(id, rating),
            ItemKind::Playlist => PlaylistRatingUpdated(id, rating),
        })
    }

    /// Set an absolute rating on an item via the Subsonic API.
    /// Applies optimistic UI update immediately, reverts on failure.
    pub(crate) fn set_item_rating_task(
        &mut self,
        id: String,
        kind: ItemKind,
        new_rating: usize,
        current_rating: u32,
    ) -> Task<Message> {
        let new_rating_u32 = new_rating as u32;
        debug!(
            "⭐ Setting rating for {} {}: {} -> {}",
            kind, id, current_rating, new_rating
        );

        // Optimistic update
        let optimistic_msg = Self::rating_revert_message(id.clone(), kind, new_rating_u32);

        let revert_id = id.clone();
        let item_id = id.clone();

        let api_task = self.shell_task(
            move |shell| async move {
                let auth_vm = shell.auth().clone();
                let client = auth_vm
                    .get_client()
                    .await
                    .ok_or_else(|| anyhow::anyhow!("No API client available"))?;
                let (server_url, subsonic_credential) = auth_vm.server_config().await;

                nokkvi_data::services::api::rating::set_rating(
                    &client.http_client(),
                    &server_url,
                    &subsonic_credential,
                    &item_id,
                    new_rating as u32,
                )
                .await?;

                Ok::<_, anyhow::Error>(())
            },
            move |result| Self::rating_result_message(result, revert_id, kind, current_rating),
        );
        let api_task = self.counting_change(kind, &id, api_task);

        Task::batch(vec![Task::done(optimistic_msg), api_task])
    }

    /// Map a setRating call's outcome: a failure toasts the error and reverts
    /// to `current_rating` (or expires the session), a success replays the
    /// event the server no longer echoes to nokkvi, as
    /// [`Self::star_result_message`] does.
    pub(crate) fn rating_result_message(
        result: anyhow::Result<()>,
        id: String,
        kind: ItemKind,
        current_rating: u32,
    ) -> Message {
        match result {
            Ok(()) if kind == ItemKind::Playlist => {
                Message::Hotkey(HotkeyMessage::PlaylistAnnotated(id))
            }
            Ok(()) => Message::LibraryChanged(
                crate::services::navidrome_sse::LibraryChange::for_annotation(kind, id),
            ),
            Err(e) => {
                if let Some(msg) = session_expired_message(&e) {
                    return msg;
                }
                // The API error already names the action ("Failed to set
                // rating: HTTP 500 …").
                error!(" {} ({} {})", e, kind, id);
                // The optimistic "⭐ Rated" toast is already up, as for a star.
                error_toast_then(
                    e.to_string(),
                    Self::rating_revert_message(id, kind, current_rating),
                )
            }
        }
    }

    /// Resolve song IDs for an entity, fetch the playlists list, and open the dialog.
    ///
    /// This is the single-point-of-truth for the "resolve songs → fetch playlists → map result"
    /// pattern used by albums, artists, genres, and playlists `AddToPlaylist` handlers.
    ///
    /// `resolve_fn` should return the `Vec<String>` of song IDs for the entity.
    pub(crate) fn resolve_and_add_to_playlist<F, Fut>(
        &self,
        resolve_fn: F,
        quick_add: Option<crate::state::QuickAddTarget>,
        error_ctx: &'static str,
    ) -> Task<Message>
    where
        F: FnOnce(nokkvi_data::backend::app_service::AppService) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<Vec<String>>> + Send,
    {
        self.shell_task(
            move |shell| async move {
                let song_ids = resolve_fn(shell.clone()).await?;
                let playlists = shell.playlists_api().await?.load_all_playlists().await?;
                // PRE-filter triples: Quick Add must see smart rows (flagged)
                // to refuse a smart default playlist.
                let triples =
                    nokkvi_data::services::api::playlists::playlist_add_target_triples(&playlists);
                Ok((triples, song_ids))
            },
            move |result| Self::map_add_to_playlist_result(result, quick_add, error_ctx),
        )
    }

    /// The id and name of the playlist Quick Add adds to: the default one,
    /// while Quick Add is on. `None` leaves the row menus with Add to
    /// Playlist alone.
    fn quick_add_playlist(&self) -> Option<(&str, &str)> {
        let settings = &self.settings;
        let id = settings.default_playlist_id.as_deref()?;
        settings
            .quick_add_to_playlist
            .then_some((id, settings.default_playlist_name.as_str()))
    }

    /// [`Self::quick_add_playlist`], to take along with an add.
    pub(crate) fn quick_add_target(&self) -> Option<crate::state::QuickAddTarget> {
        self.quick_add_playlist()
            .map(|(id, name)| crate::state::QuickAddTarget {
                id: id.to_owned(),
                name: name.to_owned(),
            })
    }

    /// What the views' row menus are drawn from.
    pub(crate) fn row_menus(&self) -> crate::widgets::context_menu::RowMenus<'_> {
        crate::widgets::context_menu::RowMenus {
            open: self.open_menu.as_ref(),
            quick_add: self.quick_add_playlist().map(|(_, name)| name),
            play_log: self.shows_play_log(),
        }
    }

    /// Whether the server is known to keep a play log an app can read.
    pub(crate) fn shows_play_log(&self) -> bool {
        self.rules_editor.caps_state.caps().play_log
    }

    /// What the playing song's menus offer here.
    pub(crate) fn strip_offers(&self) -> crate::widgets::context_menu::StripOffers {
        crate::widgets::context_menu::StripOffers {
            folder: !self.settings.local_music_path.is_empty(),
            plays: self.shows_play_log(),
        }
    }

    /// Resolve a `BatchPayload` into song IDs and fetch the playlists, then
    /// add the songs to `quick_add`, or open the dialog without one.
    pub(crate) fn handle_add_batch_to_playlist(
        &self,
        batch: nokkvi_data::types::batch::BatchPayload,
        quick_add: Option<crate::state::QuickAddTarget>,
    ) -> Task<Message> {
        let len = batch.items.len();
        debug!(" Fetching playlists for batch of {} items", len);
        self.resolve_and_add_to_playlist(
            move |shell| async move {
                let songs = shell.resolve_batch(batch).await?;
                Ok(songs.into_iter().map(|s| s.id).collect())
            },
            quick_add,
            "resolve batch for playlist",
        )
    }

    /// Whether a play in `view`'s library page is redirected to an add: only
    /// while the split view is on screen, where the library pages sit in the
    /// browsing pane beside the queue (or a Tracks editor session). The panel
    /// itself survives a switch to another view, so `browsing_panel.is_some()`
    /// alone would turn Enter in a full library view into an add. With panes
    /// up a library view can be on screen in a pane of its own beside the
    /// split view, and plays as it does anywhere: only the panel's own tab
    /// adds.
    pub(crate) fn library_play_adds_to_queue(&self, view: crate::View) -> bool {
        self.split_view_active()
            && (!self.layout_active()
                || self
                    .browsing_panel
                    .as_ref()
                    .is_some_and(|panel| panel.active_view.view() == Some(view)))
    }

    /// Enqueue a batch (Shift+A, a row menu's Add to Queue), inserting at a
    /// drag-drop position when one is pending: the row route's add body
    /// ([`Self::add_or_insert_to_queue_task`]), whose toast counts songs.
    pub(crate) fn add_or_insert_batch_to_queue_task(
        &mut self,
        payload: nokkvi_data::types::batch::BatchPayload,
    ) -> Task<Message> {
        self.add_or_insert_to_queue_task(RowItems::batch(payload))
    }

    /// Map a batch dropped into the playlist editor, resolved into editor
    /// rows: splice them in at the drop slot `at`. A rejected session drops
    /// to login; any other failure is logged here.
    pub(crate) fn editor_batch_resolved_message(
        result: anyhow::Result<Vec<nokkvi_data::backend::queue::QueueSongUIViewData>>,
        at: usize,
    ) -> Message {
        match result {
            Ok(rows) => {
                Message::Editor(crate::app_message::EditorMessage::SongsInserted { rows, at })
            }
            Err(e) => session_expired_message(&e).unwrap_or_else(|| {
                error!(" Failed to resolve dragged batch for editor: {}", e);
                Message::NoOp
            }),
        }
    }

    /// Resolve the one-shot Shuffle Play directive for a plain activate
    /// (Enter / click), honoring the `enter_shuffle` setting. `force_shuffle`
    /// (Ctrl+Enter) forces shuffle ON, always UNANCHORED (Q4: explicit surfaces
    /// never pin a track). `anchored` only matters for the setting-driven path:
    /// a clicked expansion track pins itself at index 0 (AnchorFirst).
    pub(crate) fn activate_shuffle_directive(
        &self,
        force_shuffle: bool,
        anchored: bool,
    ) -> OneShotShuffle {
        if force_shuffle {
            OneShotShuffle::Full
        } else if self.settings.enter_shuffle {
            if anchored {
                OneShotShuffle::AnchorFirst
            } else {
                OneShotShuffle::Full
            }
        } else {
            OneShotShuffle::None
        }
    }

    /// Enter / Ctrl+Enter on a multi-selection in a library view (and on an
    /// artist's release-type section header, which stands for its albums):
    /// the row route ([`Self::activate_row_task`]) with the selection as
    /// the item, so it adds from the split view's library pane, appends and
    /// plays under Append & Play, and replaces the queue otherwise.
    pub(crate) fn play_selection_task(
        &mut self,
        view: crate::View,
        payload: nokkvi_data::types::batch::BatchPayload,
        force: bool,
    ) -> Task<Message> {
        let replace_with = payload.clone();
        self.activate_row_task(view, RowItems::batch(payload), force, move |app, _| {
            app.play_batch_task(replace_with, force)
        })
    }

    /// Replace the queue with a batch and navigate to the Queue view.
    ///
    /// Sibling of [`Self::add_or_insert_batch_to_queue_task`] for the
    /// queue-replacing batch shape: queue replacement + navigation, used by
    /// the row menus' Shuffle Play, a multi-selection's Enter and Harbour.
    /// The queue is being replaced, so the helper runs the play prologue
    /// itself ([`Self::guard_play_action`] +
    /// [`Self::enter_new_playback_context`]) and uses `shell_task` +
    /// `Navigation::SwitchView(Queue)` on success.
    ///
    /// The selection is the caller's to clear (it is per-view): a row
    /// menu's resolve already did, a multi-selection's Enter clears it in
    /// the root handler. Similar's Replace Queue with All Found plays
    /// through [`Self::play_batch_in_place_task`] instead.
    pub(crate) fn play_batch_task(
        &mut self,
        payload: nokkvi_data::types::batch::BatchPayload,
        force: bool,
    ) -> Task<Message> {
        // Multi-select / context-menu batches are always unanchored (no clicked
        // track to pin), so resolve the one-shot directive centrally here — all
        // five library views then share a single force→shuffle contract.
        let shuffle = self.activate_shuffle_directive(force, false);
        let len = payload.items.len();
        debug!(" Playing batch of {} items (shuffle={:?})", len, shuffle);
        self.queue_play_task(
            move |shell| async move { shell.play_batch(payload, shuffle).await },
            || Message::Navigation(NavigationMessage::QueueAfterPlay),
            "Failed to play batch".to_string(),
        )
    }

    /// A row menu's Play: the batch in its own order, whatever Enter's shuffle
    /// setting says.
    pub(crate) fn play_batch_in_order_task(
        &mut self,
        payload: nokkvi_data::types::batch::BatchPayload,
    ) -> Task<Message> {
        self.queue_play_task(
            move |shell| async move { shell.play_batch(payload, OneShotShuffle::None).await },
            || Message::Navigation(NavigationMessage::QueueAfterPlay),
            "Failed to play batch".to_string(),
        )
    }

    /// Replace the queue with a batch, unshuffled, without leaving the
    /// current view: a toast confirms it and the queue reloads. Similar uses
    /// this from the browsing panel, where the queue is already beside the
    /// results. Runs the same play prologue as [`Self::play_batch_task`].
    pub(crate) fn play_batch_in_place_task(
        &mut self,
        payload: nokkvi_data::types::batch::BatchPayload,
    ) -> Task<Message> {
        let len = payload.items.len();
        debug!(" Playing batch of {} items in place", len);
        self.queue_play_task(
            move |shell| async move { shell.play_batch(payload, OneShotShuffle::None).await },
            move || {
                let label = format!("Playing batch of {}", Noun::ITEM.count(len));
                info!(" {}", label);
                Message::Toast(crate::app_message::ToastMessage::PushThen(
                    nokkvi_data::types::toast::Toast::new(
                        label,
                        nokkvi_data::types::toast::ToastLevel::Success,
                    ),
                    Box::new(Message::LoadQueue),
                ))
            },
            "Failed to play batch".to_string(),
        )
    }

    /// Map a failed queue play to its error toast. `station_still_on`
    /// carries the play's attempt when the station it switched away from is
    /// still the engine's source; the toast is then followed by
    /// `QueuePlayFailedOnStation`, which hands radio mode back.
    pub(crate) fn queue_play_failure_message(
        e: &anyhow::Error,
        failure: &str,
        station_still_on: Option<u64>,
    ) -> Message {
        if let Some(msg) = session_expired_message(e) {
            return msg;
        }
        error!(" {failure}: {e}");
        let toast = nokkvi_data::types::toast::Toast::new(
            format!("{failure}: {e}"),
            nokkvi_data::types::toast::ToastLevel::Error,
        );
        match station_still_on {
            Some(attempt) => Message::Toast(crate::app_message::ToastMessage::PushThen(
                toast,
                Box::new(Message::Playback(
                    crate::app_message::PlaybackMessage::QueuePlayFailedOnStation { attempt },
                )),
            )),
            None => Message::Toast(crate::app_message::ToastMessage::Push(toast)),
        }
    }

    /// Fold context-menu seeds into the Trawl crate, deduped by identity.
    /// Toasts the count (the crate is edited blind from a menu — feedback
    /// matters); a fully-duplicate add gets an info toast instead.
    pub(crate) fn add_seeds_to_mix(
        &mut self,
        seeds: Vec<nokkvi_data::types::trawl::TrawlSeed>,
    ) -> Task<Message> {
        if seeds.is_empty() {
            return Task::none();
        }
        let mut added = 0usize;
        for seed in seeds {
            if self.trawl.mix.add(seed) {
                added += 1;
            }
        }
        if added == 0 {
            self.toast_info("Already in the mix");
        } else {
            self.toast_success(format!("Added {} to the mix", Noun::SEED.count(added)));
        }
        Task::none()
    }

    /// Fresh-fetch a song by id and open the Get Info modal with the full
    /// record. Shared by the queue's ShowInfo arm and the Tracks editor's
    /// GetInfo — both render from thin queue-row projections whose persisted
    /// `Song` structs may predate newer fields (tags, compilation, …), so
    /// the modal always re-reads the server.
    pub(crate) fn song_info_fetch_task(&self, song_id: String) -> Task<Message> {
        self.shell_task(
            move |shell| async move {
                let api = shell.songs_api().await?;
                let song = api.load_song_by_id(&song_id).await?;
                Ok(nokkvi_data::types::info_modal::InfoModalItem::from_song(
                    &song,
                ))
            },
            |result: Result<nokkvi_data::types::info_modal::InfoModalItem, anyhow::Error>| {
                match result {
                    Ok(item) => Message::InfoModal(
                        crate::widgets::info_modal::InfoModalMessage::Open(Box::new(item)),
                    ),
                    Err(e) => {
                        tracing::error!("Failed to load song info: {e}");
                        Message::Toast(crate::app_message::ToastMessage::Push(
                            nokkvi_data::types::toast::Toast::new(
                                format!("Failed to load song info: {e}"),
                                nokkvi_data::types::toast::ToastLevel::Error,
                            ),
                        ))
                    }
                }
            },
        )
    }

    /// Map the result of a combined "resolve songs + fetch playlists" async task
    /// into the appropriate `Message`.
    ///
    /// Eliminates the repeated complex `Result<(Vec<(String, String)>, Vec<String>), Error>`
    /// closure annotations across albums/artists/genres handlers.
    pub(crate) fn map_add_to_playlist_result(
        result: PlaylistSongResolveResult,
        quick_add: Option<crate::state::QuickAddTarget>,
        error_ctx: &str,
    ) -> Message {
        match result {
            Ok((playlists, song_ids)) => Message::PlaylistsFetchedForAddToPlaylist {
                playlists,
                song_ids,
                quick_add,
            },
            Err(e) => {
                if let Some(msg) = session_expired_message(&e) {
                    return msg;
                }
                tracing::error!("Failed to {error_ctx}: {e}");
                Message::Toast(crate::app_message::ToastMessage::Push(
                    nokkvi_data::types::toast::Toast::new(
                        format!("Failed to load data: {e}"),
                        nokkvi_data::types::toast::ToastLevel::Error,
                    ),
                ))
            }
        }
    }

    /// Handle a `TaskStatusChanged` notification from the centralized task
    /// manager — surface failures as toasts, log lifecycle transitions for
    /// forensics. `Running` traces, `Completed` / `Cancelled` debug, `Failed`
    /// toasts the user. Returns `Task::none()` (no follow-up Task).
    ///
    /// Extracted from the inline arm in `update/mod.rs` so the central
    /// dispatcher matches every other Message arm's one-line delegation
    /// shape.
    pub(crate) fn handle_task_status_changed(
        &mut self,
        handle: nokkvi_data::services::task_manager::TaskHandle,
        status: nokkvi_data::services::task_manager::TaskStatus,
    ) -> Task<Message> {
        use nokkvi_data::services::task_manager::TaskStatus;
        match status {
            TaskStatus::Running => {
                // Optional: update active progress list or show a toast
                tracing::trace!(" [TASK] {} is running", handle.name);
            }
            TaskStatus::Completed => {
                tracing::debug!(" [TASK] {} completed", handle.name);
            }
            TaskStatus::Failed(e) => {
                self.toast_error(format!("Task failed: {} - {}", handle.name, e));
            }
            TaskStatus::Cancelled => {
                tracing::debug!(" [TASK] {} cancelled", handle.name);
            }
        }
        Task::none()
    }

    /// Open the containing folder of a song file in the user's file manager.
    ///
    /// `relative_path` is the song's path as stored by Navidrome (relative to the
    /// music library root). The method prepends `self.settings.local_music_path`, resolves
    /// the parent directory, and opens it with `xdg-open`.
    pub(crate) fn handle_show_in_folder(&mut self, relative_path: String) -> Task<Message> {
        if self.settings.local_music_path.is_empty() {
            self.toast_warn(
                "Set a Local Music Path in Settings → Application to open files in your file manager.",
            );
            return Task::none();
        }

        let prefix = self.settings.local_music_path.trim_end_matches('/');
        let full_path = format!("{prefix}/{relative_path}");
        let file_path = std::path::Path::new(&full_path);

        // Open the parent directory so the file manager shows the folder
        let folder = file_path
            .parent()
            .unwrap_or(file_path)
            .to_string_lossy()
            .to_string();

        if !std::path::Path::new(&folder).exists() {
            self.toast_warn(format!(
                "Path not found: {folder}\nCheck your Local Music Path in Settings."
            ));
        } else if let Err(e) = spawn_desktop_open(&folder) {
            tracing::warn!("Failed to open folder '{}': {}", folder, e);
            self.toast_warn(format!("Could not open file manager: {e}"));
        }

        Task::none()
    }

    /// Fetch a representative song path for an album and open its containing folder.
    ///
    /// Albums don't carry file paths directly — this fetches the first song
    /// to obtain a path, then dispatches `Message::ShowInFolder`. Used by
    /// albums, artists, and info modal handlers.
    pub(crate) fn show_album_in_folder_task(&self, album_id: String) -> Task<Message> {
        self.shell_task(
            move |shell| async move {
                let songs = shell.albums().load_album_songs(&album_id).await?;
                songs
                    .first()
                    .map(|s| s.path.clone())
                    .ok_or_else(|| anyhow::anyhow!("Album has no songs"))
            },
            |result: Result<String, anyhow::Error>| match result {
                Ok(path) => Message::ShowInFolder(path),
                Err(e) => {
                    tracing::error!("Failed to load album path: {e}");
                    Message::Toast(crate::app_message::ToastMessage::Push(
                        nokkvi_data::types::toast::Toast::new(
                            format!("Failed to open folder: {e}"),
                            nokkvi_data::types::toast::ToastLevel::Error,
                        ),
                    ))
                }
            },
        )
    }

    // ── Strip context menu helpers ──────────────────────────────────────

    /// Whether the currently playing track is starred.
    /// Used to render the star/unstar label in the strip context menu.
    pub(crate) fn is_current_track_starred(&self) -> bool {
        self.playing()
            .song()
            .and_then(|song| self.queue_row(song))
            .is_some_and(|row| row.starred)
    }

    /// Toggle star on the currently playing track via the strip context menu.
    /// Uses the existing `star_item_task` pattern with optimistic update.
    pub(crate) fn handle_toggle_star_for_playing_track(&mut self) -> Task<Message> {
        let Some(song_id) = self.playing().song_id().map(str::to_owned) else {
            self.toast_warn("No track is currently playing");
            return Task::none();
        };

        let is_starred = self.is_current_track_starred();
        let new_starred = !is_starred;
        let name = self.playback.title.clone();

        // Optimistic update
        let optimistic_msg =
            Self::starred_flag_message(song_id.clone(), ItemKind::Song, new_starred);

        // API call
        let api_task = self.star_item_task(song_id, ItemKind::Song, new_starred);

        // Toast
        let toast_label = if new_starred {
            format!("♥ Loved: {name}")
        } else {
            format!("Unloved: {name}")
        };
        let toast_msg = Message::Toast(crate::app_message::ToastMessage::Push(
            nokkvi_data::types::toast::Toast::new(
                toast_label,
                nokkvi_data::types::toast::ToastLevel::Success,
            ),
        ));

        Task::batch(vec![
            Task::done(optimistic_msg),
            api_task,
            Task::done(toast_msg),
        ])
    }

    /// The Now Playing card's stars: rate `song_id` (the song the card drew,
    /// carried in the message) with `star` pressed, by the lists' rule
    /// ([`Self::card_rating_change`]), through `set_item_rating_task`
    /// (optimistic, reverted with the error toast on a refusal). While the
    /// song still plays nothing is toasted or notified: the stars fill under
    /// the pointer, as in a list. A press that lands after the song changed
    /// (in the message's flight, or in the stars' grace after the change,
    /// which sends the song before) rates the song it was aimed at all the
    /// same, and names it in a toast, so nothing lands silently.
    pub(crate) fn handle_rate_from_card(&mut self, song_id: String, star: u8) -> Task<Message> {
        let Some(change) = self.card_rating_change(&song_id, star) else {
            debug!("⭐ Card: star {star} on {song_id} rates nothing");
            return Task::none();
        };
        if !change.plays {
            self.toast_success(format!("⭐ Rated {}: {}/5", change.name, change.new));
        }
        self.set_item_rating_task(song_id, ItemKind::Song, change.new as usize, change.current)
    }

    /// What a press on star `star` of the card that drew `song_id` does: the
    /// rating read from the playing row where that song still plays (the
    /// song can be queued twice), else from any queue row or library song
    /// holding it, else 0 (no list holds it any more); star 0 does nothing.
    pub(crate) fn card_rating_change(&self, song_id: &str, star: u8) -> Option<CardRatingChange> {
        if star == 0 {
            return None;
        }
        let playing = self.playing().song().filter(|song| song.song_id == song_id);
        let queued = playing
            .and_then(|song| self.queue_row(song))
            .or_else(|| {
                self.library
                    .queue_songs
                    .iter()
                    .find(|row| row.id == song_id)
            })
            .map(|row| (row.rating, row.title.as_str()));
        let held = queued.or_else(|| {
            self.library
                .songs
                .iter()
                .find(|song| song.id == song_id)
                .map(|song| (song.rating, song.title.as_str()))
        });
        let (rating, name) = held.unwrap_or((None, "the song"));
        let current = rating.unwrap_or(0).min(5);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a toggle of two star counts, each at most 5"
        )]
        let new = nokkvi_data::utils::formatters::compute_rating_toggle(
            current as usize,
            usize::from(star.min(5)),
        ) as u32;
        Some(CardRatingChange {
            current,
            new,
            plays: playing.is_some(),
            name: name.to_owned(),
        })
    }

    /// Fetch a song's file path from the API and dispatch `ShowInFolder`.
    /// Shared by queue ShowInFolder and strip context menu ShowInFolder.
    pub(crate) fn show_song_in_folder_task(&self, song_id: String) -> Task<Message> {
        self.shell_task(
            move |shell| async move {
                let api = shell.songs_api().await?;
                let song = api.load_song_by_id(&song_id).await?;
                Ok(song.path)
            },
            |result: Result<String, anyhow::Error>| match result {
                Ok(path) => Message::ShowInFolder(path),
                Err(e) => {
                    tracing::error!("Failed to load song path: {e}");
                    Message::Toast(crate::app_message::ToastMessage::Push(
                        nokkvi_data::types::toast::Toast::new(
                            format!("Failed to load song path: {e}"),
                            nokkvi_data::types::toast::ToastLevel::Error,
                        ),
                    ))
                }
            },
        )
    }

    /// Open Find Similar tab for the currently playing track.
    pub(crate) fn handle_find_similar_for_playing_track(&mut self) -> Task<Message> {
        match self.find_similar_for_playing() {
            Ok(ask) => Task::done(Message::Find(ask)),
            Err(why) => {
                self.toast_warn(why);
                Task::none()
            }
        }
    }

    /// What Find Similar asks for the playing track, or why it asks nothing.
    /// A station has no song to seed it (the queue song behind it is not
    /// playing).
    pub(crate) fn find_similar_for_playing(&self) -> Result<FindMessage, &'static str> {
        match self.playing() {
            Playing::Song(song) => Ok(FindMessage::Similar {
                id: song.song_id.to_owned(),
                seed_name: self.playing_text().title.to_owned(),
            }),
            Playing::Station(_) => Err("Find Similar is not available during radio playback"),
            Playing::Nothing => Err("No track is currently playing"),
        }
    }

    /// Open Top Songs tab for the currently playing track's artist.
    pub(crate) fn handle_find_top_songs_for_playing_track(&mut self) -> Task<Message> {
        match self.top_songs_for_playing() {
            Ok(ask) => Task::done(Message::Find(ask)),
            Err(why) => {
                self.toast_warn(why);
                Task::none()
            }
        }
    }

    /// What Top Songs asks for the playing track's artist, or why it asks
    /// nothing.
    /// The artist is the one the player bar shows ([`Self::playing_text`]):
    /// a station's is its stream's ICY artist, which names no library
    /// artist, so it goes by name; a queue song's row carries the id the
    /// server can look up unambiguously.
    pub(crate) fn top_songs_for_playing(&self) -> Result<FindMessage, &'static str> {
        let artist = self.playing_text().artist;
        if artist.is_empty() {
            return Err("No artist metadata for currently playing track");
        }
        let artist_id = self
            .playing()
            .song()
            .and_then(|song| self.queue_row(song))
            .map(|row| row.artist_id.clone());
        Ok(FindMessage::TopSongs {
            artist_name: artist.to_owned(),
            artist_id,
        })
    }

    /// Open the currently playing track's folder in the file manager.
    /// The strip's Show Plays: the playing queue song's.
    pub(crate) fn show_plays_for_playing_track(&mut self) -> Task<Message> {
        let Some(song_id) = self.playing().song_id().map(str::to_owned) else {
            self.toast_warn("No track is currently playing");
            return Task::none();
        };
        let title = self.playing_text().title.to_owned();
        self.show_plays_of(crate::views::row_menu::PlaysOf::song(song_id, title))
    }

    pub(crate) fn handle_show_in_folder_for_playing_track(&mut self) -> Task<Message> {
        let Some(song_id) = self.playing().song_id().map(str::to_owned) else {
            self.toast_warn("No track is currently playing");
            return Task::none();
        };
        self.show_song_in_folder_task(song_id)
    }

    // -----------------------------------------------------------------
    // Strip navigation helpers (shared by StripClicked + StripContextAction)
    // -----------------------------------------------------------------

    /// Navigate to a view from the metadata strip.
    /// When `center_on_playing` is true (context menu), also scroll the
    /// target view to the currently playing track.
    pub(crate) fn strip_navigate(&mut self, view: View, center_on_playing: bool) -> Task<Message> {
        // Already up over the panes, it stays: the switch would take it for its
        // tab pressed again and close it, under the second press of a double
        // click.
        let switch = if self.main_view_zoomed() && view == self.current_view {
            self.exit_theater()
        } else {
            self.handle_switch_view(view)
        };
        if center_on_playing {
            // The view just opened, whichever pane has the keyboard.
            let center = self.center_on_playing_in(Some(self.current_view));
            Task::batch([switch, center])
        } else {
            switch
        }
    }

    /// Copy "Artist — Title" to clipboard and show a toast.
    pub(crate) fn strip_copy_track_info(&mut self) -> Task<Message> {
        let info = self.copy_track_info_text();
        self.toast_info("Copied to clipboard");
        iced::clipboard::write(info).map(|_| Message::NoOp)
    }

    /// What Copy Track Info puts on the clipboard: what the player bar shows
    /// ([`Self::playing_text`], a station's stream track or its name).
    pub(crate) fn copy_track_info_text(&self) -> String {
        self.playing_text().line()
    }

    // -----------------------------------------------------------------
    // Session teardown (logout, session-expired and account switch share this)
    // -----------------------------------------------------------------

    /// Tear down all session-bound state and return the engine-stop Task.
    ///
    /// `handle_settings_logout` (user-initiated), `handle_session_expired`
    /// (401 from API) and an account switch (`update/accounts.rs`) all end
    /// the active Navidrome session and must leave `Nokkvi` in an identical
    /// post-teardown shape before re-arriving at the Login screen. This
    /// helper is the single source of truth for that shape; [`SessionEnd`]
    /// names the one thing that differs, what becomes of the session's
    /// saved tokens.
    ///
    /// What happens to each field is recorded once, in the exhaustive
    /// `Nokkvi` pattern at the top of the body: adding a field fails to
    /// compile there until it is sorted into "reset" or "kept". A group
    /// that keeps part of itself (a carried-forward stale-drop counter, a
    /// preference) owns a `reset_for_session()` naming what goes.
    ///
    /// The async Task returned must be awaited by the caller (returned
    /// from the handler) so PipeWire streams, the decode loop, and the
    /// render thread are torn down cleanly — preventing orphaned audio
    /// after logout. The launch's `StateStorage` handle stays on
    /// `self.cached_storage` for the next session (redb's exclusive lock
    /// would block a second open: see CLAUDE.md "One open handle on
    /// app.redb per run"); the session's own view of it is retired.
    ///
    /// Caller-specific concerns (toast, log prefix) stay at the call
    /// site; this helper logs a single `debug!` line summarizing the
    /// reset for forensic traces.
    pub(crate) fn reset_session_state(&mut self, end: SessionEnd) -> Task<Message> {
        // Every `Nokkvi` field, sorted by what logout does to it. Exhaustive
        // on purpose: a new field fails to compile here until it is placed
        // in one list (and, when session-bound, reset below). Binds nothing.
        let crate::Nokkvi {
            // ---- Reset below: tied to the server session ----
            app_service: _,
            stored_session: _,
            should_auto_login: _,
            session_user_id: _,
            screen: _,
            server_version: _,
            server_player_override: _,
            open_subsonic_extensions: _,
            // Password, error and in-progress flag; URL and username stay.
            login_page: _,
            // Capability gate; preview generation carried; columns stay.
            rules_editor: _,
            // Progressive-load counter carried (shared with a running chain).
            library: _,
            artwork: _,
            similar_songs: _,
            // Carried, like every stale-drop counter.
            similar_songs_generation: _,
            session_generation: _,
            // Cache and in-flight set; session generation carried.
            artist_info: _,
            // Cache, in-flight set and the id wait; generation carried.
            artist_recs: _,
            // Cache and in-flight set; session generation carried.
            album_info: _,
            // Shelves + search; both generations carried.
            harbour: _,
            // Crate + modal; search generation carried.
            trawl: _,
            // Play attempt carried + station record; the track display stays
            // (see `PlaybackState`).
            playback: _,
            // In-flight and queued seek; epoch carried.
            seek: _,
            // In memory only; the persisted context returns with the queue.
            active_playlist_info: _,
            strip_quad_album_ids: _,
            queue_current: _,
            playlist_editor: _,
            pending_expand: _,
            list_loading: _,
            roulette: _,
            theater: _,
            // Its holds and motion; the next session's bar starts hidden.
            lifted_bar: _,
            card_hold: _,
            // Renderer, picker and cover; the preset library stays.
            milkdrop: _,
            dynamic_accent: _,
            // Envelopes on screen and the job in flight (a scan is stopped).
            waveform: _,
            // The fill in flight, the retry gate, the pending resume and the
            // ran-out count, which the backend restarts at 0 with each login.
            autoplay: _,
            // The playing song's rows and the fetch for them (its answer is
            // dropped with the session).
            track_info: _,
            // The account's own plays; its load's counter carried.
            history: _,
            // What those add up to, and the way back to it.
            stats: _,
            stats_return: _,
            recap: _,
            marks: _,
            // The play heard now is this account's.
            play_recorder: _,
            // The root modals, through `ActiveModal::STACK`.
            text_input_dialog: _,
            info_modal: _,
            about_modal: _,
            eq_modal: _,
            default_playlist_picker: _,
            similar_artists_modal: _,
            open_menu: _,
            menu_handed_over: _,
            menu_from_more: _,
            nav_focus: _,
            nav_press_held: _,
            tab_drag_took_escape: _,
            browsing_panel: _,
            pane_focus: _,
            // The panes stay (an interface preference); the editor closes.
            layout: _,
            cross_pane_drag: _,
            start_view_applied: _,
            suppress_next_auto_center: _,
            pending_mode_commits: _,
            // Running and waiting playlist adds; ticket counter carried.
            playlist_appends: _,
            // Dropped so its FFT thread joins now.
            visualizer: _,
            // The gapless prep latch; the engine it latched for is stopped.
            engine: _,
            // What plays is this session's, and its cover's file goes with it.
            song_notifier: _,
            // The account in use; the saved list stays (it is not one
            // server's).
            accounts: _,
            // ---- Kept: independent of the server ----
            // The view pages keep sort, search, scroll and columns. Cleared:
            // expanded rows, multi-selections, toolbar reveal locks,
            // stranded drags and the queue's playlist-strip expansion.
            albums_page: _,
            artists_page: _,
            genres_page: _,
            playlists_page: _,
            queue_page: _,
            songs_page: _,
            radios_page: _,
            history_page: _,
            settings_page: _,
            similar_page: _,
            harbour_page: _,
            stats_page: _,
            // Set (not cleared) in phase 1 to the live redb handle, which
            // re-login must reuse (exclusive lock).
            cached_storage: _,
            told_config_notice: _,
            current_view: _,
            pre_settings_view: _,
            editor_return_view: _,
            settings: _,
            hotkey_config: _,
            modes: _,
            sfx_engine: _,
            window: _,
            player_bar_layout: _,
            nav_line_form: _,
            visualizer_config: _,
            boat: _,
            harbour_scene: _,
            idle: _,
            mpris_connection: _,
            notification_connection: _,
            tray_connection: _,
            tray_window_hidden: _,
            main_window_id: _,
            // The worker ends (and clears the activity) via `stop()` below.
            discord: _,
            // Turning itself off here would report the next song.
            private_mode: _,
            // ---- Kept: they follow the now-playing track, which the next
            // session's first update replaces ----
            active_playback: _,
            // Song changes are detected against its id, so the lyrics and
            // the reminder latch below must stay with it.
            scrobble: _,
            lyrics: _,
            last_reminded_song_id: _,
            last_mpris_position_us: _,
            mpris_track: _,
            radio_scrobble: _,
            // ---- Kept: the session-expired toast must outlive this reset ----
            toast: _,
        } = self;
        self.discord.stop();

        // Theater Mode never survives to the Login screen (logout or session
        // expiry); its layout must not greet the next login.
        let exit_theater = self.exit_theater();
        self.lifted_bar = crate::state::LiftedBarState::default();
        self.card_hold = crate::state::CardHold::default();
        // The MilkDrop renderer and cover belong to the session; drop them.
        self.milkdrop_release();
        self.milkdrop_clear_cover();
        // The cover accent belongs to the session too: the Login screen and
        // the next server start on the theme's own accent.
        self.dynamic_accent_reset();
        // The waveform on screen and any scan belong to the session.
        self.waveform.reset();
        // Autoplay's fill, retries, pending resume and ran-out count belong to
        // the session (its fill result is dropped with the session).
        self.autoplay = crate::state::AutoplayState::default();
        self.track_info = crate::state::TrackInfoState::default();
        self.history.reset_for_session();
        self.stats.reset_for_session();
        self.stats_return = None;
        self.recap.close();
        self.marks = crate::state::Marks::default();
        self.end_recorded_plays();
        self.play_recorder = crate::state::PlayRecorder::default();
        self.song_notifier = crate::state::SongNotifier::default();
        // Phase 1: cache the storage handle for re-login, then build a single
        // async teardown Task that — in this strict order — (1) stops the audio
        // engine, (2) drains the TaskManager so every tracked persistence /
        // credential write either finishes its synchronous redb commit or
        // outlives the budget, and only THEN (3) clears the redb session. Sequencing
        // clear_session AFTER the awaited drain gives the happens-before edge a
        // straggler queue/credential writer would otherwise race past (N3/N14):
        // an in-flight credential or queue-save task can no longer
        // re-materialize a stale or non-empty blob after the clear. A switch
        // (`SessionEnd::Parked`) parks the session at that same point instead.
        // Either way only THIS session's owner is written: its own late
        // writers are owner-checked too (`nokkvi_data::accounts`), so one
        // that outlives the drain lands in this account's parked session or
        // nowhere, never in the session that comes next.
        // Last (4), the session's storage handle is retired, which covers what
        // the drain cannot reach: an iced task still holding this backend.
        // Mirrors AppService::request_shutdown's engine-first, drain-second
        // shape and shares its `TASK_DRAIN_BUDGET`.
        let stop_task = if let Some(ref shell) = self.app_service {
            // Keep a handle on the database before `self.app_service = None`
            // drops the shell, when the launch left none (redb's lock would
            // refuse a second open). A view of its own: the session's handle
            // is retired at the end of the teardown.
            if self.cached_storage.is_none() {
                self.cached_storage = Some(shell.storage().session_view());
            }

            let task_manager = shell.task_manager();
            let engine = shell.audio_engine();
            let storage = shell.storage().clone();
            let auth = shell.auth().clone();
            let queue = shell.queue().clone();
            let play_record = shell.play_record().clone();
            // Whatever starts the next session waits for this teardown
            // (`AccountsState::teardown_finished`). The sender lives exactly
            // as long as the teardown's future.
            let (teardown_done, teardown_finished) = futures::channel::oneshot::channel::<()>();
            self.accounts.teardown = Some(futures::FutureExt::shared(teardown_finished));
            // A live rules-session draft gets a best-effort DELETE ahead of
            // the engine stop. On explicit logout auth is still valid; on
            // the 401 path this fails harmlessly and the next login's
            // orphan sweep (own-pid arm) covers it.
            let draft_cleanup = self
                .rules_session()
                .and_then(|s| s.draft.as_ref().map(|d| d.id.clone()))
                .map(|id| (id, shell.clone()));
            Task::perform(
                async move {
                    // Dropped when this future ends, which releases the waiters.
                    let _teardown_done = teardown_done;
                    // Save the queue before anything that can wait (the
                    // draft's DELETE, the engine stop behind a hard load's
                    // probe): a quit meanwhile ends the process with this
                    // future, and the app service is already gone, so quit
                    // saves nothing itself. The play that was on goes with
                    // it.
                    play_record.flush_or_log().await;
                    queue.flush().await;
                    if let Some((draft_id, shell)) = draft_cleanup {
                        if let Ok(api) = shell.playlists_api().await
                            && let Err(e) = api.delete_playlist(&draft_id).await
                        {
                            debug!(
                                " [SESSION-RESET] draft {draft_id} not deleted (the next login's sweep retries): {e:#}"
                            );
                        }
                        debug!(" [SESSION-RESET] draft cleanup attempted");
                    }
                    // (1) Stop the engine first (kills PipeWire streams, the
                    // decode loop, and the render thread). Lock, stop, drop the
                    // guard BEFORE the drain — never hold the engine lock across
                    // shutdown_all.
                    {
                        let mut guard = engine.lock().await;
                        guard.stop().await;
                    }
                    tracing::debug!(" [SESSION-RESET] Audio engine stopped");

                    // (2) Drain tracked tasks within the shared shutdown
                    // budget; past it, stragglers are no longer waited for.
                    let clean = task_manager
                        .shutdown_all(nokkvi_data::services::task_manager::TASK_DRAIN_BUDGET)
                        .await;
                    tracing::debug!(" [SESSION-RESET] task manager drained ({clean} clean)");

                    // (3) Now that no tracked credential/persistence writer can
                    // run after this point, settle the session's saved tokens
                    // last so this write wins: cleared for a logout or an
                    // expiry, parked for a switch (with the tokens the session
                    // holds in memory, the freshest).
                    let owner = nokkvi_data::credentials::SessionOwner {
                        server_url: auth.get_server_url().await,
                        username: auth.username().await,
                    };
                    let settled = match end {
                        SessionEnd::Ended => nokkvi_data::accounts::end_session(&storage, &owner),
                        SessionEnd::Parked => nokkvi_data::accounts::park_session(
                            &storage,
                            &owner,
                            &auth.get_token().await,
                            &auth.get_subsonic_credential().await,
                        ),
                    };
                    if let Err(e) = settled {
                        tracing::warn!(" [SESSION-RESET] Failed to settle the saved session: {e}");
                    }
                    let accounts = nokkvi_data::accounts::load(&storage);
                    // (4) The queue's writer flushed as the drain cancelled
                    // it; save what a task marked after that too, while this
                    // session's storage still takes writes.
                    queue.flush().await;
                    // (5) Nothing this session left running may save from here
                    // on: an iced task still holding its backend (a queue add
                    // waiting on the server, a settings write) would otherwise
                    // put this account's queue or settings under the next
                    // account's keys.
                    storage.retire();
                    accounts
                },
                // The list as the teardown left it: this account's row now
                // says whether it still has a session.
                |accounts| match accounts {
                    Ok(list) => {
                        Message::Accounts(crate::app_message::AccountsMessage::Loaded(list))
                    }
                    Err(e) => {
                        tracing::warn!(
                            " [SESSION-RESET] Could not re-read the saved accounts: {e:#}"
                        );
                        Message::NoOp
                    }
                },
            )
        } else {
            Task::none()
        };

        // Phase 2: reset every session-bound field (sorted in the pattern at
        // the top). Stale-drop counters are carried forward, never zeroed:
        // iced Tasks outlive logout, and a restarted counter would re-mint a
        // value an in-flight pre-logout task captured.
        //
        // Session identity
        self.app_service = None;
        self.accounts.active = None;
        self.stored_session = None;
        self.should_auto_login = false;
        self.session_user_id.clear();
        self.screen = crate::Screen::Login;
        self.login_page.reset_for_session();
        self.server_version = None;
        self.server_player_override = None;
        self.open_subsonic_extensions = None;
        self.rules_editor.reset_for_session();

        // Server data keyed on the old server's ids
        self.library.reset_for_session();
        // The next queue numbers its rows from 0 again.
        self.queue_page.order_before_sort = None;
        self.queue_page.follow_hold = None;
        self.queue_page.dropped_at = None;
        // Artwork caches are session-bound: server-A's cover bytes must not be
        // served for server-B's album IDs if the IDs happen to overlap after
        // re-login. Default rebuilds the LRUs at their declared capacities.
        self.artwork = crate::state::ArtworkState::default();
        self.similar_songs = None;
        self.similar_songs_generation = self.similar_songs_generation.carried_forward();
        self.session_generation = self.session_generation.carried_forward();
        self.artist_info.reset_for_session();
        self.artist_recs.reset_for_session();
        self.album_info.reset_for_session();
        self.harbour.reset_for_session();
        // A mix being built ends with the session: its answer is dropped, so
        // nothing else would take the sticky toast down.
        self.toast
            .dismiss_key(crate::update::instant_mix::BUILDING_TOAST_KEY);
        self.trawl.reset_for_session();
        self.drop_active_playlist_context();
        self.queue_current = crate::state::QueueCurrent::default();
        self.playlist_editor = None;
        self.pending_expand = crate::state::PendingExpandState::default();
        self.list_loading = crate::state::ListLoading::default();
        self.playlist_appends.reset_for_session();
        self.roulette = None;
        self.playback.reset_for_session();
        // The engine stop below reaches MPRIS and the tray only through the
        // tick (`push_mpris_state`), which stands down without a shell, so a
        // session that ends while playing would leave both saying Playing
        // until the next login. Mirror the stop once, here.
        if let Some(ref conn) = self.mpris_connection {
            conn.set_playback_status(self.playback.transport().mpris());
        }
        let title =
            crate::update::playback::tray_title(&self.playback.title, &self.playback.artist);
        self.tell_tray(|tray| tray.set_playing_state(false, title));
        // The scrobble latches gate one submission per track. A submission in
        // flight at logout never gets its result (the root drops it with the
        // session, `Message::SessionScoped`), so release them here: the same
        // track, resumed after re-login, would otherwise never scrobble. The
        // track identity stays (kept list above).
        self.scrobble.submission_in_flight = false;
        // The entry is on the server this session is leaving, and a timer
        // still armed would announce the song to the next one.
        self.scrobble.now_playing_song = None;
        self.scrobble.now_playing_timer_id += 1;
        self.radio_scrobble.release_in_flight();

        // Transient UI work tied to the prior session — including any
        // modals the user might have had open at logout. Without this
        // reset, logging in to a different server briefly shows the
        // prior server's overlay before the user dismisses it (the visible
        // field bytes are still wired to the previous session's data
        // shapes). Discarded, not closed: see `discard_modal`.
        for modal in crate::update::modals::ActiveModal::STACK {
            self.discard_modal(modal);
        }
        self.open_menu = None;
        self.nav_focus = None;
        self.nav_press_held = false;
        self.tab_drag_took_escape = false;
        self.browsing_panel = None;
        // With the panel gone, focus goes back to the queue pane, as at every
        // other place the panel closes.
        self.pane_focus = crate::state::PaneFocus::Queue;
        self.layout.editing = false;
        self.cross_pane_drag = crate::state::CrossPaneDragUi::default();
        // A sort dropdown / hover lock set at logout or session-expiry would
        // otherwise survive into the next session: the pick_list / header
        // mouse_area unmount on the Login-screen swap, so their on_close /
        // on_exit can't fire to clear the flag.
        self.clear_all_toolbar_reveal_locks();
        self.clear_stranded_within_list_drag();
        // The pages' expansions and selections point into the library buffers
        // reset above: an expanded row's children came from the old server,
        // and a kept selection would name whatever rows reload at those
        // indices (Enter would play them).
        self.albums_page.expansion.clear();
        self.artists_page.expansion.clear();
        self.genres_page.expansion.clear();
        self.playlists_page.expansion.clear();
        // The next server answers for itself (`ServerVersionFetched`).
        self.playlists_page.annotations = false;
        for common in self.all_slot_list_commons_mut() {
            common.clear_selection_for_refresh();
        }
        self.start_view_applied = false;
        self.suppress_next_auto_center = false;
        self.pending_mode_commits = 0;
        // Drop any outstanding / queued seek. The dispatched task isn't
        // cancelled by logout, so the epoch bump is what stops its late
        // `SeekApplied` writing a dead session's position onto the clock.
        self.seek.reset_for_session();

        // Drop the visualizer so its background FFT thread joins now,
        // not at next login's `self.visualizer = Some(new)` overwrite.
        // Without explicit cleanup the worker keeps spinning between
        // logout and re-login (or forever, if the user never re-logs).
        // Drop joins the thread within one `TICK_INTERVAL` (~16.67 ms).
        self.visualizer = None;
        self.engine = crate::state::EngineState::default();

        // Drop the static SSE connection registration: the session's open
        // event stream ends within a second (the slot's generation moved),
        // and the loop stops reconnecting to the prior server. Without the
        // first half an account switch left the old account's stream feeding
        // its events to the new session, whose own stream was never opened.
        crate::services::navidrome_sse::clear();

        // Drop the per-process MPRIS art cache (the
        // ~/.cache/nokkvi/mpris-art-<pid>-*.jpg files, placeholder included,
        // plus the in-memory keys). Without this, server-B's MPRIS metadata
        // would emit a file:// URL whose contents are still server-A's bytes
        // from before logout, until the next track change forces a rewrite.
        let mpris_art_clear_task =
            Task::perform(crate::services::mpris_art_writer::clear(), |_| {
                Message::NoOp
            });

        tracing::debug!(" [SESSION-RESET] cleared session-bound state");

        // Re-focus the first login field now that we're back on the login
        // screen (the window already exists, so this lands on the next frame).
        let focus_task = Task::done(Message::Login(crate::views::LoginMessage::FocusFirstField));

        Task::batch([exit_theater, stop_task, mpris_art_clear_task, focus_task])
    }
}

/// What becomes of a session's saved tokens when
/// [`Nokkvi::reset_session_state`] tears it down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionEnd {
    /// A logout, or a session the server stopped taking: the tokens are
    /// cleared (this account's only). The account stays on the saved list
    /// and needs its password next time.
    Ended,
    /// A switch to another account: the tokens are parked, so switching back
    /// needs no password while the session is still good. The API key stays
    /// on the server.
    Parked,
}

/// Desktop opener binary name (`open` on macOS, `xdg-open` on Linux and
/// other platforms).
pub(crate) fn opener_command() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "open"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "xdg-open"
    }
}

/// The command that opens `target` (a URL or local path) on the desktop, or
/// `None` in a test build: a handler test that activates a link or opens a
/// folder must not start a browser or a file manager on the desktop running
/// `cargo test`.
fn desktop_opener(target: &str) -> Option<std::process::Command> {
    if cfg!(test) {
        return None;
    }
    let mut command = std::process::Command::new(opener_command());
    command.arg(target);
    Some(command)
}

/// Spawn the desktop opener (`open` on macOS, `xdg-open` elsewhere) for
/// `target` (a URL or local path). A test build opens nothing
/// ([`desktop_opener`]).
pub(crate) fn spawn_desktop_open(target: &str) -> std::io::Result<()> {
    match desktop_opener(target) {
        Some(command) => spawn_reaped(command).map(|_| ()),
        None => Ok(()),
    }
}

/// Start `command`, wait for it on a thread of its own, and return its
/// process id. An opener exits as soon as it has handed its target over, and
/// a child nobody waits for stays in the process table, defunct, until nokkvi
/// quits: one per link or folder opened.
fn spawn_reaped(mut command: std::process::Command) -> std::io::Result<u32> {
    let mut child = command.spawn()?;
    let pid = child.id();
    let waiter = std::thread::Builder::new()
        .name("opener-wait".into())
        .spawn(move || {
            if let Err(e) = child.wait() {
                tracing::debug!("Waiting for the desktop opener (pid {pid}) failed: {e}");
            }
        });
    if let Err(e) = waiter {
        // The opener still runs; only its exit goes uncollected.
        tracing::debug!("No thread to wait for the desktop opener (pid {pid}): {e}");
    }
    Ok(pid)
}

/// Hand `url` to the desktop's opener (`open` on macOS, `xdg-open` elsewhere).
/// A failure is logged, not toasted: the link was the user's own click, and
/// the log names the URL.
pub(crate) fn open_external_url(url: &str) {
    if let Err(e) = spawn_desktop_open(url) {
        tracing::warn!("Failed to open URL '{url}': {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::{desktop_opener, opener_command};

    #[test]
    fn a_test_build_opens_nothing_on_the_desktop() {
        for target in ["https://example.com", "/tmp"] {
            assert!(desktop_opener(target).is_none(), "{target}");
        }
    }

    /// An opener exits as soon as it has handed its target over. Nobody
    /// waited for it, so each link or folder opened left a defunct process
    /// behind until nokkvi quit. (A zombie keeps its `/proc` entry.)
    #[test]
    #[cfg(target_os = "linux")]
    fn a_spawned_opener_is_collected_once_it_exits() {
        let pid = super::spawn_reaped(std::process::Command::new("true")).expect("`true` starts");
        let entry = std::path::PathBuf::from(format!("/proc/{pid}"));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while entry.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            !entry.exists(),
            "the opener's exit was never collected: pid {pid} is still in the process table"
        );
    }

    #[test]
    fn opener_command_matches_target_os() {
        #[cfg(target_os = "macos")]
        assert_eq!(opener_command(), "open");

        #[cfg(not(target_os = "macos"))]
        assert_eq!(opener_command(), "xdg-open");
    }
}
