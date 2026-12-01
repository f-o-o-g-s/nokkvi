//! Rating-reminder notification handlers + suppression logic.
//!
//! The reminder is driven from two trigger sites (the scrobble-confirmed arm
//! in `scrobbling.rs` and the percentage-played check in the playback tick),
//! both of which funnel through [`Nokkvi::maybe_fire_rating_reminder`]. The
//! suppression predicate [`Nokkvi::should_send_rating_reminder`] is pure so it
//! can be unit-tested against observable state.

use iced::Task;
use tracing::debug;

use crate::{Message, Nokkvi, services::notifications::NotificationEvent};

/// Tracks shorter than this (seconds) never trigger a rating reminder — very
/// short interludes/intros rarely warrant a prompt and firing on them is noise.
const RATING_REMINDER_MIN_TRACK_SECS: u32 = 30;

impl Nokkvi {
    /// Handle an event from the rating-reminder notification service.
    pub(crate) fn handle_notification(&mut self, event: NotificationEvent) -> Task<Message> {
        match event {
            NotificationEvent::Connected(connection) => {
                debug!(" [NOTIFY] Rating-reminder service connected");
                self.notification_connection = Some(connection);
                Task::none()
            }
        }
    }

    /// Whether a rating reminder should fire for `song_id` right now.
    ///
    /// Pure predicate (no side effects) so it is unit-testable. Suppresses when
    /// the feature is off, during radio playback, for a track already reminded
    /// this session, for an already-rated or loved track, for an unknown song,
    /// and for very short tracks.
    pub(crate) fn should_send_rating_reminder(&self, song_id: &str) -> bool {
        if !self.settings.rating_reminder_enabled {
            return false;
        }
        // Radio has no rateable song; only remind during queue playback.
        if !self.active_playback.is_queue() {
            return false;
        }
        // A nudge to leave a trace of a play that is kept private.
        if self.hides_song(song_id) {
            return false;
        }
        // Once per track per session — also covers repeat-one loops, which
        // clear the scrobble `submitted` latch each lap.
        if self.last_reminded_song_id.as_deref() == Some(song_id) {
            return false;
        }
        // Look the song up once; an unknown id has nothing to rate.
        let Some(song) = self.library.queue_songs.iter().find(|s| s.id == song_id) else {
            return false;
        };
        // Already curated — rated (loving force-sets rating to 5) or loved.
        if song.rating.unwrap_or(0) > 0 || song.starred {
            return false;
        }
        // Very short tracks are noise.
        if song.duration_seconds < RATING_REMINDER_MIN_TRACK_SECS {
            return false;
        }
        true
    }

    /// Fire a rating reminder for `song_id` when
    /// [`Self::should_send_rating_reminder`] allows it. Latches
    /// `last_reminded_song_id` (the once-per-track guard) *before* delivery so a
    /// dropped notification cannot cause a re-fire, then pushes the reminder to
    /// the notification service if it is connected.
    pub(crate) fn maybe_fire_rating_reminder(&mut self, song_id: &str) {
        if !self.should_send_rating_reminder(song_id) {
            return;
        }
        self.last_reminded_song_id = Some(song_id.to_string());

        let Some((title, artist)) = self
            .library
            .queue_songs
            .iter()
            .find(|s| s.id == song_id)
            .map(|s| (s.title.clone(), s.artist.clone()))
        else {
            return;
        };
        if let Some(connection) = &self.notification_connection {
            connection.show_rating_reminder(title, artist);
        }
    }

    /// Fire a rate-change desktop notification for `name` / `artist` set to
    /// `rating` (0..=5), when the feature is enabled and the notification
    /// service is connected — a no-op otherwise. Unlike the reminder this has
    /// no suppression latch: it is driven directly from the hotkey and IPC
    /// rating handlers, which only call it on an actual change (the hotkey path
    /// returns early on a no-op boundary press; the IPC path guards on
    /// `new_rating != current`).
    pub(crate) fn notify_rating_changed(&self, name: &str, artist: &str, rating: u32) {
        if !self.settings.rating_change_notification_enabled {
            return;
        }
        if let Some(connection) = &self.notification_connection {
            connection.show_rating_changed(name.to_string(), artist.to_string(), rating);
        }
    }

    /// Fire a love-change desktop notification for `name` / `artist` set to
    /// `loved` (true = loved, false = unloved), when the feature is enabled and
    /// the notification service is connected — a no-op otherwise. Like
    /// [`Self::notify_rating_changed`] it has no suppression latch: it is driven
    /// directly from the love hotkey and IPC handlers, which fire it on every
    /// toggle (the star state always flips, so there is no no-op boundary).
    pub(crate) fn notify_love_changed(&self, name: &str, artist: &str, loved: bool) {
        if !self.settings.love_change_notification_enabled {
            return;
        }
        if let Some(connection) = &self.notification_connection {
            connection.show_love_changed(name.to_string(), artist.to_string(), loved);
        }
    }
}
