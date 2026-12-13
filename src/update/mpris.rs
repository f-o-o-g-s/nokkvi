//! MPRIS event handlers
//!
//! Converts MPRIS D-Bus events into calls to the handlers the player bar and
//! the `nokkvi` verbs use, once their `needs()` is met (`update/needs.rs`).

use iced::Task;
use mpris_server::LoopStatus;
use nokkvi_data::types::queue::RepeatMode;
use tracing::debug;

use crate::{Message, Nokkvi, services::mpris::MprisEvent, update::needs::Needs};

/// Map MPRIS `LoopStatus` to the project's `RepeatMode`.
///
/// MPRIS clients (`playerctl`, KDE Plasma media controls, GNOME Shell
/// extensions) emit `org.mpris.MediaPlayer2.Player.LoopStatus` as a
/// *direct* request for a specific repeat mode. Routing those through
/// the on-screen cycle handler would land on the wrong mode any time
/// the current state isn't `None` — this pure fn keeps the mapping
/// exhaustive and unit-testable.
pub(crate) fn loop_status_to_repeat_mode(status: LoopStatus) -> RepeatMode {
    match status {
        LoopStatus::None => RepeatMode::None,
        LoopStatus::Track => RepeatMode::Track,
        LoopStatus::Playlist => RepeatMode::Playlist,
    }
}

impl MprisEvent {
    /// What the command needs before it acts (`update/needs.rs`). Exhaustive
    /// on purpose: a new MPRIS method is placed here before it compiles.
    pub(crate) const fn needs(&self) -> Needs {
        match self {
            // The connection and the window answer on the login screen too.
            Self::Connected(_) | Self::Raise => Needs::Nothing,
            // Playback: nobody can hear anything before a login, and the
            // handlers' work goes through the backend.
            Self::PlayPause
            | Self::Play
            | Self::Pause
            | Self::Stop
            | Self::Next
            | Self::Previous
            | Self::Seek(_)
            | Self::SetPosition { .. }
            | Self::SetVolume(_)
            | Self::SetLoopStatus(_)
            | Self::SetShuffle(_) => Needs::Session,
        }
    }
}

impl Nokkvi {
    /// Handle MPRIS events from D-Bus. A command checks its
    /// [`MprisEvent::needs`] first, then calls the same handler the player
    /// bar and the `nokkvi` verbs call.
    pub fn handle_mpris(&mut self, event: MprisEvent) -> Task<Message> {
        if let Some(unmet) = self.unmet(event.needs()) {
            debug!(" MPRIS: ignored {event:?} ({})", unmet.reason());
            return Task::none();
        }
        match event {
            MprisEvent::Connected(connection) => {
                debug!(" MPRIS connected - storing connection handle");
                self.mpris_connection = Some(connection);
                Task::none()
            }

            MprisEvent::PlayPause => {
                debug!(" MPRIS: PlayPause");
                self.handle_toggle_play()
            }

            MprisEvent::Play => {
                debug!(" MPRIS: Play");
                self.handle_play()
            }

            MprisEvent::Pause => {
                debug!(" MPRIS: Pause");
                self.handle_pause()
            }

            MprisEvent::Stop => {
                debug!(" MPRIS: Stop");
                self.handle_stop()
            }

            MprisEvent::Raise => {
                // Same entry point as the `show` IPC verb: reopens a window
                // closed to the tray, or flags one that is already open.
                debug!(" MPRIS: Raise");
                self.show_window().0
            }

            MprisEvent::Next => {
                debug!(" MPRIS: Next");
                self.handle_next_track()
            }

            MprisEvent::Previous => {
                debug!(" MPRIS: Previous");
                self.handle_prev_track()
            }

            // The spec: Seek has no effect while CanSeek is false (a station,
            // a stopped queue, a song of unknown length).
            MprisEvent::Seek(offset_us) if !self.mpris_track.accepts_seek() => {
                debug!(" MPRIS: ignored Seek {offset_us}µs (CanSeek is false)");
                Task::none()
            }

            MprisEvent::Seek(offset_us) => {
                // Relative by definition. Hand the offset straight down rather
                // than adding it to `playback.position` here: that clock is
                // whole seconds and freezes while a seek holds the engine
                // lock, so `playerctl position 5+` three times fast used to
                // read one frozen base and land as a single 5 s jump.
                let offset_s = (offset_us as f64 / 1_000_000.0) as f32;
                debug!(" MPRIS: Seek offset={offset_us}µs → {offset_s}s relative");
                self.handle_seek_relative(offset_s)
            }

            MprisEvent::SetPosition {
                track_id,
                position_us,
            } => match self.mpris_track.set_position_target(&track_id, position_us) {
                Some(position_s) => {
                    debug!(" MPRIS: SetPosition {position_us}µs → {position_s}s");
                    self.handle_seek(position_s)
                }
                // The spec's "do nothing": a stale track id, a position
                // outside the track, or nothing seekable (a station).
                None => {
                    debug!(
                        " MPRIS: ignored SetPosition {position_us}µs for {track_id} \
                         (current {}, length {}µs, can seek {})",
                        self.mpris_track.track_id,
                        self.mpris_track.length_us,
                        self.mpris_track.can_seek
                    );
                    Task::none()
                }
            },

            MprisEvent::SetVolume(volume) => {
                // Clamp to valid 0.0-1.0 range to prevent playerctl from going above 100%.
                // Route through VolumeCommitted because external D-Bus volume sets
                // (headset buttons, playerctl, hardware controls) are discrete user
                // commands, not drag intermediates — they must bypass the 500ms
                // VolumeChanged throttle so rapid presses don't drop on next launch.
                let volume_f32 = (volume as f32).clamp(0.0, 1.0);
                debug!(" MPRIS: SetVolume {volume} → {volume_f32}");
                self.handle_volume_committed(volume_f32)
            }

            MprisEvent::SetLoopStatus(status) => {
                debug!(" MPRIS: SetLoopStatus {:?}", status);
                // MPRIS LoopStatus is a *direct* request — map exhaustively
                // to RepeatMode and dispatch the direct setter so we never
                // cycle past the requested mode (the bug NF1 fixed).
                let mode = loop_status_to_repeat_mode(status);
                self.handle_set_repeat_mode(mode)
            }

            MprisEvent::SetShuffle(shuffle) => {
                debug!(" MPRIS: SetShuffle {shuffle}");
                // Only toggle if the requested state differs from current
                if shuffle != self.modes.random {
                    self.handle_toggle_random()
                } else {
                    Task::none()
                }
            }
        }
    }
}
