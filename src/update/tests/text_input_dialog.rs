//! The name dialog (`handle_text_input_dialog`): what an Enter on an empty
//! field leaves behind, for every action it can carry, and what it holds on to.

use nokkvi_data::{
    credentials::SessionOwner,
    types::{radio_station::RadioStation, toast::ToastLevel},
};

use crate::{
    Message, Nokkvi,
    test_helpers::test_app,
    test_session::Session,
    views::RadiosMessage,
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
        | A::RemoveAccount(_) => false,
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
    app.text_input_dialog
        .open_add_to_playlist(&[("pl1".to_string(), "Mix".to_string())], songs.clone());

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
