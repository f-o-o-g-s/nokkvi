//! Theater Mode — the now-playing layout: the slot list, the toolbar and the
//! nav leave the window, which shows only the playing track's cover with its
//! over-cover visualizer and lyrics.
//!
//! `Nokkvi::enter_theater` is the single entry point: every way in (F11, the
//! Queue cover's corner icon and menu row, the `theater` IPC verb) calls it. Entering and leaving are both unmount edges; see
//! the two methods for what each one clears.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use iced::{Task, widget::image::Handle};
use nokkvi_data::types::{hotkey_config::HotkeyAction, player_settings::TheaterControls};

// The theater tests name the slide's length through this module.
#[cfg(test)]
pub(crate) use crate::state::SLIDE_DURATION;
// The hold, the slide and its easing are every transient bar's
// (`state::transient_chrome`); theater's bar is one of them.
pub(crate) use crate::state::{HIDE_DELAY, slide_offset};
use crate::{
    Nokkvi, Screen,
    app_message::{Message, TheaterMessage},
    state::{ChromeMotion, TheaterState, TransientChrome},
    update::layout::{LyricsHost, OverCoverHost, PlayingSurface},
};

/// How long after an exit's restore request a contradicting mode report is
/// treated as the compositor not having caught up yet.
pub(crate) const RESTORE_SETTLE: Duration = Duration::from_secs(1);

/// The prior mode to record on entry. `reported` is the window's answer;
/// when an exit asked for a different mode within [`RESTORE_SETTLE`], the
/// answer is stale (Wayland reports the compositor's last reply) and the
/// requested mode is the truth.
pub(crate) fn effective_prior_mode(
    reported: iced::window::Mode,
    restore_sent: Option<(iced::window::Mode, Instant)>,
    now: Instant,
) -> iced::window::Mode {
    match restore_sent {
        Some((requested, at))
            if requested != reported && now.saturating_duration_since(at) < RESTORE_SETTLE =>
        {
            requested
        }
        _ => reported,
    }
}

/// Where the chrome should be right now. `AutoHide` shows it while the
/// window has focus and something holds it (the pointer on the bar or the exit
/// icon, an open overlay menu, what holds the Now Playing card:
/// `Nokkvi::theater_chrome_target`), or there was activity within
/// [`HIDE_DELAY`].
pub(crate) fn chrome_target(
    state: &TheaterState,
    now: Instant,
    held: bool,
    setting: TheaterControls,
) -> bool {
    match setting {
        TheaterControls::AlwaysShown => true,
        TheaterControls::AlwaysHidden => false,
        TheaterControls::AutoHide => state.window_focused && (held || activity_recent(state, now)),
    }
}

/// Activity within [`HIDE_DELAY`] of `now`.
fn activity_recent(state: &TheaterState, now: Instant) -> bool {
    state
        .last_activity
        .is_some_and(|at| now.saturating_duration_since(at) < HIDE_DELAY)
}

/// Whether the cursor hides over the theater panel. Its own rule,
/// independent of focus and of the controls setting: with the bar always
/// hidden the user must still be able to aim a right-click, and a pointer
/// moved over an unfocused window must show.
pub(crate) fn cursor_hidden(state: &TheaterState, now: Instant, menu_open: bool) -> bool {
    state.active && !menu_open && !activity_recent(state, now)
}

/// Per-frame step (from the frame tick): flip the chrome when its target
/// changed, recording the offset it leaves from. The only place the chrome
/// flips.
pub(crate) fn tick(app: &mut Nokkvi, now: Instant) {
    if !app.theater.active {
        return;
    }
    app.step_theater_split(now);
    let target = app.theater_chrome_target(now);
    app.theater.steer(target, now);
    if !target {
        // The pointer that rested somewhere as the card went is parked there.
        app.theater.pointer_aims = false;
    }
}

/// What a hotkey does while Theater Mode is active. See
/// [`theater_key_policy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TheaterKeyPolicy {
    /// Acts as normal and stays in theater.
    Passthrough,
    /// Leaves theater, then runs the key against the restored layout.
    ExitThenPerform,
    /// Leaves theater and swallows the key.
    ExitOnly,
}

/// Classify a hotkey action for Theater Mode. Exhaustive on purpose: a new
/// action fails to compile until someone decides what it does here.
///
/// The rule: a key that drives playback or the now-playing surfaces stays;
/// a key that navigates, opens something the user will see, or acts on the
/// PLAYING track leaves and then runs; a key that would act on a row of the
/// hidden list, or edit a hidden Settings row, only leaves. Never mutate
/// blind.
pub(crate) fn theater_key_policy(action: HotkeyAction) -> TheaterKeyPolicy {
    use HotkeyAction as A;
    use TheaterKeyPolicy as P;
    match action {
        A::TogglePlay
        | A::ToggleRandom
        | A::ToggleRepeat
        | A::ToggleConsume
        | A::ToggleAutoplay
        | A::TogglePrivateMode
        | A::ToggleSoundEffects
        | A::CycleVisualization
        | A::NextVisualizerPreset
        | A::PreviousVisualizerPreset
        | A::ToggleVisualizerPresetLock
        | A::ChooseVisualizerPreset
        | A::ToggleEqModal
        | A::ToggleCrossfade
        | A::ToggleLyrics
        | A::ToggleBitPerfect
        | A::SeekBackward
        | A::SeekForward
        | A::ToggleTheater
        // The switcher is a modal over the panel, like the EQ.
        | A::SwitchAccount
        | A::Escape
        | A::MediaPlayPause
        | A::MediaPause
        | A::MediaStop
        | A::MediaNextTrack
        | A::MediaPreviousTrack
        // The panes are behind the panel: `handle_focus_neighbour` moves
        // nothing in theater, and Ctrl+Arrow did nothing there before it had
        // a binding, so it must not start leaving theater.
        | A::FocusPaneLeft
        | A::FocusPaneRight
        | A::FocusPaneUp
        | A::FocusPaneDown
        // A pane's tabs are behind the panel too.
        | A::NextPaneTab
        | A::PrevPaneTab
        // The zoom scales the panel and the bar alike.
        | A::ZoomIn
        | A::ZoomInShifted
        | A::ZoomOut
        | A::ZoomReset => P::Passthrough,
        A::SwitchToQueue
        | A::SwitchToAlbums
        | A::SwitchToArtists
        | A::SwitchToSongs
        | A::SwitchToGenres
        | A::SwitchToPlaylists
        | A::SwitchToRadios
        | A::SwitchToHistory
        | A::SwitchToStats
        | A::SwitchToHarbour
        | A::GoHome
        | A::SwitchToSettings
        | A::FocusSearch
        | A::ToggleBrowsingPanel
        // The panes are behind the panel: leave, then open their editor.
        | A::EditLayout
        | A::CenterOnPlaying
        | A::OpenTrawl
        | A::Roulette
        | A::NewSmartPlaylist
        | A::RefreshView
        | A::SaveQueueAsPlaylist
        | A::FindSimilar
        | A::FindTopSongs
        | A::FocusNavigation => P::ExitThenPerform,
        A::SlotListUp
        | A::SlotListDown
        | A::Activate
        | A::ExpandCenter
        | A::ShufflePlay
        | A::AddToQueue
        | A::RemoveFromQueue
        | A::ClearQueue
        | A::ToggleStar
        | A::IncreaseRating
        | A::DecreaseRating
        | A::GetInfo
        | A::SimilarArtists
        | A::InstantMix
        | A::MoveTrackUp
        | A::MoveTrackDown
        | A::TrawlSaveAsPlaylist
        | A::EditCenteredPlaylist
        | A::PrevSortMode
        | A::NextSortMode
        | A::ToggleSortOrder
        | A::EditUp
        | A::EditDown
        | A::ResetToDefault
        | A::SettingsCategoryNext
        | A::SettingsCategoryPrev => P::ExitOnly,
    }
}

/// The theater panel's cover: the frosted lyrics backdrop when the caller
/// passes one, else the large art, else the mini, all keyed by `key` (the
/// playing album id, or the playing station id for radio). Pure, so the
/// lookup order is testable without rendering. Callers pass `blurred` only
/// while the lyrics layer shows: the frost is not transport-gated, and a
/// stopped panel would otherwise show a scrim with nothing on it.
pub(crate) fn theater_cover<'a>(
    large: &'a HashMap<String, Handle>,
    mini: &'a HashMap<String, Handle>,
    blurred: Option<&'a Handle>,
    key: Option<&str>,
) -> Option<&'a Handle> {
    blurred.or_else(|| key.and_then(|k| large.get(k).or_else(|| mini.get(k))))
}

/// Clear what a slot-list page's `on_exit` / blur would have cleared, for a
/// page whose widgets are about to unmount under Theater Mode.
fn clear_unmounting_list_state(common: &mut crate::widgets::SlotListPageState) {
    common.reset_reveal_locks();
    // The box unmounts whether or not auto-hide is on, so this cannot go
    // through `clear_all_search_input_focus` (which returns early when
    // auto-hide is off).
    common.search_input_focused = false;
    // A row's hover clears only on `on_exit`, which cannot fire once the row
    // unmounts; a stale one would let a click-drag on the cover arm a
    // cross-pane drag of a hidden row, or aim a drop from the browser at a
    // hidden editor row.
    common.slot_list.hovered_slot = None;
}

impl Nokkvi {
    pub(crate) fn handle_theater(&mut self, msg: TheaterMessage) -> Task<Message> {
        match msg {
            TheaterMessage::Toggle => self.toggle_theater(),
            TheaterMessage::Exit => self.exit_theater(),
            TheaterMessage::Activity => {
                self.stamp_theater_activity();
                self.theater.pointer_aims = self.theater.active && self.theater.window_focused;
                Task::none()
            }
            TheaterMessage::Wheel => {
                self.handle_theater_wheel();
                Task::none()
            }
            TheaterMessage::PriorModeKnown(id, prior) => self.handle_prior_window_mode(id, prior),
            TheaterMessage::CornerHover(hovered) => {
                if self.theater.active {
                    self.theater.corner_hovered = hovered;
                }
                Task::none()
            }
            TheaterMessage::BarHover(hovered) => {
                // Only while active: a stray exit from an unmounting bar must
                // not re-arm a flag the exit edge just cleared.
                if self.theater.active {
                    self.theater.bar_hovered = hovered;
                }
                Task::none()
            }
        }
    }

    pub(crate) fn toggle_theater(&mut self) -> Task<Message> {
        if self.theater.active {
            self.exit_theater()
        } else {
            self.enter_theater()
        }
    }

    /// The single entry point. No-op off the Home screen or when already
    /// active. Entering unmounts the slot list, its header and the split view,
    /// so every flag their `on_exit` / `on_close` would have cleared is
    /// cleared here; the search query, the split view, the editor and the
    /// current view are left alone for the way back.
    pub(crate) fn enter_theater(&mut self) -> Task<Message> {
        if self.screen != Screen::Home || self.theater.active {
            return Task::none();
        }
        self.theater.active = true;
        let now = Instant::now();
        self.theater.last_activity = Some(now);
        self.theater.bar_hovered = false;
        self.theater.corner_hovered = false;
        self.theater.pointer_aims = false;
        // The home layout's card goes, and sends no leave.
        self.card_hold = crate::state::CardHold::default();
        self.theater.chrome = ChromeMotion::Shown {
            since: now,
            from: 0.0,
        };

        // The light opens in the cover's colors where they are known already.
        let cover_colors = self.dynamic_accent_tick();
        self.snap_theater_split(now);

        self.open_menu = None;
        // The nav bar it would highlight is hidden.
        self.nav_focus = None;
        self.clear_stranded_within_list_drag();
        self.cancel_roulette_restoring_offset();
        self.cancel_cross_pane_drag();
        // A find-and-expand chain would land its expansion on a hidden row.
        self.cancel_pending_expand();
        for common in self.all_slot_list_commons_mut() {
            clear_unmounting_list_state(common);
        }
        if let Some(editor) = self.playlist_editor.as_mut() {
            clear_unmounting_list_state(&mut editor.common);
        }
        // The queue toolbar's playlist identity unmounts with the queue.
        self.queue_page.collapse_playlist_strip();

        // Theater Fills the Screen: ask the window for its current mode; the
        // answer (`PriorModeKnown`) records it and goes fullscreen.
        let window_mode = match self.main_window_id {
            Some(id) if self.settings.theater_window_fullscreen => iced::window::mode(id)
                .map(move |prior| Message::Theater(TheaterMessage::PriorModeKnown(id, prior))),
            _ => Task::none(),
        };

        // Theater may be entered from a view that is not a lyrics surface, so
        // the playing track's cover and lyrics may never have been fetched.
        Task::batch([
            window_mode,
            cover_colors,
            self.theater_large_art_task().unwrap_or_else(Task::none),
            self.lyrics_kick_if_unresolved(),
        ])
    }

    /// Leave Theater Mode. Also an unmount edge: the theater panel's menu
    /// closes with it. Never touches the current view, the browsing panel,
    /// the editor or any search query.
    pub(crate) fn exit_theater(&mut self) -> Task<Message> {
        if !self.leave_theater_state() {
            return Task::none();
        }
        // The layout rules held off while it was up (`settle_auto_layout`).
        let ruled = self.auto_layout_timer();
        // Restore the window mode Theater Fills the Screen replaced. Taken even
        // without a window, so a stale prior never outlives this exit.
        let restored = match (self.theater.prior_window_mode.take(), self.main_window_id) {
            (Some(prior), Some(id)) => {
                self.theater.restore_sent = Some((prior, Instant::now()));
                iced::window::set_mode(id, prior)
            }
            _ => Task::none(),
        };
        Task::batch([ruled, restored])
    }

    /// Keep the bar and the cursor on screen for another [`HIDE_DELAY`].
    pub(crate) fn stamp_theater_activity(&mut self) {
        if self.theater.active {
            self.theater.last_activity = Some(Instant::now());
        }
    }

    /// The Theater Controls setting.
    pub(crate) fn theater_controls(&self) -> TheaterControls {
        self.settings.theater_controls
    }

    /// Theater Fills the Screen, second half: the window's mode is known.
    /// Store it for the exit and go fullscreen, but only while theater is
    /// still active on that same window: a fast double toggle lands this
    /// after the exit, and a stale window may already be gone. Applying
    /// fullscreen here rather than chaining it after the query is what keeps
    /// a double toggle from leaving the window stuck fullscreen.
    fn handle_prior_window_mode(
        &mut self,
        id: iced::window::Id,
        prior: iced::window::Mode,
    ) -> Task<Message> {
        if !self.theater.active
            || self.main_window_id != Some(id)
            || self.theater.prior_window_mode.is_some()
        {
            return Task::none();
        }
        self.theater.prior_window_mode = Some(effective_prior_mode(
            prior,
            self.theater.restore_sent,
            Instant::now(),
        ));
        iced::window::set_mode(id, iced::window::Mode::Fullscreen)
    }

    /// Leave theater for a window that is about to close (to the tray or on
    /// quit): the recorded window mode is dropped rather than restored, so
    /// no mode change is sent to a closing window and the next window opens
    /// normally.
    pub(crate) fn exit_theater_for_closing_window(&mut self) {
        self.theater.prior_window_mode = None;
        self.leave_theater_state();
    }

    /// The state half of leaving theater, shared by both exits. Returns
    /// whether theater was active.
    fn leave_theater_state(&mut self) -> bool {
        if !self.theater.active {
            return false;
        }
        self.theater.active = false;
        self.theater.split = crate::state::TheaterSplit::default();
        // The bar unmounts, so its `on_exit` may never fire.
        self.theater.bar_hovered = false;
        self.theater.corner_hovered = false;
        self.theater.pointer_aims = false;
        self.card_hold = crate::state::CardHold::default();
        self.open_menu = None;
        true
    }

    /// [`theater_key_policy`] refined by the hidden state: a toggle whose
    /// target is already on behind theater (Settings' key over a hidden
    /// Settings view, the split-view key with the split view open, the layout
    /// editor's with the editor open) only leaves, which reveals that target instead of toggling it away unseen.
    pub(crate) fn theater_key_policy_here(&self, action: HotkeyAction) -> TheaterKeyPolicy {
        let already_on = match action {
            HotkeyAction::SwitchToSettings => self.current_view == crate::View::Settings,
            HotkeyAction::ToggleBrowsingPanel => self.browsing_panel.is_some(),
            HotkeyAction::EditLayout => self.layout.editing,
            _ => false,
        };
        // Up and Down set the volume there (`theater_volume_key`).
        let sets_volume = matches!(action, HotkeyAction::EditUp | HotkeyAction::EditDown)
            && self.theater_card().is_some();
        match theater_key_policy(action) {
            TheaterKeyPolicy::ExitOnly if sets_volume => TheaterKeyPolicy::Passthrough,
            TheaterKeyPolicy::ExitThenPerform if already_on => TheaterKeyPolicy::ExitOnly,
            policy => policy,
        }
    }

    /// Close the overlay menus anchored to the bar. The bar slides away while
    /// the window is unfocused and would leave them hanging at the edge; the
    /// panel's own menu stays because the panel does not move.
    pub(crate) fn close_theater_bar_menus(&mut self) {
        if self.theater.active
            && self
                .open_menu
                .as_ref()
                .is_some_and(|menu| menu.anchor() == crate::app_message::MenuAnchor::Chrome)
        {
            self.open_menu = None;
        }
    }

    /// What the hidden layout would show: the view, the split view's tab and
    /// whether an editor session is open. The root `update` leaves theater
    /// when a message changes it.
    pub(crate) fn theater_route_snapshot(
        &self,
    ) -> (crate::View, Option<crate::views::BrowsingView>, bool) {
        (
            self.current_view,
            self.browsing_panel.as_ref().map(|p| p.active_view),
            self.playlist_editor.is_some(),
        )
    }

    /// Load the playing song's cover at full size when the large LRU is
    /// cold, for every surface that draws it (Theater Mode, the playing
    /// panes, the queue's own panel): without this the panel would upscale
    /// the 80 px thumbnail. It calls the loader directly, as a load for the
    /// playing song does (gotchas/artwork-panel.md).
    pub(crate) fn theater_large_art_task(&mut self) -> Option<Task<Message>> {
        let album_id = self.current_queue_song_cover_key()?;
        if self.artwork.large_artwork.snapshot.contains_key(album_id) {
            return None;
        }
        let album_id = album_id.to_owned();
        Some(self.handle_load_large_artwork(album_id))
    }

    /// Whether Theater Mode's panel draws the black backdrop instead of the
    /// cover (the Cover Art setting).
    pub(crate) fn theater_cover_hidden() -> bool {
        Self::now_playing_cover_hidden(true)
    }

    /// Whether a now-playing panel draws the backdrop instead of the cover
    /// (the Cover Art setting): Theater Mode's, or the pane layout's.
    pub(crate) fn now_playing_cover_hidden(in_theater: bool) -> bool {
        crate::theme::artwork_cover().hides_cover(in_theater)
    }

    /// Whether `surface` draws the backdrop where its cover would be: the
    /// Cover Art setting for Theater Mode, the Now Playing panel and the
    /// Browsing Art pane, always for the Visualizer and Lyrics panels (which
    /// show no cover). Never for a Now Playing panel that leaves both layers
    /// to other panes ([`Self::now_playing_is_cover_alone`]): it is the cover
    /// alone, which the Cover pane was, and that one showed its cover
    /// whatever the setting hid.
    pub(crate) fn playing_cover_hidden(&self, surface: PlayingSurface) -> bool {
        match surface {
            PlayingSurface::Theater => Self::now_playing_cover_hidden(true),
            PlayingSurface::NowPlaying => {
                !self.now_playing_is_cover_alone() && Self::now_playing_cover_hidden(false)
            }
            PlayingSurface::Artwork => Self::now_playing_cover_hidden(false),
            PlayingSurface::Visualizer | PlayingSurface::Lyrics => true,
        }
    }

    /// Whether the Now Playing panel draws neither of its layers because
    /// other panes draw both: the lyrics and the over-cover visualizer each
    /// have a host on screen that is not Now Playing (`lyrics_yields`,
    /// `over_cover_yields`). A layer merely switched off still has Now
    /// Playing as its host, so this is the layout, not the lyrics or the
    /// visualizer mode. False without panes and in Theater Mode, where no
    /// pane hosts anything.
    fn now_playing_is_cover_alone(&self) -> bool {
        self.lyrics_yields(LyricsHost::NowPlaying)
            && self.over_cover_yields(OverCoverHost::NowPlaying)
    }

    /// The lyrics `surface` draws: the playing song's sheet where the
    /// surface is the one that has it (`lyrics_host`), `None` elsewhere.
    pub(crate) fn playing_lyrics(
        &self,
        surface: PlayingSurface,
    ) -> Option<crate::widgets::lyrics_viewport::LyricsPanelData<'_>> {
        let hosts = match surface {
            PlayingSurface::Theater | PlayingSurface::Lyrics => true,
            PlayingSurface::NowPlaying => !self.lyrics_yields(LyricsHost::NowPlaying),
            PlayingSurface::Artwork => !self.lyrics_yields(LyricsHost::Artwork),
            PlayingSurface::Visualizer => false,
        };
        // A window that splits shows words beside the cover only, so the cover
        // stays clear while they are looked up, and gets the no-match note
        // once there are none.
        let beside = surface == PlayingSurface::Theater
            && self.theater_split_places().is_some()
            && self.sheet_state() != Some(super::theater_split::SheetState::Missing);
        // Transport-gated and queue-only already (`None` for radio).
        (hosts && !beside)
            .then(|| self.queue_lyrics_panel_data())
            .flatten()
    }

    /// The picture `surface` shows under its layers. `None` means the
    /// placeholder.
    ///
    /// Theater Mode, Now Playing and the Browsing Art pane (showing the playing
    /// song) show the playing station's art for radio, else the playing
    /// album's, and frost it while they draw the lyrics over it. The Lyrics
    /// panel shows only the frosted cover, as a backdrop filling the pane,
    /// and only while no panel on screen shows the cover itself (Now
    /// Playing, the Browsing Art pane on the playing song): a blur of the
    /// picture next to it reads as a second, worse copy. The Visualizer
    /// panel shows none.
    pub(crate) fn surface_cover(&self, surface: PlayingSurface) -> Option<&Handle> {
        let blurred = if self.playing_lyrics(surface).is_some() {
            self.lyrics_blurred_cover_for_view()
        } else {
            None
        };
        if !surface.shows_cover() {
            // Only the Lyrics panel can have a frost to show.
            return blurred.filter(|_| !self.playing_cover_panel_on_screen());
        }
        if self.playing_cover_hidden(surface) {
            return None;
        }
        if let Some(station) = self.active_playback.radio_station() {
            return theater_cover(
                &self.artwork.radio_large_art.snapshot,
                &self.artwork.radio_art.snapshot,
                None,
                Some(&station.id),
            );
        }
        theater_cover(
            &self.artwork.large_artwork.snapshot,
            &self.artwork.album_art.snapshot,
            blurred,
            self.current_queue_song_cover_key(),
        )
    }

    /// The playing song's cover as it is, never frosted: beside its words
    /// nothing lies on it.
    pub(crate) fn sharp_playing_cover(&self) -> Option<&Handle> {
        theater_cover(
            &self.artwork.large_artwork.snapshot,
            &self.artwork.album_art.snapshot,
            None,
            self.current_queue_song_cover_key(),
        )
    }
}
