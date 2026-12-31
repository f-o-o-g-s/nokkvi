//! Your Year: opening it, moving through its plates, saving its picture.

use std::{collections::HashMap, path::Path, sync::Arc};

use iced::{Task, widget::image};
use nokkvi_data::{
    backend::year_in_music::ListenedYear,
    types::{
        history::{Day, HistorySong},
        stats::{RECAP_PLAYS, recap},
    },
};
use tracing::{debug, error, info, warn};

use crate::{
    Nokkvi,
    app_message::Message,
    state::{
        OpenRecap, Plate, RECAP_LARGE, RECAP_SMALL, RecapCovers, RecapData, RecapMade, RecapWork,
    },
    views::{RecapMessage, history::listens_trouble, recap::picture, song_cover_key},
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
            RecapMessage::Saved(saved) => {
                if let Some(open) = &mut self.recap.open {
                    open.saving = false;
                }
                match saved {
                    Ok(Some(name)) => self.toast_success(format!("Saved {name}")),
                    Ok(None) => {}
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
        // The source the pages show; a year that still runs has no summary
        // there yet.
        if self.history.is_listens() && year < today.year {
            return self.ask_for_listened_year(year);
        }
        let Some(input) = self.history.server_log() else {
            self.toast_info("Your plays aren't loaded yet");
            return Task::none();
        };
        if self.history.is_reading_songs() {
            // The lists would come out too low, and a saved picture stays so.
            self.toast_info("Still loading your plays. Try again in a moment.");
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

    /// The summary ListenBrainz made of a finished `year`: one request to it.
    fn ask_for_listened_year(&mut self, year: i32) -> Task<Message> {
        let opened = self.recap.opened.bump();
        let matcher = self.history.listens.matcher.clone();
        let known = self.history.server_log().map(|log| log.songs);
        let known = known.into_iter().flat_map(HashMap::into_values).collect();
        self.toast_info(format!("Reading {year} from ListenBrainz..."));
        self.shell_task(
            move |shell| async move {
                match shell.listened_year(year, matcher, known).await {
                    Ok(Some(listened)) => RecapMade::Listened(Arc::new(listened)),
                    Ok(None) => RecapMade::Failed(format!("ListenBrainz has no summary of {year}")),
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
                albums
                    .fetch_album_artwork_with_retry(&asked, Some(size), None)
                    .await
                    .inspect_err(|e| debug!(" [RECAP] No cover for {asked}: {e:#}"))
                    .ok()
            },
            move |bytes| {
                Message::Recap(RecapMessage::Cover {
                    opened,
                    large,
                    id,
                    cover: bytes.map(image::Handle::from_bytes),
                })
            },
        )
    }

    /// Ask where the picture goes, then draw it.
    fn save_recap(&mut self) -> Task<Message> {
        let Some(open) = self.recap.open.as_mut().filter(|open| open.can_save()) else {
            return Task::none();
        };
        open.saving = true;
        let (data, covers) = (Arc::clone(&open.data), open.covers.clone());
        self.shell_task(
            move |_| async move {
                let dialog = rfd::AsyncFileDialog::new()
                    .set_title("Save your year as a picture")
                    .set_file_name(format!("nokkvi-{}.png", data.recap.year))
                    .add_filter("PNG picture", &["png", "PNG"]);
                let Some(file) = crate::services::file_dialog::save_file(dialog).await else {
                    info!(" [RECAP] The save dialog returned no file: cancelled, or no portal");
                    return Ok(None);
                };
                save_picture(file.path(), data, covers).await.map(Some)
            },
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
    let png = tokio::task::spawn_blocking(move || picture::png(&data, &covers))
        .await
        .map_err(|e| {
            warn!(" [RECAP] Drawing the picture broke off: {e}");
            failed("it can't be drawn".to_owned())
        })?
        .map_err(failed)?;
    debug!(" [RECAP] The picture took {:?}", start.elapsed());
    tokio::fs::write(path, png)
        .await
        .map_err(|e| failed(e.to_string()))?;
    Ok(name)
}
