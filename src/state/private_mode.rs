//! Private mode: while it is on, nokkvi reports nothing about what plays (no
//! play counts, scrobbles, now-playing, Discord status, rating reminders or
//! song change notifications).
//!
//! The switch masks the settings and is never saved: every launch starts with
//! it off, so a forgotten switch cannot drop weeks of scrobbles. It stays on
//! across a logout and an account switch, because turning itself off there
//! would report the next song.
//!
//! A play heard while it was on stays private to its end, even once it is off.
//! A queue song carries that as [`crate::state::ScrobbleState::private`], so it
//! lasts exactly as long as the listening time it would be judged by. A radio
//! track is held here, by [`HeldTrack`]. Every gate asks through
//! `update/private_mode.rs`.

/// A radio track as the scrobble tracker names it: cleaned artist and title.
pub(crate) type RadioTrack = (String, String);

/// The radio track that was playing with private mode on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HeldTrack {
    station: String,
    /// `None` until the station names it.
    track: Option<RadioTrack>,
}

/// The private mode switch and the radio track it holds back.
#[derive(Debug, Clone, Default)]
pub(crate) struct PrivateMode {
    on: bool,
    held: Option<HeldTrack>,
}

impl PrivateMode {
    pub(crate) fn is_on(&self) -> bool {
        self.on
    }

    pub(crate) fn set(&mut self, on: bool) {
        self.on = on;
    }

    /// Whether [`Self::observe_stream`] has anything to follow (off with
    /// nothing held, the tick need not read the stream's title).
    pub(crate) fn follows_streams(&self) -> bool {
        self.on || self.held.is_some()
    }

    /// `station` plays `track` with the switch on, or as it was flipped. A
    /// promo or an empty title in between names no track, and keeps the one
    /// heard before it.
    pub(crate) fn hold_stream(&mut self, station: &str, track: Option<RadioTrack>) {
        let before = self.held.take().filter(|held| held.station == station);
        self.held = Some(HeldTrack {
            station: station.to_string(),
            track: track.or_else(|| before.and_then(|held| held.track)),
        });
    }

    /// Follow what a station plays, once per playback tick. Off, the held
    /// track is let go of when another one, or another station, plays.
    pub(crate) fn observe_stream(&mut self, station: &str, track: Option<RadioTrack>) {
        if self.on {
            self.hold_stream(station, track);
            return;
        }
        let Some(held) = &mut self.held else {
            return;
        };
        if held.station != station {
            self.held = None;
            return;
        }
        match (&held.track, track) {
            // No name yet, or an interlude.
            (_, None) => {}
            // The first name since it was heard: that is what played.
            (None, first) => held.track = first,
            (Some(same), Some(now)) if *same == now => {}
            (Some(_), Some(_)) => self.held = None,
        }
    }

    /// Whether what `station` plays now must go unreported.
    pub(crate) fn hides_stream(&self, station: &str, track: Option<&RadioTrack>) -> bool {
        self.on
            || self.held.as_ref().is_some_and(|held| {
                held.station == station
                    && (track.is_none() || held.track.is_none() || held.track.as_ref() == track)
            })
    }

    /// Whether a report of `track` must not be sent.
    pub(crate) fn hides_radio_track(&self, artist: &str, title: &str) -> bool {
        self.on
            || self
                .held
                .as_ref()
                .and_then(|held| held.track.as_ref())
                .is_some_and(|(a, t)| a == artist && t == title)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(title: &str) -> RadioTrack {
        ("Artist".to_string(), title.to_string())
    }

    fn held(title: &str) -> PrivateMode {
        let mut mode = PrivateMode::default();
        mode.set(true);
        mode.observe_stream("st", Some(track(title)));
        mode.set(false);
        mode
    }

    #[test]
    fn off_hides_nothing_and_follows_nothing() {
        let mode = PrivateMode::default();
        assert!(!mode.is_on() && !mode.follows_streams());
        assert!(!mode.hides_stream("st", Some(&track("one"))));
        assert!(!mode.hides_radio_track("Artist", "one"));
    }

    #[test]
    fn on_hides_every_stream() {
        let mut mode = PrivateMode::default();
        mode.set(true);
        assert!(mode.hides_stream("st", Some(&track("one"))));
        assert!(mode.hides_radio_track("Artist", "one"));
    }

    #[test]
    fn the_held_track_goes_with_the_next_one() {
        let mut mode = held("one");
        mode.observe_stream("st", Some(track("one")));
        assert!(mode.hides_stream("st", Some(&track("one"))));
        assert!(mode.hides_radio_track("Artist", "one"));
        assert!(!mode.hides_radio_track("Artist", "two"));
        mode.observe_stream("st", Some(track("two")));
        assert!(!mode.hides_stream("st", Some(&track("two"))));
        assert!(!mode.follows_streams());
    }

    #[test]
    fn an_interlude_keeps_the_hold_on_and_off() {
        let mut mode = held("one");
        mode.observe_stream("st", None);
        assert!(mode.hides_stream("st", None));
        assert!(mode.hides_stream("st", Some(&track("one"))));

        let mut mode = PrivateMode::default();
        mode.set(true);
        mode.observe_stream("st", Some(track("one")));
        mode.observe_stream("st", None);
        mode.set(false);
        assert!(
            mode.hides_radio_track("Artist", "one"),
            "turned off during a promo: the track before it was heard"
        );
    }

    #[test]
    fn an_unnamed_track_takes_the_first_name() {
        let mut mode = PrivateMode::default();
        mode.set(true);
        mode.observe_stream("st", None);
        mode.set(false);
        assert!(mode.hides_stream("st", Some(&track("one"))));
        mode.observe_stream("st", Some(track("one")));
        assert!(mode.hides_stream("st", Some(&track("one"))));
        mode.observe_stream("st", Some(track("two")));
        assert!(!mode.follows_streams());
    }

    #[test]
    fn another_station_ends_the_hold() {
        let mut mode = held("one");
        mode.observe_stream("other", Some(track("one")));
        assert!(!mode.follows_streams());
    }
}
