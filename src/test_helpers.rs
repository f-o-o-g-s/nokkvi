//! Test helper utilities
//!
//! Factory functions for constructing test data without boilerplate.
//! Only compiled under `#[cfg(test)]`.

use std::sync::atomic::{AtomicU64, Ordering};

use iced::{
    Event, Point, Rectangle, Size,
    advanced::{
        Layout, Shell, Widget as _,
        layout::Limits,
        shell::{Bus, Waker},
        widget::Tree,
    },
    mouse, window,
};
use nokkvi_data::{
    backend::{
        albums::AlbumUIViewData, artists::ArtistUIViewData, genres::GenreUIViewData,
        queue::QueueSongUIViewData, songs::SongUIViewData,
    },
    utils::search::build_searchable_lower,
};

use crate::{
    Nokkvi,
    app_message::Message,
    widgets::{HoveredSlot, SlotListView},
};

/// Monotonic process-wide counter handing out unique per-row queue entry
/// IDs to test factories. Distinct factory calls — even with the same
/// song id — get distinct `entry_id`s, which mirrors the runtime queue's
/// duplicate-row contract.
static TEST_QUEUE_ENTRY_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_test_queue_entry_id() -> u64 {
    TEST_QUEUE_ENTRY_ID.fetch_add(1, Ordering::Relaxed)
}

/// A redb path under the temp dir that no other test opens: the process id
/// keeps concurrent `cargo test` runs apart and a per-process counter keeps
/// this run's tests apart (a clock reading can repeat across threads, and a
/// second open of one path fails with "Database already open"). A file left
/// by an earlier process with the same id is removed. Mirrors the data
/// crate's `state_storage::test_db_path`, which is compiled only into its
/// own tests.
pub(crate) fn test_db_path(prefix: &str) -> std::path::PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("{prefix}_{}_{n}.redb", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

/// The one config.toml the tests of a process share (`paths::TEST_DIRS`).
///
/// A test that saves a setting keeps the file to itself until it ends, or
/// another one's save lands in it halfway. An app with a real backend
/// (`tests::library::test_app_with_shell`) already holds it; a test that
/// writes config.toml without one calls [`ConfigFile::hold`] first, and
/// `config_writer` panics if it does not. A test that does not hold it runs
/// on a first run's settings, not on what another one has in the file.
///
/// The file goes back to what it was as the test ends, passed or failed: one
/// that leaves the player's style changed failed five others, in whichever
/// order put them after it.
///
/// # The order of the locks
///
/// Two tests that take two locks in opposite orders wait for each other
/// forever, and a run that hangs names no test. So: **first the SSE slot**
/// (`sse_slot_guard`, which fails a test that holds this file already), **then
/// this file** (`hold`, `test_app_with_shell` or a `Session`).
/// `THEME_MODE_LOCK` goes anywhere: it is each test's own.
pub(crate) struct ConfigFile {
    path: std::path::PathBuf,
    /// The file as this test found it; `None` where there was none.
    found: Option<Vec<u8>>,
    /// Let go once `drop` has put the file back.
    _lock: parking_lot::MutexGuard<'static, ()>,
}

thread_local! {
    /// This test's hold on [`ConfigFile`], let go as its thread ends: after
    /// the runtime and the app, whose last saves it covers.
    static CONFIG_FILE: std::cell::RefCell<Option<ConfigFile>> =
        const { std::cell::RefCell::new(None) };
}

impl Drop for ConfigFile {
    fn drop(&mut self) {
        let put_back = match &self.found {
            Some(found) => std::fs::write(&self.path, found),
            None => std::fs::remove_file(&self.path),
        };
        // Nothing to remove where the test wrote nothing.
        if let Err(e) = put_back
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("config.toml not put back: {e}");
        }
    }
}

impl ConfigFile {
    /// Wait for the file and keep it until this test ends. Asked again, it
    /// already has it.
    pub(crate) fn hold() {
        static LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
        CONFIG_FILE.with_borrow_mut(|held| {
            held.get_or_insert_with(|| {
                let lock = LOCK.lock();
                let path = nokkvi_data::utils::paths::get_config_path().expect("the test's dirs");
                Self {
                    found: std::fs::read(&path).ok(),
                    path,
                    _lock: lock,
                }
            });
        });
    }

    /// Hold the file for `work` alone: a helper that starts a backend on it
    /// and gives that one a file of its own lets the next test have it. A test
    /// that held it before keeps it.
    pub(crate) fn hold_for<T>(work: impl FnOnce() -> T) -> T {
        let held_before = Self::is_held();
        Self::hold();
        let done = work();
        if !held_before {
            drop(CONFIG_FILE.take());
        }
        done
    }

    /// Whether this test holds the file.
    pub(crate) fn is_held() -> bool {
        CONFIG_FILE.with_borrow(Option::is_some)
    }

    /// Fail a test that is about to write a file it does not hold.
    pub(crate) fn assert_held() {
        assert!(
            Self::is_held(),
            "this test writes the config.toml every test shares: call ConfigFile::hold() first"
        );
    }
}

/// Create a default `Nokkvi` for testing.
/// No network calls are made; `app_service` is `None`. Its player is the bar,
/// which every page's room is written down for here: a test of the card picks
/// it, or puts it in a pane. Its views are slots, with Two Lines and Tight for
/// the ones a test turns into a list; the queue is Albums, as shipped.
pub(crate) fn test_app() -> Nokkvi {
    let mut app = Nokkvi::default();
    app.settings.player_bar_card = false;
    app.settings.library_lists = Default::default();
    app.settings.list_row_height = Default::default();
    app.settings.list_spacing = Default::default();
    app
}

/// [`test_app`] inside a session: on the home screen, where a fresh app is on
/// the login one. For handlers that refuse to act before a login.
pub(crate) fn home_app() -> Nokkvi {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app
}

/// The settle every root message ends in (`Nokkvi::settle_pane_layout`), for
/// a test that calls a handler directly: what the handler took off screen
/// stops there, and what it put on screen loads. Run it once before the
/// handler too, so the app has what was on screen on record (a session's
/// first settle only records), on the home screen (nothing is drawn off it).
pub(crate) fn settle(app: &mut Nokkvi) {
    let _ = app.settle_pane_layout();
}

/// Create a `QueueSongUIViewData` with the given fields, defaulting the rest.
pub(crate) fn make_queue_song(
    id: &str,
    title: &str,
    artist: &str,
    album: &str,
) -> QueueSongUIViewData {
    QueueSongUIViewData {
        id: id.to_string(),
        entry_id: next_test_queue_entry_id(),
        track_number: 1,
        title: title.to_string(),
        artist: artist.to_string(),
        artist_id: format!("artist_{id}"),
        album: album.to_string(),
        album_id: format!("album_{id}"),
        album_artist: None,
        disc: None,
        track: None,
        own_cover: None,
        artwork_url: String::new(),
        updated_at: None,
        duration: "3:00".to_string(),
        duration_seconds: 180,
        genre: "Rock".to_string(),
        starred: false,
        rating: None,
        play_count: None,
        searchable_lower: build_searchable_lower(&[title, artist, album, "Rock"]),
        autoplay: false,
    }
}

/// `n` queue rows (ids `s0..`, one album each) carrying an artwork URL.
///
/// `make_queue_song` leaves `artwork_url` empty, and the mini-artwork prefetch
/// skips an empty URL, so rows from it never produce a fetch task. Tests that
/// tell "the prefetch tail ran" from "it didn't" by `Task::units()` (with a
/// real shell) need these instead. `Task::done` counts zero units, so the
/// center row's `LoadLarge` alone can't be the signal.
pub(crate) fn make_queue_songs_with_art(n: usize) -> Vec<QueueSongUIViewData> {
    (0..n)
        .map(|i| {
            let mut row = make_queue_song(&format!("s{i}"), &format!("T{i}"), "Artist", "Album");
            row.artwork_url = format!("https://art.test/cover/album_s{i}?size=80");
            row
        })
        .collect()
}

/// Extended queue song with explicit duration and genre.
pub(crate) fn make_queue_song_full(
    id: &str,
    title: &str,
    artist: &str,
    album: &str,
    track_number: i32,
    duration_seconds: u32,
    genre: &str,
) -> QueueSongUIViewData {
    QueueSongUIViewData {
        id: id.to_string(),
        entry_id: next_test_queue_entry_id(),
        track_number,
        title: title.to_string(),
        artist: artist.to_string(),
        artist_id: format!("artist_{id}"),
        album: album.to_string(),
        album_id: format!("album_{id}"),
        album_artist: None,
        disc: None,
        track: None,
        own_cover: None,
        artwork_url: String::new(),
        updated_at: None,
        duration: format!("{}:{:02}", duration_seconds / 60, duration_seconds % 60),
        duration_seconds,
        genre: genre.to_string(),
        starred: false,
        rating: None,
        play_count: None,
        searchable_lower: build_searchable_lower(&[title, artist, album, genre]),
        autoplay: false,
    }
}

/// Create a `SongUIViewData` with the given fields, defaulting the rest.
pub(crate) fn make_song(id: &str, title: &str, artist: &str) -> SongUIViewData {
    SongUIViewData {
        id: id.to_string(),
        title: title.to_string(),
        artist: artist.to_string(),
        artist_id: None,
        album: "Test Album".to_string(),
        album_id: Some(format!("album_{id}")),
        own_cover: None,
        duration: 180,
        is_starred: false,
        track: None,
        year: None,
        genre: None,
        bpm: None,
        rating: None,
        channels: None,
        comment: None,
        play_count: None,
        created_at: None,
        play_date: None,
        album_artist: None,
        bitrate: None,
        size: 0,
        disc: None,
        suffix: None,
        sample_rate: None,
        compilation: None,
        bit_depth: None,
        updated_at: None,
        replay_gain: None,
        tags: None,
        path: format!("/music/{id}.flac"),
        participants: Vec::new(),
        searchable_lower: build_searchable_lower(&[title, artist, "Test Album"]),
    }
}

/// Create an `AlbumUIViewData` with the given fields, defaulting the rest.
pub(crate) fn make_album(id: &str, name: &str, artist: &str) -> AlbumUIViewData {
    AlbumUIViewData {
        id: id.to_string(),
        name: name.to_string(),
        artist: artist.to_string(),
        artist_id: format!("artist_{id}"),
        song_count: 10,
        artwork_url: String::new(),
        year: None,
        genre: None,
        genres: None,
        duration: None,
        is_starred: false,
        play_count: None,
        created_at: None,
        play_date: None,
        rating: None,
        compilation: None,
        size: None,
        updated_at: None,
        mbz_album_id: None,
        release_type: None,
        comment: None,
        notes: None,
        external_url: None,
        tags: Vec::new(),
        participants: Vec::new(),
        album_artist_ids: Vec::new(),
        release_types: Vec::new(),
        version: None,
        record_label: None,
        explicit: false,
        release_date: None,
        original_date: None,
        original_year: None,
        image: Default::default(),
        searchable_lower: build_searchable_lower(&[name, artist]),
    }
}

/// Create an `ArtistUIViewData` with the given fields, defaulting the rest.
pub(crate) fn make_artist(id: &str, name: &str) -> ArtistUIViewData {
    ArtistUIViewData {
        id: id.to_string(),
        name: name.to_string(),
        album_count: 5,
        song_count: 50,
        is_starred: false,
        image_url: None,
        artwork_url: None,
        rating: None,
        play_count: None,
        play_date: None,
        size: None,
        mbz_artist_id: None,
        biography: None,
        external_url: None,
        image: Default::default(),
        searchable_lower: build_searchable_lower(&[name]),
    }
}

/// Seed an active radio playback so a play handler's `guard_play_action` has
/// something observable to transition back to queue mode.
pub(crate) fn seed_radio_playback(app: &mut Nokkvi) {
    use crate::state::{ActivePlayback, RadioPlaybackState};
    app.active_playback = ActivePlayback::Radio(RadioPlaybackState {
        station: nokkvi_data::types::radio_station::RadioStation {
            id: "r1".into(),
            name: "Test".into(),
            stream_url: "http://example.invalid/stream".into(),
            home_page_url: None,
            cover_art: None,
        },
        icy_artist: None,
        icy_title: None,
        icy_url: None,
    });
}

/// Create a `GenreUIViewData` with the given fields, defaulting the rest.
pub(crate) fn make_genre(id: &str, name: &str) -> nokkvi_data::backend::genres::GenreUIViewData {
    nokkvi_data::backend::genres::GenreUIViewData {
        id: id.to_string(),
        name: name.to_string(),
        album_count: 3,
        song_count: 30,
        artwork_url: None,
        artwork_album_ids: Vec::new(),
        searchable_lower: build_searchable_lower(&[name]),
    }
}

/// Create a `PlaylistUIViewData` with the given fields, defaulting the rest.
pub(crate) fn make_playlist(
    id: &str,
    name: &str,
) -> nokkvi_data::backend::playlists::PlaylistUIViewData {
    nokkvi_data::backend::playlists::PlaylistUIViewData {
        is_starred: false,
        rating: None,
        id: id.to_string(),
        name: name.to_string(),
        comment: String::new(),
        duration: 0.0,
        song_count: 0,
        owner_name: String::new(),
        public: false,
        updated_at: String::new(),
        artwork_album_ids: Vec::new(),
        uploaded_image: None,
        is_smart: false,
        rules: None,
        evaluated_at: None,
        is_file_backed: false,
        sync: false,
        owner_id: String::new(),
        searchable_lower: name.to_lowercase(),
        image: Default::default(),
    }
}

/// The split view on Queue with a queue row (`q1`, "Queue Song") centered in
/// the queue pane and Similar results (`sim1`, "Similar One") focused in the
/// browsing pane: the keyboard steers the Similar tab.
pub(crate) fn similar_focused_over_a_queue() -> Nokkvi {
    let mut app = home_app();
    app.current_view = crate::View::Queue;
    app.library.queue_songs =
        vec![make_queue_song("q1", "Queue Song", "Queue Artist", "Al")].into();
    app.browsing_panel = Some(crate::views::BrowsingPanel {
        active_view: crate::views::BrowsingView::Similar,
    });
    app.pane_focus = crate::state::PaneFocus::Browser;
    let song: nokkvi_data::types::song::Song =
        serde_json::from_value(serde_json::json!({ "id": "sim1", "title": "Similar One" }))
            .expect("minimal Song JSON should deserialize");
    app.similar_songs = Some(crate::state::SimilarSongsState {
        songs: vec![song].into(),
        source: crate::state::SimilarSource::SimilarTo("Seed".into()),
        loading: false,
    });
    app
}

// ============================================================================
// Bulk fixtures for the album/artist/genre/song tri-mirror tests
// ============================================================================
//
// These pair with `for_each_expandable_entity!` in tests/navigation.rs and
// dedup the inline `(0..N).map(make_X)` / `pending_expand = Some(...)` /
// `library.X.set_from_vec(...)` sites that recur ~38× across navigation.rs
// and ~11× across library_refresh.rs. See `~/nokkvi-audit-results/dry-tests.md`
// §3 for the call-site survey.

/// `n` indexed albums with ids `a0..a{n-1}` and names `Album 0..Album {n-1}`.
pub(crate) fn albums_indexed(n: usize) -> Vec<AlbumUIViewData> {
    (0..n)
        .map(|i| make_album(&format!("a{i}"), &format!("Album {i}"), "Artist"))
        .collect()
}

/// Build a top-pane `PendingExpand::Album` with the given id.
pub(crate) fn pending_album(id: &str) -> crate::state::PendingExpand {
    crate::state::PendingExpand::Album {
        album_id: id.to_string(),
        for_browsing_pane: false,
    }
}

/// Build a top-pane `PendingExpand::Artist` with the given id.
pub(crate) fn pending_artist(id: &str) -> crate::state::PendingExpand {
    crate::state::PendingExpand::Artist {
        artist_id: id.to_string(),
        for_browsing_pane: false,
    }
}

/// Build a top-pane `PendingExpand::Genre` for the given genre name.
pub(crate) fn pending_genre(name: &str) -> crate::state::PendingExpand {
    crate::state::PendingExpand::Genre {
        genre_name: name.to_string(),
        for_browsing_pane: false,
    }
}

/// Build a top-pane `PendingExpand::Song` with the given id.
pub(crate) fn pending_song(id: &str) -> crate::state::PendingExpand {
    crate::state::PendingExpand::Song {
        song_id: id.to_string(),
        for_browsing_pane: false,
    }
}

/// Arm `pending_expand` for an Album target (top-pane, not browsing).
pub(crate) fn arm_pending_album(app: &mut Nokkvi, id: &str) {
    app.pending_expand.target = Some(pending_album(id));
}

/// Arm `pending_expand` for an Artist target (top-pane, not browsing).
pub(crate) fn arm_pending_artist(app: &mut Nokkvi, id: &str) {
    app.pending_expand.target = Some(pending_artist(id));
}

/// Arm `pending_expand` for a Genre target (top-pane, not browsing).
pub(crate) fn arm_pending_genre(app: &mut Nokkvi, name: &str) {
    app.pending_expand.target = Some(pending_genre(name));
}

/// Arm `pending_expand` for a Song target (top-pane, not browsing).
pub(crate) fn arm_pending_song(app: &mut Nokkvi, id: &str) {
    app.pending_expand.target = Some(pending_song(id));
}

/// `n` indexed artists with ids `ar0..ar{n-1}` and names `Artist 0..Artist {n-1}`.
pub(crate) fn artists_indexed(n: usize) -> Vec<ArtistUIViewData> {
    (0..n)
        .map(|i| make_artist(&format!("ar{i}"), &format!("Artist {i}")))
        .collect()
}

/// `n` indexed genres with ids `uuid-0..uuid-{n-1}` and names `Genre 0..Genre {n-1}`.
pub(crate) fn genres_indexed(n: usize) -> Vec<GenreUIViewData> {
    (0..n)
        .map(|i| make_genre(&format!("uuid-{i}"), &format!("Genre {i}")))
        .collect()
}

/// Replace the entire albums library buffer (sets `total_count = items.len()`).
pub(crate) fn seed_albums(app: &mut Nokkvi, items: Vec<AlbumUIViewData>) {
    app.library.albums.set_from_vec(items);
}

/// Replace the entire artists library buffer (sets `total_count = items.len()`).
pub(crate) fn seed_artists(app: &mut Nokkvi, items: Vec<ArtistUIViewData>) {
    app.library.artists.set_from_vec(items);
}

/// Replace the entire genres library buffer (sets `total_count = items.len()`).
pub(crate) fn seed_genres(app: &mut Nokkvi, items: Vec<GenreUIViewData>) {
    app.library.genres.set_from_vec(items);
}

/// Replace the entire songs library buffer (sets `total_count = items.len()`).
pub(crate) fn seed_songs(app: &mut Nokkvi, items: Vec<SongUIViewData>) {
    app.library.songs.set_from_vec(items);
}

/// `n` indexed songs with ids `s0..s{n-1}` and titles `Song 0..Song {n-1}`.
pub(crate) fn songs_indexed(n: usize) -> Vec<SongUIViewData> {
    (0..n)
        .map(|i| make_song(&format!("s{i}"), &format!("Song {i}"), "Artist"))
        .collect()
}

// ============================================================================
// Expansion setup helpers
// ============================================================================
//
// Collapse the 3-line inline expansion setup (expanded_id + parent_offset +
// children) that appeared across navigation.rs, queue.rs, and star_rating.rs.
// Each helper mirrors the struct's own field order; parent_offset is always 0
// for test setups (the render path doesn't run in tests).

/// Set up an Albums expansion with the given id and child tracks.
pub(crate) fn expand_albums_with(app: &mut Nokkvi, id: &str, children: Vec<SongUIViewData>) {
    app.albums_page.expansion.expanded_id = Some(id.into());
    app.albums_page.expansion.parent_offset = 0;
    app.albums_page.expansion.children = children.into();
}

/// Set up an Artists expansion with the given id and child albums.
pub(crate) fn expand_artists_with(app: &mut Nokkvi, id: &str, children: Vec<AlbumUIViewData>) {
    app.artists_page.expansion.expanded_id = Some(id.into());
    app.artists_page.expansion.parent_offset = 0;
    app.artists_page.expansion.children = children.into_iter().map(Into::into).collect();
}

/// Set up a Genres expansion with the given id and child albums.
pub(crate) fn expand_genres_with(app: &mut Nokkvi, id: &str, children: Vec<AlbumUIViewData>) {
    app.genres_page.expansion.expanded_id = Some(id.into());
    app.genres_page.expansion.parent_offset = 0;
    app.genres_page.expansion.children = children.into();
}

/// Set up a Playlists expansion with the given id and child tracks.
pub(crate) fn expand_playlists_with(app: &mut Nokkvi, id: &str, children: Vec<SongUIViewData>) {
    app.playlists_page.expansion.expanded_id = Some(id.into());
    app.playlists_page.expansion.parent_offset = 0;
    app.playlists_page.expansion.children = children.into();
}

// ============================================================================
// Settings view data helper
// ============================================================================

/// Build a minimal SettingsViewData for testing.
/// Only the structure matters — values are defaults/dummies.
pub(crate) fn make_settings_view_data() -> crate::views::SettingsViewData {
    crate::views::SettingsViewData {
        general: nokkvi_data::types::settings_data::GeneralSettingsData::default(),
        interface: nokkvi_data::types::settings_data::InterfaceSettingsData::default(),
        playback: nokkvi_data::types::settings_data::PlaybackSettingsData::default(),
        visualizer_config: crate::visualizer_config::VisualizerConfig::default(),
        theme_file: nokkvi_data::types::theme_file::ThemeFile::default(),
        active_theme_stem: String::new(),
        hotkey_config: nokkvi_data::types::hotkey_config::HotkeyConfig::default(),
        tab_numbers: None,
        is_light_mode: false,
        rounded_mode: nokkvi_data::types::player_settings::RoundedMode::Off,
        opacity_gradient: true,
        dynamic_accent: false,
        dynamic_visualizer: false,
    }
}

/// The software renderer: it lays out and measures text as the window does,
/// and needs no GPU.
pub(crate) async fn software_renderer() -> iced::Renderer {
    use iced::advanced::renderer::{Headless, Settings};
    <iced::Renderer as Headless>::new(Settings::default(), Some("tiny-skia"))
        .await
        .expect("the software renderer needs no GPU")
}

/// The picture `element` draws in `size`, as rgba.
pub(crate) fn picture<M>(
    renderer: &mut iced::Renderer,
    element: iced::Element<'_, M>,
    size: iced::Size<u32>,
) -> Vec<u8> {
    picture_after(renderer, element, &mut Tree::empty(), size)
}

/// [`picture`] over the widget `tree` of the frame before, as the window
/// keeps it, which is left as this frame has it.
pub(crate) fn picture_after<M>(
    renderer: &mut iced::Renderer,
    mut element: iced::Element<'_, M>,
    tree: &mut Tree,
    size: iced::Size<u32>,
) -> Vec<u8> {
    use iced::advanced::{Layout, Renderer as _, Widget as _, renderer};
    let room = iced::Size::new(size.width as f32, size.height as f32);
    tree.diff(&mut element);
    element.layout(tree, renderer, &Limits::new(iced::Size::ZERO, room));
    renderer.reset(iced::Rectangle::with_size(room));
    element.draw(
        tree,
        renderer,
        &iced::Theme::Dark,
        &renderer::Style {
            text_color: iced::Color::WHITE,
        },
        Layout::new(tree.size),
        iced::mouse::Cursor::Unavailable,
        &iced::Rectangle::with_size(room),
    );
    renderer::Headless::screenshot(renderer, size, 1.0, iced::Color::BLACK)
}

/// The size `element` takes in at most `max`.
pub(crate) fn laid_out<M>(
    renderer: &iced::Renderer,
    mut element: iced::Element<'_, M>,
    max: iced::Size,
) -> iced::Size {
    mount(renderer, &mut element, max).size
}

/// What a left press does to an element.
pub(crate) struct Pressed<M> {
    pub sent: Vec<M>,
    /// The press was taken, whether or not it sent something.
    pub captured: bool,
}

/// Press the left button at `(x, y)` on `element`, laid out in at most `max`.
pub(crate) fn press<M>(
    renderer: &iced::Renderer,
    element: iced::Element<'_, M>,
    max: iced::Size,
    at: (f32, f32),
) -> Pressed<M> {
    let click = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    send(renderer, element, max, &click, at)
}

/// A left press the window's [`PressShield`] holds back, with its
/// `CrossPaneDragMessage::Pressed` still to come.
///
/// [`PressShield`]: crate::widgets::press_shield::PressShield
pub(crate) async fn press_held_back() {
    use iced::Widget as _;

    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let shield = crate::widgets::press_shield::PressShield::new(Some(until));
    let renderer = software_renderer().await;
    let size = iced::Size::new(80.0, 24.0);
    let pressed = press::<()>(&renderer, shield.boxed(), size, (10.0, 10.0));
    assert!(pressed.captured);
}

/// What a click, the left button down and up again at `(x, y)`, sends from
/// `element`, laid out in at most `max`.
pub(crate) fn click<M>(
    renderer: &iced::Renderer,
    mut element: iced::Element<'_, M>,
    max: iced::Size,
    (x, y): (f32, f32),
) -> Vec<M> {
    use iced::{
        advanced::{Layout, Widget as _},
        mouse::{
            Button, Cursor,
            Event::{ButtonPressed, ButtonReleased},
        },
    };
    let mut tree = mount(renderer, &mut element, max);
    let laid_out = Layout::new(tree.size);
    let mut sent = Vec::new();
    // An answer each: the release is a new event, taken or not.
    for event in [ButtonPressed(Button::Left), ButtonReleased(Button::Left)] {
        let answered = answer(|shell| {
            element.update(
                &mut tree,
                &iced::Event::Mouse(event),
                laid_out,
                Cursor::Available(iced::Point::new(x, y)),
                renderer,
                shell,
                &iced::Rectangle::with_size(max),
            );
        });
        sent.extend(answered.sent);
    }
    sent
}

/// A finger's `event` at `(x, y)`.
pub(crate) fn finger(
    event: fn(iced::touch::Finger, iced::Point) -> iced::touch::Event,
    (x, y): (f32, f32),
) -> iced::Event {
    iced::Event::Touch(event(iced::touch::Finger(0), iced::Point::new(x, y)))
}

/// Hand `event` to `element`, laid out in at most `max`, with the pointer at
/// `(x, y)` (a finger moves it too).
pub(crate) fn send<M>(
    renderer: &iced::Renderer,
    mut element: iced::Element<'_, M>,
    max: iced::Size,
    event: &iced::Event,
    (x, y): (f32, f32),
) -> Pressed<M> {
    use iced::advanced::{Layout, Widget as _};
    let mut tree = mount(renderer, &mut element, max);
    let laid_out = Layout::new(tree.size);
    answer(|shell| {
        element.update(
            &mut tree,
            event,
            laid_out,
            iced::mouse::Cursor::Available(iced::Point::new(x, y)),
            renderer,
            shell,
            &iced::Rectangle::with_size(max),
        );
    })
}

/// Hand `event` to the topmost overlay `element` shows (an open menu) in a
/// `window`, with the pointer at `(x, y)`.
pub(crate) fn send_to_overlay<M>(
    renderer: &iced::Renderer,
    mut element: iced::Element<'_, M>,
    window: iced::Size,
    event: &iced::Event,
    (x, y): (f32, f32),
) -> Pressed<M> {
    use iced::advanced::{Layout, Widget as _};
    let mut tree = mount(renderer, &mut element, window);
    let laid_out = Layout::new(tree.size);
    let mut overlays = element.overlay(
        &mut tree,
        laid_out,
        renderer,
        &iced::Rectangle::with_size(window),
        iced::Vector::ZERO,
        window,
    );
    let menu = overlays.last_mut().expect("an overlay").as_overlay_mut();
    let cursor = iced::mouse::Cursor::Available(iced::Point::new(x, y));
    answer(|shell| menu.update(event, cursor, renderer, shell))
}

/// A pointer on one widget, for a test that says "this click sends this
/// message".
///
/// # How to write a click test
///
/// 1. Build the widget as its view does, with what a user would have on
///    screen: a queue, a playing song, an open menu.
/// 2. Put a hand on it, in a room as large as the window gives it. The room is
///    also the window its menus open in.
/// 3. Press it where the user would, and compare what it sent:
///
/// ```ignore
/// #[tokio::test]
/// async fn the_dialogs_buttons_do_what_they_say() {
///     let renderer = software_renderer().await;
///     let dialog = text_input_dialog_overlay(&state).expect("an open dialog");
///     let mut hand = Hand::new(&renderer, dialog, (800.0, 600.0));
///     let sent = hand.click_on("Delete");
///     assert_eq!(format!("{sent:?}"), "[Submit]");
/// }
/// ```
///
/// - A button with words: [`Self::click_on`] its text.
/// - Icons, stars, sliders and menus drawn by hand have no text to find. Press
///   along a line through all of them and compare the list: [`Self::across`]
///   for a row, [`Self::down`] for a column or an open menu. Give the line a
///   text to go through where the widget has one beside them (`"2"` for band
///   2's row, `"1K"` for the slider over it).
/// - One lone icon: [`Self::click`]. A drag: [`Self::drag`]. The wheel, or any
///   other run of events: [`Self::gesture`].
///
/// The theme and its flags are the test's own and start as shipped. Set the
/// look the test is about (`theme::set_strip_merged_mode(true)`): it takes no
/// lock, and there is nothing to put back.
///
/// Never count the widget's own pixels in the test: a copy of the sum breaks
/// with the sum. A message that changes along the line (a volume) is compared
/// by its order. Then break the widget once and see the test fail.
///
/// The test ends at the widget's message. What the app does with it is the
/// handler tests' (`update/tests/`). What a widget only draws is
/// [`picture`]'s, and the words it shows are `header_row::shown::texts`'.
pub(crate) struct Hand<'r, 'a, M> {
    renderer: &'r iced::Renderer,
    element: iced::Element<'a, M>,
    room: Size,
}

impl<'r, 'a, M: std::fmt::Debug + 'a> Hand<'r, 'a, M> {
    /// How far apart the clicks of a line are: less than the smallest thing
    /// to click, a 14 px star.
    const STEP: f32 = 6.0;

    /// A hand on `widget`, laid out in at most `room` (width, height).
    pub(crate) fn new(
        renderer: &'r iced::Renderer,
        widget: impl iced::Widget<M> + 'a,
        room: impl Into<Size>,
    ) -> Self {
        Self {
            renderer,
            element: widget.boxed(),
            room: room.into(),
        }
    }

    /// A click on the first text that reads `text`.
    pub(crate) fn click_on(&mut self, text: &str) -> Vec<M> {
        let at = self.middle(Some(text));
        self.click_at(at)
    }

    /// A click on the widget's middle.
    pub(crate) fn click(&mut self) -> Vec<M> {
        let at = self.middle(None);
        self.click_at(at)
    }

    /// Clicks from the room's left edge to its right, on a line through `text`
    /// or through the widget's middle: all they send, in that order. A click
    /// that sends the same as the one before it adds nothing.
    pub(crate) fn across(&mut self, text: Option<&str>) -> Vec<M> {
        let y = self.middle(text).y;
        self.line(self.room.width, |x| Point::new(x, y))
    }

    /// [`Self::across`], from the room's top down.
    pub(crate) fn down(&mut self, text: Option<&str>) -> Vec<M> {
        let x = self.middle(text).x;
        self.line(self.room.height, |y| Point::new(x, y))
    }

    /// The left button down at `from`, moved, and up at `to`.
    pub(crate) fn drag(&mut self, from: Point, to: Point) -> Vec<M> {
        self.gesture(&[
            (mouse::Event::ButtonPressed(mouse::Button::Left), from),
            (mouse::Event::CursorMoved { position: to }, to),
            (mouse::Event::ButtonReleased(mouse::Button::Left), to),
        ])
    }

    /// What `events`, each with the pointer at its place, send. They start on
    /// the widget as first drawn, whatever was pressed before. The menu it has
    /// open gets each event first, as in the window.
    pub(crate) fn gesture(&mut self, events: &[(mouse::Event, Point)]) -> Vec<M> {
        let window = Rectangle::with_size(self.room);
        let mut tree = mount(self.renderer, &mut self.element, self.room);
        let laid_out = Layout::new(tree.size);
        let mut sent = Vec::new();
        for (event, at) in events {
            let event = Event::Mouse(*event);
            let mut cursor = mouse::Cursor::Available(*at);
            let mut menus = self.element.overlay(
                &mut tree,
                laid_out,
                self.renderer,
                &window,
                iced::Vector::ZERO,
                self.room,
            );
            if let Some(menu) = menus.last_mut() {
                let menu = menu.as_overlay_mut();
                let over = menu.mouse_interaction(cursor, self.renderer);
                let answered = answer(|shell| menu.update(&event, cursor, self.renderer, shell));
                sent.extend(answered.sent);
                if answered.captured {
                    continue;
                }
                if over != mouse::Interaction::None {
                    // As iced hands it on: a `scrollable` still takes the
                    // wheel from under a menu that leaves it uncaptured.
                    cursor = cursor.levitate();
                }
            }
            drop(menus);
            let answered = answer(|shell| {
                self.element.update(
                    &mut tree,
                    &event,
                    laid_out,
                    cursor,
                    self.renderer,
                    shell,
                    &window,
                );
            });
            sent.extend(answered.sent);
        }
        sent
    }

    /// The middle of the first text that reads `text`, or of the widget.
    pub(crate) fn middle(&mut self, text: Option<&str>) -> Point {
        let mut tree = mount(self.renderer, &mut self.element, self.room);
        let laid_out = Layout::new(tree.size);
        let Some(text) = text else {
            return laid_out.bounds().center();
        };
        let mut texts = crate::views::header_row::shown::Texts::default();
        let window = Rectangle::with_size(self.room);
        self.element
            .operate(&mut tree, laid_out, &window, self.renderer, &mut texts);
        let found = texts.0.iter().find(|(said, _)| said == text);
        let Some((_, bounds)) = found else {
            let said: Vec<_> = texts.0.iter().map(|(said, _)| said).collect();
            panic!("nothing on the widget reads {text:?}, only {said:?}");
        };
        let middle = bounds.center();
        assert!(
            window.contains(middle),
            "{text:?} is at {middle:?}, outside the room of {:?}: give the hand a larger one",
            self.room
        );
        middle
    }

    fn click_at(&mut self, at: Point) -> Vec<M> {
        self.gesture(&[
            (mouse::Event::ButtonPressed(mouse::Button::Left), at),
            (mouse::Event::ButtonReleased(mouse::Button::Left), at),
        ])
    }

    fn line(&mut self, length: f32, at: impl Fn(f32) -> Point) -> Vec<M> {
        let (mut sent, mut last) = (Vec::new(), String::new());
        for n in 0..(length / Self::STEP) as u16 {
            let clicked = self.click_at(at((f32::from(n) + 0.5) * Self::STEP));
            let said = format!("{clicked:?}");
            if said != last {
                sent.extend(clicked);
                last = said;
            }
        }
        sent
    }
}

/// What a widget sent through the shell `update` hands it.
pub(crate) fn answer<M>(update: impl FnOnce(&mut iced::advanced::Shell<'_, M>)) -> Pressed<M> {
    use iced::advanced::{
        Shell,
        shell::{Bus, Waker},
    };
    static HEADLESS: iced::window::Headless = iced::window::Headless;
    let mut bus = Bus::new();
    let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
    update(&mut shell);
    let captured = shell.is_event_captured();
    Pressed {
        sent: bus.drain().map(|(message, _)| message).collect(),
        captured,
    }
}

/// `element`'s widget tree, laid out in at most `max`.
pub(crate) fn mount<M>(
    renderer: &iced::Renderer,
    element: &mut iced::Element<'_, M>,
    max: iced::Size,
) -> iced::advanced::widget::Tree {
    use iced::advanced::{Widget as _, layout::Limits, widget::Tree};
    let mut tree = Tree::new(&*element);
    tree.diff(&mut *element);
    element.layout(&mut tree, renderer, &Limits::new(iced::Size::ZERO, max));
    tree
}

/// The Full toolbar for a test that measures it; the shipped Compact (what
/// the test binary starts on, and what every settings load of the shipped
/// settings writes) comes back when it drops. [`FullToolbar::locked`] takes
/// `THEME_MODE_LOCK` for the guard's life, [`FullToolbar::under_held_lock`] is
/// for a test that already holds it.
pub(crate) struct FullToolbar {
    _lock: Option<crate::theme::ThemeModeGuard>,
}

impl FullToolbar {
    pub(crate) fn locked() -> Self {
        let lock = crate::theme::THEME_MODE_LOCK.lock();
        crate::theme::set_toolbar_style(nokkvi_data::types::player_settings::ToolbarStyle::Full);
        Self { _lock: Some(lock) }
    }

    pub(crate) fn under_held_lock() -> Self {
        crate::theme::set_toolbar_style(nokkvi_data::types::player_settings::ToolbarStyle::Full);
        Self { _lock: None }
    }
}

impl Drop for FullToolbar {
    fn drop(&mut self) {
        // Runs before the lock field is released.
        crate::theme::set_toolbar_style(nokkvi_data::types::player_settings::ToolbarStyle::Compact);
    }
}

/// splitmix64: random enough, and the same on every run, so a failure names a
/// seed to run again.
pub(crate) struct Dice(pub u64);

impl Dice {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number below `n` (0 for an empty range).
    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    pub(crate) fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }
}

/// The whole window with a pointer in it, so a test meets a list through the
/// widgets that draw it.
pub(crate) struct Ui {
    pub app: Nokkvi,
    /// The list the pointer is over.
    slot_list: fn(&Nokkvi) -> &SlotListView,
    tree: Option<Tree>,
    renderer: iced::Renderer,
    id: window::Id,
    /// `THEME_MODE_LOCK`, which the bars' and rows' sizes are under. `None`
    /// where the test holds it itself.
    _sizes: Option<crate::theme::ThemeModeGuard>,
}

impl Ui {
    pub(crate) async fn new(app: Nokkvi, slot_list: fn(&Nokkvi) -> &SlotListView) -> Self {
        let renderer = software_renderer().await;
        let sizes = crate::theme::THEME_MODE_LOCK.lock();
        Self::with(app, slot_list, renderer, Some(sizes))
    }

    /// [`Self::new`] for a test that holds `THEME_MODE_LOCK` itself, over the
    /// Queue's list, on a [`software_renderer`] of its own.
    pub(crate) fn under_held_lock(app: Nokkvi, renderer: iced::Renderer) -> Self {
        Self::with(app, |app| &app.queue_page.common.slot_list, renderer, None)
    }

    fn with(
        mut app: Nokkvi,
        slot_list: fn(&Nokkvi) -> &SlotListView,
        renderer: iced::Renderer,
        sizes: Option<crate::theme::ThemeModeGuard>,
    ) -> Self {
        // The bars take their form as the app settles, which moves the list.
        settle(&mut app);
        app.resync_slot_counts();
        Self {
            app,
            slot_list,
            tree: None,
            renderer,
            id: window::Id::unique(),
            _sizes: sizes,
        }
    }

    /// The window's widget tree as the last event left it.
    pub(crate) fn tree(&self) -> &Tree {
        self.tree.as_ref().expect("an event was sent")
    }

    /// Send `event` with the pointer at `at`, act on what comes of it, and say
    /// what that was.
    pub(crate) fn send(&mut self, event: Event, at: Point) -> Vec<String> {
        let messages = self.sent_by(&event, at);
        let sent = messages.iter().map(|m| format!("{m:?}")).collect();
        for message in messages {
            let _ = self.app.update(message);
        }
        sent
    }

    /// What the window sends for `event`, without acting on it.
    pub(crate) fn sent_by(&mut self, event: &Event, at: Point) -> Vec<Message> {
        static HEADLESS: window::Headless = window::Headless;
        let size = Size::new(self.app.window.width, self.app.window.height);
        let mut root = self.app.view(self.id);
        let mut tree = self.tree.take().unwrap_or_else(|| Tree::new(&root));
        tree.diff(&mut root);
        root.layout(&mut tree, &self.renderer, &Limits::new(Size::ZERO, size));
        let mut bus = Bus::new();
        let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
        let layout = Layout::new(tree.size);
        root.update(
            &mut tree,
            event,
            layout,
            mouse::Cursor::Available(at),
            &self.renderer,
            &mut shell,
            &Rectangle::with_size(size),
        );
        drop(root);
        self.tree = Some(tree);
        bus.drain().map(|(message, _)| message).collect()
    }

    pub(crate) fn move_to(&mut self, y: f32) {
        let position = Point::new(150.0, y);
        self.send(
            Event::Mouse(mouse::Event::CursorMoved { position }),
            position,
        );
    }

    pub(crate) fn press(&mut self, y: f32) {
        self.move_to(y);
        let press = mouse::Event::ButtonPressed(mouse::Button::Left);
        self.send(Event::Mouse(press), Point::new(150.0, y));
    }

    pub(crate) fn release(&mut self, y: f32) -> Vec<String> {
        let release = mouse::Event::ButtonReleased(mouse::Button::Left);
        self.send(Event::Mouse(release), Point::new(150.0, y))
    }

    pub(crate) fn redraw(&mut self, y: f32) {
        let now = std::time::Instant::now();
        self.send(
            Event::Window(window::Event::RedrawRequested(now)),
            Point::new(150.0, y),
        );
    }

    pub(crate) fn hovered(&self) -> Option<HoveredSlot> {
        (self.slot_list)(&self.app).hovered_slot
    }

    /// The list's top edge in the window: the first height with a row under it.
    pub(crate) fn top(&mut self) -> f32 {
        // Every height asked is a layout of the whole window. A row is taller
        // than a step, so the first step with one under it is at most a step
        // past the edge; single pixels find it from there.
        const STEP: usize = 12;
        let mut on_a_row = |y: usize| {
            self.move_to(y as f32 + 0.5);
            self.hovered().is_some()
        };
        let past = (0..700)
            .step_by(STEP)
            .find(|y| on_a_row(*y))
            .expect("a list on screen");
        (past.saturating_sub(STEP)..=past)
            .find(|y| on_a_row(*y))
            .map(|y| y as f32)
            .expect("the edge in the last step")
    }
}

/// A time on day `day` of a made-up month (1 to 28) that is on that day in
/// every time zone nearer than twelve hours to UTC.
pub(crate) fn history_time(day: i64) -> i64 {
    1_764_590_400 + (day - 1) * 86_400
}

/// The day [`history_time`] is on.
pub(crate) fn history_day(day: i64) -> nokkvi_data::types::history::Day {
    nokkvi_data::types::history::day_of(history_time(day)).expect("a day")
}

/// A History with `plays` (a song's id and its day), the newest first.
pub(crate) fn history_of(plays: &[(&str, i64)]) -> crate::state::HistoryState {
    use nokkvi_data::types::history::{HistorySong, Play, PlayId, PlayTrack};
    let mut history = crate::state::HistoryState::default();
    history.load = crate::state::HistoryLoad::Ready;
    for (song, _) in plays {
        let made = make_song(song, &format!("Song {song}"), "Band").into();
        let kept = HistorySong::new(made, false, None);
        (history.songs).insert((*song).to_owned(), std::sync::Arc::new(kept));
    }
    let newest = plays.len() as i64;
    let log = plays.iter().zip(0..).map(|((song, day), below)| Play {
        id: PlayId::Server(newest - below),
        // The first of a day the latest in it.
        at: history_time(*day) - below * 60,
        track: PlayTrack::Library((*song).to_owned()),
    });
    history.take_log(std::sync::Arc::new(log.collect()));
    history.unsaved = false;
    history.rebuild("");
    history
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Left to a doc comment, the wrong order was a hang once another test took
    /// the two the right way round.
    #[test]
    fn the_sse_slot_after_config_toml_fails_at_once() {
        let wrong_order = std::thread::spawn(|| {
            ConfigFile::hold();
            let _slot = crate::services::navidrome_sse::own_slot_for_test();
        });
        assert!(wrong_order.join().is_err(), "it took both");
    }
}
