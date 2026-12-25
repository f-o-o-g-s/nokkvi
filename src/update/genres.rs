//! Genre data loading and component message handlers

use iced::Task;
use nokkvi_data::{
    backend::genres::GenreUIViewData,
    types::{batch::BatchItem, library_lists::LibraryList},
};
use tracing::debug;

use crate::{
    Nokkvi, View,
    app_message::{ArtworkMessage, CollageTarget, Message, NavigationMessage},
    update::{
        GenresTarget,
        components::{
            ArtworkGate, RowItems, album_prefetch_entry, children_on_show,
            expansion_album_artwork_tasks,
        },
        list_target::{ListTarget, tree_items},
    },
    views::{self, GenresAction, GenresMessage},
    widgets::{
        SlotListPageState,
        list_layout::{ListItem, ListShape, RowKind},
        view_header::SortMode,
    },
};

impl ListTarget for GenresTarget {
    const VIEW: Option<View> = Some(View::Genres);

    fn common(app: &Nokkvi) -> Option<&SlotListPageState> {
        Some(&app.genres_page.common)
    }

    fn common_mut(app: &mut Nokkvi) -> Option<&mut SlotListPageState> {
        Some(&mut app.genres_page.common)
    }

    fn shape(app: &Nokkvi) -> Option<ListShape> {
        app.list_shape(LibraryList::Genres, false)
    }

    fn revision(app: &Nokkvi) -> (u64, u64) {
        (
            app.library.genres.generation(),
            app.genres_page.expansion.children.revision(),
        )
    }

    fn items(app: &Nokkvi) -> Vec<ListItem<'_>> {
        tree_items(
            &app.library.genres,
            &app.genres_page.expansion,
            |genre| &genre.id,
            |genre| ListItem {
                songs: genre.song_count,
                albums: genre.album_count,
                ..ListItem::default()
            },
            |album| {
                let row = ListItem {
                    kind: RowKind::Nested,
                    seconds: album.duration.unwrap_or(0.0) as u32,
                    plays: album.play_count.unwrap_or(0),
                    songs: album.song_count,
                    ..ListItem::default()
                };
                (&album.id, row)
            },
        )
    }

    fn on_show(app: &mut Nokkvi) -> Task<Message> {
        let genres = &app.library.genres;
        let page = &app.genres_page;
        let cursor = page
            .common
            .get_center_item_index(page.expansion.flattened_len(genres))
            .and_then(|row| page.expansion.owning_parent_index(row, genres, |g| &g.id));
        cursor.map_or_else(Task::none, |genre| app.load_genre_viewport_artwork(genre))
    }
}

impl Nokkvi {
    /// The albums under an open genre whose covers its list wants now, as
    /// their fetches are planned (`album_prefetch_entry`): those on show.
    pub(crate) fn genre_albums_on_show(&self) -> Vec<(String, Option<String>, String)> {
        if !self.child_album_ticks().cover {
            return Vec::new();
        }
        let page = &self.genres_page;
        let genres = &self.library.genres;
        children_on_show(&page.common.slot_list, &page.expansion, genres, |g| &g.id)
            .map(album_prefetch_entry)
            .collect()
    }

    pub(crate) fn handle_load_genres(&mut self) -> Task<Message> {
        self.load_genres(false)
    }

    /// Reload the genres behind the user's back (the server announced a
    /// change): a list keeps its rows on show and its cursor on its genre. The
    /// slots start again at the top, as for a load the user asked for.
    pub(crate) fn reload_genres_in_background(&mut self) -> Task<Message> {
        let list = self.loads_as_list::<GenresTarget>();
        if list && self.genres_page.common.current_sort_mode == SortMode::Random {
            return Task::none();
        }
        self.load_genres(list)
    }

    pub(super) fn load_genres(&mut self, background: bool) -> Task<Message> {
        debug!(" Loading genres (background: {background})...");
        let view_str =
            views::GenresPage::sort_mode_to_api_string(self.genres_page.common.current_sort_mode);
        let sort_ascending = self.genres_page.common.sort_ascending;
        let search_query_clone = self.genres_page.common.search_query.clone();

        // Mark buffer as loading to prevent duplicate fetches
        if background {
            self.library.genres.set_loading_quiet();
        } else {
            self.library.genres.set_loading(true);
        }
        // This load replaces the list: a newer one outranks it when it lands.
        let replace = Some(self.library.genres.begin_replace());

        self.shell_task(
            move |shell| async move {
                let service = match shell.genres_api().await {
                    Ok(s) => s,
                    Err(e) => return (Err(format!("{e:#}")), 0),
                };

                let sort_order_str = if sort_ascending { "ASC" } else { "DESC" };
                let library_ids = shell.active_library_ids_vec();
                match service
                    .load_genres_with_libraries(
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
                    Ok((genres, total_count)) => {
                        let ui_genres: Vec<GenreUIViewData> =
                            genres.into_iter().map(GenreUIViewData::from).collect();
                        (Ok(ui_genres), total_count as usize)
                    }
                    Err(e) => (Err(format!("{e:#}")), 0),
                }
            },
            move |(result, total_count)| {
                Message::GenresLoader(crate::app_message::GenresLoaderMessage::Loaded(
                    result,
                    total_count,
                    replace,
                    background,
                ))
            },
        )
    }

    /// Kick off a single-genre collage fetch through the shared
    /// `LoadCollage` pipeline (which writes both the row mini and the 3×3
    /// artwork-column tiles into `artwork.genre`).
    ///
    /// Skipped if the collage is already cached or a fetch is in flight.
    /// Marks the genre `pending` synchronously so the caller — typically
    /// `ExpandGenre` — can rely on the same de-dup gate the viewport-based
    /// `LoadArtwork` uses; otherwise rapid `FocusAndExpand` clicks could
    /// stack duplicate requests.
    ///
    /// Used by `ExpandGenre` because `FocusAndExpand` from a queue/songs
    /// link click does not flow through any scroll-driven `LoadArtwork`
    /// path — without this the artwork column stays blank until the user
    /// nudges the list.
    pub(crate) fn handle_load_genre_collage(&mut self, genre_id: String) -> Task<Message> {
        if self.artwork.genre.collage.snapshot.contains_key(&genre_id)
            || self.artwork.genre.pending.contains(&genre_id)
        {
            return Task::none();
        }

        let cached_album_ids = self
            .library
            .genres
            .iter()
            .find(|g| g.id == genre_id)
            .map(|g| g.artwork_album_ids.clone())
            .unwrap_or_default();

        // Mark pending before the `app_service` check so the de-dup gate
        // engages even in tests where `app_service` is None — and so
        // observable state matches the eventual production fetch.
        self.artwork.genre.pending.insert(genre_id.clone());

        let Some(shell) = &self.app_service else {
            return Task::none();
        };
        let auth_vm = shell.auth().clone();

        Task::perform(
            async move {
                let (server_url, cred) = auth_vm.server_config().await;
                (genre_id, server_url, cred, cached_album_ids)
            },
            |(id, url, cred, ids)| {
                Message::Artwork(ArtworkMessage::LoadCollage(
                    CollageTarget::Genre,
                    id,
                    url,
                    cred,
                    ids,
                ))
            },
        )
    }

    /// Load the collages of the genres the list shows, the full one of the
    /// focused genre (`center_index` in the library), for the panel, and the
    /// covers of the open genre's albums on show ([`Self::genre_albums_on_show`]).
    pub(crate) fn load_genre_viewport_artwork(&mut self, center_index: usize) -> Task<Message> {
        use crate::services::collage_artwork::{self, CollageArtworkContext};

        let Some(shell) = &self.app_service else {
            return Task::none();
        };
        if self.library.genres.is_empty() {
            return Task::none();
        }
        let albums_vm = shell.albums().clone();

        // Centered genre gets the full collage fetch (mini + 9
        // tiles for the right-side panel); every other visible
        // slot only renders a mini in its slot row.
        let center_id = self.library.genres.get(center_index).map(|g| g.id.clone());

        let ctx = CollageArtworkContext {
            slot_list: &self.genres_page.common.slot_list,
            pending_ids: &self.artwork.genre.pending,
            memory_artwork: &self.artwork.genre.mini.snapshot,
            memory_collage: &self.artwork.genre.collage.snapshot,
        };

        let (pending_inserts, mut tasks) = collage_artwork::load_visible_artwork(
            &self.library.genres,
            &ctx,
            shell.auth().clone(),
            center_id.as_deref(),
            |a, b, c, d| {
                Message::Artwork(ArtworkMessage::LoadCollage(
                    CollageTarget::Genre,
                    a,
                    b,
                    c,
                    d,
                ))
            },
            |a, b, c, d| {
                Message::Artwork(ArtworkMessage::LoadCollageMini(
                    CollageTarget::Genre,
                    a,
                    b,
                    c,
                    d,
                ))
            },
        );

        for id in pending_inserts {
            self.artwork.genre.pending.insert(id);
        }

        // Row 2×2 quads source their tiles from the shared 80px
        // album_art cache — warm the viewport's tile ids in the
        // same pass (dedup-gated, so warm viewports add nothing).
        tasks.extend(self.quad_prefetch_tasks(CollageTarget::Genre));

        let albums = self.genre_albums_on_show();
        if !albums.is_empty() {
            let (queued, covers) =
                expansion_album_artwork_tasks(&ArtworkGate::new(&self.artwork), albums_vm, albums);
            self.claim_minis(queued);
            tasks.extend(covers);
        }

        Task::batch(tasks)
    }

    pub(crate) fn handle_genres_loaded(
        &mut self,
        result: Result<Vec<GenreUIViewData>, String>,
        total_count: usize,
        replace: Option<nokkvi_data::types::paged_buffer::ReplaceTicket>,
        background: bool,
    ) -> Task<Message> {
        let task =
            self.handle_loaded_with::<GenresTarget>(result, total_count, background, None, replace);
        self.genres_page.expansion.close_if_gone(
            &self.library.genres,
            |g| &g.id,
            &mut self.genres_page.common,
        );
        task
    }

    pub(crate) fn handle_genres(&mut self, msg: views::GenresMessage) -> Task<Message> {
        if let Some(task) = crate::update::dispatch_view_chrome(self, &msg, View::Genres) {
            return task;
        }
        if let views::GenresMessage::List(pick) = msg {
            return self.handle_list_menu(pick);
        }
        // Capture child album ids before consuming `msg` so we can fan out
        // mini-artwork fetches for the newly-loaded expansion children.
        // A late load (`ExpansionState::takes_children`) stores no rows, so it
        // warms none either.
        let expansion_album_ids = match &msg {
            GenresMessage::AlbumsLoaded(id, albums)
                if self.genres_page.expansion.takes_children(id)
                    // A list asks for the covers on show (`on_show`).
                    && self.genres_page.common.slot_list.list().is_none() =>
            {
                super::components::expansion_child_album_ids(albums)
            }
            _ => Vec::new(),
        };
        // Capture the loaded genre id too — set_children inside the page
        // update clears `selected_offset`, and a find-chain pin needs to
        // re-pin the highlight on the target afterwards.
        let pin_after_albums = if let GenresMessage::AlbumsLoaded(ref id, _) = msg {
            Some(id.clone())
        } else {
            None
        };
        let (cmd, action) =
            self.genres_page
                .update(msg, self.library.genres.len(), &self.library.genres);

        if let Some(loaded_id) = pin_after_albums {
            self.pin_after_load(
                &loaded_id,
                |pin, id| matches!(pin, crate::state::PendingTopPin::Genre(p) if p == id),
                |app, id| app.library.genres.iter().position(|g| g.id == id),
                |app, idx| {
                    let total = app.genres_page.expansion.flattened_len(&app.library.genres);
                    app.genres_page.common.slot_list.pin_selected(idx, total);
                },
            );
        }

        match action {
            GenresAction::Common(common) => {
                // A search, sort or refresh supersedes an in-flight
                // find-and-expand chain.
                if common.reloads() {
                    self.cancel_pending_expand();
                }
                return self.handle_common_view_action(
                    common,
                    Message::LoadGenres,
                    "persist_genres_prefs",
                    self.genres_page.common.current_sort_mode,
                    self.genres_page.common.sort_ascending,
                    |shell, vt, asc| async move { shell.settings().set_genres_prefs(vt, asc).await },
                );
            }
            GenresAction::PlayGenre(genre, force) => {
                let items = RowItems::row(BatchItem::Genre(genre.clone()), genre.name.clone());
                return self.activate_row_task(View::Genres, items, force, move |app, _| {
                    let shuffle = app.activate_shuffle_directive(force, false);
                    app.queue_play_task(
                        move |shell| async move { shell.play_genre(&genre, shuffle).await },
                        || Message::Navigation(NavigationMessage::QueueAfterPlay),
                        "Failed to play genre".into(),
                    )
                });
            }
            GenresAction::PlaySelection(payload, force) => {
                self.genres_page
                    .common
                    .slot_list
                    .clear_selection_indices_only();
                return self.play_selection_task(View::Genres, payload, force);
            }
            GenresAction::Row(action) => return self.handle_row_action(action),
            GenresAction::PlayAlbum(album_id, force) => {
                let name = self
                    .genres_page
                    .expansion
                    .children
                    .iter()
                    .find(|a| a.id == album_id)
                    .map_or_else(|| "album".to_string(), |a| a.name.clone());
                let items = RowItems::row(BatchItem::Album(album_id.clone()), name);
                return self.activate_row_task(View::Genres, items, force, move |app, _| {
                    let shuffle = app.activate_shuffle_directive(force, false);
                    app.queue_play_task(
                        move |shell| async move { shell.play_album(&album_id, shuffle).await },
                        || Message::Navigation(NavigationMessage::QueueAfterPlay),
                        "Failed to play album from genre".into(),
                    )
                });
            }

            GenresAction::ExpandGenre(genre_id) => {
                // Load albums for the genre and send them back to the view.
                // `genre_id` is the tag id: the `genre_id` wire filter
                // matches only that since Navidrome 0.64.
                let gid = genre_id.clone();
                let load_id = genre_id.clone();

                // FocusAndExpand (link-text click in queue/songs) skips the
                // scroll-driven `LoadArtwork` path, so the 3×3 collage
                // column would stay blank until the user nudged the list.
                // Mirror the Albums fix and kick the fetch from here.
                let collage_task = self.handle_load_genre_collage(genre_id);

                let albums_task = self.expand_load_children_task(
                    move |shell| async move {
                        let genres_service = shell.genres_api().await?;
                        let albums: Vec<nokkvi_data::types::album::Album> =
                            genres_service.load_genre_albums_full(&load_id).await?;

                        // Convert Album -> AlbumUIViewData
                        let albums_vm = shell.albums().clone();
                        let (url, cred) = albums_vm.get_server_config().await;
                        let ui_albums: Vec<nokkvi_data::backend::albums::AlbumUIViewData> = albums
                            .iter()
                            .map(|album| {
                                nokkvi_data::backend::albums::AlbumUIViewData::from_album(
                                    album, &url, &cred,
                                )
                            })
                            .collect();
                        Ok(ui_albums)
                    },
                    move |albums| Message::Genres(GenresMessage::AlbumsLoaded(gid, albums)),
                    "load genre albums",
                );

                return Task::batch([collage_task, albums_task]);
            }
            GenresAction::LoadArtwork(genre_index_str) => {
                if let Ok(center_index) = genre_index_str.parse::<usize>() {
                    return self.load_genre_viewport_artwork(center_index);
                }
            }
            GenresAction::ToggleStar(item_id, kind, star) => {
                return self.toggle_star_with_revert_task(item_id, kind, star);
            }
            GenresAction::SetRating(item_id, kind, new_rating) => {
                let current = Self::find_current_rating(
                    &self.genres_page.expansion.children,
                    &item_id,
                    |a| &a.id,
                    |a| a.rating,
                );
                return self.set_item_rating_task(item_id, kind, new_rating, current);
            }
            GenresAction::ColumnVisibilityChanged(col, value) => {
                return self.persist_column_visibility(col, value);
            }
            GenresAction::None => {}
        }

        self.append_expansion_album_prefetch(cmd.map(Message::Genres), expansion_album_ids)
    }

    /// Routes `Message::GenresLoader(...)` arrivals to the existing
    /// `handle_genres_loaded` handler. Genres is single-shot (not paged),
    /// so there's only one variant — but keeping the dispatcher's match
    /// shape mirrors the paged domains' dispatchers and lets Phase 2 follow
    /// the same template.
    pub(crate) fn dispatch_genres_loader(
        &mut self,
        msg: crate::app_message::GenresLoaderMessage,
    ) -> Task<Message> {
        use crate::app_message::GenresLoaderMessage;
        match msg {
            GenresLoaderMessage::Loaded(result, total_count, replace, background) => {
                self.handle_genres_loaded(result, total_count, replace, background)
            }
        }
    }
}
