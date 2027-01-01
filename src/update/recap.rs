//! Your Year: opening it, moving through its plates, saving its picture.

use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

use iced::Task;
use nokkvi_data::{
    backend::year_in_music::ListenedYear,
    types::{
        history::{Day, HistorySong, HistorySource},
        stats::{RECAP_PLAYS, recap, recap_year},
    },
};
use tracing::{debug, error, info, warn};

use crate::{
    Nokkvi,
    app_message::Message,
    state::{
        HistoryLoad, OpenRecap, Plate, RECAP_LARGE, RECAP_SMALL, RecapCover, RecapCovers,
        RecapData, RecapMade, RecapWork, Saving,
    },
    views::{PlateTurn, RecapMessage, history::listens_trouble, recap::picture, song_cover_key},
};

impl Nokkvi {
    pub(crate) fn handle_recap(&mut self, message: RecapMessage) -> Task<Message> {
        match message {
            RecapMessage::Open(year) => self.work_recap_out(year, Day::today()),
            RecapMessage::Worked(work) => self.recap_worked_out(work, Day::today()),
            RecapMessage::Cover {
                opened,
                large,
                id,
                cover,
            } => {
                if self.recap.opened.accepts(opened)
                    && let Some(open) = &mut self.recap.open
                {
                    if large {
                        open.waits_for.remove(&id);
                    }
                    if let Some(cover) = cover {
                        let covers = if large {
                            &mut open.covers.large
                        } else {
                            &mut open.covers.small
                        };
                        covers.insert(id, cover);
                    }
                }
                Task::none()
            }
            RecapMessage::Close => {
                self.recap.close();
                Task::none()
            }
            RecapMessage::Click(turn) => {
                if !self.recap.clicks_turn() {
                    return Task::none();
                }
                self.handle_recap(match turn {
                    PlateTurn::Back => RecapMessage::Step { forward: false },
                    PlateTurn::On => RecapMessage::Step { forward: true },
                    PlateTurn::To(at) => RecapMessage::GoTo(at),
                })
            }
            RecapMessage::Step { forward } => {
                if let Some(open) = &mut self.recap.open {
                    let to = if forward {
                        Some(open.at + 1)
                    } else {
                        open.at.checked_sub(1)
                    };
                    if let Some(to) = to {
                        open.go_to(to);
                    }
                }
                Task::none()
            }
            RecapMessage::GoTo(at) => {
                if let Some(open) = &mut self.recap.open {
                    open.go_to(at);
                }
                Task::none()
            }
            RecapMessage::PointAtMonth(at) => {
                if let Some(open) = &mut self.recap.open {
                    open.month = at;
                }
                Task::none()
            }
            RecapMessage::PointAtHour(at) => {
                if let Some(open) = &mut self.recap.open {
                    open.hour = at;
                }
                Task::none()
            }
            RecapMessage::SaveImage => self.save_recap(),
            RecapMessage::Chosen(path) => self.write_recap(path),
            RecapMessage::Saved(saved) => {
                self.recap.saving = None;
                match saved {
                    Ok(name) => self.toast_success(format!("Saved {name}")),
                    Err(why) => {
                        error!(" [RECAP] {why}");
                        self.toast_error(why);
                    }
                }
                Task::none()
            }
        }
    }

    /// The numbers of `year`, off the UI thread. The recap opens as they land.
    fn work_recap_out(&mut self, year: i32, today: Day) -> Task<Message> {
        // A year that still runs has no summary there yet.
        if year < today.year && self.is_listens_picked() {
            return self.ask_for_listened_year(year);
        }
        self.work_out_of_the_log(year, today)
    }

    /// `year` from the server's log.
    fn work_out_of_the_log(&mut self, year: i32, today: Day) -> Task<Message> {
        let Some(input) = self.history.server_log() else {
            self.toast_info("Your plays aren't loaded yet");
            return Task::none();
        };
        if self.history.is_reading_songs() {
            // The lists would come out too low, and a saved picture stays so.
            self.toast_info("Still loading your plays. Try again in a moment.");
            return Task::none();
        }
        // A load that failed left songs out for good. After one that went well
        // it is at most the song of a play that just came in.
        if input.songs_missing > 0 && self.history.server_load() != HistoryLoad::Ready {
            self.toast_warn("Couldn't load all your plays. Refresh to try again.");
            return Task::none();
        }
        let opened = self.recap.opened.bump();
        self.shell_task(
            move |_| async move {
                let start = std::time::Instant::now();
                let made = tokio::task::spawn_blocking(move || recap(&input, year, today)).await;
                debug!(" [RECAP] {year} in {:?}", start.elapsed());
                match made {
                    Ok(Some(recap)) => RecapMade::Recap(Arc::new(recap)),
                    Ok(None) => RecapMade::TooFewPlays,
                    Err(e) => {
                        error!(" [RECAP] {year} can't be worked out: {e}");
                        RecapMade::Failed("Couldn't work out your year".to_owned())
                    }
                }
            },
            move |made| Message::Recap(RecapMessage::Worked(RecapWork { opened, year, made })),
        )
    }

    /// ListenBrainz makes its summaries in January: the year that just ended is
    /// the log's until then, where that has it.
    fn without_a_summary(&mut self, year: i32, today: Day) -> Task<Message> {
        let yet = if year + 1 == today.year { " yet" } else { "" };
        let why = format!("ListenBrainz has no summary of {year}{yet}");
        if recap_year(self.history.server_plays(), year) != Some(year) {
            // The log can still have it where it isn't all here.
            let load = self.history.server_load();
            let is_coming = load == HistoryLoad::Loading
                || load == HistoryLoad::Idle && self.history.server_plays().is_empty();
            if load == HistoryLoad::Failed {
                self.toast_warn(format!(
                    "{why}. Couldn't load your plays. Refresh to try again."
                ));
            } else if is_coming {
                self.toast_info(format!("{why}. Your plays aren't loaded yet."));
            } else {
                self.toast_info(why);
            }
            return Task::none();
        }
        let work = self.work_out_of_the_log(year, today);
        // Else it said what keeps the log from it.
        if work.units() > 0 {
            self.toast_info(format!("{why}. This is from the server's log."));
        }
        work
    }

    /// Whether ListenBrainz is the source the user picked, and has a token. Not
    /// which log is on show: Stats has the server's there, whatever is picked.
    fn is_listens_picked(&self) -> bool {
        self.settings.history_source == HistorySource::ListenBrainz
            && (self.app_service.as_ref()).is_some_and(|shell| shell.listenbrainz_token().is_some())
    }

    /// The summary ListenBrainz made of a finished `year`: one request to it.
    fn ask_for_listened_year(&mut self, year: i32) -> Task<Message> {
        let opened = self.recap.opened.bump();
        let matcher = (self.history.listens_held())
            .map(|listens| listens.matcher.clone())
            .unwrap_or_default();
        let known = self.history.server_log().map(|log| log.songs);
        let known = known.into_iter().flat_map(HashMap::into_values).collect();
        self.toast_info(format!("Reading {year} from ListenBrainz..."));
        self.shell_task(
            move |shell| async move {
                match shell.listened_year(year, matcher, known).await {
                    Ok(Some(listened)) => RecapMade::Listened(Arc::new(listened)),
                    Ok(None) => RecapMade::NoSummary,
                    Err(e) => RecapMade::Failed(listens_trouble(&e)),
                }
            },
            move |made| Message::Recap(RecapMessage::Worked(RecapWork { opened, year, made })),
        )
    }

    fn recap_worked_out(&mut self, work: RecapWork, today: Day) -> Task<Message> {
        if !self.recap.opened.accepts(work.opened) {
            return Task::none();
        }
        match work.made {
            RecapMade::Recap(recap) => {
                let songs = self.history.server_log().map(|log| log.songs);
                let data = RecapData::new(Arc::unwrap_or_clone(recap), today, cover_ids_of(songs));
                self.open_recap(data)
            }
            RecapMade::Listened(listened) => {
                let ListenedYear { recap, songs } = Arc::unwrap_or_clone(listened);
                let mut data = RecapData::new(recap, today, cover_ids_of(Some(songs)));
                data.note = Some("From ListenBrainz".to_owned());
                self.open_recap(data)
            }
            RecapMade::NoSummary => self.without_a_summary(work.year, today),
            RecapMade::TooFewPlays => {
                self.toast_info(format!(
                    "Your Year needs at least {RECAP_PLAYS} plays, and {} has fewer",
                    work.year
                ));
                Task::none()
            }
            RecapMade::Failed(why) => {
                self.toast_error(why);
                Task::none()
            }
        }
    }

    fn open_recap(&mut self, data: RecapData) -> Task<Message> {
        let mut open = OpenRecap::new(data);

        let opened = self.recap.opened.current();
        let ask = |id: &str, large| self.ask_for_recap_cover(opened, id.to_owned(), large);
        // The large ones first: the opening shows one of them.
        let large = open.data.large_covers();
        let covers = Task::batch(
            (large.iter().map(|id| ask(id, true)))
                .chain(open.data.small_covers().iter().map(|id| ask(id, false))),
        );
        open.waits_for = large.into_iter().map(str::to_owned).collect();
        self.recap.open = Some(open);
        covers
    }

    fn ask_for_recap_cover(&self, opened: u64, id: String, large: bool) -> Task<Message> {
        let asked = id.clone();
        self.shell_task(
            move |shell| async move {
                let size = if large { RECAP_LARGE } else { RECAP_SMALL };
                let albums = shell.albums();
                let bytes = albums
                    .fetch_album_artwork_with_retry(&asked, Some(size), None)
                    .await
                    .inspect_err(|e| debug!(" [RECAP] No cover for {asked}: {e:#}"))
                    .ok()?;
                (tokio::task::spawn_blocking(move || RecapCover::new(bytes)).await)
                    .inspect_err(|e| warn!(" [RECAP] A cover can't be made ready: {e}"))
                    .ok()
            },
            move |cover| {
                Message::Recap(RecapMessage::Cover {
                    opened,
                    large,
                    id,
                    cover,
                })
            },
        )
    }

    /// Ask where the picture goes. It will be of the year as it is now, however
    /// long that takes.
    fn save_recap(&mut self) -> Task<Message> {
        let can_save = self.recap.can_save();
        let Some(open) = self.recap.open.as_ref().filter(|_| can_save) else {
            return Task::none();
        };
        let year = open.data.recap.year;
        let saving = Saving::Choosing(Arc::clone(&open.data), open.covers.clone());
        self.recap.saving = Some(saving);
        // Not a session's work: its answer has to come after a logout too, or
        // no later recap could be saved.
        Task::perform(
            async move {
                let dialog = rfd::AsyncFileDialog::new()
                    .set_title("Save your year as a picture")
                    .set_file_name(format!("nokkvi-{year}.png"))
                    .add_filter("PNG picture", &["png", "PNG"]);
                let file = crate::services::file_dialog::save_file(dialog).await;
                file.map(|file| file.path().to_owned())
            },
            |path| Message::Recap(RecapMessage::Chosen(path)),
        )
    }

    /// The file dialog is gone: draw the picture and write it to `path`.
    fn write_recap(&mut self, path: Option<PathBuf>) -> Task<Message> {
        let Some(Saving::Choosing(data, covers)) = self.recap.saving.take() else {
            return Task::none();
        };
        let Some(path) = path else {
            info!(" [RECAP] The save dialog returned no file: cancelled, or no portal");
            return Task::none();
        };
        self.recap.saving = Some(Saving::Writing);
        Task::perform(
            async move { save_picture(&path, data, covers).await },
            |saved| Message::Recap(RecapMessage::Saved(saved)),
        )
    }

    /// Enter on the plate on show: the picture's is its button, any other's
    /// the next plate.
    pub(crate) fn activate_recap_plate(&mut self) -> Task<Message> {
        let plate = self.recap.open.as_ref().map(OpenRecap::plate);
        self.handle_recap(if plate == Some(Plate::Picture) {
            RecapMessage::SaveImage
        } else {
            RecapMessage::Step { forward: true }
        })
    }

    /// What a key with a place of its own does while Your Year is on top.
    pub(crate) fn recap_key(
        &self,
        key: &iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
    ) -> Option<RecapMessage> {
        use iced::keyboard::{Key, key::Named};

        if !modifiers.is_empty() || !self.modal_is_top(super::modals::ActiveModal::Recap) {
            return None;
        }
        let last = self.recap.open.as_ref()?.plates.len().saturating_sub(1);
        let Key::Named(named) = key else {
            return None;
        };
        #[expect(
            clippy::wildcard_enum_match_arm,
            reason = "iced's key names are hundreds, and not ours"
        )]
        match named {
            Named::ArrowLeft | Named::PageUp => Some(RecapMessage::Step { forward: false }),
            Named::ArrowRight | Named::PageDown => Some(RecapMessage::Step { forward: true }),
            Named::Home => Some(RecapMessage::GoTo(0)),
            Named::End => Some(RecapMessage::GoTo(last)),
            _ => None,
        }
    }
}

/// What the cover of one of `songs` is asked for by.
fn cover_ids_of(
    songs: Option<HashMap<String, Arc<HistorySong>>>,
) -> impl Fn(&str) -> Option<String> {
    move |song| {
        let song = songs.as_ref()?.get(song)?;
        song_cover_key(&song.song).map(str::to_owned)
    }
}

/// Draw the picture and write it to `path`, off the UI thread. The answer is
/// the file's name.
async fn save_picture(
    path: &Path,
    data: Arc<RecapData>,
    covers: RecapCovers,
) -> Result<String, String> {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let failed = |why: String| format!("Couldn't save {name}: {why}");
    let start = std::time::Instant::now();
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        let png = picture::png(&data, &covers)?;
        debug!(" [RECAP] The picture took {:?}", start.elapsed());
        put_in_place(&path, &png).map_err(|e| in_words(&e))
    })
    .await
    .map_err(|e| {
        warn!(" [RECAP] Drawing the picture broke off: {e}");
        failed("it can't be drawn".to_owned())
    })?
    .map_err(failed)?;
    Ok(name)
}

/// "Permission denied", without the system's number for it.
fn in_words(error: &std::io::Error) -> String {
    let said = error.to_string();
    let words = said.split(" (os error").next();
    words.unwrap_or(&said).to_owned()
}

/// Write `bytes` beside `path` and give them its name once they are on the
/// disk: a file that is there already stays whole when that fails. Blocks.
fn put_in_place(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // The file itself where the name is a link to it.
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let part = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let written = std::fs::File::create(&part)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            // A full disk can show only here.
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&part, &path));
    if written.is_err()
        && let Err(e) = std::fs::remove_file(&part)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        debug!(" [RECAP] A part of the picture stays behind: {e}");
    }
    written
}

#[cfg(test)]
mod tests {
    use nokkvi_data::types::stats::sample;

    use super::*;

    fn year() -> Arc<RecapData> {
        Arc::new(RecapData::new(sample::recap(), sample::TODAY, |_| None))
    }

    fn files_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = (std::fs::read_dir(folder).expect("a folder"))
            .map(|file| file.expect("a file").file_name().to_string_lossy().into())
            .collect();
        names.sort();
        names
    }

    /// Written over in place, the picture before is lost the moment the disk
    /// turns out to be full. A second name of that one still holds it, so it
    /// was put away whole.
    #[tokio::test]
    async fn a_picture_takes_the_place_of_the_one_before_whole() {
        let folder = crate::test_helpers::test_db_path("recap").with_extension("");
        std::fs::create_dir_all(&folder).expect("a folder");
        let (path, kept) = (folder.join("year.png"), folder.join("kept.png"));
        std::fs::write(&path, "last week's").expect("a file");
        std::fs::hard_link(&path, &kept).expect("a second name");

        let saved = save_picture(&path, year(), RecapCovers::default()).await;
        assert_eq!(saved, Ok("year.png".to_owned()));
        assert_eq!(std::fs::read(&kept).expect("a file"), b"last week's");
        let png = std::fs::read(&path).expect("a file");
        assert!(png.starts_with(b"\x89PNG"), "the new one");
        assert_eq!(files_in(&folder), ["kept.png", "year.png"], "nothing else");

        // A picture that can't take its place leaves nothing behind.
        let taken = folder.join("taken");
        std::fs::create_dir_all(taken.join("full")).expect("a folder");
        let failed = save_picture(&taken, year(), RecapCovers::default()).await;
        let why = failed.expect_err("a folder is in its place");
        assert!(!why.contains("os error"), "{why}");
        assert!(why.starts_with("Couldn't save taken: "), "{why}");
        assert_eq!(files_in(&folder), ["kept.png", "taken", "year.png"]);
        std::fs::remove_dir_all(&folder).expect("the folder");
    }
}
