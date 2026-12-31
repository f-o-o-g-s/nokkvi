//! The name dialog (`handle_text_input_dialog`): what an Enter on an empty
//! field leaves behind, for every action it can carry, and what it holds on to.

use nokkvi_data::{
    credentials::SessionOwner,
    types::{radio_station::RadioStation, toast::ToastLevel},
};

use crate::{
    Message, Nokkvi,
    test_helpers::{home_app, make_playlist, settle, test_app},
    test_session::{Session, keyboard_after},
    views::{PlaylistsMessage, RadiosMessage, playlists::PlaylistContextEntry},
    widgets::text_input_dialog::{
        PlaylistOption, TextInputDialogAction as A, TextInputDialogMessage as D,
    },
};

/// Whether `action` refuses an empty name. No wildcard on purpose: a new
/// action has to answer here, and then gets its row in [`every_action`].
fn needs_a_name(action: &A) -> bool {
    match action {
        A::RenamePlaylist(_)
        | A::CreatePlaylistFromQueue
        | A::CreatePlaylistWithSongs(_)
        | A::CreatePlaylistFromTrawl(_)
        | A::ImportNspCreate { .. }
        | A::ImportNspUpdate { .. }
        | A::SaveLayout
        | A::CreateRadioStation
        | A::EditRadioStation(_) => true,
        // An empty field clears the setting or the token.
        A::WriteGeneralSetting { .. }
        | A::WriteListenBrainzToken
        // Says what is missing, but closes.
        | A::WriteLastfmCredentials
        // The playlist is picked, not named.
        | A::OverwritePlaylistFromQueue(_)
        | A::AppendToPlaylist(..)
        // Confirmations without a field.
        | A::DeletePlaylist(..)
        | A::AppendToPlaylistConfirmed { .. }
        | A::ResetVisualizerSettings
        | A::ResetAllHotkeys
        | A::DeleteRadioStation(..)
        | A::CompleteLastfmAuth(_)
        | A::RemoveAccount(_)
        | A::ClearPlayRecord => false,
    }
}

fn station() -> RadioStation {
    RadioStation {
        id: "r1".to_string(),
        name: "Station".to_string(),
        stream_url: "http://station.invalid/stream".to_string(),
        home_page_url: Some("https://station.invalid".to_string()),
        cover_art: Some("ra-r1_1".to_string()),
    }
}

/// One of each action the dialog can carry.
fn every_action() -> Vec<A> {
    let id = || "id1".to_string();
    let songs = || vec!["s1".to_string(), "s2".to_string()];
    let rules = || serde_json::json!({ "all": [{ "is": { "loved": true } }] });
    vec![
        A::RenamePlaylist(id()),
        A::CreatePlaylistFromQueue,
        A::OverwritePlaylistFromQueue(id()),
        A::DeletePlaylist(id(), "Mix".to_string()),
        A::CreatePlaylistWithSongs(songs()),
        A::AppendToPlaylist(id(), songs()),
        A::AppendToPlaylistConfirmed {
            playlist_id: id(),
            playlist_name: "Mix".to_string(),
            song_ids: songs(),
            present: vec!["s1".to_string()],
        },
        A::WriteGeneralSetting {
            key: "general.local_music_path".to_string(),
        },
        A::ResetVisualizerSettings,
        A::ResetAllHotkeys,
        A::SaveLayout,
        A::CreateRadioStation,
        A::DeleteRadioStation(id(), "Station".to_string()),
        A::EditRadioStation(station()),
        A::WriteListenBrainzToken,
        A::WriteLastfmCredentials,
        A::CompleteLastfmAuth("token".to_string()),
        A::CreatePlaylistFromTrawl(songs()),
        A::ImportNspCreate {
            comment: String::new(),
            rules: rules(),
        },
        A::ImportNspUpdate {
            playlist_id: id(),
            detach_sync: false,
            comment: String::new(),
            public: true,
            rules: rules(),
        },
        A::ClearPlayRecord,
        A::RemoveAccount(SessionOwner {
            server_url: "https://demo.invalid".to_string(),
            username: "demo".to_string(),
        }),
    ]
}

fn send(app: &mut Nokkvi, message: D) {
    let _ = app.update(Message::TextInputDialog(message));
}

/// The submit takes the action out of the dialog. One that stays open without
/// putting it back is dead: the name typed next does nothing on Enter.
#[test]
fn a_name_typed_after_an_empty_enter_is_taken() {
    let mut wrong = Vec::new();
    for action in every_action() {
        let named = format!("{action:?}");
        let refuses = needs_a_name(&action);
        let mut app = test_app();
        // The second field is only read by the actions that have one.
        app.text_input_dialog.open_two_fields(
            "Title",
            "  ",
            "First...",
            "http://radio.invalid/stream",
            "Second...",
            action,
        );

        send(&mut app, D::Submit);
        if app.text_input_dialog.visible != refuses {
            wrong.push(format!(
                "{named}: open after an empty Enter: {}",
                app.text_input_dialog.visible
            ));
            continue;
        }
        if !refuses {
            continue;
        }
        assert!(
            app.toast
                .toasts
                .iter()
                .any(|toast| toast.level == ToastLevel::Warning),
            "{named}: a refusal says why"
        );
        let kept = app.text_input_dialog.action.as_ref();
        if kept.map(|action| format!("{action:?}")).as_ref() != Some(&named) {
            wrong.push(format!("{named}: open, but it now holds {kept:?}"));
            continue;
        }
        send(&mut app, D::ValueChanged("A name".to_string()));
        send(&mut app, D::Submit);
        if app.text_input_dialog.visible {
            wrong.push(format!("{named}: a good name did not close it"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Add to Playlist, an empty Enter on New Playlist, then an existing playlist
/// picked: the songs still go INTO it. Without its action the picker took the
/// dialog for Save Queue as Playlist and offered to overwrite the playlist
/// with the queue.
#[test]
fn an_empty_enter_does_not_turn_an_add_into_an_overwrite() {
    let mut app = test_app();
    let songs = vec!["s1".to_string()];
    app.text_input_dialog.open_add_to_playlist(
        &[("pl1".to_string(), "Mix".to_string(), false)],
        songs.clone(),
    );

    send(&mut app, D::Submit);
    send(
        &mut app,
        D::PlaylistSelected(PlaylistOption::Existing {
            id: "pl1".to_string(),
            name: "Mix".to_string(),
        }),
    );

    assert!(
        matches!(
            &app.text_input_dialog.action,
            Some(A::AppendToPlaylist(id, ids)) if id == "pl1" && *ids == songs
        ),
        "{:?}",
        app.text_input_dialog.action
    );
    assert_eq!(app.text_input_dialog.submit_label(), "Add");
}

/// Edit Station shows the name and the stream, and holds on to the home page:
/// the server empties one a save leaves out.
#[test]
fn edit_station_keeps_the_whole_station() {
    let mut app = test_app();
    let _ = app.update(Message::Radios(RadiosMessage::EditStationDialog(station())));

    let dialog = &app.text_input_dialog;
    assert_eq!(dialog.value, "Station");
    assert_eq!(
        dialog.secondary_value.as_deref(),
        Some("http://station.invalid/stream")
    );
    assert!(
        matches!(&dialog.action, Some(A::EditRadioStation(held)) if *held == station()),
        "{:?}",
        dialog.action
    );
}

/// A station renamed in the dialog reaches the server with the home page it
/// had.
#[test]
fn a_renamed_station_keeps_its_home_page_on_the_server() {
    let mut session = Session::start();
    session.send(Message::Radios(RadiosMessage::EditStationDialog(station())));
    session.send(Message::TextInputDialog(D::ValueChanged(
        "New name".to_string(),
    )));
    session.send(Message::TextInputDialog(D::Submit));

    let sent = session.asked("updateInternetRadioStation");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].form("id").as_deref(), Some("r1"));
    assert_eq!(sent[0].form("name").as_deref(), Some("New name"));
    assert_eq!(sent[0].form("streamUrl"), Some(station().stream_url));
    assert_eq!(sent[0].form("homepageUrl"), station().home_page_url);
}

/// A rename keeps the visibility the playlist has on the server, whether the
/// Playlists search hides its row (the rename took that for public) or the row
/// is out of date.
#[test]
fn a_rename_leaves_the_visibility_to_the_server() {
    for (on_the_server, in_the_list) in [(false, false), (true, false), (false, true), (true, true)]
    {
        let mut session = Session::answering(move |request| {
            (request.path == "/api/playlist/pl1").then(|| {
                format!(
                    r#"{{"id":"pl1","name":"Diary","comment":"mine","public":{on_the_server}}}"#
                )
            })
        });
        let app = &mut session.app;
        let action = A::RenamePlaylist("pl1".to_string());
        app.text_input_dialog
            .open("Rename Playlist", "Diary", "", action);
        if in_the_list {
            // Out of date: it says the other thing.
            let mut row = make_playlist("pl1", "Diary");
            row.public = !on_the_server;
            app.library.playlists.append_page(vec![row], 1);
        }
        session.send(Message::TextInputDialog(D::ValueChanged("Notes".into())));
        session.send(Message::TextInputDialog(D::Submit));

        let sent = session.server.requests().into_iter();
        let mut sent = sent.filter(|r| r.is("PUT", "/api/playlist/pl1"));
        let sent = sent.next().expect("a rename");
        assert_eq!(
            sent.json(),
            serde_json::json!({"name": "Notes", "comment": "mine", "public": on_the_server})
        );
    }
}

/// A dialog opened while a search is being typed in takes the keyboard: the
/// new name went into the search behind it.
#[tokio::test]
async fn a_dialog_takes_the_keyboard_from_the_search_behind_it() {
    use crate::widgets::text_input_dialog::DIALOG_INPUT_ID;

    let row = |entry| Message::Playlists(PlaylistsMessage::PlaylistContextAction(0, entry));
    let add = Message::PlaylistsFetchedForAddToPlaylist {
        playlists: vec![("pl1".to_owned(), "Diary".to_owned(), false)],
        song_ids: vec!["s1".to_owned()],
        quick_add: None,
    };
    let station = Message::Radios(RadiosMessage::EditStationDialog(station()));
    let cases = [
        (row(PlaylistContextEntry::Rename), Some(DIALOG_INPUT_ID)),
        (add, Some(DIALOG_INPUT_ID)),
        (
            Message::PlaylistsFetchedForDialog(vec![("pl1".to_owned(), "Diary".to_owned(), false)]),
            Some(DIALOG_INPUT_ID),
        ),
        (station, Some(DIALOG_INPUT_ID)),
        (
            Message::Layout(crate::app_message::LayoutMessage::SaveAs),
            Some(DIALOG_INPUT_ID),
        ),
        // Nothing to type into: the search still lets go of it.
        (row(PlaylistContextEntry::Delete), None),
    ];
    for (open, expected) in cases {
        let name = format!("{open:?}");
        let mut app = home_app();
        app.window.width = 1200.0;
        app.window.height = 800.0;
        app.current_view = crate::View::Playlists;
        let rows = vec![make_playlist("pl1", "Diary")];
        app.library.playlists.append_page(rows, 1);
        app.playlists_page.common.search_input_focused = true;
        settle(&mut app);
        let search = app.view_page(crate::View::Playlists).unwrap();
        let search = search.search_input_id();
        assert_eq!(
            keyboard_after(&app, Some(search), iced::Task::none())
                .await
                .0,
            Some(search.into())
        );

        let task = app.update(open);
        assert!(app.text_input_dialog.visible, "{name}");
        let (holder, answers) = keyboard_after(&app, Some(search), task).await;
        assert_eq!(holder, expected.map(Into::into), "{name}");
        for answer in answers {
            let _ = app.update(answer);
        }
        assert!(!app.playlists_page.common.search_input_focused, "{name}");

        // Once, on opening: typing leaves the keyboard where it is.
        let typed = app.update(Message::TextInputDialog(D::ValueChanged("N".into())));
        let (holder, _) = keyboard_after(&app, Some(search), typed).await;
        assert_eq!(holder, Some(search.into()), "{name}");
    }
}

/// Both ways to save the queue send the songs that are in it, so while a
/// large list still comes in they wait: an overwritten playlist kept the
/// first page only.
#[test]
fn a_queue_still_loading_is_not_saved() {
    for action in [
        A::CreatePlaylistFromQueue,
        A::OverwritePlaylistFromQueue("pl1".to_owned()),
    ] {
        let mut session = Session::start();
        session.queue(3, 0);
        session.app.text_input_dialog.open_save_playlist(&[(
            "pl1".to_owned(),
            "Mix".to_owned(),
            false,
        )]);
        session.app.text_input_dialog.value = "Big".to_owned();
        session.app.text_input_dialog.action = Some(action.clone());
        session.app.library.start_progressive_queue_load(500);

        let written = |session: &Session| {
            let requests = session.server.requests();
            let writes = requests
                .iter()
                .filter(|r| r.is("POST", "/api/playlist") || r.path == "/rest/createPlaylist");
            writes.count()
        };

        session.send(Message::TextInputDialog(D::Submit));
        assert_eq!(written(&session), 0, "{action:?}");
        let dialog = &session.app.text_input_dialog;
        assert!(dialog.visible, "{action:?}: still there to try again");
        let kept = format!("{:?}", dialog.action);
        assert_eq!(kept, format!("{:?}", Some(&action)));

        session.app.library.queue_loading_target = None;
        session.send(Message::TextInputDialog(D::Submit));
        assert_eq!(written(&session), 1, "{action:?}");
    }
}

/// The "already exists" note goes by the server's playlists, smart ones too,
/// not by what the Playlists view has loaded.
#[test]
fn a_taken_name_is_noted_whatever_the_playlists_view_shows() {
    let mut app = test_app();
    app.library
        .playlists
        .append_page(vec![make_playlist("old", "Gone By Now")], 1);
    app.text_input_dialog
        .open_save_playlist(&[("sp1".to_owned(), "Unrated".to_owned(), true)]);
    for (name, noted) in [("unrated ", true), ("Gone By Now", false)] {
        send(&mut app, D::ValueChanged(name.to_owned()));
        assert_eq!(app.text_input_dialog.note.is_some(), noted, "{name:?}");
    }
}

/// The Queue's rows come after a reload. A save made before it lands writes
/// the songs that are in the queue, not the rows.
#[test]
fn a_saved_queue_has_every_song_before_its_rows_are_reloaded() {
    let mut session = Session::start();
    session.queue(3, 0);
    let _ = session.app.library.queue_songs.pop();
    session.app.text_input_dialog.open_save_playlist(&[]);
    session.app.text_input_dialog.action = Some(A::OverwritePlaylistFromQueue("pl1".to_owned()));
    session.send(Message::TextInputDialog(D::Submit));

    let requests = session.asked("createPlaylist");
    let sent = requests[0].body.split('&');
    let songs: Vec<&str> = sent.filter_map(|p| p.strip_prefix("songId=")).collect();
    assert_eq!(songs, ["s0", "s1", "s2"]);
}

/// A page that fails ends the load short. It is said: from then on the queue
/// looks whole, and can be saved.
#[test]
fn a_songs_load_that_fails_says_how_many_came() {
    let mut session = Session::answering(|request| {
        (request.path == "/api/song").then(|| "not a list".to_owned())
    });
    let generation = session.app.library.start_progressive_queue_load(500);
    let last = session.follow(Message::ProgressiveQueueAppendPage {
        sort_mode: "title".to_owned(),
        sort_order: "ASC".to_owned(),
        search_query: None,
        filter: None,
        offset: 100,
        total_count: 500,
        generation,
    });
    for message in last {
        session.send(message);
    }
    assert_eq!(session.app.library.queue_loading_total(), None);
    let toast = session.app.toast.toasts.back().expect("said");
    assert_eq!(toast.level, ToastLevel::Error);
    assert!(toast.message.contains("100 of 500"), "{}", toast.message);
}
