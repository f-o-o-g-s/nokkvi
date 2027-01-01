//! The love and rating keys on what is only a copy here (Stats, the History, a
//! song queued from there): the server is asked how it is marked, then told the
//! change. Songs queued from such a copy play at once, and the queue's copies
//! are put right after it. Every view's changes are counted while they are on
//! their way, so such a key comes after them.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use iced::Task;
use nokkvi_data::{
    backend::app_service::AppService,
    types::{
        ItemKind,
        batch::{BatchItem, BatchPayload},
    },
};
use tracing::warn;

use super::CenterItemInfo;
use crate::{
    Nokkvi,
    app_message::{HotkeyMessage, Message, QueueLoaderMessage},
    state::{Answered, Mark, MarkPress, SLOW_AFTER, UnreadItem},
    update::components::session_expired_message,
    views::RowAction,
};

/// The songs among `payload`'s rows. An album, an artist or a genre is read
/// from the server when it is queued.
pub(in crate::update) fn songs_in(payload: &BatchPayload) -> Vec<String> {
    song_ids_of(&payload.items)
}

/// The songs among `items`, each queued as the copy it is.
pub(in crate::update) fn song_ids_of<'a>(
    items: impl IntoIterator<Item = &'a BatchItem>,
) -> Vec<String> {
    (items.into_iter())
        .filter_map(|item| match item {
            BatchItem::Song(song) => Some(song.id.clone()),
            BatchItem::Album(_)
            | BatchItem::Artist(_)
            | BatchItem::Genre(_)
            | BatchItem::Playlist(_) => None,
        })
        .collect()
}

/// The songs a row menu's entry puts into the queue as its row holds them.
pub(in crate::update) fn songs_queued_by(action: &RowAction) -> Vec<String> {
    match action {
        RowAction::Play(payload)
        | RowAction::ShufflePlay(payload)
        | RowAction::AddToQueue(payload) => songs_in(payload),
        // An Instant Mix sees to its own once it lands, and the mix they are
        // added to once it is played or queued.
        RowAction::InstantMix(_)
        | RowAction::AddToDefaultPlaylist(_)
        | RowAction::AddToPlaylist(_)
        | RowAction::AddToMix(_)
        | RowAction::ShowPlays(_)
        | RowAction::ShowInfo(_)
        | RowAction::ShowInFolder(_)
        | RowAction::FindSimilar { .. }
        | RowAction::TopSongs { .. }
        | RowAction::SimilarArtists(_) => Vec::new(),
    }
}

impl UnreadItem {
    fn with(self, mark: Mark) -> CenterItemInfo {
        CenterItemInfo {
            id: self.id,
            name: self.name,
            artist: self.artist,
            artist_id: self.artist_id,
            starred: mark.starred,
            rating: mark.rating,
            kind: self.kind,
        }
    }
}

/// How the server has it marked.
async fn read_mark(shell: AppService, kind: ItemKind, id: String) -> anyhow::Result<Mark> {
    let (starred, rating) = match kind {
        ItemKind::Song => {
            let songs = shell.history_songs(std::slice::from_ref(&id)).await?;
            let song = songs.get(&id);
            let song = song.ok_or_else(|| anyhow::anyhow!("The server has no such song"))?;
            (song.song.starred, song.song.rating)
        }
        ItemKind::Artist => {
            let artist = shell.artists_api().await?.load_artist(&id).await?;
            (artist.is_starred(), artist.rating)
        }
        ItemKind::Album => {
            let album = shell.albums_api().await?.load_album(&id).await?;
            (album.is_starred(), album.rating)
        }
        ItemKind::Playlist => anyhow::bail!("A playlist is not asked about"),
    };
    Ok(Mark {
        starred,
        rating: rating.unwrap_or(0),
    })
}

impl Nokkvi {
    /// Do what `press` says to `item` once the server has said how it is marked
    /// now.
    pub(in crate::update) fn press_mark(
        &mut self,
        item: UnreadItem,
        press: MarkPress,
    ) -> Task<Message> {
        if self.app_service.is_none() {
            return Task::none();
        }
        let (kind, id) = (item.kind, item.id.clone());
        let asks = self.marks.press(item, press);
        // What it waits for has been said to be slow already.
        if asks.is_none() && self.marks.is_slow(kind, &id) {
            return self.handle_mark_slow(kind, &id);
        }
        self.ask_for_marks_of(asks)
    }

    fn ask_for_marks_of(&self, item: Option<UnreadItem>) -> Task<Message> {
        item.map_or_else(Task::none, |item| self.ask_for_mark(&item))
    }

    /// `work`, and `word` once it takes longer than `time`.
    fn with_word_after(
        &self,
        time: Duration,
        word: HotkeyMessage,
        work: Task<Message>,
    ) -> Task<Message> {
        let word = Self::session_scoped(self.session_generation.current(), Message::Hotkey(word));
        let (running, ended) = futures::channel::oneshot::channel::<()>();
        // The sender goes with the work, whether it came to its end or not.
        let late = async move { tokio::time::timeout(time, ended).await.is_err() };
        let late = Task::future(late).then(move |is_late| {
            if is_late {
                Task::done(word.clone())
            } else {
                Task::none()
            }
        });
        let end = Task::future(async move { drop(running) }).discard();
        Task::batch([work.chain(end), late])
    }

    fn ask_for_mark(&self, item: &UnreadItem) -> Task<Message> {
        let (kind, id) = (item.kind, item.id.clone());
        let (asked, patience) = (id.clone(), self.marks.patience);
        let slow = HotkeyMessage::MarkSlow(kind, id.clone());
        let ask = self.shell_task(
            move |shell| tokio::time::timeout(patience, read_mark(shell, kind, asked)),
            move |answer| {
                // The error itself stays out of the log: it can quote the
                // answer, and with it what was played.
                let mark = match answer {
                    Ok(Ok(mark)) => Some(mark),
                    Ok(Err(e)) => {
                        if let Some(expired) = session_expired_message(&e) {
                            return expired;
                        }
                        warn!(" Can't read the love and rating of a {kind}");
                        None
                    }
                    Err(_) => {
                        warn!(" No answer about the love and rating of a {kind}");
                        None
                    }
                };
                Message::Hotkey(HotkeyMessage::MarkRead(kind, id, mark))
            },
        );
        self.with_word_after(SLOW_AFTER, slow, ask)
    }

    /// Nothing shows of a press that waits, so it would be made again.
    pub(super) fn handle_mark_slow(&mut self, kind: ItemKind, id: &str) -> Task<Message> {
        if let Some(item) = self.marks.slow(kind, id) {
            self.toast_info(format!("Waiting for the server: {}", item.name));
        }
        Task::none()
    }

    /// The server's answer: what was pressed until now is one change.
    pub(super) fn handle_mark_read(
        &mut self,
        kind: ItemKind,
        id: &str,
        mark: Option<Mark>,
    ) -> Task<Message> {
        let Some(was) = mark else {
            if let Some(item) = self.marks.give_up(kind, id) {
                self.toast_error(format!("Couldn't read \"{}\" from the server", item.name));
            }
            return Task::none();
        };
        let (item, presses) = match self.marks.answered(kind, id) {
            Answered::Do(item, presses) => (item, presses),
            Answered::AskAgain(item) => return self.ask_for_mark(&item),
            Answered::Waits => return Task::none(),
        };
        if kind == ItemKind::Song && item.drawn.is_some_and(|drawn| drawn != was) {
            self.history
                .songs_changed(Some(std::slice::from_ref(&item.id)));
        }
        let now = presses.iter().copied().fold(was, Mark::after);
        // The answer is as good for the queue's old copy, with the change that
        // goes out now already in it.
        let queue = if kind == ItemKind::Song && self.marks.is_unread_in_queue(id) {
            let put_right = self.mark_queued([(item.id.clone(), (now, None))].into());
            match self.marks.queued_unread(id) {
                Some(queued) => put_right.chain(self.say_shown(vec![item.id.clone()], queued)),
                None => put_right,
            }
        } else {
            Task::none()
        };
        let item = item.with(was);
        let write = match presses.first() {
            Some(MarkPress::Rate { .. }) => self.rate_item(item, now.rating),
            Some(MarkPress::Love { .. }) if now.starred != was.starred => self.toggle_star_of(item),
            // What its row didn't draw, or loved and unloved again.
            Some(MarkPress::Love { .. }) | None => {
                let is = if was.starred {
                    "★ Already starred"
                } else {
                    "☆ Already unstarred"
                };
                self.toast_info(format!("{is}: {}", item.name));
                Task::none()
            }
        };
        // Nothing more goes out while the change is on its way.
        let next = self.marks.next(kind, id);
        Task::batch([queue, write, self.ask_for_marks_of(next)])
    }

    /// `write`, a love or a rating of this that goes to the server, and the word
    /// that it is through, whichever way it went. Every one goes through here:
    /// a key that asks the server first waits for it.
    pub(in crate::update) fn counting_change(
        &mut self,
        kind: ItemKind,
        id: &str,
        write: Task<Message>,
    ) -> Task<Message> {
        if self.app_service.is_none() {
            return write;
        }
        let number = self.marks.writes(kind, id);
        let slow = HotkeyMessage::MarkSlow(kind, id.to_owned());
        let unanswered = HotkeyMessage::MarkUnanswered(kind, id.to_owned(), number);
        let written = Message::Hotkey(HotkeyMessage::MarkWritten(kind, id.to_owned(), number));
        let write = self.with_word_after(SLOW_AFTER, slow, write);
        let write = self.with_word_after(self.marks.patience, unanswered, write);
        let generation = self.session_generation.current();
        write.chain(Task::done(Self::session_scoped(generation, written)))
    }

    /// A change is through: ask again for what was pressed since.
    pub(super) fn handle_mark_written(
        &mut self,
        kind: ItemKind,
        id: &str,
        write: u64,
    ) -> Task<Message> {
        let next = self.marks.written(kind, id, write);
        self.ask_for_marks_of(next)
    }

    pub(super) fn handle_mark_unanswered(
        &mut self,
        kind: ItemKind,
        id: &str,
        write: u64,
    ) -> Task<Message> {
        if let Some(item) = self.marks.unanswered(kind, id, write) {
            self.toast_error(format!(
                "No answer from the server yet: \"{}\" wasn't changed again",
                item.name
            ));
        }
        Task::none()
    }

    /// `play`, which queues the songs `ids` from copies that can be old, and
    /// after it the word to read how the server has them marked.
    /// Until then the Queue's keys on them ask the server first.
    pub(in crate::update) fn reading_marks(
        &mut self,
        mut ids: Vec<String>,
        play: Task<Message>,
    ) -> Task<Message> {
        let mut seen = HashSet::new();
        ids.retain(|id| seen.insert(id.clone()));
        if ids.is_empty() || self.app_service.is_none() {
            return play;
        }
        let asked = Instant::now();
        self.marks.queue_lacks(&ids, asked);
        let read = Message::Hotkey(HotkeyMessage::ReadQueuedMarks(ids, asked));
        let generation = self.session_generation.current();
        play.chain(Task::done(Self::session_scoped(generation, read)))
    }

    /// The play that queued `ids` at `asked` is through.
    pub(super) fn read_queued_marks(&mut self, ids: Vec<String>, asked: Instant) -> Task<Message> {
        self.marks.queue_took(&ids, asked);
        // Nobody waits for it, and four requests share the line.
        let patience = self.marks.patience * 3;
        self.shell_task(
            move |shell| async move { shell.history_songs_in_parts(&ids, patience).await },
            move |parts| {
                let mut marks = HashMap::new();
                for part in parts {
                    match part {
                        Ok(songs) => marks.extend(songs.into_iter().map(|(id, song)| {
                            let mark = Mark {
                                starred: song.song.starred,
                                rating: song.song.rating.unwrap_or(0),
                            };
                            (id, (mark, song.song.play_count))
                        })),
                        Err(e) => {
                            if let Some(expired) = session_expired_message(&e) {
                                return expired;
                            }
                            // As above, the error stays out of the log.
                            warn!(" Can't read the loves and ratings of some queued songs");
                        }
                    }
                }
                Message::Hotkey(HotkeyMessage::QueuedMarksRead(marks, asked))
            },
        )
    }

    /// The server's answer about queued songs. Their rows count as known once
    /// they draw it; one that got none stays unread.
    pub(super) fn handle_queued_marks_read(
        &self,
        mut marks: HashMap<String, (Mark, Option<u32>)>,
        asked: Instant,
    ) -> Task<Message> {
        for (id, (mark, _)) in &mut marks {
            *mark = self.marks.own.over(id, asked, *mark);
        }
        let ids = marks.keys().cloned().collect();
        (self.mark_queued(marks)).chain(self.say_shown(ids, asked))
    }

    /// The word that the rows of `ids`, queued at `queued`, draw what the server
    /// has.
    fn say_shown(&self, ids: Vec<String>, queued: Instant) -> Task<Message> {
        let shown = Message::Hotkey(HotkeyMessage::QueuedMarksShown(ids, queued));
        let generation = self.session_generation.current();
        Task::done(Self::session_scoped(generation, shown))
    }

    /// Put the queue's copies right, all at once. The rows are read from the
    /// queue again rather than changed here: the read after the play may still
    /// be on its way with the old ones.
    fn mark_queued(&self, marks: HashMap<String, (Mark, Option<u32>)>) -> Task<Message> {
        self.shell_task(
            move |shell| async move {
                let queue = shell.queue().queue_manager();
                let changed = queue.lock().await.update_song_marks(marks.iter().map(
                    |(id, (mark, play_count))| {
                        let rating = (mark.rating > 0).then_some(mark.rating);
                        (id.as_str(), mark.starred, rating, *play_count)
                    },
                ));
                if changed {
                    Some(shell.queue().rows().await)
                } else {
                    None
                }
            },
            |rows| {
                rows.map_or(Message::NoOp, |rows| {
                    Message::QueueLoader(QueueLoaderMessage::Loaded(Ok(rows)))
                })
            },
        )
    }
}
