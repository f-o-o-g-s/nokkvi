//! Tests that see what a handler sends on.
//!
//! A handler answers with a `Task<Message>`: the message that comes next, the
//! call to the server, the setting to save. A test that drops the task checks
//! half the handler, and passes when that half does nothing.
//!
//! # How to write a test with this
//!
//! **The handler only sends messages on**: [`ready`]. A plain test, no
//! backend.
//!
//! ```ignore
//! let mut app = home_app();
//! app.current_view = View::Albums;
//! let sent = ready(app.update(Message::Hotkey(HotkeyMessage::RefreshView)));
//! assert_eq!(loaded(&sent), [View::Albums], "{sent:?}");
//! ```
//!
//! ([`loaded`] names the lists that load; for any other message,
//! `matches!(sent[..], [Message::...])`.)
//!
//! **The handler asks the backend for something**: [`Session`], the real
//! `AppService` signed in to a server on this machine that writes every
//! request down.
//!
//! ```ignore
//! let mut session = Session::start();
//! session.queue(4, 0); // songs s0 to s3, s0 current
//! session.send(Message::Queue(QueueMessage::ClickToggleStar(1)));
//! assert_eq!(session.asked("star")[0].param("id").as_deref(), Some("s1"));
//! ```
//!
//! **The handler saves a setting** (or leaves other work running): the same,
//! then wait for it.
//!
//! ```ignore
//! let mut session = Session::start();
//! let was = session.saved().list_row_height;
//! let other = if was == OneLine { TwoLines } else { OneLine };
//! session.send(Message::Songs(SongsMessage::List(ListMenuMessage::RowHeight(other))));
//! session.until("the row height is saved", |s| s.saved().list_row_height == other);
//! ```
//!
//! The tests at the end of this file use each part once.
//!
//! # Five things to know
//!
//! - **See it fail once.** Break the line the test is for and run it. A check
//!   that was already true before the handler ran passes on a handler that
//!   does nothing (an engine that was never playing is "stopped").
//! - Write `#[test]`, not `#[tokio::test]`: some handlers lock the settings
//!   for a moment, which panics inside an async test.
//! - The root `update` adds follow-up work of its own (a cover for the row the
//!   cursor is on), so with a [`Session`] ask whether a message is among the
//!   answers, not whether it is the only one.
//! - Its settings go to a file of its own. A handler that writes the
//!   config.toml every test shares all the same (light mode, a theme picked, a
//!   sign-in or a resume, which start a backend anew) needs
//!   `ConfigFile::hold()` ahead of the session, and fails without it.
//! - Out of reach: sound (the server sends no music, so no test opens a sound
//!   device), focus and clipboard (left out of the answers; a window's mode is
//!   [`asked_of_the_window`]),
//!   any host but this machine (`utils::http`), and which button sends which
//!   message (that is the view's).

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
    time::{Duration, Instant},
};

use futures::StreamExt;
use iced::Task;
use iced_runtime::{Action, task::into_stream};
use nokkvi_data::{
    backend::app_service::AppService,
    services::{
        api::test_server::{Recorded, ScriptedServer, subsonic_ok},
        state_storage::StateStorage,
    },
    types::player_settings::LivePlayerSettings,
};

use crate::{
    Nokkvi, View,
    app_message::Message,
    test_helpers::{ConfigFile, home_app, mount, software_renderer, test_db_path},
};

/// How long a [`Session`] waits for something before the test fails. Nothing
/// takes near this long: it is what a test that fails costs.
const PATIENCE: Duration = Duration::from_secs(10);

/// The messages `task` sends without waiting for anything, in order. Focus,
/// clipboard and window actions are left out.
///
/// Work in the task is started and dropped at its first wait.
pub(crate) fn ready(task: Task<Message>) -> Vec<Message> {
    let sent = ready_actions(task).into_iter();
    sent.filter_map(|action| match action {
        Action::Output(message) => Some(bare(message)),
        _ => None,
    })
    .collect()
}

/// What a handler asks of a window.
#[derive(Debug, PartialEq)]
pub(crate) enum WindowAsk {
    /// Which mode it is in.
    ItsMode(iced::window::Id),
    /// To be in this mode.
    ToBe(iced::window::Id, iced::window::Mode),
}

/// The window modes `task` asks for or sets without waiting for anything, in
/// order: [`ready`], for a handler that makes the window fullscreen.
pub(crate) fn asked_of_the_window(task: Task<Message>) -> Vec<WindowAsk> {
    use iced_runtime::window::Action as Window;
    let asked = ready_actions(task).into_iter();
    asked
        .filter_map(|action| match action {
            Action::Window(Window::GetMode(id, _)) => Some(WindowAsk::ItsMode(id)),
            Action::Window(Window::SetMode(id, mode)) => Some(WindowAsk::ToBe(id, mode)),
            _ => None,
        })
        .collect()
}

/// Run the focus moves and questions of `task` on the window as `app` draws it
/// now, `held` holding the keyboard, as iced does after an update. Returns the
/// widget that holds the keyboard then and the messages the answers sent.
pub(crate) async fn keyboard_after(
    app: &Nokkvi,
    held: Option<&'static str>,
    task: Task<Message>,
) -> (Option<iced::widget::Id>, Vec<Message>) {
    use iced::advanced::{
        Layout, Widget as _,
        widget::operation::{Operation, Outcome, focusable},
    };

    let renderer = software_renderer().await;
    let size = iced::Size::new(app.window.width, app.window.height);
    let mut view = app.view(iced::window::Id::unique());
    let mut tree = mount(&renderer, &mut view, size);
    let mut operate = |operation: &mut dyn Operation| {
        let bounds = iced::Rectangle::with_size(size);
        let laid_out = Layout::new(tree.size);
        view.operate(&mut tree, laid_out, &bounds, &renderer, operation);
    };
    if let Some(id) = held {
        operate(&mut focusable::focus::<()>(id.into()));
    }
    let mut messages = Vec::new();
    if let Some(mut stream) = into_stream(task) {
        while let Ok(Some(action)) =
            tokio::time::timeout(Duration::from_millis(200), stream.next()).await
        {
            match action {
                Action::Output(message) => messages.push(bare(message)),
                Action::Widget(mut operation) => loop {
                    operate(operation.as_mut());
                    match operation.finish() {
                        Outcome::Chain(next) => operation = next,
                        Outcome::None | Outcome::Some(()) => break,
                    }
                },
                _ => {}
            }
        }
    }
    let mut find = focusable::find_focused();
    operate(&mut iced::advanced::widget::operation::black_box(&mut find));
    match find.finish() {
        Outcome::Some(id) => (Some(id), messages),
        Outcome::None | Outcome::Chain(_) => (None, messages),
    }
}

/// Everything `task` hands to iced without waiting for anything.
fn ready_actions(task: Task<Message>) -> Vec<Action<Message>> {
    let Some(mut stream) = into_stream(task) else {
        return Vec::new();
    };
    // Started work may build a timer, which needs a runtime around it.
    let runtime = tokio::runtime::Handle::try_current().is_err().then(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
    });
    let _inside = runtime.as_ref().map(tokio::runtime::Runtime::enter);
    let woken = Arc::new(Woken(AtomicBool::new(false)));
    let waker = Waker::from(Arc::clone(&woken));
    let mut cx = Context::from_waker(&waker);
    let mut actions = Vec::new();
    // Each piece of work gives its turn back once before it starts, and a
    // batch of them stops there: messages further along come at a later look.
    // The bound is for work that would ask for another turn forever.
    for _ in 0..1000 {
        while let Poll::Ready(next) = stream.poll_next_unpin(&mut cx) {
            match next {
                Some(action) => actions.push(action),
                None => return actions,
            }
        }
        if !woken.0.swap(false, Ordering::Relaxed) {
            break;
        }
    }
    actions
}

struct Woken(AtomicBool);

impl Wake for Woken {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The views whose lists `sent` loads, in order.
pub(crate) fn loaded(sent: &[Message]) -> Vec<View> {
    let views = sent.iter().filter_map(|message| match message {
        Message::LoadAlbums => Some(View::Albums),
        Message::LoadArtists => Some(View::Artists),
        Message::LoadSongs => Some(View::Songs),
        Message::LoadGenres => Some(View::Genres),
        Message::LoadPlaylists => Some(View::Playlists),
        Message::LoadRadioStations => Some(View::Radios),
        Message::LoadHistory => Some(View::History),
        Message::LoadQueue => Some(View::Queue),
        _ => None,
    });
    views.collect()
}

/// `message` without the session stamp a `shell_task` result carries.
fn bare(message: Message) -> Message {
    match message {
        Message::SessionScoped { message, .. } => *message,
        other => other,
    }
}

/// An app on the home screen, signed in, on the real backend with a database
/// and a config.toml of its own. Its server is on this machine, answers every
/// request "ok, nothing here" and writes it down.
///
/// Like iced, it calls `update` on its own thread with a runtime at hand, so
/// a handler that locks a backend service for a moment works as in the app.
pub(crate) struct Session {
    pub(crate) app: Nokkvi,
    pub(crate) shell: AppService,
    pub(crate) server: ScriptedServer,
    /// The database's path; config.toml sits beside it.
    db_path: std::path::PathBuf,
    /// Last, so everything that runs on it is dropped first.
    runtime: tokio::runtime::Runtime,
}

impl Session {
    pub(crate) fn start() -> Self {
        Self::answering(|_| None)
    }

    /// [`Self::start`], with a JSON body of the test's own for each request
    /// `answer` knows. A song's stream is never sent, whatever it says.
    pub(crate) fn answering(
        answer: impl Fn(&Recorded) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        Self::serving(move |request| answer(request).map(|body| (200, body)))
    }

    /// [`Self::answering`], with a status of the test's own too.
    pub(crate) fn serving(
        answer: impl Fn(&Recorded) -> Option<(u16, String)> + Send + Sync + 'static,
    ) -> Self {
        let respond = move |request: &Recorded| {
            let path = request.path.as_str();
            if path == "/rest/stream" {
                (404, String::new())
            } else if let Some(answered) = answer(request) {
                answered
            } else if path.starts_with("/rest/") {
                (200, subsonic_ok(""))
            } else if path.starts_with("/api/") {
                (200, "[]".to_owned())
            } else {
                (404, String::new())
            }
        };
        // Not a current-thread runtime: the decoder reads its stream in
        // `block_in_place`.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("a runtime");
        let db_path = test_db_path("test_session");
        let start = async {
            let server = ScriptedServer::start(respond).await;
            let storage = StateStorage::new(db_path.clone()).expect("a database");
            let shell = AppService::new_with_storage(storage)
                .await
                .expect("a backend");
            let settings = shell.settings().settings_manager();
            settings
                .lock()
                .await
                .write_toml_to(db_path.with_extension("toml"));
            shell
                .auth()
                .resume_session(
                    server.base_url.clone(),
                    "tester".to_owned(),
                    "not-a-jwt".to_owned(),
                    "u=tester&t=x&s=y".to_owned(),
                )
                .await
                .expect("a session");
            (server, shell)
        };
        // It starts on the config.toml every test shares, and saves to its own
        // from there on. Light mode and the theme alone go to the shared one:
        // a test that changes those holds it.
        let (server, shell) = ConfigFile::hold_for(|| runtime.block_on(start));
        let mut app = home_app();
        app.app_service = Some(shell.clone());
        Self {
            app,
            shell,
            server,
            db_path,
            runtime,
        }
    }

    /// Queue songs `s0`, `s1`, … (each on an album of its own, `a0`, …) in the
    /// backend and the Queue view, the one at `current` the song that plays.
    pub(crate) fn queue(&mut self, count: usize, current: usize) {
        let songs = (0..count)
            .map(|i| {
                serde_json::from_value(serde_json::json!({
                    "id": format!("s{i}"),
                    "title": format!("Song {i}"),
                    "artist": "Artist",
                    "album": format!("Album {i}"),
                    "albumId": format!("a{i}"),
                    "duration": 100,
                }))
                .expect("a song")
            })
            .collect();
        let rows = self.ask(async |shell| {
            let _ = shell.queue().set_queue(songs, Some(current)).await;
            shell.queue().rows().await
        });
        let _ = self.app.handle_queue_loaded(Ok(rows));
    }

    /// Send `message` through the root `update`, run the work it asks for to
    /// its end and return the messages that work sent. The app does not get
    /// them ([`Self::follow`] hands them on).
    pub(crate) fn send(&mut self, message: Message) -> Vec<Message> {
        self.run(|app| app.update(message))
    }

    /// [`Self::send`] for a handler called by itself.
    pub(crate) fn run(
        &mut self,
        handler: impl FnOnce(&mut Nokkvi) -> Task<Message>,
    ) -> Vec<Message> {
        self.run_stamped(handler).into_iter().map(bare).collect()
    }

    /// [`Self::run`], with the messages as the root gets them: a result that
    /// belongs to its session still carries that session's stamp.
    pub(crate) fn run_stamped(
        &mut self,
        handler: impl FnOnce(&mut Nokkvi) -> Task<Message>,
    ) -> Vec<Message> {
        let task = {
            let _inside = self.runtime.enter();
            handler(&mut self.app)
        };
        let Some(mut stream) = into_stream(task) else {
            return Vec::new();
        };
        self.runtime.block_on(async {
            let mut messages = Vec::new();
            loop {
                match tokio::time::timeout(PATIENCE, stream.next()).await {
                    Ok(Some(Action::Output(message))) => messages.push(message),
                    Ok(Some(_)) => {}
                    Ok(None) => return messages,
                    Err(_) => panic!(
                        "the handler's work did not end; so far it sent {messages:?} and {}",
                        self.asked_for()
                    ),
                }
            }
        })
    }

    /// [`Self::send`], then each answer the same way: for a verb or a key
    /// that only names the message which does the work.
    pub(crate) fn follow(&mut self, message: Message) -> Vec<Message> {
        let answers = self.send(message);
        answers
            .into_iter()
            .flat_map(|next| self.send(next))
            .collect()
    }

    /// Wait until `done` for what a handler left running (`shell_spawn`,
    /// which is how settings are saved).
    pub(crate) fn until(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + PATIENCE;
        while !done(self) {
            assert!(
                Instant::now() < end,
                "never happened: {what}; {}",
                self.asked_for()
            );
            self.runtime
                .block_on(async { tokio::time::sleep(Duration::from_millis(2)).await });
        }
    }

    /// Ask the backend something.
    pub(crate) fn ask<T>(&self, question: impl AsyncFnOnce(&AppService) -> T) -> T {
        self.runtime.block_on(question(&self.shell))
    }

    /// The `/rest/<call>` requests so far, oldest first. The native API's are
    /// in `server.requests()`.
    pub(crate) fn asked(&self, call: &str) -> Vec<Recorded> {
        let path = format!("/rest/{call}");
        let requests = self.server.requests().into_iter();
        requests.filter(|request| request.path == path).collect()
    }

    /// The songs whose streams were asked for, in order: what was played.
    pub(crate) fn streamed(&self) -> Vec<String> {
        let requests = self.asked("stream");
        let mut songs: Vec<_> = requests.iter().filter_map(|r| r.param("id")).collect();
        // One play asks more than once.
        songs.dedup();
        songs
    }

    /// The songs in the backend's queue, the one that plays.
    pub(crate) fn queued(&self) -> Vec<String> {
        let rows = self.ask(async |shell| shell.queue().rows().await);
        rows.into_iter().map(|row| row.id).collect()
    }

    /// The settings as the backend holds them.
    pub(crate) fn saved(&self) -> LivePlayerSettings {
        self.ask(async |shell| shell.settings().get_player_settings().await)
    }

    /// Every request so far, for a failure message.
    fn asked_for(&self) -> String {
        let requests = self.server.requests();
        if requests.is_empty() {
            return "the server was asked for nothing".to_owned();
        }
        let lines: Vec<_> = requests
            .iter()
            .map(|request| format!("{} {}?{}", request.method, request.path, request.query))
            .collect();
        format!("the server was asked for {lines:#?}")
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        for file in [self.db_path.clone(), self.db_path.with_extension("toml")] {
            let _ = std::fs::remove_file(file);
        }
    }
}

#[cfg(test)]
mod tests {
    use nokkvi_data::types::{
        library_lists::LibraryList,
        player_settings::{CoverPaneFit, ListRowHeight},
    };

    use super::*;
    use crate::{
        app_message::{HotkeyMessage, PlaybackMessage},
        theme,
        views::{SongsMessage, list_menu::ListMenuMessage},
    };

    /// Two pieces of work ahead of a message: the batch stops at them, and
    /// the message comes at a later look.
    #[test]
    fn ready_finds_a_message_behind_started_work() {
        let never = || Task::future(std::future::pending::<Message>());
        let next = Task::done(Message::Playback(PlaybackMessage::NextTrack));
        let sent = ready(Task::batch([never(), never(), never(), next]));
        assert!(
            matches!(sent[..], [Message::Playback(PlaybackMessage::NextTrack)]),
            "{sent:?}"
        );
    }

    /// The guard is the data crate's (`utils::http`), which is compiled for
    /// these tests without its own `cfg(test)`. The address is one nobody
    /// answers at.
    #[test]
    fn a_session_reaches_no_other_host() {
        let session = Session::start();
        let client = nokkvi_data::utils::http::client_base()
            .connect_timeout(Duration::from_millis(500))
            .build()
            .expect("a client");
        let refused = session.ask(async |_| client.get("http://192.0.2.1/").send().await);
        let error = format!("{:?}", refused.expect_err("another host answered"));
        assert!(error.contains("only reaches this machine"), "{error}");
    }

    /// Its backend saves to a file of its own once started, but light mode goes
    /// to the config.toml every test shares: a test that changes it holds that
    /// file, or it fails here and not some other test now and then.
    #[test]
    fn a_session_that_saves_to_the_shared_file_without_it_fails() {
        let mut session = Session::start();
        assert!(!ConfigFile::is_held(), "let go of once started");
        let save = std::panic::AssertUnwindSafe(|| session.send(Message::ToggleLightMode));
        let refused = std::panic::catch_unwind(save).expect_err("it was saved");
        let why = refused.downcast_ref::<&str>().expect("a reason");
        assert!(why.contains("ConfigFile::hold()"), "{why}");
    }

    /// `send`, and the streams the server was asked for.
    #[test]
    fn previous_plays_the_song_before() {
        let mut session = Session::start();
        session.queue(3, 1);
        session.send(Message::Playback(PlaybackMessage::PrevTrack));
        assert_eq!(session.streamed(), ["s0"]);
    }

    /// `follow`, and the queue the backend plays from.
    #[test]
    fn the_clear_queue_key_empties_the_queue_that_plays() {
        let mut session = Session::start();
        session.queue(3, 0);
        session.app.current_view = View::Queue;
        session.follow(Message::Hotkey(HotkeyMessage::ClearQueue));
        session.until("the queue is empty", |s| s.queued().is_empty());
    }

    /// `run`, `until` and the settings the backend holds.
    #[test]
    fn a_view_shown_as_a_list_is_saved() {
        let mut session = Session::start();
        let was = session.saved().library_lists.has(LibraryList::Songs);
        session
            .app
            .settings
            .library_lists
            .set(LibraryList::Songs, was);
        session.run(|app| {
            app.show_as_list(LibraryList::Songs, !was);
            Task::none()
        });
        session.until("the layout of Songs is saved", |s| {
            s.saved().library_lists.has(LibraryList::Songs) != was
        });
    }

    /// Saving one setting loads them all, and a load puts the whole look on the
    /// flags the views draw with. It reaches the test that did it and no test
    /// beside it: while the flags were the process's, a pick in one test turned
    /// up in whichever other one was reading them, now and then.
    #[test]
    fn a_settings_load_changes_the_look_of_its_own_test_alone() {
        let look = || {
            (
                theme::theater_cover_fit(),
                theme::font_family(),
                theme::theme_generation(),
            )
        };
        let set = || {
            theme::set_theater_cover_fit(CoverPaneFit::Stretch);
            theme::set_font_family("A font of this test".to_owned());
        };
        set();
        let mine = look();

        let beside = std::thread::spawn(move || {
            let mut session = Session::start();
            set();
            let before = look();
            let height = match session.saved().list_row_height {
                ListRowHeight::OneLine => ListRowHeight::TwoLines,
                ListRowHeight::TwoLines => ListRowHeight::OneLine,
            };
            session.send(Message::Songs(SongsMessage::List(
                ListMenuMessage::RowHeight(height),
            )));
            (before, look())
        });
        let (before, after) = beside.join().expect("the test beside this one");

        assert_ne!(after.0, before.0, "the load reached its own test's flags");
        assert_ne!(after.1, before.1, "and its font");
        assert_ne!(after.2, before.2, "and its theme's generation");
        assert_eq!(look(), mine);
    }

    /// Not even by a test that answers everything: playing it would open a
    /// sound device.
    #[test]
    fn a_songs_stream_is_never_sent() {
        let session = Session::answering(|_| Some("{}".to_owned()));
        let client = nokkvi_data::utils::http::client_base()
            .build()
            .expect("a client");
        let status = |call: &str| {
            let url = format!("{}/rest/{call}", session.server.base_url);
            let answer = session.ask(async |_| client.get(url).send().await);
            answer.expect("an answer").status().as_u16()
        };
        assert_eq!([status("ping"), status("stream?id=s0")], [200, 404]);
    }
}
