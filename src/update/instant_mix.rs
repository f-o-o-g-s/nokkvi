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
//! song is the queue's current song, playing or paused, it keeps its place
//! (a paused one is resumed) and the mix replaces the rest of the queue
//! (`AppService::continue_with_mix`; [`mix_landing`] decides). An album,
//! artist, genre, playlist or multi-selection has no one song to lead with,
//! and Harbour's pre-drawn picks never lead: the queue is the mix.
//!
//! A build is bounded by [`MIX_BUILD_BUDGET`]: one runs at a time, so one
//! that never answered would lock every later ask.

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

/// How a resolved mix lands on the queue ([`mix_landing`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MixLanding {
    /// The mix (behind its lead, when it has one) replaces the queue and
    /// plays from the top.
    Fresh,
    /// The queue's current row stays where it is and the mix replaces the
    /// rest; `resume` un-pauses it.
    KeepCurrent { resume: bool },
}

/// The queue's current song as a landing sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CurrentSong {
    pub id: String,
    pub paused: bool,
}

/// Decide how a resolved mix lands, from what the ask recorded (`ticket`),
/// the song the mix leads with (`lead`, a lone song seed) and the queue's
/// current song now.
///
/// - Asked about the queue's current song: whatever is current by now stays
///   (the track can change while the server answers) and the mix replaces
///   the rest. It is resumed only if it was paused at the ask and still is.
/// - The lead has become the current song since (it was the next row and
///   started on its own): it stays too, since a fresh queue would restart
///   it mid-song.
/// - Anything else: a fresh queue, the lead first when there is one.
pub(crate) fn mix_landing(
    ticket: &MixTicket,
    lead: Option<&str>,
    current: Option<&CurrentSong>,
) -> MixLanding {
    if ticket.keeps_playing {
        let still_paused = current.is_some_and(|song| song.paused);
        return MixLanding::KeepCurrent {
            resume: ticket.resume && still_paused,
        };
    }
    match (lead, current) {
        (Some(lead), Some(current)) if current.id == lead => MixLanding::KeepCurrent {
            resume: current.paused,
        },
        _ => MixLanding::Fresh,
    }
}

/// How long a build may take. Navidrome asks outside services for similar
/// songs and nokkvi's API client sets no read timeout, so a server that
/// accepts a request and never answers would otherwise hold the one build
/// (and every later ask, and Harbour's row) until logout.
pub(crate) const MIX_BUILD_BUDGET: std::time::Duration = std::time::Duration::from_secs(60);

/// Run a build within [`MIX_BUILD_BUDGET`]; past it the build is dropped
/// (its requests with it) and fails like any other.
pub(crate) async fn within_budget<T>(
    build: impl std::future::Future<Output = anyhow::Result<T>>,
) -> anyhow::Result<T> {
    match tokio::time::timeout(MIX_BUILD_BUDGET, build).await {
        Ok(result) => result,
        Err(_elapsed) => Err(anyhow::anyhow!(
            "the server did not answer within {} s",
            MIX_BUILD_BUDGET.as_secs()
        )),
    }
}

/// The song a mix leads with: the seed, when the seeds are one song and the
/// request lets a seed lead (`MixRequest::lead_with_seed`).
pub(crate) fn lone_song(picked: &[BatchItem], lead_with_seed: bool) -> Option<Song> {
    match picked {
        [BatchItem::Song(song)] if lead_with_seed => Some((**song).clone()),
        _ => None,
    }
}

/// The queue a landed mix plays: its lead song, when it has one, then the
/// mix (which never holds the lead: the resolver leaves every seed out).
pub(crate) fn mix_queue(lead: Option<Song>, songs: Vec<Song>) -> Vec<Song> {
    lead.into_iter().chain(songs).collect()
}

/// Resolve the mix for `seeds` without touching the queue.
async fn resolve(
    shell: AppService,
    seeds: MixSeeds,
    lead_with_seed: bool,
) -> anyhow::Result<ResolvedMixSongs> {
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
    let lead = lone_song(&picked, lead_with_seed);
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
            " Building an Instant Mix like {} (keeps the current song: {}, resumes it: {})",
            ticket.like, ticket.keeps_playing, ticket.resume
        );
        self.harbour.instant_mix_building = true;
        // A play that waits for its row was wanted before this one.
        self.forget_waiting_plays();
        self.toast.push(Toast {
            key: Some(BUILDING_TOAST_KEY.to_string()),
            ..Toast::new(
                format!("Building an Instant Mix like {}…", ticket.like),
                ToastLevel::Info,
            )
        });
        let seeds = request.seeds;
        let lead_with_seed = request.lead_with_seed;
        self.shell_task(
            move |shell| within_budget(resolve(shell, seeds, lead_with_seed)),
            move |result| {
                Message::InstantMix(InstantMixMessage::Resolved {
                    ticket,
                    outcome: MixOutcome::of(result),
                })
            },
        )
    }

    /// What the landing needs to know about the ask: the seeds' name, where
    /// the user was, whether the seed is the queue's current song (and
    /// paused), and what was playing (so a mix the user outran can be told).
    pub(crate) fn mix_ticket(&self, request: &MixRequest) -> MixTicket {
        let current = self
            .mix_current_song()
            .filter(|song| request.seeds.is_only_song(&song.id));
        MixTicket {
            like: request.like.clone(),
            keeps_playing: current.is_some(),
            resume: current.is_some_and(|song| song.paused),
            asked_from: self.current_view,
            play_attempt: self.playback.play_attempt.current(),
            station: self.mix_station(),
        }
    }

    /// The queue's current song while it is loaded in the engine (playing or
    /// paused) in queue mode: the row a mix can land behind. Stopped, or on
    /// a station, nothing is.
    pub(crate) fn mix_current_song(&self) -> Option<CurrentSong> {
        if !self.playback.has_track() || !self.active_playback.is_queue() {
            return None;
        }
        let entry_id = self.queue_current.entry_id?;
        let row = self
            .library
            .queue_songs
            .iter()
            .find(|song| song.entry_id == entry_id)?;
        Some(CurrentSong {
            id: row.id.clone(),
            paused: self.playback.paused,
        })
    }

    /// The station the app is tuned to, by stream URL.
    fn mix_station(&self) -> Option<String> {
        self.active_playback
            .radio_station()
            .map(|station| station.stream_url.clone())
    }

    /// Whether the mix asked for with `ticket` is still what the user
    /// wants: no play was started, not even one that waits for its row, and no
    /// other station tuned in since.
    pub(crate) fn mix_still_wanted(&self, ticket: &MixTicket) -> bool {
        self.playback.play_attempt.accepts(ticket.play_attempt)
            && !self.a_play_waits()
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

        let landing = mix_landing(
            &ticket,
            lead.as_deref().map(|song| song.id.as_str()),
            self.mix_current_song().as_ref(),
        );
        debug!(" Instant Mix like {} lands: {landing:?}", ticket.like);
        let landed = ticket.landed_message(self.current_view, self.theater.active);
        // Asked for from the play log, the song that leads is its old copy.
        let old = (lead.as_ref())
            .filter(|_| matches!(ticket.asked_from, View::History | View::Stats))
            .map(|song| song.id.clone());
        let play = self.queue_play_task_settled(
            move |shell| async move {
                match landing {
                    // The lead, if any, is the row that stays.
                    MixLanding::KeepCurrent { resume } => {
                        shell.continue_with_mix(songs).await?;
                        if resume {
                            shell.play().await?;
                        }
                        Ok(())
                    }
                    MixLanding::Fresh => {
                        let queue = mix_queue(lead.map(|song| *song), songs);
                        shell.play_songs(queue, 0, OneShotShuffle::None).await
                    }
                }
            },
            move || landed,
            "Failed to play Instant Mix".into(),
            instant_mix_settled,
        );
        self.reading_marks(old.into_iter().collect(), play)
    }

    /// Instant Mix from the song playing now (the now-playing strip's entry,
    /// and the key where no row is focused). A station has no song to mix
    /// from.
    pub(crate) fn instant_mix_for_playing_track(&mut self) -> Task<Message> {
        let Some(song_id) = self.playing().song_id().map(str::to_owned) else {
            self.toast_warn("No track is currently playing");
            return Task::none();
        };
        let title = self.playing_text().title.to_owned();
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
                AlbumsMessage, ArtistsMessage, GenresMessage, HistoryMessage, PlaylistsMessage,
                QueueMessage, SimilarMessage, SongsMessage, StatsMessage, expansion::SlotListEntry,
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
            View::History => {
                let row = menu_row(&self.history_page.common, self.history.rows.len())?;
                Message::History(HistoryMessage::ContextMenuAction(row, MIX))
            }
            View::Stats => {
                let row = menu_row(&self.stats_page.common, self.stats.rows.len())?;
                self.stats.entry_at(row)?;
                Message::Stats(StatsMessage::ContextMenuAction(row, MIX))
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
                    QueueContextEntry::Library(MIX),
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
    /// In Theater Mode it never switches views: a view switch ends theater,
    /// and theater already shows what plays. Either way a toast names the mix.
    pub(crate) fn landed_message(&self, current_view: View, in_theater: bool) -> Message {
        let next = if current_view == self.asked_from && !in_theater {
            Message::Navigation(NavigationMessage::QueueAfterPlay)
        } else {
            Message::LoadQueue
        };
        Message::Toast(ToastMessage::PushThen(
            Toast::new(
                format!("Playing an Instant Mix like {}", self.like),
                ToastLevel::Success,
            ),
            Box::new(next),
        ))
    }
}
