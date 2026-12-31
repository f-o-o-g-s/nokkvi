//! Update function for Nokkvi
//!
//! Contains the central message handler and helper functions.
//! Message handlers are organized into submodules by domain.

/// DRY macro for view message dispatch with scroll-seek timer injection.
/// All non-Queue slot list views share the same pattern: check if the message
/// is a `SlotListPageMessage::ScrollSeek`, call the handler, then append scrollbar fade
/// and seek-settled timers when it was a seek event.
///
/// **Why this lives in `mod.rs` rather than getting per-view
/// `dispatch_<view>` extractions.** The other domain dispatchers (Artwork,
/// Playback, Hotkey, Scrobble) live in their own files because each
/// encapsulates a 14–25-arm nested match whose arms gain real locality
/// from sitting next to their domain handlers. The slot-list views are
/// different: each per-view dispatch is *already* a single line through
/// this macro, and the per-view handler bodies (`handle_albums`,
/// `handle_artists`, …) already live in their own files. Wrapping each
/// in a `dispatch_<view>` method would just indirect through this macro
/// one extra layer with no co-location win — strictly more files for
/// strictly less leverage.
///
/// A view that can be a list names its `ListTarget` too: the list's own scroll
/// ends in `scroll_list` and never reaches the handler.
macro_rules! dispatch_view_with_seek {
    ($self:ident, $msg:ident, $handler:ident, $slot_list:path, $view:expr) => {{
        let is_seek = matches!(
            $msg,
            $slot_list(crate::widgets::SlotListPageMessage::ScrollSeek(_))
        );
        let task = $self.$handler($msg);
        if is_seek {
            let view = $view;
            iced::Task::batch([
                task,
                $self.scrollbar_fade_timer(view),
                $self.seek_settled_timer(view),
            ])
        } else {
            task
        }
    }};
    ($self:ident, $msg:ident, $handler:ident, $slot_list:path, $view:expr, $list:ty) => {{
        let scrolled = if let $slot_list(message) = &$msg {
            $self.scroll_list::<$list>(message)
        } else {
            None
        };
        match scrolled {
            Some(task) => task,
            None => dispatch_view_with_seek!($self, $msg, $handler, $slot_list, $view),
        }
    }};
}

mod about_modal;
mod account_picker;
mod accounts;
mod albums;
mod artists;
mod artwork;
pub(crate) mod bar_over_cover;
mod boat;
mod browsing_panel;
pub(crate) mod chrome;
mod collage;
mod components;
mod config;
pub(crate) mod cover_card;
mod cross_pane_drag;
mod day_picker;
mod default_playlist_picker;
mod discord;
mod dynamic_accent;
mod editor;
mod eq_autoeq;
mod eq_modal;
mod frame;
pub(crate) use frame::{AMBIENT_FRAME, FrameDemand};
mod genres;
mod harbour;
mod history;
mod hotkeys;
mod info_modal;
pub(crate) mod instant_mix;
mod ipc;
pub(crate) mod layout;
mod library_filter;
mod library_lists;
mod library_refresh;
pub(crate) mod list_loading;
mod list_target;
mod listened;
mod listens;
pub(crate) mod loader_target;
mod lyrics;
mod menus;
pub(crate) mod milkdrop;
mod milkdrop_picker;
pub(crate) mod modals;
mod mpris;
pub(crate) mod nav_line;
mod navigation;
pub(crate) mod needs;
mod notifications;
pub(crate) mod nsp_import;
pub(crate) mod pane_settings;
mod pending_expand_resolve;
mod play_record;
mod playback;
mod player_bar;
mod player_style;
mod playlist_artwork;
mod playlists;
mod private_mode;
mod progressive_queue;
mod queue;
mod radio_artwork;
mod radios;
mod recap;
mod roulette;
pub(crate) mod rules_editor;
mod scrobbling;
pub(crate) mod settings;
mod similar;
mod similar_artists_modal;
mod slot_list;
mod songs;
mod stats;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_player_settings;
#[cfg(test)]
mod tests_queue_filter;
#[cfg(test)]
mod tests_star_rating;
mod text_input_dialog;
pub(crate) mod theater;
pub(crate) mod theater_card;
pub(crate) mod theater_split;
mod toast;
mod trawl_modal;
mod tray;
mod waveform;
mod window;
mod zoom;

pub(crate) use chrome::dispatch_view_chrome;
use iced::Task;
pub(crate) use ipc::{
    CLI_ARGS as IPC_CLI_ARGS, CLI_HELP as IPC_CLI_HELP, KNOWN_COMMANDS as IPC_KNOWN_COMMANDS,
    switchable_view_names as ipc_switchable_view_names,
};
pub(crate) use loader_target::{
    AlbumsTarget, ArtistsTarget, GenresTarget, PagedLoad, PlaylistsTarget, Reload, SongsTarget,
};
pub(crate) use pending_expand_resolve::{AlbumSpec, ArtistSpec, GenreSpec, SongSpec};
pub(crate) use zoom::{seed_startup_ui_scale, startup_ui_scale};

use crate::{Nokkvi, View, app_message::Message};

impl Nokkvi {
    /// Central message handler
    ///
    /// Routes the message to its domain handler, then re-sizes every page's
    /// stored `slot_count` against the state the handler left behind.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        // Anything but the idle poll keeps the tick fast for a while
        // (`Nokkvi::tick_interval`).
        if !message.is_idle_poll() {
            self.idle.last_event = Some(std::time::Instant::now());
        }
        // Theater Mode's backstop: any message that changes what the hidden
        // layout would show (the view, the split view, the editor) leaves
        // theater, so no mouse or async route changes the view invisibly.
        let theater_route = self.theater.active.then(|| self.theater_route_snapshot());
        let centred_asks = self.centred_asks_wanted();
        let adds_dropped = message.adds_dropped_rows();
        let mut task = self.dispatch_message(message);
        if adds_dropped {
            // An add that found no row has not used its place: the next add,
            // whatever it is, would go there.
            self.cross_pane_drag.pending_queue_insert_position = None;
        }
        if self.theater.active
            && theater_route.is_some_and(|before| before != self.theater_route_snapshot())
        {
            task = Task::batch([task, self.exit_theater()]);
        }
        // The server is asked about a centred album or artist only while
        // someone is looking at it. Whatever brought it back (a view or tab
        // switch, the split view opening, Theater Mode ending, a spin or a
        // find chain finishing) is caught here, once, so no route has to
        // remember to centre the row again.
        if let Some(asks) = self.newly_wanted_asks_task(centred_asks) {
            task = Task::batch([task, asks]);
        }
        // The drag mappers, the scrollbar thumb, the centered-row reads, and
        // find-and-expand read the stored slot_count between renders, so it
        // must equal what the next render draws. Its inputs (pane width,
        // header collapse and open menus, the queue's playlist detail block,
        // select columns) change in handlers all over the app, several of
        // them after `handle_queue`'s own resync has run, so one resync here
        // covers every writer. It reads no rows, so the pointer-motion
        // messages stay O(1) in the queue length.
        self.settle_open_menu();
        // Ahead of the counts: a number saved here can be the Interface Scale.
        if let Some(number) = self.settle_number_box() {
            task = Task::batch([task, number]);
        }
        self.settle_held_slider();
        if self.card_takes_more_room() {
            // The first count after the message is the one that sees the
            // lists get shorter.
            self.resync_slot_counts_on_the_cursors();
        } else {
            self.resync_slot_counts();
        }
        // The pane layout's own invariants, for the same reason: what is on
        // screen changes by routes all over the app.
        if let Some(settle) = self.settle_pane_layout() {
            task = Task::batch([task, settle]);
            self.settle_open_menu();
            self.resync_slot_counts();
        }
        if let Some(focus) = self.focus_opened_dialog() {
            task = Task::batch([task, focus]);
        }
        let mut shown = self.lists_show_more();
        shown.extend(self.lists_load());
        if !shown.is_empty() {
            task = Task::batch(std::iter::once(task).chain(shown));
        }
        if let Some(history) = self.settle_history() {
            task = Task::batch([task, history]);
        }
        if self.view_on_screen(View::Stats)
            && let Some(stats) = self.settle_stats(nokkvi_data::types::history::Day::today())
        {
            task = Task::batch([task, stats]);
        }
        if self.view_on_screen(View::Stats) || self.view_on_screen(View::History) {
            self.resync_settled_pages();
            let shown = self.lists_show_more();
            if !shown.is_empty() {
                task = Task::batch(std::iter::once(task).chain(shown));
            }
        }
        if !self.view_on_screen(View::Stats) {
            self.stats_off_screen();
        }
        self.sync_harbour_feed();
        self.scope_artwork(task)
    }

    /// Stamp the artwork messages `task` sends with the session it was made
    /// in, as `shell_task` stamps its results: a cover still on its way at a
    /// logout belongs to the old server's ids, and the root drops it. Done
    /// here, once, for every fetch, warm and refresh, however it is built.
    fn scope_artwork(&self, task: Task<Message>) -> Task<Message> {
        // Read after the handler: a login's own covers are the new session's.
        let generation = self.session_generation.current();
        task.map(move |message| {
            if matches!(message, Message::Artwork(_)) {
                Self::session_scoped(generation, message)
            } else {
                message
            }
        })
    }

    /// Route a message to the handler for its domain.
    fn dispatch_message(&mut self, message: Message) -> Task<Message> {
        if let Some(task) = self.await_missing_row(&message) {
            return task;
        }
        match message {
            // -----------------------------------------------------------------
            // Navigation
            // -----------------------------------------------------------------
            Message::Navigation(nav) => self.handle_navigation(nav),
            Message::LibraryChanged(change) => {
                self.history_hears(&change);
                self.stats.marks.hears(&change);
                self.handle_library_changed(change)
            }
            Message::DiscordCover { album_id, answer } => {
                self.discord
                    .set_cover(album_id, answer, discord::unix_now());
                Task::none()
            }
            Message::StripClicked => {
                use nokkvi_data::types::player_settings::StripClickAction;
                match crate::theme::strip_click_action() {
                    StripClickAction::GoToQueue => self.strip_navigate(crate::View::Queue, false),
                    StripClickAction::GoToAlbum => self.strip_navigate(crate::View::Albums, false),
                    StripClickAction::GoToArtist => {
                        self.strip_navigate(crate::View::Artists, false)
                    }
                    StripClickAction::CopyTrackInfo => self.strip_copy_track_info(),
                    StripClickAction::DoNothing => Task::none(),
                }
            }
            Message::StripContextAction(entry) => {
                use crate::widgets::context_menu::StripContextEntry;
                match entry {
                    StripContextEntry::GoToQueue => self.strip_navigate(crate::View::Queue, true),
                    StripContextEntry::GoToAlbum => self.strip_navigate(crate::View::Albums, true),
                    StripContextEntry::GoToArtist => {
                        self.strip_navigate(crate::View::Artists, true)
                    }
                    StripContextEntry::CopyTrackInfo => self.strip_copy_track_info(),
                    StripContextEntry::ToggleStar => self.handle_toggle_star_for_playing_track(),
                    StripContextEntry::ShowPlays => self.show_plays_for_playing_track(),
                    StripContextEntry::ShowInFolder => {
                        self.handle_show_in_folder_for_playing_track()
                    }
                    StripContextEntry::InstantMix => self.instant_mix_for_playing_track(),
                    StripContextEntry::FindSimilar => self.handle_find_similar_for_playing_track(),
                    StripContextEntry::TopSongs => self.handle_find_top_songs_for_playing_track(),
                    StripContextEntry::Separator => Task::none(),
                }
            }
            Message::ToggleSettings => {
                if self.current_view == crate::View::Settings {
                    self.handle_close_settings()
                } else {
                    self.handle_switch_view(crate::View::Settings)
                }
            }
            Message::SetOpenMenu(next) => self.handle_set_open_menu(next),
            Message::DayPicker(msg) => self.handle_day_picker(msg),
            Message::Roulette(msg) => self.handle_roulette_message(msg),
            Message::Login(msg) => self.handle_login(msg),
            Message::LoginResult(res) => self.handle_login_result(*res),
            Message::LoginProgress(progress) => {
                self.login_page.on_login_progress(progress);
                Task::none()
            }
            Message::ResumeSession => self.handle_resume_session(),
            Message::Accounts(msg) => self.handle_accounts(msg),
            Message::SessionExpired => self.handle_session_expired(),
            Message::SessionScoped {
                generation,
                message,
            } => {
                if self.session_generation.accepts(generation) {
                    self.dispatch_message(*message)
                } else {
                    // The session this task belonged to has ended (logout or
                    // an earlier rejection); its result must not act on the
                    // one that replaced it.
                    tracing::debug!(
                        " [SESSION] Dropped a result from an ended session (dispatched under {generation}, now {})",
                        self.session_generation.current()
                    );
                    Task::none()
                }
            }
            Message::PlayerOverrideFetched(player_override) => {
                self.handle_player_override_fetched(player_override)
            }
            Message::ServerVersionFetched(ver) => {
                match &ver {
                    Some(version) => {
                        // Derive the smart-playlist capability set from the
                        // same post-auth fetch (all-false on unparseable —
                        // conservative: feature-hidden).
                        let caps = nokkvi_data::types::smart_criteria::ServerCaps::from_version_str(
                            version,
                        );
                        self.rules_editor.caps_state = crate::state::CapsState::Fetched(caps);
                        self.server_version = ver;
                        // Playlist hearts, stars and their two sorts follow
                        // the server (Navidrome 0.64+). A Favorited or
                        // Rating sort kept from a newer server goes back to
                        // Name, and the list loaded under it is reloaded.
                        if self
                            .playlists_page
                            .set_annotations(caps.playlist_annotations)
                        {
                            return self.handle_load_playlists();
                        }
                    }
                    None => {
                        // A transient failure must not silently hide the
                        // feature all session — FetchFailed renders the
                        // dimmed retry entry. Never downgrade an
                        // already-Fetched state (About-modal re-fetches).
                        if matches!(
                            self.rules_editor.caps_state,
                            crate::state::CapsState::Unfetched
                        ) {
                            self.rules_editor.caps_state = crate::state::CapsState::FetchFailed;
                        }
                    }
                }
                Task::none()
            }
            Message::OpenSubsonicExtensionsFetched(exts) => {
                // A failed probe (None) leaves the field untouched so
                // extension-gated features stay fail-safe hidden rather
                // than flapping on a transient error.
                if let Some(names) = exts {
                    self.open_subsonic_extensions = Some(names.into_iter().collect());
                    // A lyrics resolve dispatched before the probe responded
                    // skipped the server channel (and its miss was deliberately
                    // not cached) — give the current track its second look now
                    // that the songLyrics capability is known.
                    return self.lyrics_kick_if_unresolved();
                }
                Task::none()
            }
            Message::LyricsIndexReady(index) => self.handle_lyrics_index_ready(index),
            Message::LyricsLoader(msg) => self.handle_lyrics_loader(msg),
            Message::Waveform(msg) => self.handle_waveform(msg),

            // -----------------------------------------------------------------
            // Data Loading: Albums
            // -----------------------------------------------------------------
            Message::LoadAlbums => self.handle_load_albums(None),
            // -----------------------------------------------------------------
            // Data Loading: Queue
            //
            // Note: the loader-result variant has migrated to
            // `Message::QueueLoader(QueueLoaderMessage::Loaded(...))`,
            // routed in the "Loader Results" block below.
            // -----------------------------------------------------------------
            Message::LoadQueue => self.handle_load_queue(),
            Message::ProgressiveQueueAppendPage {
                sort_mode,
                sort_order,
                search_query,
                filter,
                offset,
                total_count,
                generation,
            } => self.handle_progressive_queue_append_page(
                sort_mode,
                sort_order,
                search_query,
                filter,
                offset,
                total_count,
                generation,
            ),
            Message::ProgressiveQueueDone { generation } => {
                // A superseded chain's last page must not clear the count a
                // newer chain (or nothing) now owns.
                if !self
                    .library
                    .progressive_queue_generation
                    .is_current(generation)
                {
                    return Task::none();
                }
                self.library.queue_loading_target = None;
                self.handle_load_queue()
            }

            // -----------------------------------------------------------------
            // Loader Results (per-domain *LoaderMessage) — route to
            // `dispatch_<domain>_loader` helpers in `update/<domain>.rs`.
            // -----------------------------------------------------------------
            Message::AlbumsLoader(msg) => self.dispatch_albums_loader(msg),
            Message::ArtistsLoader(msg) => self.dispatch_artists_loader(msg),
            Message::SongsLoader(msg) => self.dispatch_songs_loader(msg),
            Message::GenresLoader(msg) => self.dispatch_genres_loader(msg),
            Message::PlaylistsLoader(msg) => self.dispatch_playlists_loader(msg),
            Message::QueueLoader(msg) => self.dispatch_queue_loader(msg),

            // -----------------------------------------------------------------
            // Data Loading: Artists
            //
            // Note: the loader-result variants have migrated to
            // `Message::ArtistsLoader(ArtistsLoaderMessage::{Loaded,PageLoaded})`,
            // routed in the "Loader Results" block above.
            // -----------------------------------------------------------------
            Message::LoadArtists => self.handle_load_artists(None),

            // -----------------------------------------------------------------
            // Data Loading: Songs
            //
            // Note: the loader-result variants have migrated to
            // `Message::SongsLoader(SongsLoaderMessage::{Loaded,PageLoaded}(...))`,
            // routed in the "Loader Results" block above.
            // -----------------------------------------------------------------
            Message::LoadSongs => self.handle_load_songs(None),

            // -----------------------------------------------------------------
            // Data Loading: Genres
            //
            // Note: the loader-result variant has migrated to
            // `Message::GenresLoader(GenresLoaderMessage::Loaded(...))`,
            // routed in the "Loader Results" block above. Genres is the
            // proof-of-concept for the per-domain *LoaderMessage refactor;
            // see plan §3 Phase 1 and §11 prototype notes.
            // -----------------------------------------------------------------
            Message::LoadGenres => self.handle_load_genres(),

            // -----------------------------------------------------------------
            // Data Loading: Playlists
            // -----------------------------------------------------------------
            Message::LoadPlaylists => self.handle_load_playlists(),
            Message::LoadRadioStations => self.handle_load_radio_stations(),
            Message::NspImportPicked(result) => self.handle_nsp_import_picked(result),
            Message::NspImportListed { payload, playlists } => {
                self.handle_nsp_import_listed(*payload, &playlists)
            }
            Message::PlaylistMutated(mutation) => {
                // When creating/overwriting a playlist from the queue, set the
                // playlist context header so the queue shows the same header bar
                // as when playing an existing playlist.
                match &mutation {
                    crate::app_message::PlaylistMutation::Created(name, Some(id))
                    | crate::app_message::PlaylistMutation::Overwritten(name, Some(id)) => {
                        self.active_playlist_info = Some(
                            self.library
                                .playlists
                                .iter()
                                .find(|p| p.id == *id)
                                .map_or_else(
                                    || {
                                        crate::state::ActivePlaylistContext::minimal(
                                            id.clone(),
                                            name.clone(),
                                            String::new(),
                                        )
                                    },
                                    crate::state::ActivePlaylistContext::from_playlist,
                                ),
                        );
                        self.persist_active_playlist_info();
                        // The queue IS the just-saved playlist's content —
                        // freeze the strip quad from it now; no queue reload
                        // will fire to do it for us.
                        self.snapshot_strip_quad_ids();
                    }
                    _ => {}
                }
                self.toast_success(mutation.to_string());
                // When the append targeted the playlist currently open in the
                // editor, re-resolve its decoupled buffer so the new tracks
                // appear (the editor never re-fetches on its own after the
                // initial load). Gated on a clean, loaded session so unsaved
                // staged edits are not discarded.
                let editor_reload = match &mutation {
                    crate::app_message::PlaylistMutation::Appended { id, .. } => {
                        self.editor_reload_task_if_clean_match(id)
                    }
                    _ => Task::none(),
                };
                Task::batch([editor_reload, self.reload_playlists_after_edit()])
            }
            Message::PlaylistAppendFinished {
                playlist_id,
                ticket,
                then,
            } => self.handle_playlist_append_finished(&playlist_id, ticket, *then),
            Message::PlaylistAppendConflict {
                playlist_id,
                playlist_name,
                song_ids,
                present,
            } => {
                // The check ran async: the session that asked may be gone.
                if self.screen != crate::Screen::Home {
                    return Task::none();
                }
                // Never open over a modal the user is working in: dialogs
                // draw on top of every modal, so this one's primary button
                // would sit where the user was about to click, and a click
                // meant for theirs would confirm the add. Nothing was
                // written yet.
                if self.top_modal().is_some() {
                    self.toast_warn(format!(
                        "Nothing added to '{playlist_name}': some of the songs are already there"
                    ));
                    return Task::none();
                }
                self.text_input_dialog.open_add_conflict(
                    playlist_id,
                    playlist_name,
                    song_ids,
                    present,
                );
                Task::none()
            }
            Message::PlaylistsFetchedForDialog(playlists) => {
                self.text_input_dialog.open_save_playlist(&playlists);
                Task::none()
            }
            Message::PlaylistsFetchedForAddToPlaylist {
                playlists,
                song_ids,
                quick_add,
            } => {
                // The whole list, whatever the Playlists view is searching.
                let default = self.settings.default_playlist_id.as_ref();
                let default = playlists.iter().find(|(id, _, _)| Some(id) == default);
                if let Some((_, name, _)) = default {
                    self.follow_default_playlist_name(name.clone());
                }
                // Quick Add skips the dialog. The triples are PRE-filter, so
                // it can tell a smart default (present, flagged: the server
                // would reject the append with error 50/403) from a vanished
                // one; neither case mislabels the other, and both fall
                // through to the picker dialog.
                if let Some(target) = quick_add {
                    match playlists.iter().find(|(id, _, _)| *id == target.id) {
                        Some((_, _, true)) => {
                            self.toast_warn("Default playlist is smart — pick a target");
                        }
                        None => {
                            self.toast_warn("Default playlist unavailable — pick a target");
                        }
                        Some((_, name, false)) => {
                            return self.append_songs_to_playlist_task(
                                target.id,
                                name.clone(),
                                song_ids,
                                crate::state::DuplicatePolicy::Ask,
                                "quick-add to default playlist",
                            );
                        }
                    }
                }
                self.text_input_dialog
                    .open_add_to_playlist(&playlists, song_ids);
                Task::none()
            }

            // -----------------------------------------------------------------
            // Artwork Pipeline (namespaced)
            // -----------------------------------------------------------------
            Message::Artwork(msg) => self.dispatch_artwork(msg),

            // -----------------------------------------------------------------
            // Playback (namespaced under PlaybackMessage)
            // -----------------------------------------------------------------
            Message::Playback(msg) => self.dispatch_playback(msg),
            Message::ViewPreferencesLoaded(prefs) => self.handle_view_preferences_loaded(prefs),

            // -----------------------------------------------------------------
            // Slot List Navigation (namespaced)
            // -----------------------------------------------------------------
            Message::SlotList(msg) => self.handle_slot_list_message(msg),

            // -----------------------------------------------------------------
            // Window Events
            // -----------------------------------------------------------------
            Message::WindowResized(width, height) => self.handle_window_resized(width, height),
            Message::ScaleFactorChanged(scale_factor) => {
                self.handle_scale_factor_changed(scale_factor)
            }
            Message::WindowUnfocused => {
                // Mark all pages unfocused (collapses the auto-hide toolbar's
                // transient reveals at render time) and clear any stranded
                // reveal-locks so the toolbar can't sit expanded behind another
                // app's window. Drop search-input focus where the box unmounts
                // (see clear_all_search_input_focus) so it can't re-reveal the
                // header on refocus. Close the header-anchored dropdowns
                // (`MenuAnchor::Header`: columns cog, Playlists create, queue
                // server sync) — their overlays
                // render from stored trigger bounds independent of the
                // (now-collapsed) header, so they would otherwise strand visible
                // with autohide off, or (autohide on) re-fire open on refocus
                // once the reveal-lock re-enables and remounts the trigger with
                // no user action; context menus / popovers are left open. A
                // non-empty search filter (query) is preserved.
                self.set_all_window_focused(false);
                self.clear_all_toolbar_reveal_locks();
                // Theater's bar hides while unfocused and returns on the next
                // real activity after refocus, not on focus alone; an
                // unfocused surface gets no `on_exit` to clear the hover.
                self.theater.window_focused = false;
                self.window.focused = false;
                self.theater.bar_hovered = false;
                self.theater.corner_hovered = false;
                self.theater.pointer_aims = false;
                self.theater.last_activity = None;
                self.close_theater_bar_menus();
                // The lifted bar hides too, and a menu from it closes.
                self.lifted_bar_unfocused();
                // An unfocused Wayland surface stops delivering pointer events,
                // so a held drag can never get its ButtonReleased — clear any
                // stranded within-list drag on focus loss too.
                self.clear_stranded_within_list_drag();
                self.clear_all_search_input_focus();
                self.close_header_menu();
                Task::none()
            }
            Message::CursorLeftWindow => {
                self.lifted_bar_pointer_left();
                Task::none()
            }
            Message::SearchFocusSettled(focused) => {
                self.settle_search_focus(focused.as_ref());
                Task::none()
            }
            Message::NumberBoxLeft(focused) => self.leave_number_box_for(focused),
            Message::CursorMovedCaptured(position) => {
                self.lifted_bar_pointer_captured(position);
                Task::none()
            }
            Message::UserActivity => {
                self.idle.last_input = Some(std::time::Instant::now());
                Task::none()
            }
            Message::WindowFocused => {
                // Coming back to the window counts as being there.
                self.idle.last_input = Some(std::time::Instant::now());
                // Re-enable transient reveals; the toolbar stays collapsed until
                // a genuine cursor move re-fires the header hover.
                self.set_all_window_focused(true);
                self.theater.window_focused = true;
                self.window.focused = true;
                Task::none()
            }
            Message::HotkeyConfigUpdated(config) => self.handle_hotkey_config_updated(config),
            Message::NoOp => Task::none(),
            Message::QuitApp => self.handle_quit_app(),
            // Async shutdown sequence completed (or timed out) — now exit.
            // Every quit (the app menu, the tray, the X button) ends here.
            Message::ShutdownComplete => iced::exit(),
            Message::PlaySfx(sfx_type) => self.handle_play_sfx(sfx_type),

            // -----------------------------------------------------------------
            // Scrobbling (namespaced)
            // -----------------------------------------------------------------
            Message::Scrobble(msg) => self.dispatch_scrobble(msg),

            // -----------------------------------------------------------------
            // Hotkey Actions (namespaced)
            // -----------------------------------------------------------------
            Message::Hotkey(msg) => self.dispatch_hotkey(msg),
            Message::Library(msg) => self.handle_library_message(msg),

            // -----------------------------------------------------------------
            // Component Message Bubbling
            // -----------------------------------------------------------------
            Message::PlayerBar(msg) => self.handle_player_bar(msg),
            Message::ToggleLightMode => self.handle_toggle_light_mode(),
            Message::Albums(msg) => {
                dispatch_view_with_seek!(
                    self,
                    msg,
                    handle_albums,
                    crate::views::AlbumsMessage::SlotList,
                    View::Albums,
                    AlbumsTarget
                )
            }
            Message::Queue(msg) => self.handle_queue(msg),
            Message::Artists(msg) => {
                dispatch_view_with_seek!(
                    self,
                    msg,
                    handle_artists,
                    crate::views::ArtistsMessage::SlotList,
                    View::Artists,
                    ArtistsTarget
                )
            }
            Message::Songs(msg) => {
                dispatch_view_with_seek!(
                    self,
                    msg,
                    handle_songs,
                    crate::views::SongsMessage::SlotList,
                    View::Songs,
                    SongsTarget
                )
            }
            Message::Genres(msg) => {
                dispatch_view_with_seek!(
                    self,
                    msg,
                    handle_genres,
                    crate::views::GenresMessage::SlotList,
                    View::Genres,
                    GenresTarget
                )
            }
            Message::Playlists(msg) => {
                dispatch_view_with_seek!(
                    self,
                    msg,
                    handle_playlists,
                    crate::views::PlaylistsMessage::SlotList,
                    View::Playlists,
                    PlaylistsTarget
                )
            }
            Message::Radios(msg) => {
                dispatch_view_with_seek!(
                    self,
                    msg,
                    handle_radios,
                    crate::views::RadiosMessage::SlotList,
                    View::Radios,
                    radios::RadiosTarget
                )
            }
            Message::Settings(msg) => self.handle_settings(msg),
            Message::Harbour(msg) => {
                dispatch_view_with_seek!(
                    self,
                    msg,
                    handle_harbour,
                    crate::views::HarbourMessage::SlotList,
                    View::Harbour
                )
            }
            Message::History(msg) => {
                dispatch_view_with_seek!(
                    self,
                    msg,
                    handle_history,
                    crate::views::HistoryMessage::SlotList,
                    View::History,
                    history::HistoryTarget
                )
            }
            Message::LoadHistory => self.handle_load_history(),
            Message::HistoryLoader(msg) => self.handle_history_loader(msg),
            Message::PlayRecord(msg) => self.handle_play_record(msg),
            Message::Stats(msg) => {
                dispatch_view_with_seek!(
                    self,
                    msg,
                    handle_stats,
                    crate::views::StatsMessage::SlotList,
                    View::Stats,
                    stats::StatsTarget
                )
            }
            Message::StatsListened(answer) => self.handle_stats_listened(answer),
            Message::StatsWorkedOut(stamp, stats) => self.handle_stats_worked_out(stamp, stats),
            Message::Recap(msg) => self.handle_recap(msg),
            Message::LoadHarbour => self.handle_load_harbour(),
            Message::HarbourLoader(msg) => self.handle_harbour_loader(msg),

            // -----------------------------------------------------------------
            // MPRIS D-Bus Integration
            // -----------------------------------------------------------------
            Message::Mpris(event) => self.handle_mpris(event),

            // -----------------------------------------------------------------
            // Desktop notifications
            // -----------------------------------------------------------------
            Message::Notification(event) => self.handle_notification(event),

            // -----------------------------------------------------------------
            // System Tray (StatusNotifierItem)
            // -----------------------------------------------------------------
            Message::Tray(event) => self.handle_tray(event),
            Message::CloseToTray => self.handle_close_to_tray(),
            Message::WindowOpened(id) => self.handle_window_opened(id),
            Message::WindowCloseRequested(id) => self.handle_window_close_requested(id),

            // -----------------------------------------------------------------
            // Visualizer / Theme / Settings Hot-Reload (see update/config.rs)
            // -----------------------------------------------------------------
            Message::ThemeConfigReloaded => self.handle_theme_config_reloaded(),
            Message::SettingsConfigReloaded => self.handle_settings_config_reloaded(),
            Message::SettingsReloadDataLoaded(vp, hotkeys, settings) => {
                self.handle_settings_reload_data_loaded(vp, hotkeys, settings)
            }

            // -----------------------------------------------------------------
            // Raw Keyboard Events → HotkeyConfig dispatch (see hotkeys/mod.rs)
            // -----------------------------------------------------------------
            Message::RawKeyEvent(key, unnamed, modifiers, status, repeat, typed) => {
                if self.take_tab_drag_escape(&key) {
                    return Task::none();
                }
                // An open number box in Settings types its keys, as a text
                // field would.
                if let Some(task) = self.number_box_key(&key, typed, modifiers, status, repeat) {
                    return task;
                }
                // A remote's press that releases late (a slow frame on a TV box)
                // reaches the repeat delay, and a repeat would act on what the
                // first press changed. Dropped: the repeats of a press that
                // touched the tab highlight (they walked it several tabs, and
                // once it closed they drove the view behind it), of Enter and
                // Escape (`acts_once_per_press`), and into a hotkey capture
                // (it would bind the repeated key).
                if repeat {
                    if self.nav_press_held
                        || crate::hotkeys::acts_once_per_press(&key)
                        || self.settings_page.capturing_hotkey.is_some()
                    {
                        return Task::none();
                    }
                    // The actions a held key must not repeat are dropped
                    // in `handle_key` (`repeats_while_held`).
                    let task = self.handle_key(key, unnamed, modifiers, status, true);
                    return Task::batch([task, self.show_focus_ring()]);
                }
                let highlighted_before = self.nav_focus.is_some();
                let task = self.handle_raw_key_event(key, unnamed, modifiers, status);
                self.nav_press_held = highlighted_before || self.nav_focus.is_some();
                // A key says the keyboard is in use: the pane it steers
                // shows its ring for a while (pane layouts).
                Task::batch([task, self.show_focus_ring()])
            }
            Message::ModifiersChanged(modifiers) => self.handle_modifiers_changed(modifiers),
            Message::KeyReleased => self.handle_key_released(),

            // -----------------------------------------------------------------
            // Toast Notifications
            // -----------------------------------------------------------------
            Message::Toast(msg) => self.handle_toast(msg),

            // -----------------------------------------------------------------
            // Task Manager Notifications
            // -----------------------------------------------------------------
            Message::TaskStatusChanged(handle, status) => {
                self.handle_task_status_changed(handle, status)
            }

            // -----------------------------------------------------------------
            // Text Input Dialog
            // -----------------------------------------------------------------
            Message::TextInputDialog(msg) => self.handle_text_input_dialog(msg),

            // -----------------------------------------------------------------
            // Playlist Edit Mode (split-view)
            // -----------------------------------------------------------------
            Message::BrowsingPanel(msg) => self.handle_browsing_panel_message(msg),
            Message::SplitView(msg) => self.handle_split_view_message(msg),
            Message::Layout(msg) => self.handle_layout(msg),
            Message::RulesEditor(msg) => self.handle_rules_editor(msg),
            // Phase 1: no-op stub; real handling lands in Phase 3+.
            Message::Editor(msg) => self.handle_editor_message(msg),

            // -----------------------------------------------------------------
            // Info Modal
            // -----------------------------------------------------------------
            Message::InfoModal(msg) => self.handle_info_modal(msg),

            // -----------------------------------------------------------------
            // About Modal
            // -----------------------------------------------------------------
            Message::AboutModal(msg) => self.handle_about_modal(msg),

            // -----------------------------------------------------------------
            // EQ Modal
            // -----------------------------------------------------------------
            Message::EqModal(msg) => self.handle_eq_modal(msg),

            // -----------------------------------------------------------------
            // Default Playlist Picker (header chip → modal overlay)
            // -----------------------------------------------------------------
            Message::DefaultPlaylistPicker(msg) => self.handle_default_playlist_picker(msg),

            // -----------------------------------------------------------------
            // Account switcher (hamburger → modal overlay)
            // -----------------------------------------------------------------
            Message::AccountPicker(msg) => self.handle_account_picker(msg),

            // -----------------------------------------------------------------
            // Trawl Mix Builder (Harbour row → modal overlay)
            // -----------------------------------------------------------------
            Message::TrawlModal(msg) => self.handle_trawl_modal(msg),
            Message::SimilarArtistsModal(msg) => self.handle_similar_artists_modal(msg),

            // -----------------------------------------------------------------
            // Cross-Pane Drag (browsing panel → queue)
            // -----------------------------------------------------------------
            Message::CrossPaneDrag(msg) => self.handle_cross_pane_drag_message(msg),
            Message::Theater(msg) => self.handle_theater(msg),
            Message::Milkdrop(msg) => self.handle_milkdrop(msg),
            Message::MilkdropPicker(msg) => self.handle_milkdrop_picker(msg),

            // -----------------------------------------------------------------
            // Show in File Manager
            // -----------------------------------------------------------------
            Message::ShowInFolder(path) => self.handle_show_in_folder(path),

            // -----------------------------------------------------------------
            // Similar Songs
            // -----------------------------------------------------------------
            Message::Similar(msg) => self.handle_similar_message(msg),
            Message::Find(msg) => self.handle_find_message(msg),
            Message::InstantMix(msg) => self.handle_instant_mix_message(msg),

            // -----------------------------------------------------------------
            // Per-Frame Tick
            // -----------------------------------------------------------------
            Message::FrameTick(now) => frame::handle_frame_tick(self, now),

            // -----------------------------------------------------------------
            // IPC (nokkvi-ipc workspace crate)
            // -----------------------------------------------------------------
            Message::Ipc(incoming) => ipc::handle(self, *incoming),
        }
    }

    /// Shared handler for artwork-column drag events emitted by every view's
    /// drag handle. `Change` only updates the live atomic; `Commit` also
    /// persists to TOML via the settings backend.
    pub(crate) fn handle_artwork_column_drag(
        &self,
        ev: crate::widgets::artwork_split_handle::DragEvent,
    ) -> Task<Message> {
        use crate::widgets::artwork_split_handle::DragEvent;
        match ev {
            DragEvent::Change(pct) => {
                crate::theme::set_artwork_column_width_pct(pct);
            }
            DragEvent::Commit(pct) => {
                crate::theme::set_artwork_column_width_pct(pct);
                let final_pct = crate::theme::artwork_column_width_pct();
                self.shell_spawn("persist_artwork_column_width", move |shell| async move {
                    shell
                        .settings()
                        .set_artwork_column_width_pct(final_pct)
                        .await
                });
            }
        }
        Task::none()
    }

    /// Shared handler for Always-Vertical artwork drag events. Mirrors
    /// `handle_artwork_column_drag` but stores into the vertical-height
    /// atomic / SettingsManager setter.
    pub(crate) fn handle_artwork_vertical_drag(
        &mut self,
        ev: crate::widgets::artwork_split_handle::DragEvent,
    ) -> Task<Message> {
        use crate::widgets::artwork_split_handle::DragEvent;
        match ev {
            DragEvent::Change(pct) => {
                crate::theme::set_artwork_vertical_height_pct(pct);
            }
            DragEvent::Commit(pct) => {
                crate::theme::set_artwork_vertical_height_pct(pct);
                let final_pct = crate::theme::artwork_vertical_height_pct();
                self.shell_spawn("persist_artwork_vertical_height", move |shell| async move {
                    shell
                        .settings()
                        .set_artwork_vertical_height_pct(final_pct)
                        .await
                });
            }
        }
        // The Interface tab mirrors this atomic as a settings row
        // (`general.artwork_vertical_height_pct`); the drag happens in a
        // library view, so a dirty mark is enough — the entry refreshes on
        // the next Settings entry. (`artwork_column_width_pct` has no
        // settings row, so `handle_artwork_column_drag` stays unmarked.)
        self.settings_page.config_dirty = true;
        Task::none()
    }
}
