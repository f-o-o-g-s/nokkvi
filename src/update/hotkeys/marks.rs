//! The love and rating keys on what is only a copy here (Stats, the History):
//! the server is asked how it is marked, then told the change.

use iced::Task;
use nokkvi_data::{backend::app_service::AppService, types::ItemKind};
use tracing::warn;

use super::CenterItemInfo;
use crate::{
    Nokkvi,
    app_message::{HotkeyMessage, Message},
    state::{Mark, MarkPress, UnreadItem},
    update::components::session_expired_message,
};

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
    pub(super) fn press_mark(&mut self, item: UnreadItem, press: MarkPress) -> Task<Message> {
        if self.app_service.is_none() || !self.marks.press(item.clone(), press) {
            return Task::none();
        }
        self.ask_for_mark(&item)
    }

    fn ask_for_mark(&self, item: &UnreadItem) -> Task<Message> {
        let (kind, id) = (item.kind, item.id.clone());
        let (asked, patience) = (id.clone(), self.marks.patience);
        self.shell_task(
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
        )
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
        let Some((item, presses)) = self.marks.take(kind, id) else {
            return Task::none();
        };
        if kind == ItemKind::Song && item.drawn.is_some_and(|drawn| drawn != was) {
            self.history
                .songs_changed(Some(std::slice::from_ref(&item.id)));
        }
        let now = presses.iter().copied().fold(was, Mark::after);
        let item = item.with(was);
        let write = match presses.first() {
            Some(MarkPress::Love) if now.starred != was.starred => self.toggle_star_of(item),
            Some(MarkPress::Rate { .. }) => self.rate_item(item, now.rating),
            // Loved and unloved again.
            Some(MarkPress::Love) | None => Task::none(),
        };
        self.then_written(write, kind, id.to_owned())
    }

    /// `write`, and word that it is through, whichever way it went.
    pub(super) fn then_written(
        &self,
        write: Task<Message>,
        kind: ItemKind,
        id: String,
    ) -> Task<Message> {
        let written = Message::Hotkey(HotkeyMessage::MarkWritten(kind, id));
        let generation = self.session_generation.current();
        write.chain(Task::done(Self::session_scoped(generation, written)))
    }

    /// A change is through: ask again for what was pressed since.
    pub(super) fn handle_mark_written(&mut self, kind: ItemKind, id: &str) -> Task<Message> {
        (self.marks.written(kind, id)).map_or_else(Task::none, |item| self.ask_for_mark(&item))
    }
}
