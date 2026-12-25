//! Update handler for Similar Songs feature.
//!
//! Handles SimilarMessage routing, FindSimilar/FindTopSongs API dispatch,
//! and SimilarSongsLoaded response processing with generation counter.

use iced::Task;
use nokkvi_data::{
    services::api::similar::TopSongsArtist,
    types::{ItemKind, library_lists::LibraryList, song::SongCover},
};
use tracing::{debug, info, warn};

use crate::{
    Nokkvi,
    app_message::{FindMessage, Message},
    state::{SimilarSongsState, SimilarSource},
    update::list_target::{ListTarget, RowKeys},
    views::{BrowsingPanel, BrowsingView, SimilarAction, SimilarMessage},
    widgets::{
        SlotListPageState,
        list_layout::{ListItem, ListShape},
    },
};

/// The Similar tab's side of the shared list.
pub(crate) struct SimilarTarget;

impl ListTarget for SimilarTarget {
    const VIEW: Option<crate::View> = None;

    fn common(app: &Nokkvi) -> Option<&SlotListPageState> {
        Some(&app.similar_page.common)
    }

    fn common_mut(app: &mut Nokkvi) -> Option<&mut SlotListPageState> {
        Some(&mut app.similar_page.common)
    }

    fn shape(app: &Nokkvi) -> Option<ListShape> {
        app.list_shape(LibraryList::Similar, false)
    }

    fn revision(app: &Nokkvi) -> (u64, u64) {
        let songs = app.similar_songs.as_ref();
        (songs.map_or(0, |found| found.songs.revision()), 0)
    }

    fn items(app: &Nokkvi) -> Vec<ListItem<'_>> {
        let mut keys = RowKeys::default();
        let songs = app.similar_songs.iter().flat_map(|found| &found.songs);
        songs
            .map(|song| ListItem {
                key: keys.of("", &song.id),
                album_id: song.album_id.as_deref().unwrap_or_default(),
                disc: song.disc,
                seconds: song.duration,
                plays: song.play_count.unwrap_or(0),
                ..ListItem::default()
            })
            .collect()
    }

    fn on_show(app: &mut Nokkvi) -> Task<Message> {
        Task::batch(app.similar_viewport_artwork_tasks())
    }
}

impl Nokkvi {
    /// Route SimilarMessage to the page and handle returned actions.
    pub(crate) fn handle_similar_message(&mut self, msg: SimilarMessage) -> Task<Message> {
        // Similar lives in the browsing panel and has no top-level `View`
        // variant — the only chrome paths that matter here are SetOpenMenu
        // and the artwork-drag interceptors. `View::Queue` is a placeholder
        // for the Roulette arm, which Similar's `is_roulette` always vetoes.
        if let Some(task) = crate::update::dispatch_view_chrome(self, &msg, crate::View::Queue) {
            return task;
        }
        if let SimilarMessage::List(pick) = msg {
            return self.handle_list_menu(pick);
        }
        if let SimilarMessage::SlotList(message) = &msg
            && let Some(task) = self.scroll_list::<SimilarTarget>(message)
        {
            return task;
        }
        let songs = self
            .similar_songs
            .as_ref()
            .map_or(&[][..], |s| s.songs.as_slice());

        let (task, action) = self.similar_page.update(msg, songs);
        let task = task.map(Message::Similar);

        let action_task = match action {
            SimilarAction::PlayAll(payload) => self.play_batch_in_place_task(payload),
            SimilarAction::Row(action) => self.handle_row_action(action),
            SimilarAction::ToggleStar(song_id, starred) => {
                self.toggle_star_with_revert_task(song_id, ItemKind::Song, starred)
            }

            SimilarAction::LoadLargeArtwork(album_id) => {
                // `None`: the Similar tab, in `current_target_view` terms.
                let mut tasks =
                    vec![self.panel_art_step(None, crate::state::PanelArt::Album(album_id))];
                tasks.extend(self.similar_viewport_artwork_tasks());
                Task::batch(tasks)
            }
            SimilarAction::ColumnVisibilityChanged(col, value) => {
                self.persist_column_visibility(col, value)
            }
            SimilarAction::None => Task::none(),
        };

        Task::batch([task, action_task])
    }

    /// The covers of the rows the Similar tab shows that are not here yet.
    fn similar_viewport_artwork_tasks(&mut self) -> Vec<Task<Message>> {
        let (Some(shell), Some(found)) = (&self.app_service, &self.similar_songs) else {
            return Vec::new();
        };
        let mode = self.settings.track_artwork;
        let gate = crate::update::components::ArtworkGate::new(&self.artwork);
        let (queued, tasks) = crate::update::components::prefetch_song_artwork_tasks(
            &self.similar_page.common.slot_list,
            &found.songs,
            &gate,
            shell.albums().clone(),
            |s| crate::update::components::song_cover_entry(s, &s.updated_at, mode),
        );
        drop(gate);
        self.claim_minis(queued);
        tasks
    }

    /// Dispatch `FindMessage` variants to the per-variant handlers below.
    ///
    /// Cross-cutting carrier for the find/similar lookup cluster — separate
    /// from `handle_similar_message`, which handles the Similar VIEW's own
    /// per-view interaction messages.
    pub(crate) fn handle_find_message(&mut self, msg: FindMessage) -> Task<Message> {
        match msg {
            FindMessage::Similar { id, seed_name } => self.handle_find_similar(id, seed_name),
            FindMessage::TopSongs {
                artist_name,
                artist_id,
            } => self.handle_find_top_songs(artist_name, artist_id),
            FindMessage::Loaded(generation, result, source) => {
                self.handle_similar_songs_loaded(generation, result, source)
            }
        }
    }

    /// Handle "Find Similar" — opens browsing panel on Similar tab and fires API.
    /// `seed_name` is the song/album/artist's display name for the header.
    pub(crate) fn handle_find_similar(&mut self, id: String, seed_name: String) -> Task<Message> {
        info!("🎵 Finding similar songs for id={}", id);
        self.open_similar_results(
            SimilarSource::SimilarTo(seed_name),
            move |shell| async move {
                let api = shell.similar_api().await?;
                api.get_similar_songs(&id, 500).await
            },
        )
    }

    /// Handle "Top Songs" — opens browsing panel on Similar tab and fires API.
    ///
    /// Asks by `artist_id` when the server advertises `topSongsByArtistId`
    /// (two artists can share a name), else by name; the header shows the name
    /// either way.
    pub(crate) fn handle_find_top_songs(
        &mut self,
        artist_name: String,
        artist_id: Option<String>,
    ) -> Task<Message> {
        info!("🎵 Finding top songs for artist='{}'", artist_name);
        let lookup = TopSongsArtist::choose(
            &artist_name,
            artist_id.as_deref(),
            self.supports_top_songs_by_artist_id(),
        );
        let source = SimilarSource::TopSongs {
            artist: artist_name,
            lookup: lookup.clone(),
        };
        self.open_similar_results(source, move |shell| async move {
            let api = shell.similar_api().await?;
            api.get_top_songs(&lookup, 500).await
        })
    }

    /// Shared front half of Find Similar / Top Songs: show the Similar tab in
    /// its loading state for `source`, then run `fetch` under a fresh
    /// stale-drop generation.
    fn open_similar_results<F, Fut>(&mut self, source: SimilarSource, fetch: F) -> Task<Message>
    where
        F: FnOnce(nokkvi_data::backend::app_service::AppService) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<Vec<nokkvi_data::types::song::Song>>>
            + Send,
    {
        // Results land in the split view, so Theater Mode leaves first (the
        // route backstop cannot see a re-run on an already-open Similar tab).
        let exit_theater = self.exit_theater();

        // Ensure browsing panel is open and on Similar tab
        let show_queue = self.ensure_browsing_panel_on_similar();

        // Bump generation + set loading
        let generation = self.similar_songs_generation.bump();
        self.similar_songs = Some(SimilarSongsState {
            songs: Default::default(),
            source: source.clone(),
            loading: true,
        });

        // Other songs come: back to the top, and no row ticked among the old
        // ones may stand for one of them.
        self.similar_page.common.clear_selection_for_refresh();
        self.similar_page.common.slot_list.viewport_offset = 0;

        let fetch = self.shell_task(fetch, move |result| {
            Message::Find(FindMessage::Loaded(
                generation,
                result.map_err(|e| e.to_string()),
                source,
            ))
        });
        Task::batch([exit_theater, show_queue, fetch])
    }

    /// Handle API response for similar/top songs.
    pub(crate) fn handle_similar_songs_loaded(
        &mut self,
        generation: u64,
        result: Result<Vec<nokkvi_data::types::song::Song>, String>,
        source: SimilarSource,
    ) -> Task<Message> {
        // Reject stale responses
        if !self.similar_songs_generation.accepts(generation) {
            debug!(
                "🎵 Ignoring stale similar songs response (gen {} vs current {})",
                generation,
                self.similar_songs_generation.current()
            );
            return Task::none();
        }

        match result {
            Ok(songs) => {
                let count = songs.len();

                if songs.is_empty() {
                    self.toast_info(format!("No {} found", source.result_noun()));
                    self.similar_songs = Some(SimilarSongsState {
                        songs: Default::default(),
                        source,
                        loading: false,
                    });
                    return Task::none();
                }

                info!("🎵 Loaded {} similar/top songs", count);

                // Update state FIRST so that scrolling offset operates on valid data
                self.similar_songs = Some(SimilarSongsState {
                    songs: songs.into(),
                    source,
                    loading: false,
                });

                // Reset slot list for new result set
                let total = self.similar_songs.as_ref().map_or(0, |s| s.songs.len());
                self.similar_page.common.slot_list.set_offset(0, total);

                // Prefetch visible viewport miniature artwork!
                let mut tasks = Vec::new();

                // Select the first item (center) to seed the large artwork panel immediately
                if let Some(state) = &self.similar_songs {
                    if let Some(key) = state
                        .songs
                        .first()
                        .and_then(|s| s.cover_key(self.settings.track_artwork))
                    {
                        tasks.push(Task::done(Message::Artwork(
                            crate::app_message::ArtworkMessage::LoadLarge(key.to_owned()),
                        )));
                    }

                    if let Some(shell) = &self.app_service {
                        let mode = self.settings.track_artwork;
                        let gate = crate::update::components::ArtworkGate::new(&self.artwork);
                        let (queued, prefetch_tasks) =
                            crate::update::components::prefetch_song_artwork_tasks(
                                &self.similar_page.common.slot_list,
                                &state.songs,
                                &gate,
                                shell.albums().clone(),
                                |s| {
                                    crate::update::components::song_cover_entry(
                                        s,
                                        &s.updated_at,
                                        mode,
                                    )
                                },
                            );
                        drop(gate);
                        self.claim_minis(queued);
                        tasks.extend(prefetch_tasks);
                    }
                }

                if tasks.is_empty() {
                    Task::none()
                } else {
                    Task::batch(tasks)
                }
            }
            Err(e) => {
                if nokkvi_data::types::error::NokkviError::is_unauthorized_str(&e) {
                    return self.handle_session_expired();
                }
                let noun = source.result_noun();
                warn!("🎵 Failed to load {noun}: {e}");
                self.toast_error(format!("Failed to load {noun}: {e}"));
                self.similar_songs = Some(SimilarSongsState {
                    songs: Default::default(),
                    source,
                    loading: false,
                });
                Task::none()
            }
        }
    }

    /// Ensure the browsing panel is open and focused on the Similar tab.
    /// Returns the view switch's task when it had to leave another view.
    fn ensure_browsing_panel_on_similar(&mut self) -> Task<Message> {
        // The panel only shows beside the Queue. Leaving another view goes
        // through the view switch, so its teardown runs (a roulette spin or
        // find-and-expand chain on that view stops with it).
        let show_queue = if self.current_view == crate::View::Queue {
            Task::none()
        } else {
            self.handle_switch_view(crate::View::Queue)
        };

        // Open browsing panel if not open
        if self.browsing_panel.is_none() {
            self.browsing_panel = Some(BrowsingPanel::new());
        }

        // Switch to Similar tab
        if let Some(panel) = &mut self.browsing_panel {
            panel.active_view = BrowsingView::Similar;
        }

        // Focus the browser pane
        self.pane_focus = crate::state::PaneFocus::Browser;
        show_queue
    }
}
