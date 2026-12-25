//! Playlist data loading and component message handlers

use std::collections::HashSet;

use iced::Task;
use nokkvi_data::{
    backend::playlists::PlaylistUIViewData,
    types::{ItemKind, batch::BatchItem, library_lists::LibraryList},
};
use tracing::{debug, error, info};

use super::{
    components::{
        ArtworkGate, RowItems, children_on_show, session_expired_message, song_cover_entry,
        song_cover_tasks,
    },
    list_target::{ListTarget, tree_items},
};
use crate::{
    Nokkvi, View,
    app_message::{
        ArtworkMessage, CollageTarget, Message, NavigationMessage, PlaylistMutation,
        SplitViewMessage,
    },
    state::{AppendPlan, DuplicatePolicy, PendingAppend, plan_append},
    update::PlaylistsTarget,
    views::{self, PlaylistsAction, PlaylistsMessage},
    widgets::{
        SlotListPageState,
        list_layout::{ListItem, ListShape, RowKind},
    },
};

/// What an add to a playlist did.
enum AppendOutcome {
    /// `added` songs were written; `skipped` of the batch were already there
    /// (only under `DuplicatePolicy::Skip`).
    Added { added: usize, skipped: usize },
    /// Some were there (`present`, each id once): nothing was written, the
    /// user is asked.
    Conflict {
        song_ids: Vec<String>,
        present: Vec<String>,
    },
}

impl ListTarget for PlaylistsTarget {
    const VIEW: Option<View> = Some(View::Playlists);

    fn common(app: &Nokkvi) -> Option<&SlotListPageState> {
        Some(&app.playlists_page.common)
    }

    fn common_mut(app: &mut Nokkvi) -> Option<&mut SlotListPageState> {
        Some(&mut app.playlists_page.common)
    }

    fn shape(app: &Nokkvi) -> Option<ListShape> {
        app.list_shape(LibraryList::Playlists, false)
    }

    fn revision(app: &Nokkvi) -> (u64, u64) {
        (
            app.library.playlists.generation(),
            app.playlists_page.expansion.children.revision(),
        )
    }

    fn items(app: &Nokkvi) -> Vec<ListItem<'_>> {
        tree_items(
            &app.library.playlists,
            &app.playlists_page.expansion,
            |playlist| &playlist.id,
            |playlist| ListItem {
                seconds: playlist.duration as u32,
                songs: playlist.song_count,
                ..ListItem::default()
            },
            |song| {
                let row = ListItem {
                    kind: RowKind::Nested,
                    seconds: song.duration,
                    plays: song.play_count.unwrap_or(0),
                    ..ListItem::default()
                };
                (&song.id, row)
            },
        )
    }

    fn on_show(app: &mut Nokkvi) -> Task<Message> {
        let playlists = &app.library.playlists;
        let page = &app.playlists_page;
        let cursor = page
            .common
            .get_center_item_index(page.expansion.flattened_len(playlists))
            .and_then(|row| {
                page.expansion
                    .owning_parent_index(row, playlists, |p| &p.id)
            });
        cursor.map_or_else(Task::none, |playlist| {
            app.load_playlist_viewport_artwork(playlist)
        })
    }
}

impl Nokkvi {
    /// Add `song_ids` to a playlist: the one path every add takes (quick-add
    /// to the default playlist, the picker dialog's Add, and both buttons of
    /// the add-conflict confirm), under a `DuplicatePolicy`.
    ///
    /// `Ask` and `Skip` load the target's track ids first (one Subsonic
    /// `getPlaylist`, read status-checked; there is no ids-only endpoint) and
    /// decide through `plan_append`: `Ask` writes everything when none of the
    /// batch is there and otherwise writes nothing and opens the confirm
    /// (`PlaylistAppendConflict`); `Skip` writes only the songs not there at
    /// add time; `AddAll` writes everything unread. A write ends in
    /// `PlaylistMutated(Appended)`. Only songs already in the target count;
    /// repeats inside the batch are the user's selection. A failure toasts
    /// `Failed to {error_ctx}: …`, and a 401 routes to the session-expired
    /// path.
    ///
    /// One add per playlist runs at a time (`playlist_appends`): two checks
    /// in flight together would both pass and add the song twice. An add to
    /// a busy playlist waits and runs once the one before it finishes, so
    /// its check sees that add. Every outcome comes back wrapped in
    /// `PlaylistAppendFinished`, which frees the playlist.
    pub(crate) fn append_songs_to_playlist_task(
        &mut self,
        playlist_id: String,
        playlist_name: String,
        song_ids: Vec<String>,
        policy: DuplicatePolicy,
        error_ctx: &'static str,
    ) -> Task<Message> {
        // Adds start only inside a session (the Home screen). A late playlist
        // fetch that lands after logout would otherwise mark the playlist
        // busy with an add `shell_task` never sends, so no finish would ever
        // free it.
        if self.screen != crate::Screen::Home {
            debug!(" Add to playlist {playlist_id} dropped: no session");
            return Task::none();
        }
        let add = PendingAppend {
            playlist_name,
            song_ids,
            policy,
            error_ctx,
        };
        let Some(ticket) = self.playlist_appends.start(&playlist_id, add.clone()) else {
            debug!(" Add to playlist {playlist_id} waits for the add already running on it");
            return Task::none();
        };
        let PendingAppend {
            playlist_name,
            song_ids,
            policy,
            error_ctx,
        } = add;
        let target = playlist_id.clone();
        self.shell_task(
            move |shell| async move {
                let service = shell.playlists_api().await?;
                // Status-checked: a failed read must not pass as "none there".
                let existing = if policy.checks() {
                    service.playlist_song_ids(&target).await?
                } else {
                    HashSet::new()
                };
                match plan_append(&song_ids, &existing, policy) {
                    AppendPlan::Write { to_add, skipped } => {
                        if !to_add.is_empty() {
                            service.add_songs_to_playlist(&target, &to_add).await?;
                        }
                        Ok(AppendOutcome::Added {
                            added: to_add.len(),
                            skipped,
                        })
                    }
                    AppendPlan::Ask { present } => {
                        Ok(AppendOutcome::Conflict { song_ids, present })
                    }
                }
            },
            move |result: anyhow::Result<AppendOutcome>| {
                let then = match result {
                    Ok(AppendOutcome::Added { added, skipped }) => {
                        Message::PlaylistMutated(PlaylistMutation::Appended {
                            name: playlist_name,
                            id: playlist_id.clone(),
                            added,
                            skipped,
                        })
                    }
                    Ok(AppendOutcome::Conflict { song_ids, present }) => {
                        Message::PlaylistAppendConflict {
                            playlist_id: playlist_id.clone(),
                            playlist_name,
                            song_ids,
                            present,
                        }
                    }
                    Err(e) => session_expired_message(&e).unwrap_or_else(|| {
                        error!(" Failed to {error_ctx}: {e}");
                        Message::Toast(crate::app_message::ToastMessage::Push(
                            nokkvi_data::types::toast::Toast::new(
                                format!("Failed to {error_ctx}: {e}"),
                                nokkvi_data::types::toast::ToastLevel::Error,
                            ),
                        ))
                    }),
                };
                Message::PlaylistAppendFinished {
                    playlist_id,
                    ticket,
                    then: Box::new(then),
                }
            },
        )
    }

    /// An add to `playlist_id` finished: free the playlist, handle the add's
    /// outcome (`then`), then start the next add waiting on that playlist.
    ///
    /// The outcome goes first so an expired session tears down (and drops
    /// the waiting adds with it) before anything else is sent to the server.
    pub(crate) fn handle_playlist_append_finished(
        &mut self,
        playlist_id: &str,
        ticket: u64,
        then: Message,
    ) -> Task<Message> {
        let next = self.playlist_appends.finish(playlist_id, ticket);
        let outcome = self.update(then);
        let next_task = match next {
            // The session that queued it ended while this add ran.
            Some(_) if self.screen != crate::Screen::Home => Task::none(),
            Some(next) => self.append_songs_to_playlist_task(
                playlist_id.to_string(),
                next.playlist_name,
                next.song_ids,
                next.policy,
                next.error_ctx,
            ),
            None => Task::none(),
        };
        Task::batch([outcome, next_task])
    }

    /// Load the list the user asked for (first visit, sort, search,
    /// refresh): it lands at the top.
    pub(crate) fn handle_load_playlists(&mut self) -> Task<Message> {
        self.load_playlists(false)
    }

    /// Reload the list behind the user's back (the server announced a
    /// playlist change, or confirmed nokkvi's own star or rating): the
    /// viewport and the highlight stay on their row.
    pub(crate) fn reload_playlists_in_background(&mut self) -> Task<Message> {
        self.load_playlists(true)
    }

    /// Load the list again after an edit of one of its playlists: a list stays
    /// on its rows, the slots start again at the top.
    pub(crate) fn reload_playlists_after_edit(&mut self) -> Task<Message> {
        self.load_playlists(self.loads_as_list::<PlaylistsTarget>())
    }

    fn load_playlists(&mut self, background: bool) -> Task<Message> {
        debug!(" Loading playlists (background: {background})...");
        let view_str = views::PlaylistsPage::sort_mode_to_api_string(
            self.playlists_page.common.current_sort_mode,
        );
        let sort_ascending = self.playlists_page.common.sort_ascending;
        let search_query_clone = self.playlists_page.common.search_query.clone();

        // Mark buffer as loading to prevent duplicate fetches. A background
        // reload keeps the rows on screen meanwhile; a load the user asked
        // for covers them with "Loading...".
        if background {
            self.library.playlists.set_loading_quiet();
        } else {
            self.library.playlists.set_loading(true);
        }
        // This load replaces the list: a newer one outranks it when it lands.
        let replace = Some(self.library.playlists.begin_replace());

        self.shell_task(
            move |shell| async move {
                let service = match shell.playlists_api().await {
                    Ok(s) => s,
                    Err(e) => return (Err(format!("{e:#}")), 0),
                };

                let sort_order_str = if sort_ascending { "ASC" } else { "DESC" };
                let library_ids = shell.active_library_ids_vec();
                match service
                    .load_playlists_with_libraries(
                        view_str,
                        sort_order_str,
                        if search_query_clone.is_empty() {
                            None
                        } else {
                            Some(search_query_clone.as_str())
                        },
                        &library_ids,
                    )
                    .await
                {
                    Ok((playlists, total_count)) => {
                        let ui_playlists: Vec<PlaylistUIViewData> = playlists
                            .into_iter()
                            .map(PlaylistUIViewData::from)
                            .collect();
                        (Ok(ui_playlists), total_count as usize)
                    }
                    Err(e) => (Err(format!("{e:#}")), 0),
                }
            },
            move |(result, total_count)| {
                Message::PlaylistsLoader(crate::app_message::PlaylistsLoaderMessage::Loaded(
                    result,
                    total_count,
                    replace,
                    background,
                ))
            },
        )
    }

    pub(crate) fn handle_playlists_loaded(
        &mut self,
        result: Result<Vec<PlaylistUIViewData>, String>,
        total_count: usize,
        replace: Option<nokkvi_data::types::paged_buffer::ReplaceTicket>,
        background: bool,
    ) -> Task<Message> {
        let task = self.handle_loaded_with::<PlaylistsTarget>(
            result,
            total_count,
            background,
            None,
            replace,
        );
        self.playlists_page.expansion.close_if_gone(
            &self.library.playlists,
            |p| &p.id,
            &mut self.playlists_page.common,
        );
        // The restored banner context can be stale (persisted at last play);
        // re-sync it against the freshly loaded metadata so count / duration /
        // updated-date / visibility always reflect the server.
        self.resync_active_playlist_context();
        // The row says whether the active playlist has an uploaded cover; the
        // viewport prefetch only covers the rows on screen.
        Task::batch([task, self.prefetch_active_playlist_custom_cover()])
    }

    /// The songs under an open playlist whose covers its list wants now: those
    /// on show, where Songs' list has a thumbnail.
    pub(crate) fn playlist_songs_on_show(
        &self,
    ) -> Vec<&nokkvi_data::backend::songs::SongUIViewData> {
        if !self.child_song_ticks().cover {
            return Vec::new();
        }
        let page = &self.playlists_page;
        let playlists = &self.library.playlists;
        children_on_show(&page.common.slot_list, &page.expansion, playlists, |p| {
            &p.id
        })
        .collect()
    }

    /// Load the artwork of the playlist rows on screen: the full collage
    /// for the playlist at `center_index` (an index into the playlist
    /// buffer, the row the artwork panel shows), a mini for every other
    /// visible row, plus their quad tiles and custom covers, and the covers of
    /// the open playlist's songs on show ([`Self::playlist_songs_on_show`]).
    pub(crate) fn load_playlist_viewport_artwork(&mut self, center_index: usize) -> Task<Message> {
        use crate::services::collage_artwork::{self, CollageArtworkContext};

        let Some(shell) = &self.app_service else {
            return Task::none();
        };
        let total = self.library.playlists.len();
        if total == 0 {
            return Task::none();
        }
        let albums_vm = shell.albums().clone();

        // Centered playlist gets the full collage fetch (mini +
        // 9 tiles for the right-side panel); every other visible
        // slot only renders a mini in its slot row.
        let center_id = self
            .library
            .playlists
            .get(center_index)
            .map(|p| p.id.clone());

        let ctx = CollageArtworkContext {
            slot_list: &self.playlists_page.common.slot_list,
            pending_ids: &self.artwork.playlist.pending,
            memory_artwork: &self.artwork.playlist.mini.snapshot,
            memory_collage: &self.artwork.playlist.collage.snapshot,
        };

        let (pending_inserts, mut tasks) = collage_artwork::load_visible_artwork(
            &self.library.playlists,
            &ctx,
            shell.auth().clone(),
            center_id.as_deref(),
            |a, b, c, d| {
                Message::Artwork(ArtworkMessage::LoadCollage(
                    CollageTarget::Playlist,
                    a,
                    b,
                    c,
                    d,
                ))
            },
            |a, b, c, d| {
                Message::Artwork(ArtworkMessage::LoadCollageMini(
                    CollageTarget::Playlist,
                    a,
                    b,
                    c,
                    d,
                ))
            },
        );

        for id in pending_inserts {
            self.artwork.playlist.pending.insert(id);
        }

        // Row 2×2 quads source their tiles from the shared 80px
        // album_art cache — warm the viewport's tile ids in the
        // same pass (dedup-gated, so warm viewports add nothing).
        tasks.extend(self.quad_prefetch_tasks(CollageTarget::Playlist));

        // Custom (user-uploaded) covers: warm the viewport's
        // minis, plus the centered playlist's large panel image
        // (the handler gates on the live uploaded_image field,
        // so this is a no-op for collage playlists).
        tasks.push(self.prefetch_playlist_custom_art_tasks());
        if let Some(id) = center_id {
            tasks.push(Task::done(Message::Artwork(
                ArtworkMessage::LoadPlaylistCustomLarge(id),
            )));
        }

        let songs = self.playlist_songs_on_show();
        if !songs.is_empty() {
            let mode = self.settings.track_artwork;
            let (queued, covers) =
                song_cover_tasks(songs, &ArtworkGate::new(&self.artwork), albums_vm, |song| {
                    song_cover_entry(song, &song.updated_at, mode)
                });
            self.claim_minis(queued);
            tasks.extend(covers);
        }

        Task::batch(tasks)
    }

    /// Refresh `active_playlist_info` from the freshly loaded playlists list.
    ///
    /// Restore seeds the banner context from persisted settings; once the
    /// authoritative playlists metadata loads, upgrade the context to it (and
    /// re-persist) so a server-side edit between sessions is reflected. No-ops
    /// when no playlist is active or the active one isn't in the loaded page.
    pub(crate) fn resync_active_playlist_context(&mut self) {
        let Some(active_id) = self.active_playlist_info.as_ref().map(|ctx| ctx.id.clone()) else {
            return;
        };
        if let Some(playlist) = self.library.playlists.iter().find(|p| p.id == active_id) {
            let fresh = crate::state::ActivePlaylistContext::from_playlist(playlist);
            if self.active_playlist_info.as_ref() != Some(&fresh) {
                self.active_playlist_info = Some(fresh);
                self.persist_active_playlist_info();
            }
        }
    }

    pub(crate) fn handle_playlists(&mut self, msg: views::PlaylistsMessage) -> Task<Message> {
        if let Some(task) = crate::update::dispatch_view_chrome(self, &msg, View::Playlists) {
            return task;
        }
        if let views::PlaylistsMessage::List(pick) = msg {
            return self.handle_list_menu(pick);
        }
        let (cmd, action) =
            self.playlists_page
                .update(msg, self.library.playlists.len(), &self.library.playlists);

        match action {
            views::PlaylistsAction::Common(common) => {
                return self.handle_common_view_action(
                    common,
                    Message::LoadPlaylists,
                    "persist_playlists_prefs",
                    self.playlists_page.common.current_sort_mode,
                    self.playlists_page.common.sort_ascending,
                    |shell, vt, asc| async move { shell.settings().set_playlists_prefs(vt, asc).await },
                );
            }
            views::PlaylistsAction::PlayPlaylist(playlist_id, force) => {
                let name = self
                    .library
                    .playlists
                    .iter()
                    .find(|p| p.id == playlist_id)
                    .map_or_else(|| "playlist".to_string(), |p| p.name.clone());
                let items = RowItems::row(BatchItem::Playlist(playlist_id.clone()), name);
                return self.activate_row_task(View::Playlists, items, force, move |app, _| {
                    // The queue header's "Playing From" context is set after
                    // the prologue (which clears it) and before the play.
                    let header_id = playlist_id.clone();
                    app.queue_play_task_with(
                        move |app| {
                            app.active_playlist_info = app
                                .library
                                .playlists
                                .iter()
                                .find(|p| p.id == header_id)
                                .map(crate::state::ActivePlaylistContext::from_playlist);
                            app.persist_active_playlist_info();
                            app.activate_shuffle_directive(force, false)
                        },
                        move |shell, shuffle| async move {
                            shell.play_playlist(&playlist_id, shuffle).await
                        },
                        || Message::Navigation(NavigationMessage::QueueAfterPlay),
                        "Failed to play playlist".into(),
                    )
                });
            }
            views::PlaylistsAction::PlaySelection(payload, force) => {
                self.playlists_page
                    .common
                    .slot_list
                    .clear_selection_indices_only();
                return self.play_selection_task(View::Playlists, payload, force);
            }
            views::PlaylistsAction::Row(action) => return self.handle_row_action(action),
            views::PlaylistsAction::ExpandPlaylist(playlist_id) => {
                // Load tracks for the playlist and send them back to the view
                let id = playlist_id.clone();
                return self.expand_load_children_task(
                    move |shell| async move {
                        let playlists_service = shell.playlists_api().await?;
                        // Playlist-level attrs (OpenSubsonic readonly) are a
                        // play-flow signal, not an expansion one — drop them.
                        let (songs, _attrs) = playlists_service.load_playlist_songs(&id).await?;
                        Ok(songs)
                    },
                    move |songs: Vec<nokkvi_data::types::song::Song>| {
                        let tracks: Vec<nokkvi_data::backend::songs::SongUIViewData> =
                            songs.into_iter().map(Into::into).collect();
                        Message::Playlists(PlaylistsMessage::TracksLoaded(playlist_id, tracks))
                    },
                    "load playlist tracks",
                );
            }
            views::PlaylistsAction::PlayPlaylistFromTrack(playlist_id, track_idx, force) => {
                // The item is the track itself: Append & Play adds that one
                // track, Play All plays its playlist from it.
                let Some(track) = self.playlists_page.expansion.children.get(track_idx) else {
                    return Task::none();
                };
                let items = RowItems::row(
                    BatchItem::Song(Box::new(track.clone().into())),
                    track.title.clone(),
                );
                return self.activate_row_task(View::Playlists, items, force, move |app, _| {
                    // The queue header's "Playing From" context is set after
                    // the prologue (which clears it) and before the play, as
                    // for the album sibling (`AlbumsAction::PlayAlbumFromTrack`).
                    let header_id = playlist_id.clone();
                    app.queue_play_task_with(
                        move |app| {
                            app.active_playlist_info = app
                                .library
                                .playlists
                                .iter()
                                .find(|p| p.id == header_id)
                                .map(crate::state::ActivePlaylistContext::from_playlist);
                            app.persist_active_playlist_info();
                            app.activate_shuffle_directive(force, true)
                        },
                        move |shell, shuffle| async move {
                            shell
                                .play_playlist_from_track(&playlist_id, track_idx, shuffle)
                                .await
                        },
                        || Message::Navigation(NavigationMessage::QueueAfterPlay),
                        "Failed to play playlist from track".into(),
                    )
                });
            }

            views::PlaylistsAction::LoadArtwork(playlist_index_str) => {
                if let Ok(center_index) = playlist_index_str.parse::<usize>() {
                    return self.load_playlist_viewport_artwork(center_index);
                }
            }
            PlaylistsAction::ToggleStar(item_id, kind, star) => {
                return self.toggle_star_with_revert_task(item_id, kind, star);
            }
            PlaylistsAction::SetRating(item_id, kind, new_rating) => {
                let current = if kind == ItemKind::Song {
                    let songs = &self.playlists_page.expansion.children;
                    Self::find_current_rating(songs, &item_id, |s| &s.id, |s| s.rating)
                } else {
                    let playlists = &self.library.playlists;
                    Self::find_current_rating(playlists, &item_id, |p| &p.id, |p| p.rating)
                };
                return self.set_item_rating_task(item_id, kind, new_rating, current);
            }
            PlaylistsAction::RemoveTrackFromPlaylist {
                playlist_id,
                song_id,
                position,
            } => {
                // Defensively built (the silent-no-op class): (i) verify-read
                // confirms the song at the 1-based position, narrowing the
                // reorder TOCTOU window; (ii) single-id DELETE — a stale
                // position 404s server-side instead of deleting silently;
                // (iii) the echoed-id check inside remove_playlist_track_at
                // treats a no-op 200 as failure; (iv) the settle handler
                // refreshes unconditionally, bounding any residual race.
                let pid = playlist_id.clone();
                return self.shell_task(
                    move |shell| async move {
                        let service = shell.playlists_api().await?;
                        let (songs, _attrs) = service.load_playlist_songs(&playlist_id).await?;
                        let at = songs.get(position.saturating_sub(1) as usize);
                        if at.map(|s| s.id.as_str()) != Some(song_id.as_str()) {
                            return Ok(false); // playlist changed under us
                        }
                        match service
                            .remove_playlist_track_at(&playlist_id, position)
                            .await
                        {
                            Ok(()) => Ok(true),
                            // A 404 is the stale-position lane (the server's
                            // len(ids)==1 ErrNotFound branch), not a hard
                            // failure — same "changed" recovery.
                            Err(e) if format!("{e:#}").contains("status 404") => Ok(false),
                            Err(e) => Err(e),
                        }
                    },
                    move |result: Result<bool, anyhow::Error>| match result {
                        Ok(removed) => Message::Playlists(PlaylistsMessage::TrackRemovalSettled {
                            playlist_id: pid,
                            removed,
                        }),
                        Err(e) => {
                            if let Some(msg) =
                                crate::update::components::session_expired_message(&e)
                            {
                                return msg;
                            }
                            tracing::error!("Failed to remove track from playlist: {e:#}");
                            Message::Toast(crate::app_message::ToastMessage::Push(
                                nokkvi_data::types::toast::Toast::new(
                                    format!("Failed to remove track: {e}"),
                                    nokkvi_data::types::toast::ToastLevel::Error,
                                ),
                            ))
                        }
                    },
                );
            }
            PlaylistsAction::TrackRemovalSettled {
                playlist_id,
                removed,
            } => {
                if removed {
                    self.toast_success("Removed from playlist");
                } else {
                    self.toast_warn("Playlist changed — refresh and retry");
                }
                // Unconditional refresh: reload the list (counts) and re-pull
                // the expansion children so the rows reflect server truth.
                let id = playlist_id.clone();
                let refetch = self.expand_load_children_task(
                    move |shell| async move {
                        let playlists_service = shell.playlists_api().await?;
                        let (songs, _attrs) = playlists_service.load_playlist_songs(&id).await?;
                        Ok(songs)
                    },
                    move |songs: Vec<nokkvi_data::types::song::Song>| {
                        let tracks: Vec<nokkvi_data::backend::songs::SongUIViewData> =
                            songs.into_iter().map(Into::into).collect();
                        Message::Playlists(PlaylistsMessage::TracksLoaded(playlist_id, tracks))
                    },
                    "reload playlist tracks",
                );
                return Task::batch([self.reload_playlists_after_edit(), refetch]);
            }
            PlaylistsAction::EditRules(playlist_id) => {
                return self.handle_enter_rules_mode(crate::app_message::RulesEntryTarget::Edit {
                    playlist_id,
                });
            }
            PlaylistsAction::NewSmartPlaylist => {
                return self.handle_enter_rules_mode(crate::app_message::RulesEntryTarget::Create);
            }
            PlaylistsAction::ImportNsp => {
                return self.handle_import_nsp();
            }
            PlaylistsAction::RetryCapsFetch => {
                // Re-attempt the post-auth version fetch (the dimmed entry's
                // whole purpose). Failure keeps FetchFailed → retry stays. A
                // `shell_task`, so an answer landing after logout cannot set
                // the next session's server version.
                return self.shell_task(
                    |shell| async move { shell.auth().fetch_server_version().await.ok() },
                    Message::ServerVersionFetched,
                );
            }
            PlaylistsAction::DeletePlaylist(playlist_id) => {
                let row = self.library.playlists.iter().find(|p| p.id == playlist_id);
                let name = row.map_or_else(|| "playlist".to_string(), |p| p.name.clone());
                // File-backed honesty (verified against the server's scan
                // import: a deleted row leaves nothing for the path lookup
                // to find, so the file re-imports UNCONDITIONALLY — no
                // client-side action can prevent it while the file exists).
                let file_backed = row.is_some_and(|p| p.is_file_backed);
                self.text_input_dialog
                    .open_delete_confirmation(playlist_id, name, file_backed);
            }
            PlaylistsAction::RenamePlaylist(playlist_id) => {
                let row = self.library.playlists.iter().find(|p| p.id == playlist_id);
                let current_name = row.map_or_else(String::new, |p| p.name.clone());
                // File-backed truth (verified against the server's scan
                // re-sync, which PRESERVES the API-set name of a
                // path-matched playlist): an in-app rename IS durable. The
                // true residual is that a still-synced file's RULES keep
                // overwriting rule edits on every scan — stated as a dimmed
                // note, never a false resurrection warning. (The Detach
                // offer lands with M4's ServerCaps — the sync PUT is a
                // 0.62+ capability.)
                let synced_file = row.is_some_and(|p| p.is_file_backed && p.sync);
                self.text_input_dialog.open(
                    "Rename Playlist",
                    current_name,
                    "Playlist name...",
                    crate::widgets::text_input_dialog::TextInputDialogAction::RenamePlaylist(
                        playlist_id,
                    ),
                );
                if synced_file {
                    self.text_input_dialog.set_note(
                        "Renaming here won't rename the server-side file — and that \
                         file's rules keep overwriting rule edits on every scan.",
                    );
                }
            }
            PlaylistsAction::EditPlaylist(
                playlist_id,
                playlist_name,
                playlist_comment,
                playlist_public,
            ) => {
                // Smart gate (D4): the Tracks editor's saves would 403 —
                // smart rows route into the RULES session instead (owned;
                // the enter handler owns the ownership refusal).
                if self
                    .library
                    .playlists
                    .iter()
                    .any(|p| p.id == playlist_id && p.is_smart)
                {
                    return self.handle_enter_rules_mode(
                        crate::app_message::RulesEntryTarget::Edit { playlist_id },
                    );
                }
                return Task::done(Message::SplitView(SplitViewMessage::EnterEditMode {
                    playlist_id,
                    playlist_name,
                    playlist_comment,
                    playlist_public,
                }));
            }
            PlaylistsAction::SetCustomArtwork(playlist_id, playlist_name) => {
                return self.handle_set_playlist_artwork(playlist_id, playlist_name);
            }
            PlaylistsAction::ResetCustomArtwork(playlist_id, playlist_name) => {
                return self.handle_reset_playlist_artwork(playlist_id, playlist_name);
            }
            PlaylistsAction::SetAsDefaultPlaylist(playlist_id, playlist_name) => {
                info!(
                    " Setting default playlist: '{}' ({})",
                    playlist_name, playlist_id
                );
                self.settings.default_playlist_id = Some(playlist_id.clone());
                self.settings.default_playlist_name = playlist_name.clone();
                self.settings_page.config_dirty = true;
                self.toast_success(format!("Default playlist set to '{playlist_name}'"));
                self.shell_spawn("persist_default_playlist", move |shell| async move {
                    shell
                        .settings()
                        .set_default_playlist(Some(playlist_id), playlist_name)
                        .await
                });
            }
            views::PlaylistsAction::OpenDefaultPlaylistPicker => {
                return Task::done(Message::DefaultPlaylistPicker(
                    crate::widgets::default_playlist_picker::DefaultPlaylistPickerMessage::Open,
                ));
            }
            views::PlaylistsAction::NewPlaylistInEditor => {
                // Drop straight into a blank track editor (no naming modal) —
                // the editor's own guard refuses if an edit is already open.
                return self.handle_enter_playlist_create_mode();
            }
            views::PlaylistsAction::ColumnVisibilityChanged(col, value) => {
                return self.persist_column_visibility(col, value);
            }
            views::PlaylistsAction::None => {}
        }

        cmd.map(Message::Playlists)
    }

    /// Routes `Message::PlaylistsLoader(...)` arrivals to the existing
    /// `handle_playlists_loaded` handler. Playlists is single-shot (not
    /// paged), so there's only one variant — same shape as Genres.
    pub(crate) fn dispatch_playlists_loader(
        &mut self,
        msg: crate::app_message::PlaylistsLoaderMessage,
    ) -> Task<Message> {
        use crate::app_message::PlaylistsLoaderMessage;
        match msg {
            PlaylistsLoaderMessage::Loaded(result, total_count, replace, background) => {
                self.handle_playlists_loaded(result, total_count, replace, background)
            }
        }
    }
}
