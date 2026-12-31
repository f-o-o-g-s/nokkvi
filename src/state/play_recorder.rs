//! nokkvi's own play record: what the play heard now adds to it. Pure, with
//! the time passed in. What is to be written piles up in the recorder and the
//! handlers (`update/play_record.rs`) take it from there.
//!
//! It listens to the scrobbler's steps and to nothing else of it: whether a
//! play is scrobbled changes nothing here.

use nokkvi_data::types::play_record::{Heard, HowEnded, PlayRow, RecordWrite};

/// A play heard for less leaves no row.
const MIN_HEARD_MS: u64 = 2_000;
/// How much may be heard before the running play is written again: what a crash
/// can lose.
const WRITE_EVERY_MS: u64 = 60_000;
/// The longest step a station's clock takes: a suspended PC heard nothing.
const MAX_STATION_STEP_MS: i64 = 10_000;

/// What follows a play that ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextUp {
    /// The queue was cleared or ran out, the session or the app ends.
    Nothing,
    /// The same song from its top again.
    SameSong,
    Another,
}

/// What one tick heard of a queue song.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    pub seconds: f32,
    /// Where in the song it is now, in seconds.
    pub position: u32,
    /// The song's length in seconds, 0 while it isn't known.
    pub length: u32,
}

/// A play on its way.
#[derive(Debug, Clone)]
struct Running {
    row: PlayRow,
    heard_ms: u64,
    /// How much of it the last write had; `None` before the first.
    written_ms: Option<u64>,
    /// Stop, a station or an error came in between, and nothing was heard
    /// since.
    interrupted: bool,
}

impl Running {
    fn new(what: Heard, started_ms: i64) -> Self {
        Self {
            row: PlayRow {
                started_ms,
                what,
                seconds: 0,
                left_at: 0,
                ended: None,
            },
            heard_ms: 0,
            written_ms: None,
            interrupted: false,
        }
    }

    fn as_row(&self, ended: Option<HowEnded>) -> PlayRow {
        PlayRow {
            seconds: u32::try_from(self.heard_ms / 1000).unwrap_or(u32::MAX),
            ended,
            ..self.row.clone()
        }
    }

    /// Write it as it stands once `unwritten_ms` were heard since the last
    /// time.
    fn write_past(&mut self, unwritten_ms: u64, writes: &mut Vec<RecordWrite>) {
        let unwritten = self.heard_ms - self.written_ms.unwrap_or(0);
        if self.heard_ms >= MIN_HEARD_MS && unwritten >= unwritten_ms {
            self.written_ms = Some(self.heard_ms);
            writes.push(RecordWrite::Put(self.as_row(None)));
        }
    }

    fn close(self, ended: HowEnded, writes: &mut Vec<RecordWrite>) {
        if self.heard_ms >= MIN_HEARD_MS {
            writes.push(RecordWrite::Put(self.as_row(Some(ended))));
        }
    }

    /// Left at 90 % or later of a length that is known.
    fn left_near_its_end(&self) -> bool {
        match self.row.what {
            Heard::Song { length, .. } => {
                length > 0 && u64::from(self.row.left_at) * 10 >= u64::from(length) * 9
            }
            Heard::Radio { .. } => false,
        }
    }
}

/// A sitting at a station.
#[derive(Debug, Clone)]
struct Sitting {
    station_id: String,
    play: Running,
    /// Its clock at the last tick.
    last_ms: i64,
}

#[derive(Debug, Default)]
pub struct PlayRecorder {
    /// The queue song's play, from its first second heard. It waits through a
    /// station, as the scrobbler's does.
    song: Option<Running>,
    station: Option<Sitting>,
    /// How many tracks have ended by themselves (`PlaybackStateUpdate::
    /// went_on_epoch`), as the last tick said.
    went_on: u64,
    /// The same count when the tracked play began: one past it, and the play
    /// has run to its end. `None` when nothing said a play began since the last
    /// one was closed; the next second heard begins one.
    went_on_before: Option<u64>,
    /// The backend said the play ended by itself, with the same song next.
    lap_told: bool,
    /// The server stopped sending the song in the middle: its end is no end.
    stream_lost: bool,
    writes: Vec<RecordWrite>,
}

impl PlayRecorder {
    /// Every tick, before anything else of it: how many tracks have ended by
    /// themselves, and whether the server cut the stream off.
    pub fn saw(&mut self, went_on: u64, stream_lost: bool) {
        self.went_on = self.went_on.max(went_on);
        self.stream_lost |= stream_lost;
    }

    /// The backend says a lap ended by itself; [`Self::end_song`] follows. The
    /// tick that carries the count can come before this or after it.
    pub fn lap_ended(&mut self) {
        self.lap_told = true;
    }

    /// The queue song's play is over, and another one begins.
    pub fn next_play(&mut self, next: NextUp) {
        let lap = self.lap_told;
        self.end_song(next);
        self.went_on_before = Some(match self.went_on_before {
            // The lap's own end is counted, seen on a tick or not.
            Some(before) if lap => self.went_on.max(before + 1),
            _ => self.went_on,
        });
        self.lap_told = false;
        self.stream_lost = false;
    }

    fn ended_by_itself(&self) -> bool {
        self.lap_told
            || self
                .went_on_before
                .is_some_and(|before| self.went_on > before)
    }

    /// Close the queue song's play, by the end rule.
    fn end_song(&mut self, next: NextUp) {
        let Some(mut play) = self.song.take() else {
            return;
        };
        let by_itself = self.ended_by_itself();
        let ended = if by_itself && !self.stream_lost {
            if let Heard::Song { length, .. } = play.row.what
                && length > 0
            {
                play.row.left_at = length;
            }
            HowEnded::Finished
        } else if play.left_near_its_end() {
            HowEnded::Finished
        } else if by_itself || play.interrupted || next != NextUp::Another {
            HowEnded::Stopped
        } else {
            HowEnded::Skipped
        };
        play.close(ended, &mut self.writes);
    }

    /// A tick heard `step` of the queue song `what`.
    pub fn heard_song(&mut self, step: Step, now_ms: i64, what: impl FnOnce() -> Heard) {
        let step_ms = (f64::from(step.seconds) * 1000.0).round() as u64;
        self.went_on_before.get_or_insert(self.went_on);
        let play = self
            .song
            .get_or_insert_with(|| Running::new(what(), now_ms - step_ms as i64));
        play.heard_ms += step_ms;
        play.interrupted = false;
        play.row.left_at = step.position;
        if let Heard::Song { length, .. } = &mut play.row.what
            && step.length > 0
        {
            *length = step.length;
        }
        play.write_past(WRITE_EVERY_MS, &mut self.writes);
    }

    /// A seek arrived at `position`.
    pub fn seek_landed(&mut self, position: u32) {
        if let Some(play) = &mut self.song {
            play.row.left_at = position;
        }
    }

    /// The queue song is paused: a good moment to write it.
    pub fn song_rests(&mut self) {
        if let Some(play) = &mut self.song {
            play.write_past(1, &mut self.writes);
        }
    }

    /// The player stopped, or a station took it over. A song that ran to its
    /// end is closed here, not when the next one starts; any other waits, for
    /// it may be heard again.
    pub fn song_interrupted(&mut self) {
        if self.song.is_some() && self.ended_by_itself() {
            self.end_song(NextUp::Nothing);
            self.went_on_before = None;
            return;
        }
        if let Some(play) = &mut self.song {
            play.interrupted = true;
        }
        self.song_rests();
    }

    /// Forget the queue song's play, on disk too: it is private from its first
    /// second on.
    pub fn drop_song(&mut self) {
        if let Some(play) = self.song.take()
            && play.written_ms.is_some()
        {
            self.writes.push(RecordWrite::Delete(play.row.started_ms));
        }
    }

    /// A tick of the station `id`; `playing`: it is heard, not paused.
    pub fn station_tick(&mut self, id: &str, name: &str, playing: bool, now_ms: i64) {
        if self.station.as_ref().is_some_and(|s| s.station_id != id) {
            self.end_station();
        }
        match &mut self.station {
            Some(sitting) => {
                let step = (now_ms - sitting.last_ms).clamp(0, MAX_STATION_STEP_MS);
                sitting.last_ms = now_ms;
                if playing {
                    sitting.play.heard_ms += step.unsigned_abs();
                }
                let write_past = if playing { WRITE_EVERY_MS } else { 1 };
                sitting.play.write_past(write_past, &mut self.writes);
            }
            None if playing => {
                let station = name.to_owned();
                self.station = Some(Sitting {
                    station_id: id.to_owned(),
                    play: Running::new(Heard::Radio { station }, now_ms),
                    last_ms: now_ms,
                });
            }
            None => {}
        }
    }

    /// The sitting is over: Stop, another station, a queue song, a private
    /// track.
    pub fn end_station(&mut self) {
        if let Some(sitting) = self.station.take() {
            sitting.play.close(HowEnded::Stopped, &mut self.writes);
        }
    }

    /// The session or the app ends, or the record was switched off: close
    /// whatever is on its way.
    pub fn end_all(&mut self) {
        self.end_song(NextUp::Nothing);
        self.went_on_before = None;
        self.end_station();
    }

    /// The record is about to be read: write what is on its way as it stands.
    pub fn write_running(&mut self) {
        self.song_rests();
        if let Some(sitting) = &mut self.station {
            sitting.play.write_past(1, &mut self.writes);
        }
    }

    /// The record was cleared: what plays now starts over at 0.
    pub fn start_over(&mut self) {
        self.writes = vec![RecordWrite::Clear];
        self.song = None;
        self.station = None;
    }

    /// What is to be written, in order.
    pub fn take_writes(&mut self) -> Vec<RecordWrite> {
        std::mem::take(&mut self.writes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A recorder with a clock of its own and what the disk would have.
    #[derive(Default)]
    struct Bench {
        recorder: PlayRecorder,
        now_ms: i64,
        disk: std::collections::BTreeMap<i64, PlayRow>,
        puts: usize,
    }

    impl Bench {
        fn start() -> Self {
            Self {
                now_ms: 1_000_000,
                ..Self::default()
            }
        }

        fn sync(&mut self) {
            for write in self.recorder.take_writes() {
                match write {
                    RecordWrite::Put(row) => {
                        self.puts += 1;
                        self.disk.insert(row.started_ms, row);
                    }
                    RecordWrite::Delete(at) => assert!(self.disk.remove(&at).is_some()),
                    RecordWrite::Clear => self.disk.clear(),
                }
            }
        }

        /// Hear `id` (200 s long) from second `from` up to `to`.
        fn hear(&mut self, id: &str, from: u32, to: u32) {
            for position in from + 1..=to {
                self.now_ms += 1000;
                let step = Step {
                    seconds: 1.0,
                    position,
                    length: 200,
                };
                self.recorder.heard_song(step, self.now_ms, || Heard::Song {
                    id: id.to_owned(),
                    title: String::new(),
                    artist: String::new(),
                    album: String::new(),
                    length: 0,
                });
                self.sync();
            }
        }

        fn next(&mut self, next: NextUp) {
            self.recorder.next_play(next);
            self.sync();
        }

        fn sit(&mut self, id: &str, playing: bool, seconds: usize) {
            for _ in 0..seconds {
                self.now_ms += 1000;
                self.recorder
                    .station_tick(id, &format!("Station {id}"), playing, self.now_ms);
                self.sync();
            }
        }

        /// Seconds, where it was left and how it ended, by start.
        fn rows(&self) -> Vec<(u32, u32, Option<HowEnded>)> {
            let rows = self.disk.values();
            rows.map(|r| (r.seconds, r.left_at, r.ended)).collect()
        }
    }

    use HowEnded::{Finished, Skipped, Stopped};

    #[test]
    fn a_song_left_for_another_is_skipped_before_90_percent_and_finished_after() {
        for (left_at, ended) in [(5, Skipped), (179, Skipped), (180, Finished)] {
            let mut bench = Bench::start();
            bench.next(NextUp::Another);
            bench.hear("a", 0, left_at);
            bench.next(NextUp::Another);
            assert_eq!(bench.rows(), [(left_at, left_at, Some(ended))]);
        }
    }

    #[test]
    fn a_length_nobody_knows_has_no_90_percent() {
        let mut bench = Bench::start();
        bench.hear("a", 0, 100);
        let play = bench.recorder.song.as_mut().unwrap();
        if let Heard::Song { length, .. } = &mut play.row.what {
            *length = 0;
        }
        bench.next(NextUp::Another);
        assert_eq!(bench.rows(), [(100, 100, Some(Skipped))]);
    }

    #[test]
    fn a_song_that_went_on_by_itself_is_finished_at_its_length() {
        let mut bench = Bench::start();
        bench.next(NextUp::Another);
        // A blend hands over before the last seconds are heard, and this one
        // was jumped into.
        bench.hear("a", 100, 170);
        bench.recorder.saw(1, false);
        bench.next(NextUp::Another);
        bench.hear("b", 0, 3);
        bench.next(NextUp::Another);
        assert_eq!(
            bench.rows(),
            [(70, 200, Some(Finished)), (3, 3, Some(Skipped))],
            "the end of a is not b's"
        );
    }

    #[test]
    fn a_stream_the_server_cut_off_is_stopped() {
        let mut bench = Bench::start();
        bench.hear("a", 0, 50);
        bench.recorder.saw(0, true);
        bench.hear("a", 50, 55);
        bench.recorder.saw(1, false);
        bench.next(NextUp::Another);
        bench.hear("b", 0, 200);
        bench.recorder.saw(2, false);
        bench.next(NextUp::Another);
        assert_eq!(
            bench.rows(),
            [(55, 55, Some(Stopped)), (200, 200, Some(Finished))]
        );
    }

    /// The signal of a lap and the tick that carries its count come in either
    /// order.
    #[test]
    fn every_lap_is_a_play_of_its_own_and_the_last_one_can_be_skipped() {
        for tick_first in [true, false] {
            let mut bench = Bench::start();
            bench.next(NextUp::Another);
            for lap in 1..=2 {
                bench.hear("a", 0, 199);
                if tick_first {
                    bench.recorder.saw(lap, false);
                }
                bench.recorder.lap_ended();
                bench.next(NextUp::SameSong);
                bench.recorder.saw(lap, false);
            }
            bench.hear("a", 0, 30);
            bench.next(NextUp::Another);
            assert_eq!(
                bench.rows(),
                [
                    (199, 200, Some(Finished)),
                    (199, 200, Some(Finished)),
                    (30, 30, Some(Skipped)),
                ],
                "tick first: {tick_first}"
            );
        }
    }

    #[test]
    fn started_again_by_hand_is_stopped() {
        let mut bench = Bench::start();
        bench.next(NextUp::Another);
        bench.hear("a", 0, 40);
        bench.next(NextUp::SameSong);
        bench.hear("a", 0, 50);
        bench.next(NextUp::Nothing);
        assert_eq!(
            bench.rows(),
            [(40, 40, Some(Stopped)), (50, 50, Some(Stopped))]
        );
    }

    #[test]
    fn a_stop_or_a_station_in_between_makes_it_stopped_not_skipped() {
        let mut bench = Bench::start();
        bench.next(NextUp::Another);
        bench.hear("a", 0, 40);
        bench.recorder.song_interrupted();
        bench.sync();
        assert_eq!(bench.rows(), [(40, 40, None)], "written at the stop");
        bench.next(NextUp::Another);
        assert_eq!(bench.rows(), [(40, 40, Some(Stopped))]);

        // Heard again after it, it can be skipped again.
        bench.hear("b", 0, 40);
        bench.recorder.song_interrupted();
        bench.hear("b", 40, 45);
        bench.next(NextUp::Another);
        assert_eq!(bench.rows()[1], (45, 45, Some(Skipped)));
    }

    #[test]
    fn the_queues_last_song_is_closed_as_the_player_stops() {
        let mut bench = Bench::start();
        bench.next(NextUp::Another);
        bench.hear("a", 0, 199);
        bench.recorder.saw(1, false);
        bench.recorder.song_interrupted();
        bench.sync();
        assert_eq!(bench.rows(), [(199, 200, Some(Finished))]);
        // Played once more: its end before is not this play's.
        for told in [true, false] {
            if told {
                bench.next(NextUp::SameSong);
            }
            bench.hear("a", 0, 20);
            bench.next(NextUp::Another);
            bench.recorder.went_on_before = None;
        }
        let ends: Vec<_> = bench.rows().into_iter().skip(1).collect();
        assert_eq!(ends, [(20, 20, Some(Skipped)), (20, 20, Some(Skipped))]);
    }

    #[test]
    fn a_repeated_song_loaded_afresh_stops_for_a_moment_and_starts_a_new_play() {
        let mut bench = Bench::start();
        bench.next(NextUp::Another);
        bench.hear("a", 0, 199);
        bench.recorder.saw(1, false);
        bench.recorder.song_interrupted();
        bench.recorder.lap_ended();
        bench.next(NextUp::SameSong);
        bench.hear("a", 0, 199);
        bench.recorder.saw(2, false);
        bench.next(NextUp::Another);
        assert_eq!(bench.rows(), [(199, 200, Some(Finished)); 2]);
    }

    #[test]
    fn a_seek_moves_where_it_was_left_and_adds_no_second() {
        let mut bench = Bench::start();
        bench.next(NextUp::Another);
        bench.hear("a", 0, 10);
        bench.recorder.seek_landed(150);
        bench.hear("a", 150, 160);
        bench.recorder.seek_landed(20);
        bench.next(NextUp::Another);
        assert_eq!(bench.rows(), [(20, 20, Some(Skipped))]);
    }

    #[test]
    fn under_two_seconds_is_no_row() {
        let mut bench = Bench::start();
        bench.hear("a", 0, 1);
        bench.recorder.song_interrupted();
        bench.next(NextUp::Another);
        bench.sit("s", true, 2);
        bench.recorder.end_station();
        bench.sync();
        assert_eq!(bench.rows(), []);
        bench.hear("a", 0, 2);
        bench.next(NextUp::Another);
        assert_eq!(bench.rows(), [(2, 2, Some(Skipped))]);
    }

    #[test]
    fn a_running_play_is_written_once_a_minute_and_begins_with_its_first_second() {
        let mut bench = Bench::start();
        bench.next(NextUp::Another);
        // Cued, and played an hour later.
        bench.now_ms += 3_600_000;
        let began = bench.now_ms;
        bench.hear("a", 0, 59);
        assert_eq!(bench.puts, 0);
        bench.hear("a", 59, 60);
        assert_eq!(bench.rows(), [(60, 60, None)]);
        bench.hear("a", 60, 130);
        assert_eq!((bench.puts, bench.rows()), (2, vec![(120, 120, None)]));
        bench.recorder.song_rests();
        bench.recorder.song_rests();
        bench.sync();
        assert_eq!((bench.puts, bench.rows()), (3, vec![(130, 130, None)]));
        assert_eq!(bench.disk.keys().collect::<Vec<_>>(), [&began]);
        bench.recorder.end_all();
        bench.sync();
        assert_eq!(bench.rows(), [(130, 130, Some(Stopped))]);
    }

    #[test]
    fn a_private_play_takes_its_row_with_it() {
        let mut bench = Bench::start();
        bench.next(NextUp::Another);
        bench.hear("a", 0, 90);
        assert_eq!(bench.disk.len(), 1);
        bench.recorder.drop_song();
        bench.sync();
        assert_eq!(bench.rows(), []);
        bench.recorder.drop_song();
        bench.next(NextUp::Another);
        assert_eq!(bench.rows(), []);
    }

    #[test]
    fn a_station_counts_its_clock_without_pauses_and_sleep() {
        let mut bench = Bench::start();
        bench.sit("s", false, 3);
        // The first tick starts the clock.
        bench.sit("s", true, 1 + 30);
        bench.sit("s", false, 40);
        assert_eq!(bench.rows(), [(30, 0, None)], "written at the pause");
        bench.sit("s", true, 5);
        // Suspended for an hour, then the clock set back by one.
        bench.now_ms += 3_600_000;
        bench.sit("s", true, 1);
        bench.now_ms -= 3_600_000;
        bench.sit("s", true, 1);
        bench.sit("t", true, 1 + 7);
        bench.recorder.end_station();
        bench.sync();
        // By start: the clock went back in between.
        let mut rows = bench.rows();
        rows.sort_unstable_by_key(|(seconds, ..)| *seconds);
        assert_eq!(rows, [(7, 0, Some(Stopped)), (45, 0, Some(Stopped))]);
    }

    #[test]
    fn a_clear_starts_the_running_play_over() {
        let mut bench = Bench::start();
        bench.next(NextUp::Another);
        bench.hear("a", 0, 90);
        bench.recorder.song_rests();
        bench.recorder.start_over();
        assert_eq!(bench.recorder.writes, [RecordWrite::Clear]);
        bench.sync();
        bench.hear("a", 90, 100);
        bench.recorder.saw(1, false);
        bench.next(NextUp::Another);
        assert_eq!(bench.rows(), [(10, 200, Some(Finished))]);
    }
}
