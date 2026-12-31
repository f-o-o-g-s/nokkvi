//! nokkvi's own play record: what the tick, the scrobbler's turns, Private Mode
//! and the ends of a session tell [`crate::state::PlayRecorder`], and the
//! writes it asks for.
//!
//! It never changes what is scrobbled, and records with scrobbling off too.

use std::sync::Arc;

use iced::Task;
use nokkvi_data::types::{
    history::Day,
    play_record::{Heard, RecordStats},
    stats::Period,
};
use tracing::{debug, warn};

use crate::{
    Nokkvi,
    app_message::{Message, PlayRecordMessage},
    state::{ActivePlayback, NextUp, Step},
};

#[cfg(test)]
thread_local! {
    /// The time a test says it is; the real one while it says nothing.
    pub(crate) static TEST_CLOCK_MS: std::cell::Cell<Option<i64>> =
        const { std::cell::Cell::new(None) };
}

/// The clock in unix milliseconds, which a play's start is kept in.
fn unix_now_ms() -> i64 {
    #[cfg(test)]
    if let Some(now) = TEST_CLOCK_MS.get() {
        return now;
    }
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

impl Nokkvi {
    /// The scrobbler ends the tracked play and `next` begins.
    pub(crate) fn record_next_play(&mut self, next: Option<&str>, same_song: bool) {
        if self.scrobble.private {
            self.play_recorder.drop_song();
        }
        self.play_recorder.next_play(match next {
            None => NextUp::Nothing,
            Some(_) if same_song => NextUp::SameSong,
            Some(_) => NextUp::Another,
        });
    }

    /// The scrobbler credits a step of the queue song `song_id`.
    pub(crate) fn record_song_step(&mut self, song_id: &str, step: Step) {
        if !self.settings.keep_listening_time {
            return;
        }
        if self.hides_song(song_id) {
            self.play_recorder.drop_song();
            return;
        }
        // The tick has put the song's own words there.
        let bar = &self.playback;
        self.play_recorder
            .heard_song(step, unix_now_ms(), || Heard::Song {
                id: song_id.to_owned(),
                title: bar.title.clone(),
                artist: bar.artist.clone(),
                album: bar.album.clone(),
                length: step.length,
            });
    }

    /// The rest of a tick that describes what is active: a pause, a stop, and
    /// a station's clock (`position_ms`). `engine_on_item`: the station itself
    /// streams.
    pub(crate) fn record_tick(
        &mut self,
        playing: bool,
        paused: bool,
        engine_on_item: bool,
        position_ms: u32,
    ) {
        if !self.settings.keep_listening_time {
            self.play_recorder.switch_off();
            return;
        }
        let stopped = !playing && !paused;
        let ActivePlayback::Radio(radio) = &self.active_playback else {
            self.play_recorder.end_station();
            if stopped {
                self.play_recorder.song_interrupted();
            } else if paused {
                self.play_recorder.song_rests();
            }
            return;
        };
        self.play_recorder.song_interrupted();
        if stopped || self.hides_current_play() {
            self.play_recorder.end_station();
            return;
        }
        let heard = playing && !paused && engine_on_item;
        self.play_recorder.station_tick(
            &radio.station.id,
            &radio.station.name,
            heard,
            position_ms,
            unix_now_ms(),
        );
    }

    /// Private Mode was switched: the running play of a song goes with its
    /// row, a sitting at a station ends with what was heard before.
    pub(crate) fn record_private_mode(&mut self) {
        if self.scrobble.private {
            self.play_recorder.drop_song();
        }
        if self.active_playback.is_radio() && self.hides_current_play() {
            self.play_recorder.end_station();
        }
        self.write_play_record();
    }

    /// The session or the app ends: close what plays. The teardown and the
    /// shutdown do the writes noted here first of all.
    pub(crate) fn end_recorded_plays(&mut self) {
        self.play_recorder.end_all();
        self.note_play_record();
    }

    /// Hand the recorder's writes to the backend, in their order. Whether there
    /// were any.
    fn note_play_record(&mut self) -> bool {
        let writes = self.play_recorder.take_writes();
        let any = !writes.is_empty();
        if let Some(shell) = &self.app_service {
            for write in writes {
                shell.play_record().note(write);
            }
        }
        any
    }

    /// [`Self::note_play_record`], and have them done.
    pub(crate) fn write_play_record(&mut self) {
        if self.note_play_record() {
            self.shell_spawn("play_record", |shell| async move {
                shell.play_record().flush_or_log().await;
                Ok(())
            });
        }
    }

    /// Ask what the record adds up to over `period`; the answer lands in
    /// [`crate::state::StatsState::own_record`] while that period is on show.
    pub fn read_play_record(&mut self, period: Period) -> Task<Message> {
        self.play_recorder.write_running();
        self.note_play_record();
        let today = Day::today();
        let days = (period != Period::AllTime).then(|| period.days(today, today));
        self.shell_task(
            move |shell| async move { shell.play_record().stats(days).await },
            move |read| {
                Message::PlayRecord(PlayRecordMessage::AddedUp {
                    period,
                    record: read.map(Arc::new).map_err(|e| format!("{e:#}")),
                })
            },
        )
    }

    /// A song that is always skipped never gets into the server's log, which the
    /// page has its covers from.
    fn look_up_skipped_songs(&mut self) -> Task<Message> {
        let asked = self.stats.skipped_unknown(&self.history);
        if asked.is_empty() {
            return Task::none();
        }
        self.stats.skipped_asked.extend(asked.iter().cloned());
        let ids = asked.clone();
        self.shell_task(
            move |shell| async move { shell.history_songs(&ids).await },
            move |songs| {
                Message::PlayRecord(PlayRecordMessage::SkippedSongs {
                    asked,
                    songs: songs.map_err(|e| format!("{e:#}")),
                })
            },
        )
    }

    /// Delete the account's record. What plays now starts over at 0. The
    /// question comes before this.
    pub fn clear_play_record(&mut self) -> Task<Message> {
        self.play_recorder.start_over();
        self.note_play_record();
        self.shell_task(
            |shell| async move { shell.play_record().flush_clear().await },
            |done| {
                Message::PlayRecord(PlayRecordMessage::Cleared(
                    done.map_err(|e| format!("{e:#}")),
                ))
            },
        )
    }

    pub(crate) fn handle_play_record(&mut self, message: PlayRecordMessage) -> Task<Message> {
        match message {
            PlayRecordMessage::AddedUp { period, record } => {
                match record {
                    Ok(record) if period == self.stats.period => {
                        self.stats.record = Some((period, record));
                        return self.look_up_skipped_songs();
                    }
                    Ok(_) => {}
                    Err(e) => warn!(" [PLAY RECORD] Can't be read: {e}"),
                }
                Task::none()
            }
            PlayRecordMessage::SkippedSongs { asked, songs } => {
                match songs {
                    Ok(songs) => {
                        self.stats.skipped_songs.extend(songs);
                        // Their covers are asked for with the rows.
                        self.change_stats(|_| {});
                    }
                    Err(e) => {
                        debug!(" [PLAY RECORD] No look at the skipped songs: {e}");
                        for id in asked {
                            self.stats.skipped_asked.remove(&id);
                        }
                    }
                }
                Task::none()
            }
            PlayRecordMessage::Cleared(Ok(())) => {
                // An empty one until the next read: without any, the part of the
                // page with the ring would be gone.
                let empty = Arc::new(RecordStats::default());
                self.stats.record = Some((self.stats.period, empty));
                self.toast_success("Listening record cleared");
                self.read_play_record(self.stats.period)
            }
            PlayRecordMessage::Cleared(Err(e)) => {
                warn!(" [PLAY RECORD] Can't be cleared: {e}");
                self.toast_error("Couldn't clear the listening record");
                Task::none()
            }
        }
    }
}
