//! Which song change is announced, judged from the playback tick.
//!
//! An item is announced once it is heard and has been the current one for
//! [`SETTLE`], so skipping through a queue announces only the song it ends on.
//! An item that was announced (or passed over while the setting, the focus or
//! private mode said no) is done: a resume, a seek, a Repeat One lap or the
//! song started again by hand says nothing more. Whether a due announcement is
//! shown is the caller's question (`update/notifications.rs`).

use std::time::{Duration, Instant};

use crate::services::mpris_art_writer::CoverFile;

/// How long an item is the current one before it is announced.
const SETTLE: Duration = Duration::from_secs(1);

/// How long, counted from when the item became the current one, its
/// announcement waits for a cover still on its way, or for a station's first
/// title.
const DETAIL_WAIT: Duration = Duration::from_secs(3);

/// What plays, as far as "is it another one" goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PlayingItem {
    /// A queue row: the same song on the next row is another item.
    Song { entry_id: u64, song_id: String },
    /// A station and the track its stream names (artist, title), if any.
    Station {
        station_id: String,
        track: Option<(String, String)>,
    },
}

impl PlayingItem {
    /// Whether this says nothing new after `done`: the same item, or a station
    /// between two titles.
    fn follows(&self, done: &Self) -> bool {
        match (self, done) {
            (
                Self::Station {
                    station_id,
                    track: None,
                },
                Self::Station {
                    station_id: before, ..
                },
            ) => station_id == before,
            (Self::Song { .. } | Self::Station { .. }, _) => self == done,
        }
    }

    /// The queue row `done` named, when this is its song on another row. A row
    /// that is gone by now means the queue was replaced by one that starts the
    /// song again (with Consume on, a song queued twice in a row reads the same
    /// and goes unannounced).
    fn same_song_elsewhere(&self, done: &Self) -> Option<u64> {
        match (self, done) {
            (
                Self::Song { entry_id, song_id },
                Self::Song {
                    entry_id: before,
                    song_id: song_before,
                },
            ) => (song_id == song_before && entry_id != before).then_some(*before),
            (Self::Song { .. } | Self::Station { .. }, _) => None,
        }
    }
}

/// What plays, as a notification shows it. Built whole from one tick, so the
/// text and the cover always belong together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NowPlaying {
    pub item: PlayingItem,
    pub title: String,
    pub artist: String,
    /// The station's name, when `title` is the track it plays.
    pub station: Option<String>,
    pub cover: CoverFile,
}

impl NowPlaying {
    /// The title, artist and station a reply names. A station that names no
    /// track is a station, not a song titled after it.
    pub(crate) fn names(&self) -> (Option<&str>, Option<&str>, Option<&str>) {
        match &self.item {
            PlayingItem::Station { track: None, .. } => (None, None, Some(&self.title)),
            PlayingItem::Song { .. } | PlayingItem::Station { track: Some(_), .. } => (
                Some(&self.title),
                Some(&self.artist),
                self.station.as_deref(),
            ),
        }
    }

    /// Whether something it would show may still arrive: its cover, or a
    /// station's first title.
    fn wants_detail(&self) -> bool {
        self.cover == CoverFile::Loading
            || matches!(self.item, PlayingItem::Station { track: None, .. })
    }
}

/// Follows what plays and says when an item's announcement is due.
#[derive(Debug, Default)]
pub(crate) struct SongNotifier {
    /// What the last tick found, and when it became current.
    current: Option<(NowPlaying, Instant)>,
    /// The last item whose announcement came due.
    done: Option<PlayingItem>,
}

impl SongNotifier {
    /// What plays (or sits paused, or is cued), as of the last tick.
    pub(crate) fn current(&self) -> Option<&NowPlaying> {
        self.current.as_ref().map(|(playing, _)| playing)
    }

    /// The queue row of the last announcement that came due: the tick says
    /// whether the queue still holds it.
    pub(crate) fn announced_row(&self) -> Option<u64> {
        match &self.done {
            Some(PlayingItem::Song { entry_id, .. }) => Some(*entry_id),
            Some(PlayingItem::Station { .. }) | None => None,
        }
    }

    /// Take what a tick read at `read_at`. `true` once per item, when its
    /// announcement is due. `gone` is [`Self::announced_row`] when the queue no
    /// longer holds it.
    pub(crate) fn observe(
        &mut self,
        read_at: Instant,
        playing: Option<NowPlaying>,
        heard: bool,
        gone: Option<u64>,
    ) -> bool {
        let Some(playing) = playing else {
            // `done` stays: the same song played again is no song change.
            self.current = None;
            return false;
        };
        let since = match &self.current {
            Some((before, since)) if before.item == playing.item => *since,
            Some(_) | None => read_at,
        };
        let (playing, since) = self.current.insert((playing, since));
        if !heard
            || self
                .done
                .as_ref()
                .is_some_and(|done| playing.item.follows(done))
        {
            return false;
        }
        let wait = if playing.wants_detail() {
            DETAIL_WAIT
        } else {
            SETTLE
        };
        if read_at.saturating_duration_since(*since) < wait {
            return false;
        }
        let again = self
            .done
            .as_ref()
            .and_then(|done| playing.item.same_song_elsewhere(done))
            .is_some_and(|row| gone == Some(row));
        self.done = Some(playing.item.clone());
        !again
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A notifier driven by a clock the test moves.
    struct Rig {
        notifier: SongNotifier,
        start: Instant,
        /// Queue entries that exist.
        queue: Vec<u64>,
    }

    impl Rig {
        fn new() -> Self {
            Self {
                notifier: SongNotifier::default(),
                start: Instant::now(),
                queue: (1..=20).collect(),
            }
        }

        fn tick(&mut self, ms: u64, playing: Option<NowPlaying>, heard: bool) -> bool {
            let gone = self
                .notifier
                .announced_row()
                .filter(|row| !self.queue.contains(row));
            let read_at = self.start + Duration::from_millis(ms);
            self.notifier.observe(read_at, playing, heard, gone)
        }

        /// Ticks every 100 ms over `from..=to`; the times an announcement came.
        fn run(&mut self, from: u64, to: u64, playing: &NowPlaying) -> Vec<u64> {
            (from..=to)
                .step_by(100)
                .filter(|ms| self.tick(*ms, Some(playing.clone()), true))
                .collect()
        }
    }

    fn song(entry_id: u64, song_id: &str) -> NowPlaying {
        NowPlaying {
            item: PlayingItem::Song {
                entry_id,
                song_id: song_id.to_string(),
            },
            title: song_id.to_string(),
            artist: "Artist".to_string(),
            station: None,
            cover: CoverFile::Ready(format!("/covers/{song_id}.jpg").into()),
        }
    }

    fn with_cover(playing: NowPlaying, cover: CoverFile) -> NowPlaying {
        NowPlaying { cover, ..playing }
    }

    fn station(station_id: &str, track: Option<&str>) -> NowPlaying {
        NowPlaying {
            item: PlayingItem::Station {
                station_id: station_id.to_string(),
                track: track.map(|title| ("Artist".to_string(), title.to_string())),
            },
            title: track.unwrap_or("Station").to_string(),
            artist: String::new(),
            station: track.map(|_| "Station".to_string()),
            cover: CoverFile::None,
        }
    }

    #[test]
    fn a_song_is_announced_once_a_second_after_it_became_current() {
        let mut rig = Rig::new();
        assert_eq!(rig.run(0, 10_000, &song(1, "a")), [1_000]);
        assert_eq!(rig.run(10_100, 20_000, &song(2, "b")), [11_100]);
    }

    #[test]
    fn skipping_announces_only_the_song_it_ends_on() {
        let mut rig = Rig::new();
        assert_eq!(rig.run(0, 5_000, &song(1, "a")), [1_000]);
        for (n, id) in [(2, "b"), (3, "c"), (4, "d"), (5, "e")] {
            let from = 5_100 + (n - 2) * 900;
            assert!(rig.run(from, from + 800, &song(n, id)).is_empty(), "{id}");
        }
        assert_eq!(rig.run(8_700, 12_000, &song(6, "f")), [9_700]);
    }

    #[test]
    fn skipping_away_and_back_says_nothing() {
        let mut rig = Rig::new();
        assert_eq!(rig.run(0, 5_000, &song(1, "a")), [1_000]);
        assert!(rig.run(5_100, 5_500, &song(2, "b")).is_empty());
        assert!(rig.run(5_600, 20_000, &song(1, "a")).is_empty());
    }

    #[test]
    fn a_song_that_is_not_heard_waits_until_it_is() {
        let mut rig = Rig::new();
        assert!(!rig.tick(0, Some(song(1, "a")), false));
        assert!(!rig.tick(60_000, Some(song(1, "a")), false));
        assert!(rig.tick(60_100, Some(song(1, "a")), true));
    }

    #[test]
    fn a_resume_says_nothing() {
        let mut rig = Rig::new();
        assert_eq!(rig.run(0, 2_000, &song(1, "a")), [1_000]);
        for ms in (2_100..5_000).step_by(100) {
            assert!(!rig.tick(ms, Some(song(1, "a")), false));
        }
        assert!(rig.run(5_000, 20_000, &song(1, "a")).is_empty());
    }

    #[test]
    fn a_stop_and_a_play_of_the_same_song_say_nothing() {
        let mut rig = Rig::new();
        assert_eq!(rig.run(0, 2_000, &song(1, "a")), [1_000]);
        assert!(!rig.tick(2_100, None, false));
        assert!(rig.run(5_000, 20_000, &song(1, "a")).is_empty());
    }

    #[test]
    fn the_same_song_on_the_next_row_is_announced() {
        let mut rig = Rig::new();
        assert_eq!(rig.run(0, 2_000, &song(1, "a")), [1_000]);
        assert_eq!(rig.run(2_100, 9_000, &song(2, "a")), [3_100]);
    }

    #[test]
    fn the_same_song_played_as_a_new_queue_says_nothing() {
        let mut rig = Rig::new();
        assert_eq!(rig.run(0, 2_000, &song(1, "a")), [1_000]);
        rig.queue = vec![30, 31];
        assert!(rig.run(2_100, 9_000, &song(30, "a")).is_empty());
        assert_eq!(rig.run(9_100, 12_000, &song(31, "b")), [10_100]);
        // And back on it, after another song.
        assert_eq!(rig.run(12_100, 15_000, &song(30, "a")), [13_100]);
    }

    #[test]
    fn a_late_cover_is_waited_for() {
        let mut rig = Rig::new();
        let loading = with_cover(song(1, "a"), CoverFile::Loading);
        assert!(rig.run(0, 2_200, &loading).is_empty());
        assert_eq!(rig.run(2_300, 9_000, &song(1, "a")), [2_300]);
    }

    #[test]
    fn a_cover_that_never_comes_is_waited_for_three_seconds() {
        let mut rig = Rig::new();
        let loading = with_cover(song(1, "a"), CoverFile::Loading);
        assert_eq!(rig.run(0, 9_000, &loading), [3_000]);
        // Landing later, it announces nothing more.
        assert!(rig.run(9_100, 12_000, &song(1, "a")).is_empty());
    }

    #[test]
    fn a_song_without_a_cover_is_not_held_up() {
        let mut rig = Rig::new();
        let bare = with_cover(song(1, "a"), CoverFile::None);
        assert_eq!(rig.run(0, 9_000, &bare), [1_000]);
    }

    #[test]
    fn each_title_of_a_station_is_announced() {
        let mut rig = Rig::new();
        assert_eq!(rig.run(0, 5_000, &station("st", Some("one"))), [1_000]);
        assert_eq!(rig.run(5_100, 9_000, &station("st", Some("two"))), [6_100]);
    }

    #[test]
    fn a_station_that_names_its_track_late_is_announced_once() {
        let mut rig = Rig::new();
        assert!(rig.run(0, 2_500, &station("st", None)).is_empty());
        assert_eq!(rig.run(2_600, 9_000, &station("st", Some("one"))), [3_600]);
    }

    #[test]
    fn a_station_without_titles_announces_its_name_once() {
        let mut rig = Rig::new();
        assert_eq!(rig.run(0, 60_000, &station("st", None)), [3_000]);
        assert_eq!(rig.run(60_100, 70_000, &station("other", None)), [63_100]);
    }

    #[test]
    fn an_interlude_without_a_title_says_nothing() {
        let mut rig = Rig::new();
        assert_eq!(rig.run(0, 5_000, &station("st", Some("one"))), [1_000]);
        assert!(rig.run(5_100, 20_000, &station("st", None)).is_empty());
        assert!(
            rig.run(20_100, 30_000, &station("st", Some("one")))
                .is_empty()
        );
        assert_eq!(
            rig.run(30_100, 40_000, &station("st", Some("two"))),
            [31_100]
        );
    }

    #[test]
    fn a_song_resumed_after_a_station_is_announced_again() {
        let mut rig = Rig::new();
        assert_eq!(rig.run(0, 5_000, &song(1, "a")), [1_000]);
        assert_eq!(rig.run(5_100, 9_000, &station("st", Some("one"))), [6_100]);
        assert_eq!(rig.run(9_100, 12_000, &song(1, "a")), [10_100]);
    }

    /// A tick can land late (it waits for the cover). Counted by when the
    /// ticks read the player, a song skipped after 0.9 s was never current for
    /// a second, however late the next song's first tick lands.
    #[test]
    fn the_settle_counts_when_the_ticks_read_the_player() {
        let mut rig = Rig::new();
        assert!(rig.run(0, 900, &song(1, "a")).is_empty());
        assert!(!rig.tick(1_000, Some(song(2, "b")), true));
        assert!(!rig.tick(1_900, Some(song(2, "b")), true));
        assert!(rig.tick(2_000, Some(song(2, "b")), true));
    }

    #[test]
    fn the_current_item_is_the_last_ticks() {
        let mut rig = Rig::new();
        assert_eq!(rig.notifier.current(), None);
        rig.tick(0, Some(song(1, "a")), false);
        assert_eq!(rig.notifier.current(), Some(&song(1, "a")));
        rig.tick(
            100,
            Some(with_cover(song(1, "a"), CoverFile::Loading)),
            false,
        );
        assert_eq!(
            rig.notifier.current().map(|p| &p.cover),
            Some(&CoverFile::Loading)
        );
        rig.tick(200, None, false);
        assert_eq!(rig.notifier.current(), None);
    }
}
