//! Tests for the song change notification: when a playback tick sends one, and
//! what it sends.

use std::time::{Duration, Instant};

use nokkvi_data::types::player_settings::SongChangeNotification;
use tokio::sync::mpsc::UnboundedReceiver;

use super::playback::{make_playback_update, radio_playing};
use crate::{
    Nokkvi,
    app_message::{Message, PlaybackStateUpdate},
    services::{
        mpris_art_writer::CoverFile,
        notifications::{NotificationCommand, NotificationConnection, NowPlayingHeading},
    },
    state::{ActivePlayback, NowPlaying, PlayingItem},
    test_helpers::*,
};

type Commands = UnboundedReceiver<NotificationCommand>;

/// An app whose notification service the test reads, with the setting at
/// `when` and no window that has the focus.
fn app_with(when: SongChangeNotification) -> (Nokkvi, Commands) {
    let mut app = test_app();
    app.settings.song_change_notification = when;
    let (connection, commands) = NotificationConnection::for_test();
    app.notification_connection = Some(connection);
    (app, commands)
}

/// A tick `ms` into the test that finds queue row `entry` playing `id`.
fn song_tick(start: Instant, ms: u64, entry: u64, id: &str) -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        title: format!("Title {id}"),
        artist: format!("Artist {id}"),
        cover: CoverFile::Ready(format!("/covers/{id}.jpg").into()),
        read_at: start + Duration::from_millis(ms),
        current_entry_id: Some(entry),
        song_id: Some(id.to_string()),
        ..make_playback_update()
    }
}

/// A tick of station `id`, with `icy` as the stream's metadata.
fn radio_tick(start: Instant, ms: u64, id: &str, icy: Option<&str>) -> PlaybackStateUpdate {
    PlaybackStateUpdate {
        title: format!("Station {id}"),
        artist: String::new(),
        read_at: start + Duration::from_millis(ms),
        song_id: Some(id.to_string()),
        station_id: Some(id.to_string()),
        live_icy_metadata: icy.map(str::to_owned),
        ..make_playback_update()
    }
}

/// Play `id` for 1.2 s, past the settle.
fn settle(app: &mut Nokkvi, start: Instant, from_ms: u64, entry: u64, id: &str) {
    for ms in [0, 600, 1_200] {
        let _ = app.handle_playback_state_updated(song_tick(start, from_ms + ms, entry, id));
    }
}

/// The titles announced since the last call.
fn announced(commands: &mut Commands) -> Vec<String> {
    let mut titles = Vec::new();
    while let Ok(command) = commands.try_recv() {
        match command {
            NotificationCommand::ShowNowPlaying { heading, playing } => {
                assert_eq!(heading, NowPlayingHeading::NowPlaying);
                titles.push(playing.expect("an announcement names what plays").title);
            }
            other => panic!("not an announcement: {other:?}"),
        }
    }
    titles
}

/// An open window, told it has the focus or not.
fn open_window(app: &mut Nokkvi, focused: bool) {
    app.main_window_id = Some(iced::window::Id::unique());
    let _ = app.update(if focused {
        Message::WindowFocused
    } else {
        Message::WindowUnfocused
    });
}

#[test]
fn a_song_change_is_sent_with_its_text_and_cover() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Always);
    settle(&mut app, Instant::now(), 0, 7, "a");
    match commands.try_recv() {
        Ok(NotificationCommand::ShowNowPlaying { heading, playing }) => {
            assert_eq!(heading, NowPlayingHeading::NowPlaying);
            assert_eq!(
                playing,
                Some(NowPlaying {
                    item: PlayingItem::Song {
                        entry_id: 7,
                        song_id: "a".to_string()
                    },
                    title: "Title a".to_string(),
                    artist: "Artist a".to_string(),
                    station: None,
                    cover: CoverFile::Ready("/covers/a.jpg".into()),
                })
            );
        }
        other => panic!("expected an announcement, got {other:?}"),
    }
    assert!(commands.try_recv().is_err(), "one per song");
}

#[test]
fn off_sends_nothing_and_turning_it_on_does_not_catch_up() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Off);
    let start = Instant::now();
    settle(&mut app, start, 0, 1, "a");
    assert!(announced(&mut commands).is_empty());

    app.settings.song_change_notification = SongChangeNotification::Always;
    settle(&mut app, start, 5_000, 1, "a");
    assert!(announced(&mut commands).is_empty());
    settle(&mut app, start, 10_000, 2, "b");
    assert_eq!(announced(&mut commands), ["Title b"]);
}

#[test]
fn skips_within_a_second_announce_the_last_song() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Always);
    let start = Instant::now();
    for (n, id) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
        let ms = n as u64 * 400;
        let _ = app.handle_playback_state_updated(song_tick(start, ms, n as u64, id));
    }
    settle(&mut app, start, 2_000, 5, "f");
    assert_eq!(announced(&mut commands), ["Title f"]);
}

#[test]
fn when_unfocused_is_silent_for_the_focused_window_only() {
    for (focused, expected) in [(true, 0), (false, 1)] {
        let (mut app, mut commands) = app_with(SongChangeNotification::WhenUnfocused);
        open_window(&mut app, focused);
        settle(&mut app, Instant::now(), 0, 1, "a");
        assert_eq!(announced(&mut commands).len(), expected, "{focused}");
    }
}

#[test]
fn always_announces_to_a_focused_window_too() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Always);
    open_window(&mut app, true);
    settle(&mut app, Instant::now(), 0, 1, "a");
    assert_eq!(announced(&mut commands), ["Title a"]);
}

#[test]
fn a_song_that_changed_in_a_focused_window_is_not_announced_later() {
    let (mut app, mut commands) = app_with(SongChangeNotification::WhenUnfocused);
    let start = Instant::now();
    open_window(&mut app, true);
    settle(&mut app, start, 0, 1, "a");
    let _ = app.update(Message::WindowUnfocused);
    settle(&mut app, start, 5_000, 1, "a");
    assert!(announced(&mut commands).is_empty());
    settle(&mut app, start, 10_000, 2, "b");
    assert_eq!(announced(&mut commands), ["Title b"]);
}

/// A window that opens behind another is told nothing.
#[test]
fn a_window_that_was_never_focused_has_no_focus() {
    let mut app = test_app();
    app.main_window_id = Some(iced::window::Id::unique());
    assert!(!app.window_has_focus());
    let _ = app.update(Message::WindowFocused);
    assert!(app.window_has_focus());
}

type Close = fn(&mut Nokkvi);

/// A window closed to the tray may get no word that it lost the focus, and the
/// next one opens without it until told otherwise.
#[test]
fn a_window_closed_to_the_tray_takes_its_focus_along() {
    let closes: [(&str, Close); 2] = [
        ("the close button", |app| {
            let id = app.main_window_id.expect("a window is open");
            let _ = app.handle_window_close_requested(id);
        }),
        ("Close to Tray", |app| {
            let _ = app.handle_close_to_tray();
        }),
    ];
    for (how, close) in closes {
        let (mut app, mut commands) = app_with(SongChangeNotification::WhenUnfocused);
        app.settings.show_tray_icon = true;
        app.settings.close_to_tray = true;
        open_window(&mut app, true);
        assert!(app.window_has_focus());

        close(&mut app);
        assert!(!app.window_has_focus(), "{how}");
        settle(&mut app, Instant::now(), 0, 1, "a");
        assert_eq!(announced(&mut commands), ["Title a"], "{how}");

        let _ = app.handle_window_opened(iced::window::Id::unique());
        assert!(!app.window_has_focus(), "{how}, reopened behind another");
        let _ = app.update(Message::WindowFocused);
        assert!(app.window_has_focus(), "{how}, reopened in front");
    }
}

#[test]
fn private_mode_is_silent_to_the_end_of_the_song() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Always);
    let start = Instant::now();
    let _ = app.handle_toggle_private_mode();
    settle(&mut app, start, 0, 1, "a");
    let _ = app.handle_toggle_private_mode();
    settle(&mut app, start, 5_000, 1, "a");
    assert!(announced(&mut commands).is_empty());
    settle(&mut app, start, 10_000, 2, "b");
    assert_eq!(announced(&mut commands), ["Title b"]);
}

/// The track a station played in private stays private when it is turned off.
#[test]
fn a_private_radio_track_is_silent_to_its_end() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Always);
    let start = Instant::now();
    app.active_playback = radio_playing("st");
    let play = |app: &mut Nokkvi, ms: u64, title: &str| {
        let icy = format!("StreamTitle='Artist - {title}';");
        for after in [0, 1_100] {
            let tick = radio_tick(start, ms + after, "st", Some(&icy));
            let _ = app.handle_playback_state_updated(tick);
        }
    };
    let _ = app.handle_toggle_private_mode();
    play(&mut app, 0, "one");
    let _ = app.handle_toggle_private_mode();
    play(&mut app, 5_000, "one");
    assert!(announced(&mut commands).is_empty());
    play(&mut app, 10_000, "two");
    assert_eq!(announced(&mut commands), ["two"]);
}

#[test]
fn a_paused_song_waits_until_it_is_heard() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Always);
    let start = Instant::now();
    for ms in [0, 2_000] {
        let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
            paused: true,
            ..song_tick(start, ms, 1, "a")
        });
    }
    assert!(announced(&mut commands).is_empty());
    let _ = app.handle_playback_state_updated(song_tick(start, 2_100, 1, "a"));
    assert_eq!(announced(&mut commands), ["Title a"]);
}

/// Playing a song again from a library list replaces the queue: another row,
/// the same song, and the row before gone.
#[test]
fn the_same_song_in_a_new_queue_is_not_announced() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Always);
    let start = Instant::now();
    settle(&mut app, start, 0, 1, "a");
    assert_eq!(announced(&mut commands), ["Title a"]);
    assert_eq!(app.song_notifier.announced_row(), Some(1));

    for ms in [5_000, 6_200] {
        let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
            announced_row_gone: Some(1),
            ..song_tick(start, ms, 9, "a")
        });
    }
    assert!(announced(&mut commands).is_empty());

    // Queued twice, the second row is a song change.
    assert_eq!(app.song_notifier.announced_row(), Some(9));
    settle(&mut app, start, 10_000, 10, "a");
    assert_eq!(announced(&mut commands), ["Title a"]);
}

/// A play from a library list leaves the station at once, while the engine
/// streams it until the songs are resolved: the queue's resting song is not
/// what is heard. A skip's decoder that is still building reads the same.
#[test]
fn a_song_the_engine_is_not_on_yet_is_not_announced() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Always);
    let start = Instant::now();
    for ms in [0, 2_000, 4_000] {
        let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
            engine_on_item: false,
            ..song_tick(start, ms, 1, "a")
        });
    }
    assert!(announced(&mut commands).is_empty());
    let _ = app.handle_playback_state_updated(song_tick(start, 4_100, 1, "a"));
    assert_eq!(announced(&mut commands), ["Title a"]);
}

#[test]
fn a_station_shows_its_streams_track_over_its_name() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Always);
    let start = Instant::now();
    app.active_playback = radio_playing("st");
    for ms in [0, 1_100] {
        let _ = app.handle_playback_state_updated(radio_tick(
            start,
            ms,
            "st",
            Some("StreamTitle='Some Artist - Some Song';"),
        ));
    }
    match commands.try_recv() {
        Ok(NotificationCommand::ShowNowPlaying {
            playing: Some(playing),
            ..
        }) => {
            assert_eq!(playing.title, "Some Song");
            assert_eq!(playing.artist, "Some Artist");
            assert_eq!(playing.station.as_deref(), Some("Station st"));
        }
        other => panic!("expected an announcement, got {other:?}"),
    }
}

#[test]
fn a_station_without_a_title_shows_its_name_alone() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Always);
    let start = Instant::now();
    app.active_playback = radio_playing("st");
    for ms in [0, 2_000, 4_000] {
        let _ = app.handle_playback_state_updated(radio_tick(start, ms, "st", None));
    }
    match commands.try_recv() {
        Ok(NotificationCommand::ShowNowPlaying {
            playing: Some(playing),
            ..
        }) => {
            assert_eq!(playing.title, "Station st");
            assert_eq!((playing.artist.as_str(), playing.station), ("", None));
        }
        other => panic!("expected an announcement, got {other:?}"),
    }
    assert!(commands.try_recv().is_err());
}

/// A tick built for the item before a switch to a station names neither.
#[test]
fn a_stale_tick_announces_nothing() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Always);
    let start = Instant::now();
    app.active_playback = radio_playing("st");
    for ms in [0, 2_000, 4_000] {
        let _ = app.handle_playback_state_updated(song_tick(start, ms, 1, "a"));
    }
    assert!(announced(&mut commands).is_empty());
    assert_eq!(app.song_notifier.current(), None);

    app.active_playback = ActivePlayback::Queue;
    for ms in [2_000, 4_000, 6_000] {
        let _ = app.handle_playback_state_updated(radio_tick(start, ms, "st", None));
    }
    assert!(announced(&mut commands).is_empty());
}

#[test]
fn nothing_current_announces_nothing() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Always);
    let start = Instant::now();
    for ms in [0, 2_000, 4_000] {
        let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
            song_id: None,
            current_index: None,
            current_entry_id: None,
            title: "Not Playing".to_string(),
            ..song_tick(start, ms, 1, "a")
        });
    }
    assert!(announced(&mut commands).is_empty());
}

#[test]
fn a_session_end_forgets_what_played() {
    let (mut app, _commands) = app_with(SongChangeNotification::Always);
    settle(&mut app, Instant::now(), 0, 1, "a");
    assert!(app.song_notifier.current().is_some());
    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);
    assert!(app.song_notifier.current().is_none());
}

// --- `nokkvi now-playing`: what plays, shown on demand ------------------------

/// Run the `now-playing` verb: its reply, and the one command it sent.
fn ask(
    app: &mut Nokkvi,
    commands: &mut Commands,
) -> (serde_json::Value, NowPlayingHeading, Option<NowPlaying>) {
    let reply = super::ipc::drive_on(app, "now-playing");
    assert!(reply.error.is_none(), "{:?}", reply.error);
    let command = commands.try_recv().expect("the verb sends a notification");
    assert!(commands.try_recv().is_err(), "one notification per ask");
    match command {
        NotificationCommand::ShowNowPlaying { heading, playing } => {
            (reply.data.expect("a reply carries data"), heading, playing)
        }
        other => panic!("not what plays: {other:?}"),
    }
}

/// The verb was asked for, so nothing an announcement answers to holds it back:
/// the setting, the focus, the settle and private mode.
#[test]
fn now_playing_answers_whatever_holds_an_announcement_back() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Off);
    open_window(&mut app, true);
    let _ = app.handle_toggle_private_mode();
    let _ = app.handle_playback_state_updated(song_tick(Instant::now(), 0, 1, "a"));

    for _ in 0..2 {
        let (reply, heading, playing) = ask(&mut app, &mut commands);
        assert_eq!(heading, NowPlayingHeading::NowPlaying);
        let playing = playing.expect("a song plays");
        assert_eq!(playing.title, "Title a");
        assert_eq!(playing.cover, CoverFile::Ready("/covers/a.jpg".into()));
        assert_eq!(
            reply,
            serde_json::json!({
                "state": "playing",
                "title": "Title a",
                "artist": "Artist a",
                "station": null,
            })
        );
    }
}

#[test]
fn now_playing_says_paused() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Off);
    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        paused: true,
        ..song_tick(Instant::now(), 0, 1, "a")
    });
    let (reply, heading, playing) = ask(&mut app, &mut commands);
    assert_eq!(heading, NowPlayingHeading::Paused);
    assert_eq!(playing.expect("a song is paused").title, "Title a");
    assert_eq!(reply["state"], "paused");
}

/// Stopped, the queue still rests on a song; nothing plays all the same.
#[test]
fn now_playing_says_not_playing_when_stopped() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Off);
    let nothing = serde_json::json!({
        "state": "stopped", "title": null, "artist": null, "station": null,
    });
    let (reply, heading, playing) = ask(&mut app, &mut commands);
    assert_eq!((heading, playing), (NowPlayingHeading::NotPlaying, None));
    assert_eq!(reply, nothing, "before any tick");

    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        playing: false,
        ..song_tick(Instant::now(), 0, 1, "a")
    });
    let (reply, heading, playing) = ask(&mut app, &mut commands);
    assert_eq!((heading, playing), (NowPlayingHeading::NotPlaying, None));
    assert_eq!(reply, nothing);
}

#[test]
fn now_playing_names_the_station_and_its_track() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Off);
    app.active_playback = radio_playing("st");
    let _ = app.handle_playback_state_updated(radio_tick(
        Instant::now(),
        0,
        "st",
        Some("StreamTitle='Some Artist - Some Song';"),
    ));
    let (reply, heading, playing) = ask(&mut app, &mut commands);
    assert_eq!(heading, NowPlayingHeading::NowPlaying);
    assert_eq!(
        playing.expect("a station plays").station.as_deref(),
        Some("Station st")
    );
    assert_eq!(
        reply,
        serde_json::json!({
            "state": "playing",
            "title": "Some Song",
            "artist": "Some Artist",
            "station": "Station st",
        })
    );
}

/// Asking says nothing about a song change: the announcement still comes.
#[test]
fn now_playing_leaves_the_announcement_due() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Always);
    let start = Instant::now();
    let _ = app.handle_playback_state_updated(song_tick(start, 0, 1, "a"));
    ask(&mut app, &mut commands);
    settle(&mut app, start, 100, 1, "a");
    assert_eq!(announced(&mut commands), ["Title a"]);
}

#[test]
fn now_playing_without_a_notification_service_is_an_error() {
    let mut app = test_app();
    let reply = super::ipc::drive_on(&mut app, "now-playing");
    assert_eq!(reply.error.expect("refused").code, "unavailable");
}

/// The queue was cleared under a song that still sounds: nothing is named, so
/// the reply says nothing plays.
#[test]
fn now_playing_with_nothing_to_name_says_stopped() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Off);
    let _ = app.handle_playback_state_updated(PlaybackStateUpdate {
        song_id: None,
        current_index: None,
        current_entry_id: None,
        ..song_tick(Instant::now(), 0, 1, "a")
    });
    let (reply, heading, playing) = ask(&mut app, &mut commands);
    assert_eq!((heading, playing), (NowPlayingHeading::NotPlaying, None));
    assert_eq!(reply["state"], "stopped");
}

/// A station that sends no titles is still a station to a script: its name is
/// the reply's `station`, and no song is named.
#[test]
fn now_playing_names_a_station_without_titles_as_a_station() {
    let (mut app, mut commands) = app_with(SongChangeNotification::Off);
    app.active_playback = radio_playing("st");
    let _ = app.handle_playback_state_updated(radio_tick(Instant::now(), 0, "st", None));
    let (reply, heading, playing) = ask(&mut app, &mut commands);
    assert_eq!(heading, NowPlayingHeading::NowPlaying);
    assert_eq!(playing.expect("a station plays").title, "Station st");
    assert_eq!(
        reply,
        serde_json::json!({
            "state": "playing",
            "title": null,
            "artist": null,
            "station": "Station st",
        })
    );
}
