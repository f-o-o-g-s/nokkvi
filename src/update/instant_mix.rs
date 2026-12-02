//! Instant Mix: songs like what the user picked, played as a fresh queue.
//!
//! One path for every way to ask (a row menu's Instant Mix, its key and CLI
//! verb, Enter on Harbour's row), in two phases:
//!
//! 1. [`Nokkvi::start_instant_mix`] asks the backend to RESOLVE the mix and
//!    changes nothing else. A mix takes seconds on a slow similarity agent,
//!    and for that time the queue, the Playing From header, a progressive
//!    load and a playing station stay exactly as they were. A sticky toast
//!    says a mix is being built; Harbour's row reads "Building…" off the
//!    same flag (`HarbourState::instant_mix_building`: one build at a time).
//! 2. [`InstantMixMessage::Resolved`] lands. A mix that found nothing or
//!    failed toasts and ends there. A mix the user has outrun (another play
//!    or another station since the ask) is dropped. Otherwise the songs
//!    play through `queue_play_task_settled`, like every queue-replacing
//!    play, and the busy flag clears when that play settles.
//!
//! The mix never holds a song it was asked about. A mix asked for ONE song
//! plays that song first, then the songs like it ([`mix_queue`]); when that
//! song is the queue song playing at the ask it simply keeps playing and
//! the mix replaces the rest of the queue (`AppService::continue_with_mix`).
//! An album, artist, genre, playlist or multi-selection has no one song to
//! lead with: the queue is the mix.

use iced::Task;
use nokkvi_data::{
    backend::{app_service::AppService, instant_mix::NO_SEEDS_ERROR},
    types::{
        OneShotShuffle,
        batch::BatchItem,
        song::Song,
        toast::{Toast, ToastLevel},
    },
};
use tracing::{debug, info, warn};

use crate::{
    Nokkvi, View,
    app_message::{
        HarbourLoaderMessage, InstantMixMessage, Message, MixOutcome, MixRequest, MixSeeds,
        MixTicket, NavigationMessage, ResolvedMixSongs, ToastMessage,
    },
};

/// Key of the sticky toast shown while a mix is being built. Dismissed when
/// the build's answer lands and at every session end (a result from an ended
/// session is dropped, so nothing else would take it down).
pub(crate) const BUILDING_TOAST_KEY: &str = "instant_mix_building";

/// The toast a second ask gets while a build runs.
pub(crate) const ALREADY_BUILDING_TOAST: &str = "An Instant Mix is already being built";

/// The toast the key gets on a row (or a view) with nothing to mix from.
pub(crate) const NOTHING_FOCUSED_TOAST: &str = "Nothing here to build an Instant Mix from";

/// The toast for a mix that landed after the user started something else.
pub(crate) const OUTRUN_TOAST: &str = "Instant Mix dropped: something else started playing";

/// Wrap an Instant Mix's last message so its arrival clears the busy flag
/// first (`HarbourLoaderMessage::InstantMixSettled`). A fn item, so it
/// passes as the `settle` hook of `queue_play_task_settled` as is.
pub(crate) fn instant_mix_settled(then: Message) -> Message {
    Message::HarbourLoader(HarbourLoaderMessage::InstantMixSettled(Box::new(then)))
}

/// A queue song's full `Song` for a mix seed, from the queue's song pool
/// (the UI holds only projected rows). A song that left the queue since the
/// ask leaves nothing to mix from.
pub(crate) async fn queued_mix_seed(shell: &AppService, song_id: &str) -> anyhow::Result<Song> {
    shell
        .queue_song(song_id)
        .await
        .ok_or_else(|| anyhow::anyhow!(NO_SEEDS_ERROR))
}

/// The song a mix leads with: the seed, when the seeds are one song.
pub(crate) fn lone_song(picked: &[BatchItem]) -> Option<Song> {
    match picked {
        [BatchItem::Song(song)] => Some((**song).clone()),
        _ => None,
    }
}

/// The queue a landed mix plays: its lead song, when it has one, then the
/// mix (which never holds the lead: the resolver leaves every seed out).
pub(crate) fn mix_queue(lead: Option<Song>, songs: Vec<Song>) -> Vec<Song> {
    lead.into_iter().chain(songs).collect()
}

/// Resolve the mix for `seeds` without touching the queue.
async fn resolve(shell: AppService, seeds: MixSeeds) -> anyhow::Result<ResolvedMixSongs> {
    let picked = match seeds {
        MixSeeds::Items(items) => items,
        MixSeeds::QueueSongs(ids) => {
            let mut songs = Vec::with_capacity(ids.len());
            for id in &ids {
                // A row removed since the ask is skipped; none left is the
                // resolver's "nothing to build a mix from".
                if let Some(song) = shell.queue_song(id).await {
                    songs.push(BatchItem::Song(Box::new(song)));
                }
            }
            songs
        }
    };
    let lead = lone_song(&picked);
    let songs = shell.resolve_instant_mix(picked).await?;
    Ok((lead, songs))
}

impl Nokkvi {
    /// Start building an Instant Mix for `request`. Changes nothing but the
    /// busy flag and the sticky toast; the play happens when the mix lands
    /// (module docs). A second ask while one builds only says so.
    pub(crate) fn start_instant_mix(&mut self, request: MixRequest) -> Task<Message> {
        if self.harbour.instant_mix_building {
            self.toast_info(ALREADY_BUILDING_TOAST);
            return Task::none();
        }
        if request.seeds.is_empty() {
            self.toast_info(NO_SEEDS_ERROR);
            return Task::none();
        }
        let ticket = self.mix_ticket(&request);
        info!(
            " Building an Instant Mix like {} (keeps the playing song: {})",
            ticket.like, ticket.keeps_playing
        );
        self.harbour.instant_mix_building = true;
        self.toast.push(Toast {
            key: Some(BUILDING_TOAST_KEY.to_string()),
            ..Toast::new(
                format!("Building an Instant Mix like {}…", ticket.like),
                ToastLevel::Info,
            )
        });
        let seeds = request.seeds;
        self.shell_task(
            move |shell| resolve(shell, seeds),
            move |result| {
                Message::InstantMix(InstantMixMessage::Resolved {
                    ticket,
                    outcome: MixOutcome::of(result),
                })
            },
        )
    }

    /// What the landing needs to know about the ask: the seeds' name, where
    /// the user was, whether the seed is the song playing, and what was
    /// playing (so a mix the user outran can be told).
    pub(crate) fn mix_ticket(&self, request: &MixRequest) -> MixTicket {
        let playing = self.instant_mix_playing();
        let keeps_playing = playing
            .as_ref()
            .is_some_and(|p| request.seeds.is_only_song(&p.song_id));
        MixTicket {
            like: request.like.clone(),
            keeps_playing,
            asked_from: self.current_view,
            play_attempt: self.playback.play_attempt.current(),
            station: self.mix_station(),
        }
    }

    /// The station the app is tuned to, by stream URL.
    fn mix_station(&self) -> Option<String> {
        self.active_playback
            .radio_station()
            .map(|station| station.stream_url.clone())
    }

    /// Whether the mix asked for with `ticket` is still what the user
    /// wants: no play was started and no other station tuned in since.
    pub(crate) fn mix_still_wanted(&self, ticket: &MixTicket) -> bool {
        self.playback.play_attempt.accepts(ticket.play_attempt)
            && self.mix_station() == ticket.station
    }

    pub(crate) fn handle_instant_mix_message(&mut self, msg: InstantMixMessage) -> Task<Message> {
        match msg {
            InstantMixMessage::Resolved { ticket, outcome } => {
                self.handle_instant_mix_resolved(ticket, outcome)
            }
        }
    }

    /// A build's answer landed: play the mix, or say why not. Every arm but
    /// the play clears the busy flag here; the play clears it when it
    /// settles.
    fn handle_instant_mix_resolved(
        &mut self,
        ticket: MixTicket,
        outcome: MixOutcome,
    ) -> Task<Message> {
        self.toast.dismiss_key(BUILDING_TOAST_KEY);
        let (lead, songs) = match outcome {
            MixOutcome::Songs { lead, songs } => (lead, songs),
            MixOutcome::NothingFound => {
                self.harbour.instant_mix_building = false;
                self.toast_warn(format!("No songs like {} found", ticket.like));
                return Task::none();
            }
            MixOutcome::SessionExpired => {
                self.harbour.instant_mix_building = false;
                return self.handle_session_expired();
            }
            MixOutcome::Failed(reason) => {
                self.harbour.instant_mix_building = false;
                warn!(" Instant Mix like {} failed: {reason}", ticket.like);
                self.toast_error(format!("Failed to build Instant Mix: {reason}"));
                return Task::none();
            }
        };
        if !self.mix_still_wanted(&ticket) {
            self.harbour.instant_mix_building = false;
            debug!(" Instant Mix like {} dropped: outrun", ticket.like);
            self.toast_info(OUTRUN_TOAST);
            return Task::none();
        }

        let landed = ticket.landed_message(self.current_view);
        let keeps_playing = ticket.keeps_playing;
        self.queue_play_task_settled(
            move |shell| async move {
                if keeps_playing {
                    // The lead is the row that plays: it stays where it is.
                    shell.continue_with_mix(songs).await.map(|_added| ())
                } else {
                    let queue = mix_queue(lead.map(|song| *song), songs);
                    shell.play_songs(queue, 0, OneShotShuffle::None).await
                }
            },
            move || landed,
            "Failed to play Instant Mix".into(),
            instant_mix_settled,
        )
    }

    /// Instant Mix from the song playing now (the now-playing strip's entry,
    /// and the key where no row is focused). A station has no song to mix
    /// from.
    pub(crate) fn instant_mix_for_playing_track(&mut self) -> Task<Message> {
        let song_id = if self.active_playback.is_radio() {
            None
        } else {
            self.scrobble.current_song_id.clone()
        };
        let Some(song_id) = song_id else {
            self.toast_warn("No track is currently playing");
            return Task::none();
        };
        let title = self.playback.title.clone();
        self.start_instant_mix(MixRequest::for_queue_song(song_id, &title))
    }
}

/// What the Instant Mix key asks for, read off the focused pane before
/// anything is mutated ([`Nokkvi::focused_mix_ask`]).
enum FocusedMix {
    /// A row with the entry in its menu: the menu's own message for that
    /// row, so the key and a right-click resolve the same rows.
    Menu(Message),
    /// A Harbour item row (Harbour has no row menus).
    Request(MixRequest),
    /// Harbour's Instant Mix row: its Enter.
    HarbourRow,
}

impl Nokkvi {
    /// The Instant Mix key (Ctrl+M) and `nokkvi instant-mix`: the row menus'
    /// Instant Mix for the focused row of the focused pane, or for the
    /// ticked rows as one mix, as Shift+A takes them. A row or a view with
    /// nothing to mix from says so.
    pub(crate) fn handle_instant_mix_hotkey(&mut self) -> Task<Message> {
        match self.focused_mix_ask() {
            // Run in this same update, like Ctrl+D's menu twin: a reload
            // landing in between would re-point the row.
            Some(FocusedMix::Menu(message)) => self.update(message),
            Some(FocusedMix::Request(request)) => self.start_instant_mix(request),
            Some(FocusedMix::HarbourRow) => {
                self.handle_harbour(crate::views::HarbourMessage::SlotList(
                    crate::widgets::SlotListPageMessage::ActivateCenter(false),
                ))
            }
            None => {
                self.toast_warn(NOTHING_FOCUSED_TOAST);
                Task::none()
            }
        }
    }

    /// The focused pane's Instant Mix ask. Exhaustive over `View`, so a new
    /// view decides whether its rows mix.
    fn focused_mix_ask(&self) -> Option<FocusedMix> {
        use crate::{
            views::{
                AlbumsMessage, ArtistsMessage, GenresMessage, PlaylistsMessage, QueueMessage,
                SimilarMessage, SongsMessage, expansion::SlotListEntry,
                playlists::PlaylistContextEntry, queue::QueueContextEntry,
            },
            widgets::{SlotListPageState, context_menu::LibraryContextEntry},
        };
        const MIX: LibraryContextEntry = LibraryContextEntry::InstantMix;

        /// The row the menu entry is "clicked" on: one of the ticked rows,
        /// which keeps the selection whole through the menu's batch
        /// resolution, else the focused row.
        fn menu_row(common: &SlotListPageState, total: usize) -> Option<usize> {
            common
                .activation_batch()
                .and_then(|batch| batch.first().copied())
                .or_else(|| common.get_center_item_index(total))
        }

        let Some(view) = self.current_target_view() else {
            // The Similar tab, under browser focus.
            let total = self.similar_songs.as_ref().map_or(0, |s| s.songs.len());
            let row = menu_row(&self.similar_page.common, total)?;
            return Some(FocusedMix::Menu(Message::Similar(
                SimilarMessage::ContextMenuAction(row, MIX),
            )));
        };
        let message = match view {
            View::Albums => {
                let page = &self.albums_page;
                let total = page.expansion.flattened_len(&self.library.albums);
                let row = menu_row(&page.common, total)?;
                Message::Albums(AlbumsMessage::ContextMenuAction(row, MIX))
            }
            View::Artists => {
                let page = &self.artists_page;
                let total = page.expansion.flattened_len(&self.library.artists);
                let row = menu_row(&page.common, total)?;
                Message::Artists(ArtistsMessage::ContextMenuAction(row, MIX))
            }
            View::Genres => {
                let page = &self.genres_page;
                let total = page.expansion.flattened_len(&self.library.genres);
                let row = menu_row(&page.common, total)?;
                Message::Genres(GenresMessage::ContextMenuAction(row, MIX))
            }
            View::Songs => {
                let row = menu_row(&self.songs_page.common, self.library.songs.len())?;
                Message::Songs(SongsMessage::ContextMenuAction(row, MIX))
            }
            View::Playlists => {
                let page = &self.playlists_page;
                let playlists = &self.library.playlists;
                let total = page.expansion.flattened_len(playlists);
                let row = menu_row(&page.common, total)?;
                // A playlist row and a track row carry different menus.
                match page.expansion.get_entry_at(row, playlists, |p| &p.id)? {
                    SlotListEntry::Parent(_) => {
                        Message::Playlists(PlaylistsMessage::PlaylistContextAction(
                            row,
                            PlaylistContextEntry::Library(MIX),
                        ))
                    }
                    SlotListEntry::Child(..) => {
                        Message::Playlists(PlaylistsMessage::ContextMenuAction(row, MIX))
                    }
                }
            }
            View::Queue => {
                let total = self.filter_queue_songs().len();
                let row = menu_row(&self.queue_page.common, total)?;
                Message::Queue(QueueMessage::ContextMenuAction(
                    row,
                    QueueContextEntry::InstantMix,
                ))
            }
            View::Harbour => return self.harbour_mix_ask(),
            // A station is no seed, and neither view lists library rows.
            View::Radios | View::Settings | View::PlaylistEditor => return None,
        };
        Some(FocusedMix::Menu(message))
    }

    /// The centred Harbour row's ask: an item row mixes from its item, the
    /// Instant Mix row runs its own Enter. Shelves, the Random rows, the
    /// Trawl door and a genre pick known only by name have no one seed.
    fn harbour_mix_ask(&self) -> Option<FocusedMix> {
        use nokkvi_data::types::trawl::TrawlSeed;

        use crate::views::harbour::{HarbourRow, PlayTarget};

        let rows = self.harbour_rows();
        let center = self.harbour_page.common.get_center_item_index(rows.len())?;
        match rows.into_iter().nth(center)? {
            HarbourRow::Item {
                title,
                subtitle,
                play: PlayTarget::Item(item),
                ..
            } => MixRequest::from_seeds(vec![TrawlSeed::new(item, title, subtitle)])
                .map(FocusedMix::Request),
            HarbourRow::InstantMix { .. } => Some(FocusedMix::HarbourRow),
            HarbourRow::Item { .. }
            | HarbourRow::RandomPlay { .. }
            | HarbourRow::ShelfPlay { .. }
            | HarbourRow::Section { .. }
            | HarbourRow::Trawl { .. }
            | HarbourRow::Hint(_) => None,
        }
    }
}

impl MixTicket {
    /// The message a played mix ends on: the Queue view, as after any play,
    /// while the user is still on the view they asked from; if they moved on
    /// while it was built they stay there and the queue reloads behind them.
    /// Either way a toast names the mix.
    pub(crate) fn landed_message(&self, current_view: View) -> Message {
        let next = if current_view == self.asked_from {
            Message::Navigation(NavigationMessage::SwitchView(View::Queue))
        } else {
            Message::LoadQueue
        };
        Message::Toast(ToastMessage::PushThen(
            Toast::new(
                format!("Instant Mix: songs like {}", self.like),
                ToastLevel::Success,
            ),
            Box::new(next),
        ))
    }
}
