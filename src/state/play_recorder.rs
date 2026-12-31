//! nokkvi's own play record: what the play heard now adds to it. Pure, with
//! the time passed in; the handlers carry out what it returns.

use nokkvi_data::types::play_record::{Heard, PlayRow};

/// What is to be done to the kept record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordWrite {
    Put(PlayRow),
    /// By the play's start.
    Delete(i64),
}

/// What follows a play that ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextUp {
    Nothing,
    SameSong,
    Another,
}

/// What one tick heard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    pub seconds: f32,
    pub position: u32,
    /// The engine plays the item the tick names.
    pub on_item: bool,
}

#[derive(Debug, Default)]
pub struct PlayRecorder {
    /// The play heard now.
    row: Option<PlayRow>,
}

impl PlayRecorder {
    /// A play begins at `position`.
    pub fn begin(&mut self, what: Heard, position: u32, now_ms: i64) {
        self.row = Some(PlayRow {
            started_ms: now_ms,
            what,
            seconds: 0,
            left_at: position,
            ended: None,
        });
    }

    /// Time passed. What to write, once a minute.
    pub fn tick(&mut self, step: Step, now_ms: i64) -> Option<RecordWrite> {
        let _ = (&mut self.row, step, now_ms);
        None
    }

    /// A seek arrived at `position`.
    pub fn seek_landed(&mut self, position: u32) {
        let _ = (&mut self.row, position);
    }

    /// Something other than the song's end or a pick stopped it.
    pub fn interrupted(&mut self) {
        let _ = &mut self.row;
    }

    /// The play heard now is private from its first second on.
    pub fn go_private(&mut self) -> Option<RecordWrite> {
        self.row
            .take()
            .map(|row| RecordWrite::Delete(row.started_ms))
    }

    /// The play ends.
    pub fn end(&mut self, by_itself: bool, next: NextUp) -> Option<RecordWrite> {
        let _ = (self.row.take(), by_itself, next);
        None
    }
}
