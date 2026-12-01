//! Private mode: the switch and what every report of a play asks first.
//!
//! The reports it holds back leave from `update/scrobbling.rs` (play
//! submissions, now playing, radio), `update/discord.rs` and
//! `update/notifications.rs` (the rating reminder, the song change); the state is
//! [`crate::state::PrivateMode`] and [`crate::state::ScrobbleState::private`].

use iced::Task;
use nokkvi_data::services::{
    api::scrobble::{PLAYBACK_REPORT_EXTENSION, ScrobbleError},
    radio_scrobble::ScrobbleTrack,
};
use tracing::debug;

use crate::{
    Nokkvi,
    app_message::{Message, ScrobbleMessage},
    hotkeys::resolve_action,
    state::{ActivePlayback, RadioTrack, TransportState},
};

/// What a radio stream plays: its station's id and the track its title names.
fn stream_of(active: &ActivePlayback) -> Option<(&str, Option<RadioTrack>)> {
    match active {
        ActivePlayback::Radio(radio) => {
            let track = ScrobbleTrack::from_icy(
                radio.icy_artist.as_deref(),
                radio.icy_title.as_deref(),
                None,
                None,
            );
            Some((
                radio.station.id.as_str(),
                track.map(|track| (track.artist, track.title)),
            ))
        }
        ActivePlayback::Queue => None,
    }
}

impl Nokkvi {
    /// Whether a play of `song_id` must go unreported: everything while it is
    /// on, then the tracked song if any of it was heard with it on.
    pub(crate) fn hides_song(&self, song_id: &str) -> bool {
        self.private_mode.is_on()
            || (self.scrobble.private && self.scrobble.current_song_id.as_deref() == Some(song_id))
    }

    /// Whether a radio track must go unreported.
    pub(crate) fn hides_radio_track(&self, artist: &str, title: &str) -> bool {
        self.private_mode.hides_radio_track(artist, title)
    }

    /// Whether what plays now must go unreported.
    pub(crate) fn hides_current_play(&self) -> bool {
        // Never used: the tick builds nothing.
        if !self.private_mode.follows_streams() && !self.scrobble.private {
            return false;
        }
        match stream_of(&self.active_playback) {
            Some((station, track)) => self.private_mode.hides_stream(station, track.as_ref()),
            None => self.private_mode.is_on() || self.scrobble.private,
        }
    }

    /// Whether a play of `song_id` is reported to the server: scrobbling is on
    /// and private mode does not hide it.
    pub(crate) fn reports_song(&self, song_id: &str) -> bool {
        self.settings.scrobbling_enabled && !self.hides_song(song_id)
    }

    /// Keep what plays (or sits paused) private to its end. A song that was
    /// only cued, or a station that was stopped, is no play.
    fn keep_current_play_private(&mut self) {
        let stopped = self.playback.transport() == TransportState::Stopped;
        match stream_of(&self.active_playback) {
            Some((station, track)) => {
                if !stopped {
                    self.private_mode.hold_stream(station, track);
                }
            }
            None => {
                let heard = self.scrobble.listening_time > 0.0;
                if self.scrobble.current_song_id.is_some() && (heard || !stopped) {
                    self.scrobble.private = true;
                }
            }
        }
    }

    /// Follow what plays, for the plays private mode keeps hidden once it is
    /// off. Runs each playback tick.
    pub(crate) fn observe_private_play(&mut self) {
        if self.private_mode.is_on() {
            self.keep_current_play_private();
        } else if self.private_mode.follows_streams()
            && let Some((station, track)) = stream_of(&self.active_playback)
        {
            self.private_mode.observe_stream(station, track);
        }
    }

    /// Flip private mode (app menu, hotkey, tray, the `private` CLI verb).
    pub(crate) fn handle_toggle_private_mode(&mut self) -> Task<Message> {
        let on = !self.private_mode.is_on();
        self.private_mode.set(on);
        // Both ways: what plays was heard, or is about to be, with it on.
        self.keep_current_play_private();
        debug!("Private mode: turned {}", if on { "on" } else { "off" });
        if let Some(tray) = &self.tray_connection {
            tray.set_private_mode(on);
        }
        if !on {
            self.toast_info(if self.hides_current_play() {
                "Private Mode off: plays count again from the next song"
            } else {
                "Private Mode off"
            });
            return Task::none();
        }
        self.toast_info(
            "Private Mode on: plays aren't scrobbled or shown until you turn it off or quit",
        );
        // Ends the now-playing heartbeat, whatever it was waiting for.
        self.scrobble.now_playing_timer_id += 1;
        self.radio_scrobble.clear();
        // Clears the activity now; the tick keeps it off.
        self.discord.sync(false, "", None, 0);
        let withdraw = self.now_playing_to_withdraw();
        self.scrobble.now_playing_song = None;
        withdraw.map_or_else(Task::none, |song_id| {
            self.withdraw_now_playing_task(song_id)
        })
    }

    /// A held private mode key: each repeat would flip the switch, and a long
    /// press would end on either side.
    pub(crate) fn is_repeated_private_toggle(
        &self,
        key: &iced::keyboard::Key,
        unnamed: Option<u32>,
        modifiers: iced::keyboard::Modifiers,
        repeat: bool,
    ) -> bool {
        use nokkvi_data::types::hotkey_config::HotkeyAction;
        repeat
            && resolve_action(key, unnamed, modifiers, &self.hotkey_config)
                == Some(HotkeyAction::TogglePrivateMode)
    }

    /// The now-playing entry the server should drop as private mode goes on:
    /// the song this session last announced, on a server that can drop one. A
    /// song the server was never told about is none of its business.
    pub(crate) fn now_playing_to_withdraw(&self) -> Option<String> {
        let can_drop = self
            .open_subsonic_extensions
            .as_ref()
            .is_some_and(|names| names.contains(PLAYBACK_REPORT_EXTENSION));
        self.scrobble.now_playing_song.clone().filter(|_| can_drop)
    }

    /// Ask the server to drop its now-playing entry for `song_id`. Navidrome
    /// would keep it for the song's length past the last heartbeat.
    fn withdraw_now_playing_task(&self, song_id: String) -> Task<Message> {
        self.shell_task(
            move |shell| async move {
                let auth = shell.auth();
                let (server_url, cred) = auth.server_config().await;
                let Some(api_client) = auth.get_client().await else {
                    return Err(ScrobbleError::Failed("No API client".to_string()));
                };
                nokkvi_data::services::api::scrobble::send_stopped(
                    &api_client.http_client(),
                    &server_url,
                    &cred,
                    &song_id,
                )
                .await
            },
            Self::now_playing_withdrawn_message,
        )
    }

    /// Map the withdrawal's answer to its message: a rejected session goes to
    /// login, anything else is only logged.
    pub(crate) fn now_playing_withdrawn_message(result: Result<(), ScrobbleError>) -> Message {
        match result {
            Err(ScrobbleError::SessionRejected) => Message::SessionExpired,
            result => Message::Scrobble(ScrobbleMessage::NowPlayingWithdrawn(result)),
        }
    }

    /// Log the withdrawal's answer: an entry that stays runs out by itself.
    pub(crate) fn handle_now_playing_withdrawn(result: Result<(), ScrobbleError>) -> Task<Message> {
        match result {
            Ok(()) => debug!("Private mode: the server dropped its now-playing entry"),
            Err(e) => debug!("Private mode: the now-playing entry is left to run out: {e}"),
        }
        Task::none()
    }
}
