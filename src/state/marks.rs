//! Presses of a key that loves or rates something whose copy here can be old:
//! the play log's songs come off the disk, and it knows an artist and an album
//! by id alone. The server is asked for the love and the rating first, then
//! told the new one, and what is pressed meanwhile waits its turn.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use nokkvi_data::types::{ItemKind, song::Song};

/// A key that loves or rates what the ring is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkPress {
    Love,
    Rate { up: bool },
}

/// Whether something is loved, and its stars.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mark {
    pub starred: bool,
    pub rating: u32,
}

impl Mark {
    /// What it is after `press`.
    #[must_use]
    pub fn after(self, press: MarkPress) -> Self {
        match press {
            MarkPress::Love => Self {
                starred: !self.starred,
                ..self
            },
            MarkPress::Rate { up: true } => Self {
                rating: (self.rating + 1).min(5),
                ..self
            },
            MarkPress::Rate { up: false } => Self {
                rating: self.rating.saturating_sub(1),
                ..self
            },
        }
    }
}

/// Something whose love and rating the server is asked for before a key
/// changes them.
#[derive(Debug, Clone)]
pub struct UnreadItem {
    pub kind: ItemKind,
    pub id: String,
    pub name: String,
    /// The artist of a song or an album, and their id where it is known.
    pub artist: String,
    pub artist_id: Option<String>,
    /// How its row draws it, for whoever only wants to read that; `None` where
    /// the row says nothing of it.
    pub drawn: Option<Mark>,
}

impl UnreadItem {
    pub fn song(song: &Song) -> Self {
        Self {
            kind: ItemKind::Song,
            id: song.id.clone(),
            name: song.title.clone(),
            artist: song.artist.clone(),
            artist_id: song.artist_id.clone(),
            drawn: None,
        }
    }
}

/// How long the server has to say how something is marked, and to take a
/// change: the API client itself waits for ever.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Debug)]
struct Turn {
    item: UnreadItem,
    /// What was pressed and not yet done, in order.
    presses: Vec<MarkPress>,
    /// Changes on their way to the server.
    writes: u32,
    since: Instant,
}

/// What was pressed on each thing, one ask and one change of it at a time.
#[derive(Debug)]
pub struct Marks {
    turns: HashMap<(ItemKind, String), Turn>,
    pub patience: Duration,
}

impl Default for Marks {
    fn default() -> Self {
        Self {
            turns: HashMap::new(),
            patience: PATIENCE,
        }
    }
}

impl Marks {
    /// Keep `press` until its turn. Whether the server has to be asked now: not
    /// while an ask or a change is on its way, unless the change got no answer.
    pub fn press(&mut self, item: UnreadItem, press: MarkPress) -> bool {
        let patience = self.patience;
        let mut is_new = false;
        let turn = (self.turns)
            .entry((item.kind, item.id.clone()))
            .or_insert_with(|| {
                is_new = true;
                Turn {
                    item,
                    presses: Vec::new(),
                    writes: 0,
                    since: Instant::now(),
                }
            });
        turn.presses.push(press);
        if turn.writes > 0 && turn.since.elapsed() > patience {
            turn.writes = 0;
            is_new = true;
        }
        is_new
    }

    /// The server didn't say: nothing that was pressed is done.
    pub fn give_up(&mut self, kind: ItemKind, id: &str) -> Option<UnreadItem> {
        let turn = self.turns.remove(&(kind, id.to_owned()))?;
        Some(turn.item)
    }

    /// The server said: what to change now. Loves or ratings, not both: a
    /// song's love gives it five stars, so a rating after it goes by the next
    /// answer.
    pub fn take(&mut self, kind: ItemKind, id: &str) -> Option<(UnreadItem, Vec<MarkPress>)> {
        let turn = self.turns.get_mut(&(kind, id.to_owned()))?;
        let is_love = |press: &MarkPress| matches!(press, MarkPress::Love);
        let first = turn.presses.first().is_some_and(is_love);
        let run = (turn.presses.iter())
            .take_while(|press| is_love(press) == first)
            .count();
        turn.writes = 1;
        turn.since = Instant::now();
        Some((turn.item.clone(), turn.presses.drain(..run).collect()))
    }

    /// A change leads to another one, a song's love to its five stars. Whether
    /// it is one of these: [`Self::written`] is then said of it too.
    pub fn writes_more(&mut self, kind: ItemKind, id: &str) -> bool {
        let turn = self.turns.get_mut(&(kind, id.to_owned()));
        let turn = turn.filter(|turn| turn.writes > 0);
        turn.map(|turn| turn.writes += 1).is_some()
    }

    /// The server took a change, or refused it. What waited since then is to be
    /// asked about.
    pub fn written(&mut self, kind: ItemKind, id: &str) -> Option<UnreadItem> {
        let of = (kind, id.to_owned());
        let turn = self.turns.get_mut(&of)?;
        // One that was no longer waited for.
        if turn.writes == 0 {
            return None;
        }
        turn.writes -= 1;
        if turn.writes > 0 {
            return None;
        }
        if turn.presses.is_empty() {
            self.turns.remove(&of);
            return None;
        }
        Some(turn.item.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: MarkPress = MarkPress::Rate { up: true };
    const SONG: ItemKind = ItemKind::Song;

    fn song() -> UnreadItem {
        UnreadItem {
            kind: SONG,
            id: "s1".to_owned(),
            name: "Song".to_owned(),
            artist: String::new(),
            artist_id: None,
            drawn: None,
        }
    }

    /// The server is asked once for all that is pressed until it answers, and
    /// again for what came while the change was on its way.
    #[test]
    fn presses_take_turns() {
        let mut marks = Marks::default();
        assert!(marks.press(song(), MarkPress::Love));
        assert!(!marks.press(song(), UP));
        let (_, run) = marks.take(SONG, "s1").expect("a turn");
        assert_eq!(run, [MarkPress::Love]);
        assert!(marks.writes_more(SONG, "s1"), "its five stars");
        assert!(marks.written(SONG, "s1").is_none(), "the stars to come");
        assert!(!marks.press(song(), UP));
        assert!(marks.written(SONG, "s1").is_some(), "the stars wait");
        let (_, run) = marks.take(SONG, "s1").expect("a turn");
        assert_eq!(run, [UP, UP]);
        assert!(marks.written(SONG, "s1").is_none());
        assert!(!marks.writes_more(SONG, "s1"), "a love from elsewhere");
        assert!(marks.press(song(), UP), "all done: asked anew");
    }

    /// A change that never gets an answer doesn't keep the keys for good, and
    /// its late answer ends nobody else's turn.
    #[test]
    fn a_change_without_an_answer_is_not_waited_for() {
        let mut marks = Marks {
            patience: Duration::ZERO,
            ..Marks::default()
        };
        assert!(marks.press(song(), UP));
        assert!(!marks.press(song(), UP), "an ask ends by itself");
        let _ = marks.take(SONG, "s1");
        std::thread::sleep(Duration::from_millis(2));
        assert!(marks.press(song(), UP));
        assert!(marks.written(SONG, "s1").is_none(), "too late");
        let (_, run) = marks.take(SONG, "s1").expect("still its turn");
        assert_eq!(run, [UP]);
    }
}
