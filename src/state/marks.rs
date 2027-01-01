//! Presses of a key that loves or rates something whose copy here can be old:
//! the play log's songs come off the disk, it knows an artist and an album by id
//! alone, and a song queued from it lies in the queue as that copy until its
//! love and rating are read ([`OwnMarks`]). The server is asked for both first,
//! then told the new one, and what is pressed meanwhile waits its turn. So does
//! a press for the changes other views have on their way.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use nokkvi_data::{
    backend::queue::QueueSongUIViewData,
    types::{ItemKind, song::Song},
};

/// A key that loves or rates what the ring is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkPress {
    Love {
        /// Whether the row drew a heart as the key was pressed, which is then
        /// pressed for the opposite. `None` where it says nothing of it: the key
        /// turns around what the server has.
        drawn: Option<bool>,
    },
    Rate {
        up: bool,
    },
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
            MarkPress::Love { drawn } => Self {
                starred: !drawn.unwrap_or(self.starred),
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

/// `presses` without the loves that take each other back: two for the same
/// heart, or two where none was drawn.
fn that_count(presses: impl IntoIterator<Item = MarkPress>) -> Vec<MarkPress> {
    let mut count: Vec<MarkPress> = Vec::new();
    for press in presses {
        if matches!(press, MarkPress::Love { .. }) && count.last() == Some(&press) {
            count.pop();
        } else {
            count.push(press);
        }
    }
    count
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
    /// What its row has of it, for whoever only wants to read that; `None`
    /// where the row says nothing of it.
    pub drawn: Option<Mark>,
    /// Whether the row draws the heart too: its column can be hidden.
    pub shows_heart: bool,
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
            shows_heart: false,
        }
    }

    /// A song as the Queue draws it.
    pub fn queued(song: &QueueSongUIViewData, shows_heart: bool) -> Self {
        Self {
            kind: ItemKind::Song,
            id: song.id.clone(),
            name: song.title.clone(),
            artist: song.artist.clone(),
            artist_id: Some(song.artist_id.clone()).filter(|id| !id.is_empty()),
            drawn: Some(Mark {
                starred: song.starred,
                rating: song.rating.unwrap_or(0),
            }),
            shows_heart,
        }
    }

    /// The key for its heart.
    #[must_use]
    pub fn love(&self) -> MarkPress {
        let drawn = self.drawn.filter(|_| self.shows_heart);
        MarkPress::Love {
            drawn: drawn.map(|mark| mark.starred),
        }
    }
}

/// How long the server has to say how something is marked, and to take a
/// change: the API client itself waits for ever.
const PATIENCE: Duration = Duration::from_secs(10);

/// How long the server takes before whoever pressed a key hears that it is being
/// waited for.
pub(crate) const SLOW_AFTER: Duration = Duration::from_millis(500);

/// A love or a rating changed in nokkvi itself.
#[derive(Debug)]
struct OwnChange<T> {
    to: T,
    at: Instant,
    /// When the server was through with it.
    through: Option<Instant>,
}

impl<T> OwnChange<T> {
    fn new(to: T) -> Self {
        Self {
            to,
            at: Instant::now(),
            through: None,
        }
    }

    /// Whether what the server says, asked at `asked`, can be from before it.
    fn is_over(&self, asked: Instant) -> bool {
        match self.through {
            Some(through) => asked < through,
            // A change can take the server as long as an answer.
            None => asked.saturating_duration_since(self.at) < PATIENCE,
        }
    }
}

/// The loves and ratings of songs changed in nokkvi itself: an answer asked for
/// before the server was through with one can be older than it.
#[derive(Debug, Default)]
pub struct OwnMarks {
    loves: HashMap<String, OwnChange<bool>>,
    ratings: HashMap<String, OwnChange<u32>>,
}

impl OwnMarks {
    pub fn loved(&mut self, song_id: &str, starred: bool) {
        self.loves
            .insert(song_id.to_owned(), OwnChange::new(starred));
    }

    pub fn rated(&mut self, song_id: &str, rating: u32) {
        self.ratings
            .insert(song_id.to_owned(), OwnChange::new(rating));
    }

    /// Nothing of this song is on its way to the server any more.
    fn through(&mut self, song_id: &str) {
        let now = Some(Instant::now());
        if let Some(love) = self.loves.get_mut(song_id) {
            love.through = love.through.or(now);
        }
        if let Some(stars) = self.ratings.get_mut(song_id) {
            stars.through = stars.through.or(now);
        }
    }

    /// What `song_id` is marked by now, where the server, asked at `asked`,
    /// says `answer`.
    #[must_use]
    pub fn over(&self, song_id: &str, asked: Instant, answer: Mark) -> Mark {
        let love = self.loves.get(song_id).filter(|love| love.is_over(asked));
        let stars = (self.ratings.get(song_id)).filter(|stars| stars.is_over(asked));
        Mark {
            starred: love.map_or(answer.starred, |love| love.to),
            rating: stars.map_or(answer.rating, |stars| stars.to),
        }
    }
}

#[derive(Debug, Default)]
struct Turn {
    /// As its row stood at the last press.
    item: Option<UnreadItem>,
    /// What was pressed and not yet done, in order.
    presses: Vec<MarkPress>,
    /// The server is being asked.
    is_asked: bool,
    /// A change began since then, so the answer can be from before it.
    is_outrun: bool,
    /// Changes on their way to the server, by their number.
    writes: Vec<u64>,
    /// The server takes its time over what is on its way.
    is_slow: bool,
}

impl Turn {
    /// Whether the server is to be asked now, which then counts as done: for a
    /// press, and once nothing is on its way.
    fn asks(&mut self) -> Option<UnreadItem> {
        if self.presses.is_empty() || self.is_asked || !self.writes.is_empty() {
            return None;
        }
        self.is_asked = true;
        self.item.clone()
    }

    fn is_over(&self) -> bool {
        self.presses.is_empty() && !self.is_asked && self.writes.is_empty()
    }
}

/// What to do once the server has said how something is marked.
#[derive(Debug)]
pub enum Answered {
    /// Nothing was pressed, or a change is on its way: its word comes.
    Waits,
    /// A change was made meanwhile.
    AskAgain(UnreadItem),
    Do(UnreadItem, Vec<MarkPress>),
}

/// What was pressed on each thing, one ask and one change of it at a time, and
/// every change on its way.
#[derive(Debug)]
pub struct Marks {
    turns: HashMap<(ItemKind, String), Turn>,
    /// The number of the last change.
    last_write: u64,
    /// Queued songs whose love and rating in the queue are an old copy's, and
    /// when they were queued.
    unread: HashMap<String, Instant>,
    /// Those of them that are in the queue by now: no old copy comes after.
    landed: HashSet<String>,
    pub patience: Duration,
    pub own: OwnMarks,
}

impl Default for Marks {
    fn default() -> Self {
        Self {
            turns: HashMap::new(),
            last_write: 0,
            unread: HashMap::new(),
            landed: HashSet::new(),
            patience: PATIENCE,
            own: OwnMarks::default(),
        }
    }
}

impl Marks {
    /// The turn of this, to change; one that is over is forgotten.
    fn turn<T>(&mut self, kind: ItemKind, id: &str, change: impl FnOnce(&mut Turn) -> T) -> T {
        let of = (kind, id.to_owned());
        let turn = self.turns.entry(of.clone()).or_default();
        let result = change(turn);
        if turn.is_over() {
            self.turns.remove(&of);
        }
        result
    }

    /// Keep `press` until its turn. Returns what the server has to be asked
    /// about now: nothing while an ask or a change is on its way.
    pub fn press(&mut self, item: UnreadItem, press: MarkPress) -> Option<UnreadItem> {
        let (kind, id) = (item.kind, item.id.clone());
        self.turn(kind, &id, |turn| {
            turn.item = Some(item);
            turn.presses.push(press);
            turn.asks()
        })
    }

    /// The server takes its time over this. Returns what waits for it.
    pub fn slow(&mut self, kind: ItemKind, id: &str) -> Option<UnreadItem> {
        self.turn(kind, id, |turn| {
            turn.is_slow = true;
            turn.item.clone().filter(|_| !turn.presses.is_empty())
        })
    }

    #[must_use]
    pub fn is_slow(&self, kind: ItemKind, id: &str) -> bool {
        (self.turns.get(&(kind, id.to_owned()))).is_some_and(|turn| turn.is_slow)
    }

    /// The server didn't say: nothing that was pressed is done.
    pub fn give_up(&mut self, kind: ItemKind, id: &str) -> Option<UnreadItem> {
        self.turn(kind, id, |turn| {
            (turn.is_asked, turn.is_slow) = (false, false);
            let dropped = std::mem::take(&mut turn.presses);
            turn.item.take().filter(|_| !dropped.is_empty())
        })
    }

    /// The server said: what to change now. Loves or ratings, not both: a
    /// song's love gives it five stars, so a rating after it goes by the next
    /// answer ([`Self::next`]).
    pub fn answered(&mut self, kind: ItemKind, id: &str) -> Answered {
        self.turn(kind, id, |turn| {
            (turn.is_asked, turn.is_slow) = (false, false);
            let is_outrun = std::mem::take(&mut turn.is_outrun);
            if turn.presses.is_empty() || !turn.writes.is_empty() {
                return Answered::Waits;
            }
            if is_outrun {
                return turn.asks().map_or(Answered::Waits, Answered::AskAgain);
            }
            let Some(item) = turn.item.clone() else {
                return Answered::Waits;
            };
            let is_love = |press: &MarkPress| matches!(press, MarkPress::Love { .. });
            let first = turn.presses.first().is_some_and(is_love);
            let run = (turn.presses.iter())
                .take_while(|press| is_love(press) == first)
                .count();
            Answered::Do(item, that_count(turn.presses.drain(..run)))
        })
    }

    /// What the server has to be asked about now that one thing is done.
    pub fn next(&mut self, kind: ItemKind, id: &str) -> Option<UnreadItem> {
        self.turn(kind, id, Turn::asks)
    }

    /// A change goes to the server, whoever makes it. Returns its number, for
    /// [`Self::written`] or [`Self::unanswered`].
    pub fn writes(&mut self, kind: ItemKind, id: &str) -> u64 {
        self.last_write += 1;
        let write = self.last_write;
        self.turn(kind, id, |turn| {
            turn.writes.push(write);
            turn.is_outrun = turn.is_asked;
        });
        write
    }

    /// The server took a change, or refused it. Returns what waited for it and
    /// is to be asked about.
    pub fn written(&mut self, kind: ItemKind, id: &str, write: u64) -> Option<UnreadItem> {
        let (is_last, asks) = self.turn(kind, id, |turn| {
            turn.writes.retain(|other| *other != write);
            turn.is_slow &= !turn.writes.is_empty();
            (turn.writes.is_empty(), turn.asks())
        });
        if is_last && kind == ItemKind::Song {
            self.own.through(id);
        }
        asks
    }

    /// A change got no answer in time: it is no longer waited for. Returns what
    /// was pressed on since, which is not done: done later, or together with
    /// the next press, it would come as a surprise.
    pub fn unanswered(&mut self, kind: ItemKind, id: &str, write: u64) -> Option<UnreadItem> {
        self.turn(kind, id, |turn| {
            let before = turn.writes.len();
            turn.writes.retain(|other| *other != write);
            turn.is_slow &= !turn.writes.is_empty();
            if turn.writes.len() == before || turn.presses.is_empty() {
                return None;
            }
            turn.presses.clear();
            turn.item.take()
        })
    }

    /// These songs are queued from copies that can be old: until
    /// [`Self::queue_has`] the keys don't go by their rows.
    pub fn queue_lacks(&mut self, song_ids: &[String], queued: Instant) {
        for id in song_ids {
            self.unread.insert(id.clone(), queued);
            self.landed.remove(id);
        }
    }

    /// What was queued at `queued` is in the queue.
    pub fn queue_took(&mut self, song_ids: &[String], queued: Instant) {
        for id in song_ids {
            if self.unread.get(id).is_some_and(|since| *since <= queued) {
                self.landed.insert(id.clone());
            }
        }
    }

    /// When this song was queued, where its rows still wait for an answer and
    /// one put into them now would stay: for [`Self::queue_has`].
    #[must_use]
    pub fn queued_unread(&self, song_id: &str) -> Option<Instant> {
        let queued = self.unread.get(song_id)?;
        self.landed.contains(song_id).then_some(*queued)
    }

    /// The rows of these draw what the server has, where they weren't queued
    /// again since `queued`.
    pub fn queue_has(&mut self, song_ids: &[String], queued: Instant) {
        for id in song_ids {
            if self.unread.get(id).is_some_and(|since| *since <= queued) {
                self.unread.remove(id);
                self.landed.remove(id);
            }
        }
    }

    /// Whether a key can't go by this song's queue rows: their love and rating
    /// are an old copy's, or a press before it still waits.
    #[must_use]
    pub fn is_unread_in_queue(&self, song_id: &str) -> bool {
        let turn = self.turns.get(&(ItemKind::Song, song_id.to_owned()));
        self.unread.contains_key(song_id) || turn.is_some_and(|turn| !turn.presses.is_empty())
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
            shows_heart: false,
        }
    }

    /// What the server's answer has done; that it is asked instead fails.
    fn done(marks: &mut Marks) -> Vec<MarkPress> {
        match marks.answered(SONG, "s1") {
            Answered::Do(_, presses) => presses,
            other => panic!("{other:?}"),
        }
    }

    /// The server is asked once for all that is pressed until it answers, and
    /// again for what came while the change was on its way.
    #[test]
    fn presses_take_turns() {
        let mut marks = Marks::default();
        let love = song().love();
        assert!(marks.press(song(), love).is_some());
        assert!(marks.press(song(), UP).is_none());
        assert_eq!(done(&mut marks), [love]);
        let star = marks.writes(SONG, "s1");
        assert!(marks.next(SONG, "s1").is_none(), "the star is on its way");
        let stars = marks.writes(SONG, "s1");
        assert!(marks.written(SONG, "s1", star).is_none(), "its five stars");
        assert!(marks.press(song(), UP).is_none());
        assert!(marks.written(SONG, "s1", stars).is_some(), "the rating");
        assert_eq!(done(&mut marks), [UP, UP]);
        assert!(marks.turns.is_empty(), "nothing is left over");
        assert!(marks.press(song(), UP).is_some(), "all done: asked anew");
    }

    /// An answer asked for before a change from another view says nothing of it,
    /// whether that is through by then or not.
    #[test]
    fn an_answer_from_before_a_change_is_asked_for_again() {
        for is_through in [true, false] {
            let mut marks = Marks::default();
            assert!(marks.press(song(), UP).is_some());
            let click = marks.writes(SONG, "s1");
            if is_through {
                assert!(marks.written(SONG, "s1", click).is_none(), "one ask");
                let answer = marks.answered(SONG, "s1");
                assert!(matches!(answer, Answered::AskAgain(_)), "{answer:?}");
            } else {
                let answer = marks.answered(SONG, "s1");
                assert!(matches!(answer, Answered::Waits), "{answer:?}");
                assert!(marks.written(SONG, "s1", click).is_some());
            }
            assert_eq!(done(&mut marks), [UP]);
            assert!(marks.turns.is_empty());
        }
    }

    /// Two loves for the same heart are none; where the row has changed since
    /// the first, the second one is for what it draws then.
    #[test]
    fn loves_for_the_same_heart_cancel_out() {
        let love = |drawn| MarkPress::Love { drawn };
        let (unseen, empty, full) = (love(None), love(Some(false)), love(Some(true)));
        for (presses, on_server, is) in [
            (vec![empty], true, true),
            (vec![empty], false, true),
            (vec![full], false, false),
            (vec![empty; 2], true, true),
            (vec![empty; 2], false, false),
            (vec![empty; 3], false, true),
            (vec![empty, full], true, false),
            (vec![unseen], true, false),
            (vec![unseen; 2], true, true),
            (vec![unseen, full], false, false),
        ] {
            let was = Mark {
                starred: on_server,
                rating: 3,
            };
            let now = (that_count(presses.clone()).into_iter()).fold(was, Mark::after);
            let is = Mark { starred: is, ..was };
            assert_eq!(now, is, "{presses:?} on {on_server}");
        }
        assert_eq!(that_count([UP, UP]), [UP, UP], "stars add up");
    }

    /// nokkvi's own change counts over an answer asked for before it or right
    /// after it, each of the two by itself; a later answer knows of it.
    #[test]
    fn a_change_of_ones_own_is_newer_than_an_answer() {
        let mut own = OwnMarks::default();
        let answer = Mark {
            starred: false,
            rating: 2,
        };
        let before = Instant::now();
        own.loved("s1", true);
        let is = |own: &OwnMarks, asked| {
            let mark = own.over("s1", asked, answer);
            (mark.starred, mark.rating)
        };
        assert_eq!(is(&own, before), (true, 2));
        own.rated("s1", 5);
        assert_eq!(is(&own, Instant::now()), (true, 5));
        assert_eq!(is(&own, Instant::now() + PATIENCE * 2), (false, 2));
        assert_eq!(own.over("s2", before, answer), answer);
    }

    /// A change that never gets an answer doesn't keep the keys for good, and
    /// its late answer ends no other change's turn.
    #[test]
    fn a_change_without_an_answer_is_not_waited_for() {
        let mut marks = Marks::default();
        let lost = marks.writes(SONG, "s1");
        assert!(marks.unanswered(SONG, "s1", lost).is_none(), "none waits");
        assert!(marks.press(song(), UP).is_some(), "the keys work again");
        assert_eq!(done(&mut marks), [UP]);
        let second = marks.writes(SONG, "s1");
        assert!(marks.press(song(), UP).is_none(), "it waits for the second");
        assert!(marks.written(SONG, "s1", lost).is_none(), "too late");
        assert!(marks.unanswered(SONG, "s1", lost).is_none(), "nor that");
        assert!(marks.written(SONG, "s1", second).is_some(), "its own word");

        // What waits for one that is lost is dropped, and not done later.
        let _ = done(&mut marks);
        let lost = marks.writes(SONG, "s1");
        assert!(marks.press(song(), UP).is_none());
        assert!(marks.unanswered(SONG, "s1", lost).is_some());
        assert!(marks.turns.is_empty());
    }

    /// A press behind something slow is told of, one that waits for nothing
    /// slow isn't.
    #[test]
    fn slow_is_what_is_on_its_way() {
        let mut marks = Marks::default();
        let click = marks.writes(SONG, "s1");
        assert!(marks.slow(SONG, "s1").is_none(), "nobody waits");
        assert!(marks.is_slow(SONG, "s1"));
        let _ = marks.press(song(), UP);
        assert!(marks.slow(SONG, "s1").is_some());
        assert!(marks.written(SONG, "s1", click).is_some());
        assert!(!marks.is_slow(SONG, "s1"), "the ask has only begun");
        let _ = marks.slow(SONG, "s1");
        let _ = done(&mut marks);
        assert!(marks.slow(SONG, "s1").is_none());
        assert!(!marks.is_slow(SONG, "s1"), "nothing is on its way");
    }

    /// The answer about one add says nothing of the copy a later one put in.
    #[test]
    fn a_queued_song_is_known_by_the_answer_to_its_last_add() {
        let mut marks = Marks::default();
        let ids = ["s1".to_owned()];
        let first = Instant::now();
        let second = first + Duration::from_millis(1);
        marks.queue_lacks(&ids, first);
        marks.queue_lacks(&ids, second);
        marks.queue_has(&ids, first);
        assert!(marks.is_unread_in_queue("s1"));
        marks.queue_has(&ids, second);
        assert!(!marks.is_unread_in_queue("s1"));
    }

    /// An answer put into the rows while the add is still on its way would be
    /// followed by the old copy: only what is in the queue can be known.
    #[test]
    fn a_song_still_being_queued_is_not_put_right() {
        let mut marks = Marks::default();
        let ids = ["s1".to_owned()];
        let first = Instant::now();
        marks.queue_lacks(&ids, first);
        assert_eq!(marks.queued_unread("s1"), None, "on its way");
        marks.queue_took(&ids, first);
        assert_eq!(marks.queued_unread("s1"), Some(first));

        let again = first + Duration::from_secs(1);
        marks.queue_lacks(&ids, again);
        marks.queue_took(&ids, first);
        assert_eq!(marks.queued_unread("s1"), None, "on its way again");
    }
}
