//! Star/Favorite and Rating hotkey handlers

use iced::Task;
use nokkvi_data::types::{
    ItemKind,
    history::{Day, day_label},
    history_rows::HistoryRow,
};
use tracing::{debug, error};

use crate::{
    Nokkvi, View,
    app_message::Message,
    state::{Mark, MarkPress, UnreadItem},
    views::{DiscographyRow, expansion::SlotListEntry},
};

/// Run `$body` once against every in-memory collection that holds the song
/// `$id`, binding `$items` to the collection's mutable slice and `$label` to
/// its debug-log entity label. The canonical set lives in one place so the
/// three song-propagation handlers (starred / rating / play count) cannot
/// silently miss a collection: library songs, queue songs, similar results,
/// and the albums/playlists expansion children.
///
/// A collection without the song is only read: a list is laid out again
/// whenever its rows were borrowed to change them (`RevisedRows`).
///
/// A macro rather than a closure because the element types are heterogeneous
/// (`SongUIViewData` / `QueueSongUIViewData` / `Song`) — each `$body`
/// instantiation type-checks independently against the generic data-crate
/// list helpers, which all three element types implement via
/// `Starable` / `Ratable` / `PlayCountable`.
macro_rules! for_each_song_collection {
    ($self:ident, $id:expr, |$items:ident, $label:ident| $body:expr) => {{
        for_each_song_collection!(@in $self.library.songs, "song", $id, $items, $label, $body);
        for_each_song_collection!(
            @in $self.library.queue_songs, "queue song", $id, $items, $label, $body
        );
        if let Some(similar) = &mut $self.similar_songs {
            for_each_song_collection!(@in similar.songs, "similar", $id, $items, $label, $body);
        }
        for_each_song_collection!(
            @in $self.albums_page.expansion.children, "album track", $id, $items, $label, $body
        );
        for_each_song_collection!(
            @in $self.playlists_page.expansion.children,
            "playlist track",
            $id,
            $items,
            $label,
            $body
        );
    }};
    (@in $rows:expr, $name:literal, $id:expr, $items:ident, $label:ident, $body:expr) => {
        if $rows.iter().any(|song| song.id == $id) {
            let $items = &mut $rows[..];
            let $label = $name;
            $body
        }
    };
}

/// Info about the currently centered item in the slot list, used by star/rating hotkeys.
pub(in crate::update) struct CenterItemInfo {
    pub id: String,
    pub name: String,
    pub artist: String,
    /// The id of the artist `artist` names: a song's or an album's artist.
    /// `None` for an artist row (the row is the artist) and for a song the
    /// server sent without one.
    pub artist_id: Option<String>,
    pub starred: bool,
    pub rating: u32,
    pub kind: ItemKind,
}

/// The focused list's centered row, resolved once per view for every reader:
/// the star and rating keys, the IPC `selection` record and the IPC
/// `add-to-queue` reply.
pub(in crate::update) enum CenterItem {
    /// A song, album, artist or (Navidrome 0.64+) playlist: the star and
    /// rating keys act on it.
    Rateable(CenterItemInfo),
    /// The same, but its love and rating here are none or an old copy's (Stats,
    /// the History, a song queued from there): the keys ask the server first
    /// ([`Nokkvi::press_mark`]).
    Unread(UnreadItem),
    /// A row Shift+A enqueues that nothing stars or rates: a genre parent,
    /// a playlist on a server that doesn't star them, a Harbour item or
    /// Random row.
    Named(String),
}

impl CenterItem {
    pub(in crate::update) fn into_name(self) -> String {
        match self {
            Self::Rateable(info) => info.name,
            Self::Unread(item) => item.name,
            Self::Named(name) => name,
        }
    }
}

impl Nokkvi {
    /// The centered row where its love and rating are known here.
    #[cfg(test)]
    pub(in crate::update) fn get_center_item_info(&self) -> Option<CenterItemInfo> {
        match self.center_item()? {
            CenterItem::Rateable(info) => Some(info),
            CenterItem::Unread(_) | CenterItem::Named(_) => None,
        }
    }

    /// The centered row of the list the keyboard steers
    /// ([`Self::current_target_view`]): the browsing panel's tab under
    /// browser focus, else the current view.
    pub(in crate::update) fn center_item(&self) -> Option<CenterItem> {
        // `None` is the Similar tab.
        let Some(view) = self.current_target_view() else {
            return self.similar_center_song().map(|song| {
                CenterItem::Rateable(CenterItemInfo {
                    id: song.id.clone(),
                    name: song.title.clone(),
                    artist: song.artist.clone(),
                    artist_id: song.artist_id.clone(),
                    starred: song.starred,
                    rating: song.rating.unwrap_or(0),
                    kind: ItemKind::Song,
                })
            });
        };
        match view {
            View::Queue => {
                let filtered = self.filter_queue_songs();
                self.queue_page
                    .common
                    .get_center_item_index(filtered.len())
                    .and_then(|idx| filtered.get(idx).cloned())
                    .map(|song| {
                        if self.marks.is_unread_in_queue(&song.id) {
                            let shows_heart = self.queue_page.column_visibility.love;
                            return CenterItem::Unread(UnreadItem::queued(&song, shows_heart));
                        }
                        CenterItem::Rateable(CenterItemInfo {
                            id: song.id.clone(),
                            name: song.title.clone(),
                            artist: song.artist.clone(),
                            artist_id: Some(song.artist_id.clone()).filter(|id| !id.is_empty()),
                            starred: song.starred,
                            rating: song.rating.unwrap_or(0),
                            kind: ItemKind::Song,
                        })
                    })
            }
            View::Albums => self
                .albums_page
                .expansion
                .resolve_center(&self.library.albums, &self.albums_page.common, |a| &a.id)
                .map(|entry| {
                    CenterItem::Rateable(match entry {
                        SlotListEntry::Child(song, _) => CenterItemInfo {
                            id: song.id.clone(),
                            name: song.title.clone(),
                            artist: song.artist.clone(),
                            artist_id: song.artist_id.clone(),
                            starred: song.is_starred,
                            rating: song.rating.unwrap_or(0),
                            kind: ItemKind::Song,
                        },
                        SlotListEntry::Parent(album) => CenterItemInfo {
                            id: album.id.clone(),
                            name: album.name.clone(),
                            artist: album.artist.clone(),
                            artist_id: Some(album.artist_id.clone()),
                            starred: album.is_starred,
                            rating: album.rating.unwrap_or(0),
                            kind: ItemKind::Album,
                        },
                    })
                }),
            View::Songs => self
                .songs_page
                .common
                .get_center_item_index(self.library.songs.len())
                .and_then(|idx| self.library.songs.get(idx))
                .map(|song| {
                    CenterItem::Rateable(CenterItemInfo {
                        id: song.id.clone(),
                        name: song.title.clone(),
                        artist: song.artist.clone(),
                        artist_id: song.artist_id.clone(),
                        starred: song.is_starred,
                        rating: song.rating.unwrap_or(0),
                        kind: ItemKind::Song,
                    })
                }),
            View::Artists => self
                .artists_page
                .expansion
                .resolve_center(&self.library.artists, &self.artists_page.common, |a| &a.id)
                .map(|entry| match entry {
                    SlotListEntry::Child(DiscographyRow::Album(album), _) => {
                        CenterItem::Rateable(CenterItemInfo {
                            id: album.id.clone(),
                            name: album.name.clone(),
                            artist: album.artist.clone(),
                            artist_id: Some(album.artist_id.clone()),
                            starred: album.is_starred,
                            rating: album.rating.unwrap_or(0),
                            kind: ItemKind::Album,
                        })
                    }
                    // A release-type section header: Shift+A enqueues its
                    // albums, nothing stars or rates it.
                    SlotListEntry::Child(DiscographyRow::Section(header), _) => {
                        CenterItem::Named(header.group.label().to_string())
                    }
                    SlotListEntry::Parent(artist) => CenterItem::Rateable(CenterItemInfo {
                        id: artist.id.clone(),
                        name: artist.name.clone(),
                        artist: String::new(),
                        artist_id: None,
                        starred: artist.is_starred,
                        rating: artist.rating.unwrap_or(0),
                        kind: ItemKind::Artist,
                    }),
                }),
            View::Playlists => self
                .playlists_page
                .expansion
                .resolve_center(&self.library.playlists, &self.playlists_page.common, |p| {
                    &p.id
                })
                .map(|entry| match entry {
                    SlotListEntry::Child(song, _) => CenterItem::Rateable(CenterItemInfo {
                        id: song.id.clone(),
                        name: song.title.clone(),
                        artist: song.artist.clone(),
                        artist_id: song.artist_id.clone(),
                        starred: song.is_starred,
                        rating: song.rating.unwrap_or(0),
                        kind: ItemKind::Song,
                    }),
                    // A playlist is starred and rated where the server
                    // does that (Navidrome 0.64+); elsewhere the row is
                    // only named, and the keys find nothing on it.
                    SlotListEntry::Parent(playlist) if self.playlists_page.annotations => {
                        CenterItem::Rateable(CenterItemInfo {
                            id: playlist.id.clone(),
                            name: playlist.name.clone(),
                            artist: String::new(),
                            artist_id: None,
                            starred: playlist.is_starred,
                            rating: playlist.rating.unwrap_or(0),
                            kind: ItemKind::Playlist,
                        })
                    }
                    SlotListEntry::Parent(playlist) => CenterItem::Named(playlist.name.clone()),
                }),
            View::Genres => self
                .genres_page
                .expansion
                .resolve_center(&self.library.genres, &self.genres_page.common, |g| &g.id)
                .map(|entry| match entry {
                    SlotListEntry::Child(album, _) => CenterItem::Rateable(CenterItemInfo {
                        id: album.id.clone(),
                        name: album.name.clone(),
                        artist: album.artist.clone(),
                        artist_id: Some(album.artist_id.clone()),
                        starred: album.is_starred,
                        rating: album.rating.unwrap_or(0),
                        kind: ItemKind::Album,
                    }),
                    // Genres themselves can't be starred or rated.
                    SlotListEntry::Parent(genre) => CenterItem::Named(genre.name.clone()),
                }),
            View::History => {
                let row =
                    (self.history_page.common).get_center_item_index(self.history.rows.len())?;
                match self.history.rows.get(row)? {
                    // A day: Shift+A takes its plays, nothing stars or rates it.
                    HistoryRow::Day { day, .. } => {
                        Some(CenterItem::Named(day_label(*day, Day::today()).0))
                    }
                    HistoryRow::More => None,
                    // A run the same way, by its album.
                    row @ HistoryRow::Run { .. } => Some(CenterItem::Named(
                        self.history.run_said(row)?.song.album.clone(),
                    )),
                    HistoryRow::Play(play) | HistoryRow::InRun(play) => {
                        let song = &self.history.song_of(*play)?.song;
                        // Kept with the log, and read again only once it shows.
                        Some(CenterItem::Unread(UnreadItem {
                            drawn: Some(Mark {
                                starred: song.starred,
                                rating: song.rating.unwrap_or(0),
                            }),
                            shows_heart: self.history_page.column_visibility.love,
                            ..UnreadItem::song(song)
                        }))
                    }
                }
            }
            View::Stats => self.stats_center_item(),
            View::Harbour => self.harbour_center_name().map(CenterItem::Named),
            // Nothing centered here is starred, rated or enqueued — a new
            // view must opt in explicitly.
            View::Radios | View::Settings | View::PlaylistEditor => None,
        }
    }

    /// The centered Harbour row's title, for the rows Shift+A enqueues (the
    /// same rows `handle_harbour_slot_list`'s `AddCenterToQueue` arm adds).
    fn harbour_center_name(&self) -> Option<String> {
        use crate::views::harbour::{
            HarbourRow, ShelfStyle, has_random_pick, has_shelf_pick, shelf_title,
        };

        let rows = self.harbour_rows();
        let center = self.harbour_page.common.get_center_item_index(rows.len())?;
        match rows.into_iter().nth(center)? {
            HarbourRow::Item { title, .. } => Some(title),
            // A Random row with no pick drawn yet enqueues nothing.
            HarbourRow::RandomPlay { kind } => {
                has_random_pick(&self.harbour, kind).then(|| kind.title())
            }
            // So does an empty one-press shelf.
            HarbourRow::ShelfPlay { id, .. } => has_shelf_pick(&self.harbour, id)
                .then(|| shelf_title(id, ShelfStyle::OnePress).to_string()),
            // So does the Instant Mix row with nothing to mix from or a build
            // running.
            HarbourRow::InstantMix { from, .. } => {
                crate::views::harbour::instant_mix_runs(&self.harbour, &from)
                    .then(|| crate::views::harbour::INSTANT_MIX_TITLE.to_string())
            }
            HarbourRow::Section { .. } | HarbourRow::Trawl { .. } | HarbourRow::Hint(_) => None,
        }
    }

    /// The artist the focused row names, for the Similar Artists key: the
    /// row itself when it is an artist, else its song's or album's artist.
    /// On Harbour, an artist or song item row. `None` for a row that names
    /// no artist (a playlist or genre parent, a radio station, a shelf or
    /// album row on Harbour). An artist id the server left out comes back
    /// empty; opening the modal for it toasts.
    pub(in crate::update) fn focused_artist(&self) -> Option<crate::views::ArtistRef> {
        use crate::views::ArtistRef;
        if self.current_target_view() == Some(View::Harbour) {
            return self.harbour_center_artist();
        }
        let (kind, id, name, artist_id, artist) = match self.center_item()? {
            CenterItem::Rateable(it) => (it.kind, it.id, it.name, it.artist_id, it.artist),
            CenterItem::Unread(it) => (it.kind, it.id, it.name, it.artist_id, it.artist),
            CenterItem::Named(_) => return None,
        };
        match kind {
            ItemKind::Artist => Some(ArtistRef::new(id, name)),
            ItemKind::Album | ItemKind::Song => {
                Some(ArtistRef::new(artist_id.unwrap_or_default(), artist))
            }
            // A playlist names no artist.
            ItemKind::Playlist => None,
        }
    }

    /// The artist of the centred Harbour row: an artist item, or a song
    /// item's artist. Album rows carry only the album id.
    fn harbour_center_artist(&self) -> Option<crate::views::ArtistRef> {
        use nokkvi_data::types::batch::BatchItem;

        use crate::views::{
            ArtistRef,
            harbour::{HarbourRow, PlayTarget},
        };

        let rows = self.harbour_rows();
        let center = self.harbour_page.common.get_center_item_index(rows.len())?;
        match rows.into_iter().nth(center)? {
            HarbourRow::Item {
                title,
                play: PlayTarget::Item(BatchItem::Artist(id)),
                ..
            } => Some(ArtistRef::new(id, title)),
            HarbourRow::Item {
                play: PlayTarget::Item(BatchItem::Song(song)),
                ..
            } => Some(ArtistRef::of_song(song.artist_id.as_ref(), &song.artist)),
            HarbourRow::Item { .. }
            | HarbourRow::RandomPlay { .. }
            | HarbourRow::ShelfPlay { .. }
            | HarbourRow::Section { .. }
            | HarbourRow::Trawl { .. }
            | HarbourRow::InstantMix { .. }
            | HarbourRow::Hint(_) => None,
        }
    }

    pub(crate) fn handle_toggle_star(&mut self) -> Task<Message> {
        debug!(" ToggleStar (Shift+L) hotkey pressed");

        match self.item_to_mark(UnreadItem::love) {
            Ok(info) => self.toggle_star_of(info),
            Err(task) => task,
        }
    }

    /// What the ring is on, for a key that loves or rates it. `Err` where there
    /// is nothing to, which is said, or where the server is asked first and then
    /// told what `press` comes to.
    fn item_to_mark(
        &mut self,
        press: impl FnOnce(&UnreadItem) -> MarkPress,
    ) -> Result<CenterItemInfo, Task<Message>> {
        match self.center_item() {
            Some(CenterItem::Rateable(info)) => return Ok(info),
            Some(CenterItem::Unread(item)) => {
                let press = press(&item);
                return Err(self.press_mark(item, press));
            }
            Some(CenterItem::Named(_)) | None => {}
        }
        let why = match self.current_target_view() {
            Some(View::Stats) => Some(self.stats_unmarkable()),
            Some(View::History) => self.history_unmarkable(),
            _ => None,
        };
        match why {
            Some(why) => self.toast_info(why),
            None => self.toast_warn("No item selected"),
        }
        Err(Task::none())
    }

    /// Love `info`, or take the love back.
    pub(in crate::update) fn toggle_star_of(&mut self, info: CenterItemInfo) -> Task<Message> {
        let new_starred = !info.starred;
        debug!(
            "  Toggling star for {}: {} - {} (currently: {})",
            info.kind,
            info.name,
            info.artist,
            if info.starred {
                "starred"
            } else {
                "not starred"
            }
        );

        let label = if new_starred {
            "★ Starred"
        } else {
            "☆ Unstarred"
        };
        self.toast_success(format!("{label}: {}", info.name));
        // Confirm with a desktop notification (opt-in) for when the window is
        // minimized / on another workspace — the same rationale as the
        // rating-change notification. The star state always flips on a toggle,
        // so there is no no-op boundary to guard. Kind-agnostic: fires for a
        // centered song, album, or artist alike (an artist carries an empty
        // artist field, which the body handles).
        self.notify_love_changed(&info.name, &info.artist, new_starred);

        self.toggle_star_with_revert_task(info.id, info.kind, new_starred)
    }

    /// Set a song's starred flag in every loaded collection and persist it
    /// to the queue storage: the user's own change, or the restore after the
    /// server refused it. A love's five stars come from
    /// [`Self::handle_song_loved`], once the server has taken the star.
    pub(crate) fn handle_song_starred_status_updated(
        &mut self,
        song_id: String,
        starred: bool,
    ) -> Task<Message> {
        debug!(
            "🔄 Updating starred status for song {} to {}",
            song_id, starred
        );
        self.marks.own.loved(&song_id, starred);
        for_each_song_collection!(self, song_id, |items, label| {
            nokkvi_data::backend::update_starred_in_list(items, &song_id, starred, label);
        });
        self.history
            .update_song(&song_id, |song| song.starred = starred);
        self.stats
            .update_song(&song_id, |song| song.starred = starred);
        self.shell_task(
            move |shell| async move {
                let queue_manager = shell.queue().queue_manager();
                let mut qm = queue_manager.lock().await;
                qm.update_song_starred(&song_id, starred);
            },
            |_| Message::NoOp,
        )
    }

    /// The server took a love on a song: rate it five stars, locally now (the
    /// same handler the rating hotkeys use) and with `setRating` on the
    /// server. Reached only from `star_result_message`'s Ok arm, so a love
    /// the server refused never rates.
    pub(crate) fn handle_song_loved(&mut self, song_id: String) -> Task<Message> {
        let local = self.handle_song_rating_updated(song_id.clone(), 5);
        let (sid, loved) = (song_id.clone(), song_id.clone());
        let write = self.shell_task(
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
                    &sid,
                    5,
                )
                .await
            },
            // One replay for the two events our tagged requests no longer
            // echo, the star's and the rating's. It waits for the second
            // write: whoever reads the song again at the star's would get the
            // rating from before it. The star holds where the rating failed.
            move |result| {
                if let Err(e) = result {
                    if let Some(expired) = crate::update::components::session_expired_message(&e) {
                        return expired;
                    }
                    error!("⭐ Failed to set 5-star rating on loved song: {}", e);
                }
                Message::LibraryChanged(
                    crate::services::navidrome_sse::LibraryChange::for_annotation(
                        ItemKind::Song,
                        song_id,
                    ),
                )
            },
        );
        // Counted before the star is told as through, so a love is through with
        // its stars.
        let write = self.counting_change(ItemKind::Song, &loved, write);
        Task::batch([local, write])
    }

    pub(crate) fn handle_album_starred_status_updated(
        &mut self,
        album_id: String,
        new_starred_status: bool,
    ) -> Task<Message> {
        debug!(
            "🔄 Updating starred status for album {} to {}",
            album_id, new_starred_status
        );
        nokkvi_data::backend::update_starred_in_list(
            &mut self.library.albums,
            &album_id,
            new_starred_status,
            "albums",
        );
        // Update expanded child albums in artists/genres views
        if let Some(album) = self
            .artists_page
            .expanded_albums_mut()
            .find(|a| a.id == album_id)
        {
            album.is_starred = new_starred_status;
        }
        if let Some(album) = self
            .genres_page
            .expansion
            .children
            .iter_mut()
            .find(|a| a.id == album_id)
        {
            album.is_starred = new_starred_status;
        }
        Task::none()
    }

    pub(crate) fn handle_artist_starred_status_updated(
        &mut self,
        artist_id: String,
        new_starred_status: bool,
    ) -> Task<Message> {
        debug!(
            "🔄 Updating starred status for artist {} to {}",
            artist_id, new_starred_status
        );
        nokkvi_data::backend::update_starred_in_list(
            &mut self.library.artists,
            &artist_id,
            new_starred_status,
            "artists",
        );
        Task::none()
    }

    pub(crate) fn handle_playlist_starred_status_updated(
        &mut self,
        playlist_id: String,
        new_starred_status: bool,
    ) -> Task<Message> {
        debug!(
            "🔄 Updating starred status for playlist {} to {}",
            playlist_id, new_starred_status
        );
        nokkvi_data::backend::update_starred_in_list(
            &mut self.library.playlists,
            &playlist_id,
            new_starred_status,
            "playlists",
        );
        Task::none()
    }

    /// Handle increasing the rating of the currently centered item
    pub(crate) fn handle_increase_rating(&mut self) -> Task<Message> {
        self.handle_rating_change(true)
    }

    /// Handle decreasing the rating of the currently centered item
    pub(crate) fn handle_decrease_rating(&mut self) -> Task<Message> {
        self.handle_rating_change(false)
    }

    /// Shared logic for rating increase/decrease
    fn handle_rating_change(&mut self, increase: bool) -> Task<Message> {
        let direction = if increase { "Increase" } else { "Decrease" };
        debug!(" {} rating hotkey pressed", direction);

        let press = MarkPress::Rate { up: increase };
        match self.item_to_mark(|_| press) {
            Ok(info) => {
                let mark = Mark {
                    starred: info.starred,
                    rating: info.rating,
                };
                self.rate_item(info, mark.after(press).rating)
            }
            Err(task) => task,
        }
    }

    /// Give `info` `new_rating` stars.
    pub(in crate::update) fn rate_item(
        &mut self,
        info: CenterItemInfo,
        new_rating: u32,
    ) -> Task<Message> {
        let current_rating = info.rating;

        // Skip if no change (already at boundary)
        let display_name = if info.artist.is_empty() {
            info.name.clone()
        } else {
            format!("{} - {}", info.name, info.artist)
        };
        if new_rating == current_rating {
            debug!(
                "  Rating already at {} for {}, skipping",
                current_rating, display_name
            );
            self.toast_info(format!(
                "Rating already at {current_rating}/5 for {display_name}"
            ));
            return Task::none();
        }

        debug!(
            "  Setting rating for {} {}: {} -> {}",
            info.kind, display_name, current_rating, new_rating
        );

        self.toast_success(format!("⭐ Rated {display_name}: {new_rating}/5"));
        // Confirm the change with a desktop notification (opt-in) for when the
        // window is minimized / on another workspace. Fires for songs, albums,
        // and artists alike — the summary is kind-agnostic. The no-op boundary
        // press returned early above, so this only runs on a real change.
        self.notify_rating_changed(&info.name, &info.artist, new_rating);

        self.set_item_rating_task(info.id, info.kind, new_rating as usize, current_rating)
    }

    /// Update song rating in local state after successful API call
    pub(crate) fn handle_song_rating_updated(
        &mut self,
        song_id: String,
        new_rating: u32,
    ) -> Task<Message> {
        debug!("🔄 Updating rating for song {} to {}", song_id, new_rating);
        self.marks.own.rated(&song_id, new_rating);
        let rating_opt = if new_rating == 0 {
            None
        } else {
            Some(new_rating)
        };
        for_each_song_collection!(self, song_id, |items, label| {
            nokkvi_data::backend::update_rating_in_list(items, &song_id, rating_opt, label);
        });
        self.history
            .update_song(&song_id, |song| song.rating = rating_opt);
        self.stats
            .update_song(&song_id, |song| song.rating = rating_opt);
        // Persist to queue storage
        self.shell_task(
            move |shell| async move {
                let queue_manager = shell.queue().queue_manager();
                let mut qm = queue_manager.lock().await;
                qm.update_song_rating(&song_id, rating_opt);
            },
            |_| Message::NoOp,
        )
    }

    /// Bump a song's play count by 1 across every in-memory song collection,
    /// then persist the new count to the queue manager. Dispatched from
    /// `handle_scrobble_submission_result` on a successful submission so the
    /// UI mirrors what Navidrome just incremented server-side.
    pub(crate) fn handle_song_play_count_incremented(&mut self, song_id: String) -> Task<Message> {
        debug!("🔁 Bumping play count for song {}", song_id);
        for_each_song_collection!(self, song_id, |items, label| {
            nokkvi_data::backend::increment_play_count_in_list(items, &song_id, label);
        });
        self.history.count_play(&song_id);

        self.shell_task(
            move |shell| async move {
                let queue_manager = shell.queue().queue_manager();
                let mut qm = queue_manager.lock().await;
                qm.increment_song_play_count(&song_id);
            },
            |_| Message::NoOp,
        )
    }

    /// Update album rating in local state after successful API call
    pub(crate) fn handle_album_rating_updated(
        &mut self,
        album_id: String,
        new_rating: u32,
    ) -> Task<Message> {
        debug!(
            "🔄 Updating rating for album {} to {}",
            album_id, new_rating
        );
        let rating_opt = if new_rating == 0 {
            None
        } else {
            Some(new_rating)
        };
        nokkvi_data::backend::update_rating_in_list(
            &mut self.library.albums,
            &album_id,
            rating_opt,
            "album",
        );
        // Update expanded child albums in artists/genres views
        if let Some(album) = self
            .artists_page
            .expanded_albums_mut()
            .find(|a| a.id == album_id)
        {
            album.rating = rating_opt;
        }
        if let Some(album) = self
            .genres_page
            .expansion
            .children
            .iter_mut()
            .find(|a| a.id == album_id)
        {
            album.rating = rating_opt;
        }
        Task::none()
    }

    /// Update artist rating in local state after successful API call
    pub(crate) fn handle_artist_rating_updated(
        &mut self,
        artist_id: String,
        new_rating: u32,
    ) -> Task<Message> {
        debug!(
            "🔄 Updating rating for artist {} to {}",
            artist_id, new_rating
        );
        let rating_opt = if new_rating == 0 {
            None
        } else {
            Some(new_rating)
        };
        nokkvi_data::backend::update_rating_in_list(
            &mut self.library.artists,
            &artist_id,
            rating_opt,
            "artist",
        );
        Task::none()
    }

    /// Update playlist rating in local state: the user's own change, or the
    /// restore after the server refused it.
    pub(crate) fn handle_playlist_rating_updated(
        &mut self,
        playlist_id: String,
        new_rating: u32,
    ) -> Task<Message> {
        debug!(
            "🔄 Updating rating for playlist {} to {}",
            playlist_id, new_rating
        );
        let rating_opt = if new_rating == 0 {
            None
        } else {
            Some(new_rating)
        };
        nokkvi_data::backend::update_rating_in_list(
            &mut self.library.playlists,
            &playlist_id,
            rating_opt,
            "playlist",
        );
        Task::none()
    }

    /// The server took nokkvi's own star or rating on a playlist. The row
    /// already shows it (the optimistic update), so the list reloads only
    /// under the two sorts it can reorder, Favorited and Rating, as an
    /// album's does. Under any other sort a reload brings nothing new, and
    /// under Updated At it reshuffles the rows: the server re-evaluates
    /// smart playlists as the list is read, which stamps them updated, and
    /// the row just rated slid out from under the pointer.
    pub(crate) fn handle_playlist_annotated(&mut self, playlist_id: &str) -> Task<Message> {
        use crate::widgets::view_header::SortMode;
        let reorders = matches!(
            self.playlists_page.common.current_sort_mode,
            SortMode::Favorited | SortMode::Rating
        );
        if !reorders || self.library.playlists.is_empty() {
            debug!("⭐ Playlist {playlist_id} annotated: no reload under this sort");
            return Task::none();
        }
        self.reload_playlists_in_background()
    }
}
