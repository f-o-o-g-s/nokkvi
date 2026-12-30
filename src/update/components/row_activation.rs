//! Enter (or a click) on a library row: one route for every row kind.
//!
//! Enter / Click Behavior (General) says what a press on a library row does.
//! Every row kind asks [`Nokkvi::activate_row_task`]: an album, artist,
//! genre or playlist row, a track under an album or a playlist, an album
//! under an artist or a genre, a release-type section header, a song, a
//! multi-selection and Harbour's picks. The three-way choice lives in
//! [`Nokkvi::row_play`] and the add and the append are written once here;
//! each row kind brings only its queue-replacing play. Until 2026-12-12 every
//! kind wrote the choice out by hand, and the child rows, the selections and
//! Harbour replaced the queue under Append & Play.

use iced::Task;
use nokkvi_data::{
    backend::app_service::AppService,
    types::{
        batch::{BatchItem, BatchPayload},
        player_settings::EnterBehavior,
        song::Song,
        song_source::SongSource,
        toast::{Toast, ToastLevel},
    },
    utils::noun::Noun,
};
use tracing::info;

use super::{lacked_text, songs_added_text, songs_inserted_text};
use crate::{
    Nokkvi, View,
    app_message::{Message, ToastMessage},
};

/// What a press on a library row does, read from where the row is and
/// Enter / Click Behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowPlay {
    /// The split view's library pane: the row joins the queue (at a pending
    /// drop position, else at the end) and playback is left alone, like Add
    /// to Queue.
    AddToQueue,
    /// Append & Play: the queue stays, the row joins it, and the first song
    /// it added plays.
    AppendAndPlay,
    /// Play All or Play Single: the row kind's own queue-replacing play.
    Replace(ReplaceWith),
}

/// Which replacing play the setting asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReplaceWith {
    /// Play All: the Songs view queues its whole list; every other row
    /// plays its entity (an album from the pressed track).
    All,
    /// Play Single: the Songs view queues the pressed song alone; every
    /// other row plays as Play All does.
    Single,
}

/// The songs a row stands for.
enum RowSongs {
    /// What the backend resolves: the row's entity or song (resolved as
    /// that entity, `SongSource::from(BatchItem)`), songs in hand, or a
    /// multi-selection.
    Source(SongSource),
    /// A Harbour genre pick: a capped random draw of the genre, made when
    /// pressed (the whole genre would be thousands of songs).
    GenreDraw(String),
}

impl RowSongs {
    /// The source to dispatch; a genre draw is drawn here, in the task.
    async fn into_source(self, shell: &AppService) -> anyhow::Result<SongSource> {
        match self {
            Self::Source(source) => Ok(source),
            Self::GenreDraw(genre) => Ok(SongSource::Preloaded(
                super::super::harbour::random_genre_songs(shell, &genre).await?,
            )),
        }
    }
}

/// What a press adds or appends ("the item is the row itself": a track
/// under an album is that track, a selection is the selection), and the name
/// its toast gives it.
pub(crate) struct RowItems {
    songs: RowSongs,
    /// A single row's name; `None` for a selection or a batch of songs,
    /// whose toast counts the songs.
    name: Option<String>,
    /// Songs of the selection that the library lacks, which an add mentions.
    lacked: usize,
}

impl RowItems {
    /// The rest of a selection of which the library lacks so many songs.
    pub(crate) fn without(self, lacked: usize) -> Self {
        Self { lacked, ..self }
    }

    /// One row: its entity or song, and its name.
    pub(crate) fn row(item: BatchItem, name: impl Into<String>) -> Self {
        Self::item(item, Some(name.into()))
    }

    /// One entity or song, named when the press has a name for it (a
    /// Harbour shelf's pick has none: its toast counts the songs).
    pub(crate) fn item(item: BatchItem, name: Option<String>) -> Self {
        Self {
            songs: RowSongs::Source(item.into()),
            name,
            lacked: 0,
        }
    }

    /// A multi-selection, in display order.
    pub(crate) fn batch(payload: BatchPayload) -> Self {
        Self {
            songs: RowSongs::Source(SongSource::Batch(payload)),
            name: None,
            lacked: 0,
        }
    }

    /// Songs already in hand: a Harbour song shelf or Random Songs pick.
    pub(crate) fn songs(songs: Vec<Song>) -> Self {
        Self {
            songs: RowSongs::Source(SongSource::Preloaded(songs)),
            name: None,
            lacked: 0,
        }
    }

    /// A Harbour genre pick, drawn when pressed.
    pub(crate) fn genre_draw(genre: String) -> Self {
        Self {
            name: Some(genre.clone()),
            songs: RowSongs::GenreDraw(genre),
            lacked: 0,
        }
    }
}

impl Nokkvi {
    /// What a press on a row of `view` does: an add from the split view's
    /// library pane ([`Self::library_play_adds_to_queue`]), else what
    /// Enter / Click Behavior says.
    pub(crate) fn row_play(&self, view: View) -> RowPlay {
        if self.library_play_adds_to_queue(view) {
            return RowPlay::AddToQueue;
        }
        match self.settings.enter_behavior {
            EnterBehavior::AppendAndPlay => RowPlay::AppendAndPlay,
            EnterBehavior::PlayAll => RowPlay::Replace(ReplaceWith::All),
            EnterBehavior::PlaySingle => RowPlay::Replace(ReplaceWith::Single),
        }
    }

    /// Enter (or a click) on a row of `view` that stands for `items`:
    /// adds them from the split view's library pane, appends and plays them
    /// under Append & Play, else runs `replace`, the row kind's own
    /// queue-replacing play (which runs the play prologue itself, through
    /// `queue_play_task` or a sibling). `force` is Ctrl+Enter's one-shot
    /// shuffle; the append honours it (and Shuffle Play on Enter) like the
    /// replacing plays.
    pub(crate) fn activate_row_task(
        &mut self,
        view: View,
        items: RowItems,
        force: bool,
        replace: impl FnOnce(&mut Self, ReplaceWith) -> Task<Message>,
    ) -> Task<Message> {
        match self.row_play(view) {
            RowPlay::AddToQueue => self.add_or_insert_to_queue_task(items),
            RowPlay::AppendAndPlay => self.append_and_play_task(items, force),
            RowPlay::Replace(with) => replace(self, with),
        }
    }

    /// Append & Play: keep the queue, add the row, play the first song it
    /// added. The prologue is the guard alone
    /// ([`Self::queue_append_play_task`]), so radio mode ends and a Songs
    /// load keeps filling the queue; a failure while the station still
    /// streams hands radio mode back, as for every queue play.
    fn append_and_play_task(&mut self, items: RowItems, force: bool) -> Task<Message> {
        let shuffle = self.activate_shuffle_directive(force, false);
        let RowItems { songs, name, .. } = items;
        self.queue_append_play_task(
            move |shell| async move {
                let source = songs.into_source(&shell).await?;
                shell.add_source_and_play(source, shuffle).await
            },
            move |count| {
                let label = name.map_or_else(
                    || format!("Playing {}", Noun::SONG.count(count)),
                    |name| format!("Playing '{name}'"),
                );
                info!(" {label}");
                Message::Toast(ToastMessage::PushThen(
                    Toast::new(label, ToastLevel::Success),
                    Box::new(Message::LoadQueue),
                ))
            },
            "Failed to append and play".to_string(),
        )
    }

    /// Add `items` to the queue, inserting them at a pending drop position
    /// when there is one (into the playlist editor's buffer while an edit
    /// session holds the drop target). Takes the position, so callers must
    /// not take it first. The row route's add and every batch add (Shift+A,
    /// the row menus' Add to Queue) share it.
    pub(crate) fn add_or_insert_to_queue_task(&mut self, items: RowItems) -> Task<Message> {
        let RowItems {
            songs,
            name,
            lacked,
        } = items;
        let and_lacked = lacked_text(lacked);
        if let Some(pos) = self.cross_pane_drag.pending_queue_insert_position.take() {
            // While a playlist edit session is active the drop target is the
            // editor's LEFT pane, so the rows are resolved into editor rows
            // and spliced into its buffer at the drop slot: the live queue,
            // the engine and redb are never touched. Building rows needs the
            // server URL and credential for artwork URLs, hence the task.
            if self.playlist_editor.is_some() {
                return self.shell_task(
                    move |shell| async move {
                        let source = songs.into_source(&shell).await?;
                        shell.resolve_source_for_editor(source).await
                    },
                    move |result| Self::editor_batch_resolved_message(result, pos),
                );
            }
            self.queue_page.dropped_at = Some(pos);
            return self.shell_task(
                move |shell| async move {
                    let source = songs.into_source(&shell).await?;
                    shell.insert_source_at_position(source, pos).await
                },
                move |result| {
                    Self::queue_insert_message(result, pos, |count| {
                        let said = name.map_or_else(
                            || songs_inserted_text(count, pos),
                            |name| format!("Inserted '{name}' at position {}", pos + 1),
                        );
                        said + &and_lacked
                    })
                },
            );
        }
        self.shell_labeled_queue_task(
            move |shell| async move {
                let source = songs.into_source(&shell).await?;
                shell.add_source_to_queue(source).await
            },
            move |count| {
                let said = name.map_or_else(
                    || songs_added_text(count),
                    |name| format!("Added '{name}' to queue"),
                );
                said + &and_lacked
            },
            "add to queue",
        )
    }
}
