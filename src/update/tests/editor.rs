//! Tests for the playlist-editor handlers.
//!
//! The editor owns its OWN in-memory track buffer (`Nokkvi.playlist_editor`),
//! fully decoupled from the live play queue. These tests assert that entering
//! edit mode no longer touches the queue, that `SongsLoaded` populates the
//! buffer and seeds a clean dirty snapshot, and that creating a new (empty)
//! playlist for edit leaves a populated queue intact.

use nokkvi_data::types::playlist_edit::PlaylistEditState;

use crate::{
    app_message::{EditorMessage, Message, SplitViewMessage},
    state::PlaylistEditorState,
    test_helpers::*,
    test_session::{Session, ready},
    views::queue::QueueContextEntry,
    widgets::drag_column::DragEvent,
};

/// Enter edit mode via the same message the UI dispatches.
fn enter_edit(app: &mut crate::Nokkvi, playlist_id: &str) {
    let _ = app.update(Message::SplitView(SplitViewMessage::EnterEditMode {
        playlist_id: playlist_id.to_string(),
        playlist_name: "Test Playlist".to_string(),
        playlist_comment: String::new(),
        playlist_public: false,
    }));
}

#[test]
fn entering_edit_mode_does_not_touch_queue() {
    // Seed a non-empty live queue, then enter edit mode. The synchronous enter
    // path must NOT mutate the queue — the async resolve task that fills the
    // editor buffer doesn't run in test_app, which is fine; we only assert the
    // queue is left byte-for-byte unchanged.
    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("q1", "Queue One", "Artist A", "Album A"),
        make_queue_song("q2", "Queue Two", "Artist B", "Album B"),
    ]
    .into();
    let before = app.queue_song_ids();

    enter_edit(&mut app, "pl_1");

    assert_eq!(
        app.queue_song_ids(),
        before,
        "entering edit mode must not mutate the live queue"
    );
    assert!(
        app.playlist_editor.is_some(),
        "entering edit mode must create an editor session"
    );
}

#[test]
fn entering_edit_mode_collapses_playlist_strip() {
    // The "Playing From" banner's hover `mouse_area` is unmounted the moment
    // edit mode swaps the queue pane out for the editor, so its `on_exit` can
    // never fire to collapse a hover-expanded strip. Edit-mode entry must reset
    // the expansion flag explicitly (a reset hook alongside
    // `clear_active_playlist`), or the banner re-mounts stale-expanded with no
    // cursor over it (e.g. on the Queue tab mid-edit).
    let mut app = test_app();
    app.queue_page.playlist_strip_expanded = true;

    enter_edit(&mut app, "pl_1");

    assert!(
        !app.queue_page.playlist_strip_expanded,
        "entering edit mode must collapse the playlist strip (its hover on_exit \
         can never fire once the banner is unmounted)"
    );
}

#[test]
fn exiting_edit_mode_collapses_playlist_strip() {
    // Symmetric to the enter edge: leaving edit mode re-mounts the queue banner.
    // A strip expansion stranded true during the session must not survive the
    // return, or the banner appears fully expanded with no cursor over it.
    let mut app = test_app();
    enter_edit(&mut app, "pl_1");
    app.queue_page.playlist_strip_expanded = true;

    let _ = app.update(Message::SplitView(SplitViewMessage::ExitEditMode));

    assert!(
        !app.queue_page.playlist_strip_expanded,
        "exiting edit mode must re-mount the queue banner collapsed"
    );
}

#[test]
fn editor_songs_loaded_populates_buffer() {
    let mut app = test_app();
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "pl_1".into(),
        "Test Playlist".into(),
        String::new(),
        false,
        Vec::new(),
    )));

    let row_a = make_queue_song("a", "Song A", "Artist", "Album");
    let row_b = make_queue_song("b", "Song B", "Artist", "Album");
    let row_c = make_queue_song("c", "Song C", "Artist", "Album");

    let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(vec![
        row_a, row_b, row_c,
    ])));

    let ids: Vec<&str> = app
        .playlist_editor
        .as_ref()
        .expect("editor session present")
        .songs
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["a", "b", "c"],
        "SongsLoaded must populate the editor buffer in order"
    );
}

#[test]
fn freshly_loaded_editor_is_not_dirty() {
    // Regression for bug 10: PlaylistEditState::new seeds an EMPTY snapshot, so
    // a freshly-loaded session is "dirty" against the loaded rows until the
    // snapshot is re-seeded on SongsLoaded.
    let mut app = test_app();
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "pl_1".into(),
        "Test Playlist".into(),
        String::new(),
        false,
        Vec::new(),
    )));

    let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(vec![
        make_queue_song("a", "Song A", "Artist", "Album"),
        make_queue_song("b", "Song B", "Artist", "Album"),
    ])));

    let editor_ids = app.editor_song_ids();
    assert_eq!(
        editor_ids.len(),
        2,
        "SongsLoaded must fill the buffer before dirty-detection is meaningful"
    );
    let is_dirty = app
        .playlist_editor
        .as_ref()
        .expect("editor session present")
        .edit
        .is_dirty(&editor_ids);
    assert!(
        !is_dirty,
        "a freshly-loaded editor must be clean (snapshot seeded from loaded rows)"
    );
}

// --- Entering the editor is a view switch ------------------------------------

/// The Playlists view with a roulette spin running on it.
fn playlists_with_a_roulette_spin() -> crate::Nokkvi {
    let mut app = home_app();
    app.current_view = crate::View::Playlists;
    app.library.playlists.set_from_vec(
        (0..4)
            .map(|i| make_playlist(&format!("p{i}"), &format!("Playlist {i}")))
            .collect(),
    );
    let _ = app.handle_roulette_message(crate::app_message::RouletteMessage::Start(
        crate::View::Playlists,
    ));
    assert!(app.roulette.is_some(), "the spin is running");
    settle(&mut app);
    app
}

#[test]
fn entering_edit_mode_cancels_a_roulette_spin() {
    // The spin's list leaves the screen; left running it would keep
    // scrolling the hidden Playlists view and play wherever it lands.
    let mut app = playlists_with_a_roulette_spin();

    enter_edit(&mut app, "p0");

    assert_eq!(app.current_view, crate::View::PlaylistEditor);
    assert!(app.roulette.is_none(), "the spin stops with its list");
}

#[test]
fn entering_create_mode_cancels_a_roulette_spin() {
    let mut app = playlists_with_a_roulette_spin();

    let _ = app.handle_enter_playlist_create_mode();
    settle(&mut app);

    assert_eq!(app.current_view, crate::View::PlaylistEditor);
    assert!(app.roulette.is_none(), "the spin stops with its list");
}

#[test]
fn entering_edit_mode_closes_an_open_menu() {
    // A menu's anchor belongs to the outgoing view's layout.
    let mut app = test_app();
    app.current_view = crate::View::Playlists;
    app.open_menu = Some(crate::app_message::OpenMenu::Hamburger);

    enter_edit(&mut app, "p0");

    assert!(app.open_menu.is_none());
}

#[test]
fn entering_edit_mode_from_settings_shows_the_editor() {
    // Some entries land after an async fetch, and Settings can open in the
    // meantime: the switch out of Settings must still reach the editor
    // rather than the view Settings was opened from.
    let mut app = test_app();
    app.current_view = crate::View::Settings;
    app.pre_settings_view = crate::View::Albums;

    enter_edit(&mut app, "p0");

    assert_eq!(app.current_view, crate::View::PlaylistEditor);
    assert_eq!(app.editor_return_view, crate::View::Settings);
}

#[test]
fn the_editing_pill_in_settings_opens_the_editor() {
    // The nav bar shows the Editing pill over Settings too; its switch is
    // explicit, unlike the Settings tab's dummy Queue target.
    let mut app = test_app();
    enter_edit(&mut app, "p0");
    app.current_view = crate::View::Settings;
    app.pre_settings_view = crate::View::Albums;

    let _ = app.handle_switch_view(crate::View::PlaylistEditor);

    assert_eq!(app.current_view, crate::View::PlaylistEditor);
}

/// New Playlist once emptied the play queue, on screen and on disk.
#[test]
fn a_new_playlist_leaves_the_play_queue_alone() {
    let mut session = Session::start();
    session.queue(3, 0);

    session.send(Message::Playlists(
        crate::views::PlaylistsMessage::NewPlaylistInEditor,
    ));

    let editor = session.app.playlist_editor.as_ref().expect("an editor");
    assert_eq!(editor.edit.playlist_id, "", "no playlist on the server yet");
    assert_eq!(session.app.queue_song_ids(), ["s0", "s1", "s2"]);
    assert_eq!(session.queued(), ["s0", "s1", "s2"]);
}

/// Seed a clean editor session with a small loaded buffer.
fn seeded_editor(app: &mut crate::Nokkvi) {
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "pl_1".into(),
        "Test Playlist".into(),
        "Original comment".into(),
        true,
        Vec::new(),
    )));
    let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(vec![
        make_queue_song("a", "Song A", "Artist", "Album"),
        make_queue_song("b", "Song B", "Artist", "Album"),
        make_queue_song("c", "Song C", "Artist", "Album"),
    ])));
}

/// Ctrl+D takes the editor's highlighted song, or its ticked ones, while the
/// editor has the keyboard; the live queue is never touched.
#[test]
fn the_remove_key_takes_songs_from_the_edited_playlist() {
    use crate::widgets::SlotListPageMessage as L;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let key = || Message::Hotkey(crate::app_message::HotkeyMessage::RemoveFromQueue);
    let app = || {
        let mut app = test_app();
        app.current_view = crate::View::PlaylistEditor;
        app.library.queue_songs = vec![make_queue_song("q", "Q", "A", "B")].into();
        seeded_editor_with(&mut app, &["a", "b", "c", "d"]);
        app
    };
    let send = |app: &mut crate::Nokkvi, message| {
        let _ = app.update(Message::Editor(EditorMessage::SlotList(message)));
    };

    let mut one = app();
    let click = L::SetOffset(2, iced::keyboard::Modifiers::empty());
    send(&mut one, click);
    let _ = one.update(key());
    assert_eq!(editor_ids(&one), ["a", "b", "d"]);
    assert_eq!(one.library.queue_songs.len(), 1, "the queue is left alone");
    assert!(one.toast.toasts.is_empty(), "no refusal");

    let mut ticks = app();
    for row in [1, 3] {
        send(&mut ticks, L::SelectionToggle(row));
    }
    let _ = ticks.update(key());
    assert_eq!(editor_ids(&ticks), ["a", "c"]);

    // The search's rows, not the buffer's.
    let mut search = app();
    send(&mut search, L::SearchQueryChanged("Song c".into()));
    let _ = search.update(key());
    assert_eq!(editor_ids(&search), ["a", "b", "d"]);

    // The library pane beside it has the keyboard: nothing goes.
    let mut browsing = app();
    browsing.browsing_panel = Some(crate::views::BrowsingPanel::new());
    browsing.pane_focus = crate::state::PaneFocus::Browser;
    assert!(browsing.focused_browsing_tab().is_some());
    let _ = browsing.update(key());
    assert_eq!(editor_ids(&browsing), ["a", "b", "c", "d"]);
    assert_eq!(
        browsing.toast.toasts.len(),
        1,
        "it says where the key works"
    );

    // A rules playlist shows a preview: its songs are not the editor's to take.
    let mut rules = app();
    let edit = rules.playlist_editor.take().expect("an editor").edit;
    let session = crate::state::RulesSessionUi::open(
        nokkvi_data::types::rules_session::RulesTarget::Create,
        nokkvi_data::types::smart_criteria::SmartRules::new_empty(),
        nokkvi_data::types::smart_criteria::ServerCaps::default(),
    );
    rules.playlist_editor = Some(PlaylistEditorState::new_rules(edit, session));
    let _ = rules.update(key());
    let said = rules
        .toast
        .toasts
        .back()
        .map(|toast| toast.message.as_str());
    assert_eq!(said, Some("This playlist's songs come from its rules"));
}

/// A second Ctrl+D takes the neighbour that moved up, never the first row in
/// view: in the middle, at the end, under a search and for ticked songs.
#[test]
fn a_second_remove_press_takes_the_next_editor_song() {
    use iced::keyboard::Modifiers;

    use crate::widgets::SlotListPageMessage as L;
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    let ids: Vec<String> = (10..40).map(|n| n.to_string()).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let run = |before: Vec<L>| {
        let mut app = test_app();
        app.current_view = crate::View::PlaylistEditor;
        seeded_editor_with(&mut app, &ids);
        for message in before {
            let _ = app.update(Message::Editor(EditorMessage::SlotList(message)));
        }
        for _ in 0..2 {
            let key = crate::app_message::HotkeyMessage::RemoveFromQueue;
            let _ = app.update(Message::Hotkey(key));
        }
        let left = editor_ids(&app);
        let gone = ids.iter().filter(|id| !left.iter().any(|l| l == *id));
        gone.copied().collect::<Vec<_>>()
    };
    let click = |row| L::SetOffset(row, Modifiers::empty());
    let tick = |row| L::SetOffset(row, Modifiers::CTRL);
    assert_eq!(run(vec![click(3)]), ["13", "14"]);
    assert_eq!(run(vec![click(29)]), ["38", "39"], "at the end");
    // Shows 15, 25 and 35.
    let search = L::SearchQueryChanged("5".into());
    assert_eq!(run(vec![search, click(1)]), ["25", "35"], "search");
    let ticked = vec![click(2), tick(4), tick(6)];
    assert_eq!(run(ticked), ["12", "13", "14", "16"], "ticked");
    let boxes = vec![L::SelectionToggle(5), L::SelectionToggle(3)];
    assert_eq!(run(boxes), ["13", "14", "15"], "boxes");
}

#[test]
fn editor_name_changed_marks_name_dirty() {
    let mut app = test_app();
    seeded_editor(&mut app);

    let _ = app.update(Message::Editor(EditorMessage::NameChanged(
        "Renamed Playlist".into(),
    )));

    let edit = &app
        .playlist_editor
        .as_ref()
        .expect("editor session present")
        .edit;
    assert_eq!(edit.playlist_name, "Renamed Playlist");
    assert!(
        edit.is_name_dirty(),
        "changing the name must flip the name-dirty flag"
    );
}

#[test]
fn editor_comment_changed_marks_comment_dirty() {
    let mut app = test_app();
    seeded_editor(&mut app);

    let _ = app.update(Message::Editor(EditorMessage::CommentChanged(
        "Updated comment".into(),
    )));

    let edit = &app
        .playlist_editor
        .as_ref()
        .expect("editor session present")
        .edit;
    assert_eq!(edit.playlist_comment, "Updated comment");
    assert!(
        edit.is_comment_dirty(),
        "changing the comment must flip the comment-dirty flag"
    );
}

#[test]
fn comment_only_edit_leaves_name_and_public_clean() {
    // N21: a comment-only edit must NOT mark name or public dirty — proving the
    // save path will omit them from the wire (so it cannot re-write the name or
    // silently revert a concurrent visibility change). Observable PlaylistEditState.
    let mut app = test_app();
    seeded_editor(&mut app);

    let _ = app.update(Message::Editor(EditorMessage::CommentChanged(
        "Updated comment".into(),
    )));

    let edit = &app
        .playlist_editor
        .as_ref()
        .expect("editor session present")
        .edit;
    assert!(
        edit.is_comment_dirty(),
        "the comment edit must dirty the comment"
    );
    assert!(
        !edit.is_name_dirty(),
        "a comment-only edit must leave the name clean (save omits it)"
    );
    assert!(
        !edit.is_public_dirty(),
        "a comment-only edit must leave public clean (save omits it — no silent revert)"
    );
}

#[test]
fn editor_public_toggled_marks_public_dirty() {
    let mut app = test_app();
    seeded_editor(&mut app);
    // Seeded session starts public = true.

    let _ = app.update(Message::Editor(EditorMessage::PublicToggled(false)));

    let edit = &app
        .playlist_editor
        .as_ref()
        .expect("editor session present")
        .edit;
    assert!(!edit.playlist_public);
    assert!(
        edit.is_public_dirty(),
        "toggling public must flip the public-dirty flag"
    );
}

#[test]
fn editor_slot_selection_toggle_updates_selection() {
    use crate::widgets::SlotListPageMessage;

    let mut app = test_app();
    seeded_editor(&mut app);

    let _ = app.update(Message::Editor(EditorMessage::SlotList(
        SlotListPageMessage::SelectionToggle(1),
    )));

    let editor = app
        .playlist_editor
        .as_ref()
        .expect("editor session present");
    assert!(
        editor.common.slot_list.selected_indices.contains(&1),
        "selection toggle must add the index to the editor's own slot-list selection"
    );
}

// --- N22: editor load-state lifecycle gate -------------------------------

#[test]
fn fresh_editor_session_starts_loading() {
    // Entering edit mode constructs the editor BEFORE the async resolve
    // returns. In test_app the resolve never runs, so the session must stay
    // Loading — distinguishing an in-flight resolve from a genuinely-empty
    // playlist.
    use crate::state::EditorLoadState;

    let mut app = test_app();
    enter_edit(&mut app, "pl_1");

    assert_eq!(
        app.playlist_editor
            .as_ref()
            .expect("editor session present")
            .load_state,
        EditorLoadState::Loading,
        "a freshly-entered editor must start in the Loading state"
    );
}

#[test]
fn editor_songs_loaded_marks_loaded() {
    use crate::state::EditorLoadState;

    let mut app = test_app();
    enter_edit(&mut app, "pl_1");

    let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(vec![
        make_queue_song("a", "Song A", "Artist", "Album"),
    ])));

    assert_eq!(
        app.playlist_editor
            .as_ref()
            .expect("editor session present")
            .load_state,
        EditorLoadState::Loaded,
        "a successful resolve must mark the session Loaded"
    );
}

#[test]
fn editor_songs_load_failed_marks_failed() {
    use crate::state::EditorLoadState;

    let mut app = test_app();
    enter_edit(&mut app, "pl_1");

    let _ = app.update(Message::Editor(EditorMessage::SongsLoadFailed));

    assert_eq!(
        app.playlist_editor
            .as_ref()
            .expect("editor session present")
            .load_state,
        EditorLoadState::Failed,
        "a failed resolve must mark the session Failed (editor stays mounted)"
    );
    // The session is NOT auto-aborted — the editor remains for reload/discard.
    assert!(
        app.playlist_editor.is_some(),
        "a failed resolve must keep the editor mounted (no auto-abort)"
    );
}

/// The rows of a playlist that is still loading, or that failed to load, are
/// not the playlist: a Save then sends nothing, not even a new name.
#[test]
fn save_blocked_until_loaded() {
    use nokkvi_data::types::toast::ToastLevel;

    for (failed, why) in [
        (false, "Playlist hasn't finished loading"),
        (true, "Playlist failed to load — reload before saving"),
    ] {
        let mut session = Session::start();
        enter_edit(&mut session.app, "pl_1");
        if failed {
            session.send(Message::Editor(EditorMessage::SongsLoadFailed));
        }
        session.send(Message::Editor(EditorMessage::NameChanged("New".into())));

        session.send(Message::SplitView(SplitViewMessage::SavePlaylistEdits));

        assert_eq!(playlist_writes(&session), [""; 0], "{why}");
        assert!(session.app.playlist_editor.is_some(), "the editor stays");
        let toast = last_toast_text(&session.app);
        assert_eq!(toast, Some((ToastLevel::Warning, why.to_owned())));
    }
}

/// Rows added to, or taken from, a playlist that is not there yet would be
/// all that a later Save keeps of it.
#[test]
fn a_playlist_that_is_not_loaded_takes_no_track_edits() {
    use crate::state::EditorLoadState;

    let drag = |event| Message::Editor(EditorMessage::DragReorder(event));
    let edits = [
        vec![Message::Editor(EditorMessage::RemoveAt(1))],
        vec![Message::Editor(EditorMessage::SongsInserted {
            rows: vec![make_queue_song("x", "Song X", "Artist", "Album")],
            at: 1,
        })],
        vec![
            drag(DragEvent::Picked { index: 0 }),
            drag(DragEvent::Dropped {
                index: 0,
                target_index: 2,
            }),
        ],
    ];
    for state in [
        EditorLoadState::Loading,
        EditorLoadState::Failed,
        EditorLoadState::Loaded,
    ] {
        for edit in &edits {
            let mut app = test_app();
            seeded_editor(&mut app);
            app.playlist_editor.as_mut().expect("an editor").load_state = state;
            for message in edit {
                let _ = app.update(message.clone());
            }
            let changed = editor_ids(&app) != ["a", "b", "c"];
            assert_eq!(
                changed,
                state == EditorLoadState::Loaded,
                "{state:?} {edit:?}"
            );
        }
    }
}

/// Setting a playlist's tracks replaces all of them, so a Save sends them only
/// when they changed. What went out for each field is that field.
#[test]
fn save_sends_only_what_changed() {
    let mut session = editor_on_the_server("T0");
    save(&mut session);
    assert_eq!(playlist_writes(&session), [""; 0], "nothing changed");

    for change in [
        EditorMessage::NameChanged("New name".into()),
        EditorMessage::CommentChanged("New comment".into()),
        EditorMessage::PublicToggled(false),
    ] {
        session.send(Message::Editor(change));
    }
    save(&mut session);
    assert_eq!(playlist_writes(&session), ["PUT /api/playlist/pl_1"]);
    let requests = session.server.requests();
    let put = requests.iter().find(|r| r.method == "PUT").expect("a PUT");
    assert_eq!(put.json()["name"], "New name");
    assert_eq!(put.json()["comment"], "New comment");
    assert_eq!(put.json()["public"], false);
}

/// A Save sends every song of the playlist, in the order on screen.
#[test]
fn save_sends_the_songs_in_their_new_order() {
    let mut session = editor_on_the_server("T0");
    move_first_song_down(&mut session);

    let sent = save(&mut session);

    assert_eq!(playlist_writes(&session), ["createPlaylist"]);
    let request = &session.asked("createPlaylist")[0];
    assert_eq!(request.param("playlistId").as_deref(), Some("pl_1"));
    let form = format!("{}&{}", request.query, request.body);
    let songs: Vec<_> = form
        .split('&')
        .filter_map(|pair| pair.strip_prefix("songId="))
        .collect();
    assert_eq!(songs, ["b", "a", "c"]);
    assert!(
        sent.iter().any(|m| matches!(
            m,
            Message::SplitView(SplitViewMessage::PlaylistEditsSaved(token)) if token == "T0"
        )),
        "{sent:?}"
    );
}

/// The playlist was changed somewhere else since the editor opened (its
/// `updatedAt` moved on): replacing its tracks would undo that change.
#[test]
fn save_leaves_a_playlist_changed_elsewhere_alone() {
    let mut session = editor_on_the_server("T1");
    move_first_song_down(&mut session);

    let sent = save(&mut session);

    assert_eq!(playlist_writes(&session), [""; 0]);
    let told = format!("{sent:?}");
    assert!(told.contains("Playlist changed on the server"), "{told}");
}

/// [`seeded_editor`]'s playlist, opened when its `updatedAt` was `T0`; the
/// server says `updated_at` now.
fn editor_on_the_server(updated_at: &'static str) -> Session {
    let mut session = Session::answering(move |request| {
        (request.method == "GET" && request.path == "/api/playlist/pl_1").then(|| {
            serde_json::json!({
                "id": "pl_1",
                "name": "Test Playlist",
                "comment": "Original comment",
                "public": true,
                "updatedAt": updated_at,
            })
            .to_string()
        })
    });
    seeded_editor(&mut session.app);
    let editor = session.app.playlist_editor.as_mut().expect("an editor");
    editor.edit.set_loaded_updated_at("T0".into());
    session
}

fn move_first_song_down(session: &mut Session) {
    for event in [
        DragEvent::Picked { index: 0 },
        DragEvent::Dropped {
            index: 0,
            target_index: 2,
        },
    ] {
        session.send(Message::Editor(EditorMessage::DragReorder(event)));
    }
    assert_eq!(editor_ids(&session.app), ["b", "a", "c"]);
}

fn save(session: &mut Session) -> Vec<Message> {
    session.send(Message::SplitView(SplitViewMessage::SavePlaylistEdits))
}

/// What the server was asked to change about playlists, in order.
fn playlist_writes(session: &Session) -> Vec<String> {
    let requests = session.server.requests().into_iter();
    let writes = requests.filter_map(|request| match request.path.strip_prefix("/rest/") {
        Some(call) => call.ends_with("ePlaylist").then(|| call.to_owned()),
        None => (request.method != "GET").then(|| format!("{} {}", request.method, request.path)),
    });
    writes.collect()
}

// --- Phase 4: buffer mutations (reorder / remove) ------------------------

/// Read the editor buffer's song IDs in order.
fn editor_ids(app: &crate::Nokkvi) -> Vec<String> {
    app.playlist_editor
        .as_ref()
        .expect("editor session present")
        .songs
        .iter()
        .map(|s| s.id.clone())
        .collect()
}

#[test]
fn editor_drag_reorder_moves_row() {
    // [a,b,c] — drag row 0 (a) so it lands after b (drop target index 2).
    // Insert-before semantics: dropping at target 2 with from < to lands the
    // dragged row at index 1, yielding [b,a,c]. Small buffers top-pack, so
    // slot index == item index (slot_count > 3).
    let mut app = test_app();
    seeded_editor(&mut app);

    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Picked { index: 0 },
    )));
    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Dropped {
            index: 0,
            target_index: 2,
        },
    )));

    assert_eq!(
        editor_ids(&app),
        vec!["b", "a", "c"],
        "drag-reorder must move the dragged row to its new buffer position"
    );
}

/// Shift+Up/Down moves the ticked rows together, and they stay ticked.
#[test]
fn editor_move_takes_the_ticked_rows_together() {
    let mut app = test_app();
    seeded_editor(&mut app);
    app.current_view = crate::View::PlaylistEditor;
    for row in [1, 2] {
        let toggle = crate::widgets::SlotListPageMessage::SelectionToggle(row);
        let _ = app.update(Message::Editor(EditorMessage::SlotList(toggle)));
    }
    let _ = app.handle_move_track(true);
    assert_eq!(editor_ids(&app), vec!["b", "c", "a"]);
    let editor = app.playlist_editor.as_ref().expect("an editor");
    assert_eq!(editor.common.activation_batch(), Some(vec![0, 1]));
}

/// A row dragged outside the selection becomes the selection: a tick left
/// behind would name another song after the drop.
#[test]
fn editor_drag_outside_the_ticks_lets_them_go() {
    let mut app = test_app();
    seeded_editor(&mut app);
    let toggle = crate::widgets::SlotListPageMessage::SelectionToggle(0);
    let _ = app.update(Message::Editor(EditorMessage::SlotList(toggle)));
    let ticks = |app: &crate::Nokkvi| {
        let editor = app.playlist_editor.as_ref().expect("an editor");
        editor.common.activation_batch()
    };
    assert_eq!(ticks(&app), Some(vec![0]));

    for event in [
        DragEvent::Picked { index: 2 },
        DragEvent::Dropped {
            index: 2,
            target_index: 0,
        },
    ] {
        let _ = app.update(Message::Editor(EditorMessage::DragReorder(event)));
    }
    assert_eq!(editor_ids(&app), vec!["c", "a", "b"]);
    assert_eq!(ticks(&app), None);
}

#[test]
fn editor_drop_moves_pick_time_row_after_midwait_viewport_shift() {
    // Every update recounts the slots from the live nav layout and row height.
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    // Regression: the editor drop must move the row grabbed at PICK time, not
    // whatever the frozen pick slot re-resolves to after a mid-drag viewport
    // shift (reachable today via a mid-drag wheel scroll). Mirror of the queue's
    // `drag_reorder_moves_pick_time_row_after_midwait_viewport_shift`.
    let mut app = test_app();
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "pl_1".into(),
        "Test Playlist".into(),
        "Original comment".into(),
        true,
        Vec::new(),
    )));
    let rows: Vec<_> = (0..20)
        .map(|i| make_queue_song(&format!("s{i}"), &format!("T{i}"), "Artist", "Album"))
        .collect();
    let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(rows)));

    {
        let editor = app.playlist_editor.as_mut().unwrap();
        // Pin a deterministic 9-slot window (center 4) so the math is fixed.
        editor.common.slot_list.slot_count = 9;
        editor.common.slot_list.set_offset(5, 20);
    }

    // At offset 5 (effective_center 4): slot 3 → item 4.
    let pick_id = app.playlist_editor.as_ref().unwrap().songs[4].id.clone();

    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Picked { index: 3 },
    )));

    // Mid-drag the viewport shifts (auto-follow re-center / wheel scroll). The
    // pick's update recounted the slots, so the window is pinned again.
    let editor = app.playlist_editor.as_mut().unwrap();
    editor.common.slot_list.slot_count = 9;
    editor.common.slot_list.set_offset(11, 20);

    // Release over slot 7. At offset 11: slot 7 → item 14 (destination follows
    // the live cursor). The frozen pick slot 3 would map to item 10 — the bug.
    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Dropped {
            index: 3,
            target_index: 7,
        },
    )));

    let songs = &app.playlist_editor.as_ref().unwrap().songs;
    assert_eq!(
        songs.iter().position(|s| s.id == pick_id),
        Some(13),
        "the row grabbed at pick time (item 4) must be the one that moved to 13, \
         not whatever the frozen pick slot 3 resolves to after the viewport shifted"
    );
}

#[test]
fn editor_remove_at_deletes_row() {
    // RemoveAt(1) on [a,b,c] → [a,c].
    let mut app = test_app();
    seeded_editor(&mut app);

    let _ = app.update(Message::Editor(EditorMessage::RemoveAt(1)));

    assert_eq!(
        editor_ids(&app),
        vec!["a", "c"],
        "RemoveAt must delete the single targeted row"
    );
}

#[test]
fn editor_context_menu_remove_deletes_selection() {
    // Multi-select aware (mirrors the queue's RemoveFromQueue): select rows 0
    // and 2, then trigger the editor remove path on one of them. Both removed.
    use crate::widgets::SlotListPageMessage;

    let mut app = test_app();
    seeded_editor(&mut app);

    let _ = app.update(Message::Editor(EditorMessage::SlotList(
        SlotListPageMessage::SelectionToggle(0),
    )));
    let _ = app.update(Message::Editor(EditorMessage::SlotList(
        SlotListPageMessage::SelectionToggle(2),
    )));

    // RemoveAt on a row that IS part of the selection removes the whole
    // selection (evaluate_context_menu semantics, like the queue).
    let _ = app.update(Message::Editor(EditorMessage::RemoveAt(2)));

    assert_eq!(
        editor_ids(&app),
        vec!["b"],
        "removing a selected row must remove the whole multi-selection"
    );
    // Selection is cleared after the batch remove (mirrors the queue).
    assert!(
        app.playlist_editor
            .as_ref()
            .unwrap()
            .common
            .slot_list
            .selected_indices
            .is_empty(),
        "selection must be cleared after a batch remove"
    );
}

#[test]
fn editor_context_menu_action_remove_deletes_row() {
    // The context-menu "Remove from Playlist" entry also routes through the
    // ContextMenuAction(idx, RemoveFromQueue) path; assert it removes the row.
    let mut app = test_app();
    seeded_editor(&mut app);

    let _ = app.update(Message::Editor(EditorMessage::ContextMenuAction(
        0,
        QueueContextEntry::RemoveFromQueue,
    )));

    assert_eq!(
        editor_ids(&app),
        vec!["b", "c"],
        "ContextMenuAction(RemoveFromQueue) must delete the targeted row"
    );
}

#[test]
fn editor_reorder_under_active_search_is_guarded() {
    // Invariant #1: with a search query active, slot indices are relative to a
    // filtered view, so a raw-index reorder could move the wrong row. Mirror
    // the queue's guard (views/queue/update.rs:119) — reorder is a no-op while
    // a search query is active; the buffer is left uncorrupted.
    let mut app = test_app();
    seeded_editor(&mut app);

    // Pick a row while clean so a source is actually captured — otherwise the
    // guard is untested (a bare Dropped no-ops via the `None` arm regardless).
    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Picked { index: 0 },
    )));
    assert!(
        app.playlist_editor.as_ref().unwrap().drag_source.is_some(),
        "a clean pick must capture a source before the guard clears it"
    );

    if let Some(editor) = app.playlist_editor.as_mut() {
        editor.common.search_query = "song".to_string();
    }
    let before = editor_ids(&app);

    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Dropped {
            index: 0,
            target_index: 2,
        },
    )));

    assert_eq!(
        editor_ids(&app),
        before,
        "reorder must be a no-op (guarded) while a search query is active"
    );
    assert!(
        app.playlist_editor.as_ref().unwrap().drag_source.is_none(),
        "the search-active guard must clear the captured source so a later \
         search-cleared drop cannot replay it"
    );
}

#[test]
fn editor_batch_drag_moves_whole_selection() {
    // Every update recounts the slots from the live nav layout and row height.
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    // Batch drag: two rows selected, pick one of them, drop before a later row.
    // The whole selection moves as a contiguous block and stays ticked there.
    // Covers the new batch capture (Picked) + reorder (Dropped) path.
    use crate::widgets::SlotListPageMessage;

    let mut app = test_app();
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "pl_1".into(),
        "Test Playlist".into(),
        "Original comment".into(),
        true,
        Vec::new(),
    )));
    let rows: Vec<_> = (0..6)
        .map(|i| make_queue_song(&format!("s{i}"), &format!("T{i}"), "Artist", "Album"))
        .collect();
    let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(rows)));
    // Top-pack the window so slot index == item index for a deterministic map.
    app.playlist_editor
        .as_mut()
        .unwrap()
        .common
        .slot_list
        .slot_count = 9;

    // Select items 0 and 1.
    let _ = app.update(Message::Editor(EditorMessage::SlotList(
        SlotListPageMessage::SelectionToggle(0),
    )));
    let _ = app.update(Message::Editor(EditorMessage::SlotList(
        SlotListPageMessage::SelectionToggle(1),
    )));

    // Pick a selected row (→ batch), drop before item 4.
    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Picked { index: 0 },
    )));
    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Dropped {
            index: 0,
            target_index: 4,
        },
    )));

    // [s0,s1,s2,s3,s4,s5] moving {s0,s1} before item 4 → [s2,s3,s0,s1,s4,s5].
    assert_eq!(
        editor_ids(&app),
        vec!["s2", "s3", "s0", "s1", "s4", "s5"],
        "batch drag must move the whole selection as a contiguous block before the target"
    );
    let common = &app.playlist_editor.as_ref().unwrap().common;
    assert_eq!(common.activation_batch(), Some(vec![2, 3]));
    assert_eq!(common.get_center_item_index(6), Some(2), "on the first");
}

#[test]
fn editor_dragged_stores_live_state_when_pick_active() {
    // A DragEvent::Dragged during an accepted drag records the live cursor,
    // edge band, and drop-target slot (drives the ghost + auto-scroll).
    use crate::widgets::drag_column::EdgeZone;

    let mut app = test_app();
    seeded_editor(&mut app);

    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Picked { index: 0 },
    )));
    assert!(
        app.playlist_editor.as_ref().unwrap().drag_source.is_some(),
        "pick must capture a source before Dragged is meaningful"
    );

    let p = iced::Point::new(50.0, 99.0);
    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Dragged {
            cursor: p,
            edge: EdgeZone::Top,
            target_slot: 1,
        },
    )));

    let editor = app.playlist_editor.as_ref().unwrap();
    assert_eq!(editor.drag_cursor, Some(p));
    assert_eq!(editor.drag_edge, EdgeZone::Top);
    assert_eq!(editor.drag_target_slot, Some(1));
    assert!(
        editor.drag_source.is_some(),
        "Dragged must NOT clear the captured source"
    );
}

#[test]
fn editor_within_list_drag_ghost_identity_constant_across_offset_shift() {
    // Every update recounts the slots from the live nav layout and row height.
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    // Editor parity for the ghost-identity contract: the floating ghost resolves
    // the grabbed row by entry_id, so it stays pinned to the same track across a
    // mid-drag viewport shift (no cycling) — mirrors the queue's test.
    use crate::widgets::drag_column::DragEvent;

    let mut app = test_app();
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "pl_1".into(),
        "Test Playlist".into(),
        "Original comment".into(),
        true,
        Vec::new(),
    )));
    let rows: Vec<_> = (0..20)
        .map(|i| make_queue_song(&format!("s{i}"), &format!("T{i}"), "Artist", "Album"))
        .collect();
    let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(rows)));
    {
        let editor = app.playlist_editor.as_mut().unwrap();
        editor.common.slot_list.slot_count = 9;
        editor.common.slot_list.set_offset(5, 20);
    }

    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Picked { index: 3 },
    )));

    // At offset 5 (effective_center 4): slot 3 → item 4 (id "s4").
    let ghost_before = app
        .active_within_list_drag()
        .and_then(|d| d.ghost_song().map(|s| s.id.clone()));
    assert_eq!(ghost_before.as_deref(), Some("s4"));

    app.playlist_editor
        .as_mut()
        .unwrap()
        .common
        .slot_list
        .set_offset(11, 20);

    let ghost_after = app
        .active_within_list_drag()
        .and_then(|d| d.ghost_song().map(|s| s.id.clone()));
    assert_eq!(
        ghost_after, ghost_before,
        "editor ghost must stay pinned to the grabbed track across a viewport shift"
    );
}

#[test]
fn tick_edge_bottom_autoscrolls_editor_viewport() {
    // Every update recounts the slots from the live nav layout and row height.
    let _sizes = crate::theme::THEME_MODE_LOCK.lock();
    // Editor-surface parity for edge auto-scroll (the editor branch of
    // tick_within_list_autoscroll is structurally parallel to the queue's and
    // must not drift).
    use crate::{app_message::PlaybackMessage, widgets::drag_column::EdgeZone};

    let mut app = test_app();
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "pl_1".into(),
        "Test Playlist".into(),
        "Original comment".into(),
        true,
        Vec::new(),
    )));
    let rows: Vec<_> = (0..20)
        .map(|i| make_queue_song(&format!("s{i}"), &format!("T{i}"), "Artist", "Album"))
        .collect();
    let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(rows)));
    {
        let editor = app.playlist_editor.as_mut().unwrap();
        editor.common.slot_list.slot_count = 9;
        editor.common.slot_list.set_offset(5, 20);
    }

    // Accept a pick, then hold the cursor at the bottom edge.
    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Picked { index: 3 },
    )));
    app.playlist_editor.as_mut().unwrap().drag_edge = EdgeZone::Bottom;

    // First tick is absorbed by the pick's focus-marker snap; steady-state
    // advance shows from the second tick.
    let _ = app.update(Message::Playback(PlaybackMessage::Tick));
    let v1 = app
        .playlist_editor
        .as_ref()
        .unwrap()
        .common
        .slot_list
        .viewport_offset;
    let _ = app.update(Message::Playback(PlaybackMessage::Tick));
    let v2 = app
        .playlist_editor
        .as_ref()
        .unwrap()
        .common
        .slot_list
        .viewport_offset;

    assert!(
        v2 > v1,
        "editor: holding the bottom edge must advance the viewport each tick (v1={v1}, v2={v2})"
    );
}

/// Editor twin of the queue's `tick_edge_autoscroll_prefetches_queue_artwork_for_scrolled_rows`:
/// the editor's drag motion dispatches nothing, so rows scrolled in by an
/// edge-hold get their thumbnails from the tick. With a real shell and
/// uncached rows that carry an artwork URL, a tick that moved the viewport
/// returns fetch tasks; a tick that left it in place returns none.
#[tokio::test]
async fn tick_edge_autoscroll_prefetches_editor_artwork_for_scrolled_rows() {
    use super::library::test_app_with_shell;
    use crate::widgets::drag_column::EdgeZone;

    const N: usize = 200;
    let (mut app, db_path) = test_app_with_shell().await;
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "pl_1".into(),
        "Test Playlist".into(),
        "Original comment".into(),
        true,
        Vec::new(),
    )));
    let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(
        make_queue_songs_with_art(N),
    )));
    {
        let editor = app.playlist_editor.as_mut().unwrap();
        editor.common.slot_list.slot_count = 9;
        editor.common.slot_list.set_offset(5, N);
    }
    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Picked { index: 3 },
    )));
    assert!(app.playlist_editor.as_ref().unwrap().drag_source.is_some());
    app.playlist_editor.as_mut().unwrap().drag_edge = EdgeZone::Bottom;

    let offset = |app: &crate::Nokkvi| {
        app.playlist_editor
            .as_ref()
            .unwrap()
            .common
            .slot_list
            .viewport_offset
    };

    // The pick's focus-marker snap can absorb the first tick, so tick until
    // the viewport moves. A tick that leaves it in place dispatches nothing.
    let mut moved = false;
    for _ in 0..3 {
        let before = offset(&app);
        let task = app.tick_within_list_autoscroll();
        if offset(&app) == before {
            assert_eq!(task.units(), 0, "an unmoved tick must not dispatch artwork");
        } else {
            assert!(
                task.units() >= 1,
                "a tick that scrolled rows in must dispatch their artwork"
            );
            moved = true;
            break;
        }
    }
    assert!(moved, "holding the bottom edge must advance the viewport");

    // Cursor back in the middle: no scroll, nothing dispatched.
    app.playlist_editor.as_mut().unwrap().drag_edge = EdgeZone::None;
    let before = offset(&app);
    let task = app.tick_within_list_autoscroll();
    assert_eq!(offset(&app), before);
    assert_eq!(task.units(), 0, "edge None must not dispatch artwork");

    // Already at the end: the clamp leaves the offset in place.
    {
        let editor = app.playlist_editor.as_mut().unwrap();
        editor.common.slot_list.set_offset(N - 1, N);
        editor.drag_edge = EdgeZone::Bottom;
    }
    let task = app.tick_within_list_autoscroll();
    assert_eq!(offset(&app), N - 1);
    assert_eq!(
        task.units(),
        0,
        "a clamped tick at the end must not dispatch"
    );

    let _ = std::fs::remove_file(db_path);
}

#[test]
fn editor_remove_under_active_search_maps_filtered_index() {
    // With a search active that filters the buffer down, RemoveAt receives an
    // index into the FILTERED view. It must map through the filtered view to
    // the correct full-buffer row — never delete by raw index. Buffer is
    // [a,b,c]; a search matching only "b" leaves the filtered view as [b], so
    // RemoveAt(0) must delete "b" (not "a").
    let mut app = test_app();
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "pl_1".into(),
        "Test Playlist".into(),
        String::new(),
        false,
        Vec::new(),
    )));
    let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(vec![
        make_queue_song("a", "Alpha", "Artist", "Album"),
        make_queue_song("b", "Bravo", "Artist", "Album"),
        make_queue_song("c", "Charlie", "Artist", "Album"),
    ])));

    if let Some(editor) = app.playlist_editor.as_mut() {
        editor.common.search_query = "bravo".to_string();
    }

    let _ = app.update(Message::Editor(EditorMessage::RemoveAt(0)));

    assert_eq!(
        editor_ids(&app),
        vec!["a", "c"],
        "RemoveAt under active search must map the filtered index to the right full-buffer row"
    );
}

// --- Phase 5: cross-pane drop targets the editor buffer ------------------

#[test]
fn drop_browser_song_inserts_into_editor_at_index() {
    // A completed browser→editor drop resolves to `SongsInserted { rows, at }`.
    // Buffer [a,b,c]; dropping a new row at slot 1 yields [a,NEW,b,c].
    let mut app = test_app();
    seeded_editor(&mut app);

    let _ = app.update(Message::Editor(EditorMessage::SongsInserted {
        rows: vec![make_queue_song("x", "Song X", "Artist", "Album")],
        at: 1,
    }));

    assert_eq!(
        editor_ids(&app),
        vec!["a", "x", "b", "c"],
        "a browser drop must splice the resolved row into the editor buffer at the drop slot"
    );

    // Fresh, unique entry_id: must not collide with any existing buffer row.
    let editor = app.playlist_editor.as_ref().expect("editor present");
    let inserted = editor
        .songs
        .iter()
        .find(|s| s.id == "x")
        .expect("inserted row present");
    let others: Vec<u64> = editor
        .songs
        .iter()
        .filter(|s| s.id != "x")
        .map(|s| s.entry_id)
        .collect();
    assert!(
        !others.contains(&inserted.entry_id),
        "inserted row must get a fresh entry_id that does not collide with existing rows"
    );
}

#[test]
fn drop_into_editor_does_not_modify_queue() {
    // Editing must keep the live queue byte-for-byte unchanged: a browser drop
    // splices into the editor buffer, never the queue.
    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("q1", "Queue One", "Artist A", "Album A"),
        make_queue_song("q2", "Queue Two", "Artist B", "Album B"),
    ]
    .into();
    let before = app.queue_song_ids();
    seeded_editor(&mut app);

    let _ = app.update(Message::Editor(EditorMessage::SongsInserted {
        rows: vec![make_queue_song("x", "Song X", "Artist", "Album")],
        at: 0,
    }));

    assert_eq!(
        app.queue_song_ids(),
        before,
        "a drop into the editor buffer must not mutate the live queue"
    );
}

#[test]
fn drop_appends_when_index_beyond_buffer() {
    // A drop slot past the buffer length clamps to the end (append) — the
    // editor-aware staleness gate / insert never panics on an out-of-range
    // index. Buffer [a,b,c]; dropping at slot 99 → appended at the tail.
    let mut app = test_app();
    seeded_editor(&mut app);

    let _ = app.update(Message::Editor(EditorMessage::SongsInserted {
        rows: vec![make_queue_song("x", "Song X", "Artist", "Album")],
        at: 99,
    }));

    assert_eq!(
        editor_ids(&app),
        vec!["a", "b", "c", "x"],
        "an out-of-range drop index must clamp to the buffer end (append)"
    );
}

#[test]
fn drop_staleness_gate_uses_editor_len() {
    // `compute_editor_drop_slot` is the editor-mode sibling of
    // `compute_queue_drop_slot`: it reads the EDITOR pane's hovered slot and
    // rejects payloads whose baked `items_len` no longer matches the EDITOR
    // buffer length — NOT the queue length. Construct queue_len != editor_len
    // so the test distinguishes which length the gate uses.
    use crate::widgets::HoveredSlot;

    let mut app = test_app();
    // Queue length 5 (deliberately different from the editor buffer).
    app.library.queue_songs = vec![
        make_queue_song("q1", "Q1", "ar", "Al"),
        make_queue_song("q2", "Q2", "ar", "Al"),
        make_queue_song("q3", "Q3", "ar", "Al"),
        make_queue_song("q4", "Q4", "ar", "Al"),
        make_queue_song("q5", "Q5", "ar", "Al"),
    ]
    .into();
    seeded_editor(&mut app); // editor buffer len == 3

    // Hover payload baked against the editor's length (3) at item 1 → valid.
    if let Some(editor) = app.playlist_editor.as_mut() {
        editor.common.slot_list.hovered_slot = Some(HoveredSlot::Item {
            slot_index: 1,
            item_index: 1,
            items_len: 3,
        });
    }
    assert_eq!(
        app.compute_editor_drop_slot(),
        Some(1),
        "a hover baked against the editor buffer length must resolve to its item index"
    );

    // Now bake against the QUEUE length (5). The editor gate must REJECT it as
    // stale, even though 5 matches the live queue length.
    if let Some(editor) = app.playlist_editor.as_mut() {
        editor.common.slot_list.hovered_slot = Some(HoveredSlot::Item {
            slot_index: 1,
            item_index: 1,
            items_len: 5,
        });
    }
    assert_eq!(
        app.compute_editor_drop_slot(),
        None,
        "the editor staleness gate must compare against the editor buffer length, not the queue"
    );
}

#[test]
fn drop_into_editor_makes_session_dirty() {
    // An insert changes membership, so the session dirties automatically
    // (dirty is computed from the buffer ids at render time).
    let mut app = test_app();
    seeded_editor(&mut app);
    assert!(
        !app.playlist_editor
            .as_ref()
            .unwrap()
            .edit
            .is_dirty(&app.editor_song_ids()),
        "freshly-loaded editor must be clean before the drop"
    );

    let _ = app.update(Message::Editor(EditorMessage::SongsInserted {
        rows: vec![make_queue_song("x", "Song X", "Artist", "Album")],
        at: 1,
    }));

    assert!(
        app.playlist_editor
            .as_ref()
            .unwrap()
            .edit
            .is_dirty(&app.editor_song_ids()),
        "inserting a row changes membership and must dirty the session"
    );
}

// --- Phase 6: save reads the editor buffer; exit needs no restore --------

#[test]
fn save_success_seeds_snapshot_from_editor_buffer() {
    // Dirty the editor (reorder), then dispatch the save-success message. The
    // snapshot must be re-seeded from the EDITOR buffer ids, so the session is
    // clean afterward. If save read the queue instead, the snapshot would
    // mismatch the editor buffer and the session would stay dirty — so a clean
    // session here is observable proof the save path uses the editor buffer.
    let mut app = test_app();
    seeded_editor(&mut app);

    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Picked { index: 0 },
    )));
    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Dropped {
            index: 0,
            target_index: 2,
        },
    )));
    assert!(
        app.playlist_editor
            .as_ref()
            .unwrap()
            .edit
            .is_dirty(&app.editor_song_ids()),
        "the reorder must leave the session dirty before save"
    );

    let _ = app.update(Message::SplitView(SplitViewMessage::PlaylistEditsSaved(
        String::new(),
    )));

    assert!(
        !app.playlist_editor
            .as_ref()
            .unwrap()
            .edit
            .is_dirty(&app.editor_song_ids()),
        "after save the snapshot must be re-seeded from the editor buffer, leaving it clean"
    );
}

#[test]
fn save_serializes_full_buffer_even_with_search() {
    // Preserve the verified-SAFE property: save serializes the FULL ordered
    // buffer, never the filtered subset. With a search active that filters the
    // buffer down, `editor_song_ids()` (what save serializes) must still return
    // ALL buffer ids in order.
    let mut app = test_app();
    seeded_editor(&mut app); // buffer [a,b,c]

    if let Some(editor) = app.playlist_editor.as_mut() {
        // A query matching only one row, so the filtered view is a strict subset.
        editor.common.search_query = "Song B".to_string();
    }

    // Sanity: the filtered view is indeed a subset.
    assert_eq!(
        app.filter_editor_songs().len(),
        1,
        "the search must filter the buffer down for this test to be meaningful"
    );

    assert_eq!(
        app.editor_song_ids(),
        vec!["a", "b", "c"],
        "save must serialize the full ordered buffer, not the filtered subset"
    );
}

#[test]
fn exit_leaves_queue_untouched() {
    // Seed a non-empty live queue, enter edit, load a DIFFERENT set into the
    // editor buffer, mutate it, then exit. The queue must be byte-for-byte
    // unchanged and the editor session cleared (no restore needed — the queue
    // was never touched: fixes bugs 3/11).
    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("q1", "Queue One", "Artist A", "Album A"),
        make_queue_song("q2", "Queue Two", "Artist B", "Album B"),
    ]
    .into();
    let before = app.queue_song_ids();

    seeded_editor(&mut app); // editor buffer is [a,b,c] — a different set
    let _ = app.update(Message::Editor(EditorMessage::RemoveAt(1)));

    let _ = app.update(Message::SplitView(SplitViewMessage::ExitEditMode));

    assert_eq!(
        app.queue_song_ids(),
        before,
        "exiting edit mode must leave the live queue untouched"
    );
    assert!(
        app.playlist_editor.is_none(),
        "exiting edit mode must clear the editor session"
    );
}

#[test]
fn exit_when_editor_dirty_warns() {
    // The discard warning must be driven by the editor's (correct) dirty state:
    // a mutated buffer at exit pushes the "Discarded unsaved playlist changes"
    // warn toast.
    let mut app = test_app();
    seeded_editor(&mut app);
    let _ = app.update(Message::Editor(EditorMessage::RemoveAt(1)));
    assert!(app.toast.toasts.is_empty(), "no toast before exit");

    let _ = app.update(Message::SplitView(SplitViewMessage::ExitEditMode));

    assert_eq!(
        app.toast.toasts.len(),
        1,
        "a dirty editor must push exactly one discard-warning toast on exit"
    );
    let toast = &app.toast.toasts[0];
    assert_eq!(toast.level, nokkvi_data::types::toast::ToastLevel::Warning);
    assert!(
        toast.message.to_lowercase().contains("discard"),
        "the toast must be the discard warning, got: {}",
        toast.message
    );
}

#[test]
fn exit_when_clean_no_warn() {
    // A clean editor at exit must NOT push the discard warning.
    let mut app = test_app();
    seeded_editor(&mut app); // freshly loaded == clean
    assert!(app.toast.toasts.is_empty(), "no toast before exit");

    let _ = app.update(Message::SplitView(SplitViewMessage::ExitEditMode));

    assert!(
        app.toast.toasts.is_empty(),
        "a clean editor must not push a discard warning on exit"
    );
}

// --- Phase 7: regression lock on root-cause-Y isolation ------------------
//
// These tests prove the editor buffer (`Nokkvi.playlist_editor.songs`) is
// STRUCTURALLY ISOLATED from the live play queue (`library.queue_songs`).
// Each sets up BOTH a populated queue AND an editor session loaded with a
// DIFFERENT set of rows, then drives a queue/playback mutation and asserts the
// editor buffer is byte-for-byte unchanged. The point is to lock in the
// decoupling so a future change cannot silently re-couple them (which is what
// caused the original root-cause-Y bugs 5/6/8/9).
//
// Bugs 8 (MPRIS / media keys) and 9 (scrobble during edit) are DISSOLVED BY
// CONSTRUCTION and asserted indirectly: the editor buffer is a separate `Vec`
// that is never the playback queue, and the scrobble/MPRIS handlers carry NO
// reference to `playlist_editor` at all (`src/update/scrobbling.rs`,
// `src/update/mpris.rs`, `src/update/playback.rs` — verified: zero matches for
// `playlist_editor`). They drive the engine/queue exclusively. There is no
// state-level `test_app` assertion for them because both require a live
// `app_service`/engine (scrobble issues an HTTP request; MPRIS reads engine
// transport), so they are listed as MANUAL smoke checks rather than faked. The
// queue-isolation tests below cover the buffer-mutation half of the same
// guarantee; the transport half is the manual check.

/// Snapshot the editor buffer's `(id, entry_id)` pairs for an exact
/// before/after equality assertion (catches reorder, removal, or insertion).
fn editor_buffer_snapshot(app: &crate::Nokkvi) -> Vec<(String, u64)> {
    app.playlist_editor
        .as_ref()
        .expect("editor session present")
        .songs
        .iter()
        .map(|s| (s.id.clone(), s.entry_id))
        .collect()
}

#[test]
fn consume_style_queue_mutation_does_not_alter_editor_buffer() {
    // Bug 5 regression: consume mode removes the just-played track from the
    // queue. With the old coupling, that removal hit the playlist-being-edited
    // and silently shrank the saved playlist. The remove-from-queue handler is
    // the same code path consume drives (`QueueAction::RemoveFromQueue` →
    // optimistic `library.queue_songs` mutation). Drive it with an editor
    // session present and assert the editor buffer is untouched.
    use crate::views::{QueueMessage, queue::QueueContextEntry};

    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("q1", "Queue One", "Artist A", "Album A"),
        make_queue_song("q2", "Queue Two", "Artist B", "Album B"),
        make_queue_song("q3", "Queue Three", "Artist C", "Album C"),
    ]
    .into();
    seeded_editor(&mut app); // editor buffer is [a,b,c] — a DIFFERENT set
    let editor_before = editor_buffer_snapshot(&app);

    // Remove the head of the queue — exactly what a consume tick does after a
    // track finishes.
    let _ = app.handle_queue(QueueMessage::ContextMenuAction(
        0,
        QueueContextEntry::RemoveFromQueue,
    ));

    // The queue lost its head row...
    assert_eq!(
        app.queue_song_ids(),
        vec!["q2", "q3"],
        "the queue mutation must apply to the live queue"
    );
    // ...but the editor buffer is byte-for-byte unchanged.
    assert_eq!(
        editor_buffer_snapshot(&app),
        editor_before,
        "a consume-style queue removal must never touch the editor buffer (bug 5)"
    );
}

#[test]
fn queue_navigation_during_edit_leaves_editor_buffer_untouched() {
    // Bug 6 regression: auto-advance / reposition walks the queue cursor and
    // (via reorder) mutates queue order. The reachable, app_service-free queue
    // navigation/reorder path in test_app is the drag-reorder → MoveItem
    // optimistic local reorder of `library.queue_songs`. Drive a queue reorder
    // with an editor session present and assert the editor buffer is untouched.
    use crate::{views::QueueMessage, widgets::drag_column::DragEvent};

    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("q1", "Queue One", "Artist A", "Album A"),
        make_queue_song("q2", "Queue Two", "Artist B", "Album B"),
        make_queue_song("q3", "Queue Three", "Artist C", "Album C"),
    ]
    .into();
    seeded_editor(&mut app); // editor buffer is [a,b,c]
    let editor_before = editor_buffer_snapshot(&app);

    // Reorder the queue (move row 0 down) — exercises the queue-navigation /
    // reorder mutation path on `library.queue_songs`. The source row is
    // snapshotted by entry_id on Pick, so the gesture is Pick-then-Drop.
    let _ = app.handle_queue(QueueMessage::DragReorder(DragEvent::Picked { index: 0 }));
    let _ = app.handle_queue(QueueMessage::DragReorder(DragEvent::Dropped {
        index: 0,
        target_index: 2,
    }));

    // The queue order changed...
    assert_eq!(
        app.queue_song_ids(),
        vec!["q2", "q1", "q3"],
        "the queue reorder must apply to the live queue"
    );
    // ...the editor buffer did not.
    assert_eq!(
        editor_buffer_snapshot(&app),
        editor_before,
        "queue navigation/reorder during edit must never touch the editor buffer (bug 6)"
    );
}

#[test]
fn scrobble_and_mpris_handlers_are_independent_of_editor_by_construction() {
    // Bugs 8 (MPRIS / media keys) and 9 (scrobble during edit) are dissolved by
    // construction: the editor buffer is a separate Vec, and the scrobble/MPRIS
    // handlers never read `playlist_editor`. This test documents that guarantee
    // at the level test_app CAN assert — that an editor session present does not
    // change the editor buffer when an unrelated playback-adjacent message flows
    // through update(). Full transport/scrobble behaviour requires a live engine
    // and is covered by the MANUAL smoke checks in the handoff.
    let mut app = test_app();
    app.library.queue_songs = vec![
        make_queue_song("q1", "Queue One", "Artist A", "Album A"),
        make_queue_song("q2", "Queue Two", "Artist B", "Album B"),
    ]
    .into();
    seeded_editor(&mut app);
    let editor_before = editor_buffer_snapshot(&app);

    // A scrobble-submission result (the path that increments play counts) flows
    // through update(); it reads queue/engine state, never the editor buffer.
    let _ = app.update(Message::Scrobble(
        crate::app_message::ScrobbleMessage::SubmissionResult {
            play: app.scrobble.play.current(),
            result: Ok(app.scrobbled_song("q1".into())),
        },
    ));

    assert_eq!(
        editor_buffer_snapshot(&app),
        editor_before,
        "scrobble/MPRIS-adjacent messages must never touch the editor buffer (bugs 8/9)"
    );
}

// --- Phase 8: CRUD-from-queue-banner fixes --------------------------------
//
// These pin the save/enter behavior reachable from the queue "Playing From"
// banner's edit button (QueueAction::EditPlaylist), the exact path the user hit.

/// A library-list playlist entry with explicit name/comment/updated_at, for
/// seeding `library.playlists` (the post-save cache the banner-refresh reads).
fn playlist_entry(
    id: &str,
    name: &str,
    comment: &str,
    updated_at: &str,
) -> nokkvi_data::backend::playlists::PlaylistUIViewData {
    nokkvi_data::backend::playlists::PlaylistUIViewData {
        is_starred: false,
        rating: None,
        id: id.into(),
        name: name.into(),
        comment: comment.into(),
        duration: 0.0,
        song_count: 0,
        owner_name: String::new(),
        public: true,
        updated_at: updated_at.into(),
        artwork_album_ids: vec![],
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

/// Seed a loaded editor session for a specific playlist id/name/comment so the
/// save handler's `id`/name/comment line up with a chosen `active_playlist_info`.
fn seeded_editor_for(app: &mut crate::Nokkvi, id: &str, name: &str, comment: &str) {
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        id.into(),
        name.into(),
        comment.into(),
        true,
        Vec::new(),
    )));
    let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(vec![
        make_queue_song("a", "Song A", "Artist", "Album"),
        make_queue_song("b", "Song B", "Artist", "Album"),
    ])));
}

#[test]
fn save_reflects_typed_name_in_banner_over_stale_cache() {
    // Bug: playing FROM a playlist, edit it from the queue banner, RENAME, Save.
    // The banner must show the just-typed name. The save handler rebuilds
    // active_playlist_info from library.playlists, which still holds the OLD
    // name (the reload is async and hasn't run), so the refresh must NOT let the
    // stale cache entry clobber the name the user just typed and saved.
    let mut app = test_app();
    app.library.playlists.append_page(
        vec![playlist_entry("pl_1", "Old Name", "Old comment", "T0")],
        1,
    );
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::minimal(
        "pl_1".into(),
        "Old Name".into(),
        "Old comment".into(),
    ));
    seeded_editor_for(&mut app, "pl_1", "Old Name", "Old comment");

    let _ = app.update(Message::Editor(EditorMessage::NameChanged(
        "New Name".into(),
    )));
    let _ = app.update(Message::SplitView(SplitViewMessage::PlaylistEditsSaved(
        String::new(),
    )));

    assert_eq!(
        app.active_playlist_info.as_ref().map(|c| c.name.as_str()),
        Some("New Name"),
        "the Playing-From banner must show the just-saved name, not the stale library-cache value"
    );
}

#[test]
fn save_reflects_typed_comment_in_banner_over_stale_cache() {
    // Same bug, comment field: editing the comment and saving must surface the
    // new comment in the banner, not snap back to the stale cached comment.
    let mut app = test_app();
    app.library.playlists.append_page(
        vec![playlist_entry("pl_1", "Old Name", "Old comment", "T0")],
        1,
    );
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::minimal(
        "pl_1".into(),
        "Old Name".into(),
        "Old comment".into(),
    ));
    seeded_editor_for(&mut app, "pl_1", "Old Name", "Old comment");

    let _ = app.update(Message::Editor(EditorMessage::CommentChanged(
        "New comment".into(),
    )));
    let _ = app.update(Message::SplitView(SplitViewMessage::PlaylistEditsSaved(
        String::new(),
    )));

    assert_eq!(
        app.active_playlist_info
            .as_ref()
            .map(|c| c.comment.as_str()),
        Some("New comment"),
        "the Playing-From banner must show the just-saved comment, not the stale cache value"
    );
}

#[test]
fn save_advances_loaded_updated_at_token() {
    // A successful save must advance the editor's optimistic-concurrency token
    // to the server's new updatedAt (carried on PlaylistEditsSaved). Otherwise a
    // SECOND track-changing save in the same still-mounted session re-reads a
    // server token the FIRST save already bumped and false-aborts as "stale".
    let mut app = test_app();
    seeded_editor_for(&mut app, "pl_1", "Mix", "");
    if let Some(editor) = app.playlist_editor.as_mut() {
        editor.edit.set_loaded_updated_at("T0".into());
    }

    let _ = app.update(Message::SplitView(SplitViewMessage::PlaylistEditsSaved(
        "T1".into(),
    )));

    assert_eq!(
        app.playlist_editor
            .as_ref()
            .expect("editor session present")
            .edit
            .loaded_updated_at(),
        "T1",
        "a successful save must advance the staleness token to the server's new value"
    );
}

#[test]
fn enter_edit_seeds_staleness_token_from_active_context_when_list_empty() {
    // Banner-edit entry with the playlists list NOT loaded (e.g. a restored
    // session that opened on Queue): the optimistic-concurrency token must fall
    // back to the active-playlist context (same object the name/comment come
    // from) instead of staying empty, which would silently disable the guard.
    let mut app = test_app();
    // library.playlists is empty; the active context carries the server token.
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::from_persisted(
        nokkvi_data::types::active_playlist::ActivePlaylistRecord {
            id: "pl_1".into(),
            name: "Mix".into(),
            comment: String::new(),
            duration_secs: 0.0,
            updated: "SERVER_TOKEN".into(),
            public: true,
            song_count: 3,
        },
    ));

    let _ = app.update(Message::SplitView(SplitViewMessage::EnterEditMode {
        playlist_id: "pl_1".into(),
        playlist_name: "Mix".into(),
        playlist_comment: String::new(),
        playlist_public: true,
    }));

    assert_eq!(
        app.playlist_editor
            .as_ref()
            .expect("editor session present")
            .edit
            .loaded_updated_at(),
        "SERVER_TOKEN",
        "with the playlists list empty, the staleness token must fall back to the active context"
    );
}

#[test]
fn a_dropped_batch_rejected_by_the_session_goes_to_login() {
    // Dragging a batch into the editor resolves it on the server; a dead
    // session must reach the login screen, not fail silently.
    let expired = crate::Nokkvi::editor_batch_resolved_message(
        Err(nokkvi_data::types::error::NokkviError::Unauthorized.into()),
        1,
    );
    assert!(
        matches!(expired, Message::SessionExpired),
        "got {expired:?}"
    );

    let other = crate::Nokkvi::editor_batch_resolved_message(Err(anyhow::anyhow!("boom")), 1);
    assert!(matches!(other, Message::NoOp), "got {other:?}");

    let rows = vec![make_queue_song("x", "Song X", "Artist", "Album")];
    let inserted = crate::Nokkvi::editor_batch_resolved_message(Ok(rows), 1);
    assert!(
        matches!(
            inserted,
            Message::Editor(EditorMessage::SongsInserted { ref rows, at: 1 }) if rows.len() == 1
        ),
        "got {inserted:?}"
    );
}

// --- Append-to-open-editor refresh decision (UI-not-refreshing bug) ---------

#[test]
fn append_reload_routes_a_rejected_credential_to_session_expired() {
    // The re-resolve reads the playlist through the checked reader, so a dead
    // session arrives as `Unauthorized` and must reach the login screen;
    // any other failure stays a quiet no-op that leaves the editor alone.
    let expired = crate::update::editor::editor_reload_result_message(Err(
        nokkvi_data::types::error::NokkviError::Unauthorized.into(),
    ));
    assert!(
        matches!(expired, Message::SessionExpired),
        "got {expired:?}"
    );

    let other = crate::update::editor::editor_reload_result_message(Err(anyhow::anyhow!(
        "Subsonic playlist: data not found"
    )));
    assert!(matches!(other, Message::NoOp), "got {other:?}");
}

#[test]
fn append_reload_matches_clean_open_editor() {
    // A backend append to the playlist currently open (clean, loaded) in the
    // editor must be eligible for a buffer re-resolve so the new tracks appear.
    let mut app = test_app();
    seeded_editor(&mut app); // clean, loaded, playlist_id = "pl_1"

    assert!(
        app.editor_matches_clean_for_reload("pl_1"),
        "a clean, loaded editor on the appended playlist must opt into a reload"
    );
}

#[test]
fn append_reload_skips_other_playlist() {
    // Appending to a DIFFERENT playlist must not touch the open editor.
    let mut app = test_app();
    seeded_editor(&mut app); // editor on "pl_1"

    assert!(
        !app.editor_matches_clean_for_reload("pl_other"),
        "an append to a different playlist must not trigger an editor reload"
    );
}

#[test]
fn append_reload_skips_when_no_editor() {
    let app = test_app();
    assert!(
        !app.editor_matches_clean_for_reload("pl_1"),
        "no edit session means nothing to reload"
    );
}

#[test]
fn append_reload_skips_while_loading() {
    // A still-loading session has an empty/partial buffer that is NOT the real
    // playlist; re-resolving it is pointless and the load is already in flight.
    let mut app = test_app();
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "pl_1".into(),
        "Test Playlist".into(),
        String::new(),
        false,
        Vec::new(),
    ))); // never SongsLoaded → load_state stays Loading

    assert!(
        !app.editor_matches_clean_for_reload("pl_1"),
        "a Loading editor must not be reloaded"
    );
}

#[test]
fn append_reload_skips_when_metadata_dirty() {
    // Unsaved metadata edits must not be clobbered by a re-resolve.
    let mut app = test_app();
    seeded_editor(&mut app);
    let _ = app.update(Message::Editor(EditorMessage::NameChanged(
        "Renamed Playlist".into(),
    )));

    assert!(
        !app.editor_matches_clean_for_reload("pl_1"),
        "a metadata-dirty editor must not be auto-reloaded"
    );
}

#[test]
fn append_reload_skips_when_tracks_dirty() {
    // Unsaved track edits (e.g. a prior drag-add) must not be clobbered by a
    // re-resolve — Save's track-dirty gate then leaves the backend append
    // intact since this clean-only path declined to overwrite the buffer.
    let mut app = test_app();
    seeded_editor(&mut app); // 3 songs, clean
    let _ = app.update(Message::Editor(EditorMessage::SongsInserted {
        rows: vec![make_queue_song("d", "Song D", "Artist", "Album")],
        at: 3,
    }));

    assert!(
        app.editor_song_ids().len() == 4,
        "precondition: the drag-add must have made the buffer dirty"
    );
    assert!(
        !app.editor_matches_clean_for_reload("pl_1"),
        "a track-dirty editor must not be auto-reloaded"
    );
}

/// The songs added elsewhere to the playlist that is open show in the editor;
/// songs added to another playlist read nothing.
#[test]
fn songs_added_to_the_open_playlist_reload_the_editor() {
    let playlist = r#""playlist":{"id":"pl_1","entry":[
        {"id":"a","title":"Song A"},{"id":"new","title":"New Song"}]}"#;
    let body = nokkvi_data::services::api::test_server::subsonic_ok(playlist);
    let mut session = Session::answering(move |request| {
        (request.path == "/rest/getPlaylist").then(|| body.clone())
    });
    seeded_editor(&mut session.app);
    let added = |id: &str| {
        Message::PlaylistMutated(crate::app_message::PlaylistMutation::Appended {
            name: "Test Playlist".into(),
            id: id.into(),
            added: 1,
            skipped: 0,
        })
    };

    session.send(added("pl_other"));
    assert!(session.asked("getPlaylist").is_empty());

    let sent = session.send(added("pl_1"));
    for message in sent {
        if matches!(message, Message::Editor(_)) {
            session.send(message);
        }
    }
    assert_eq!(editor_ids(&session.app), ["a", "new"]);
}

/// Edit Playlist in a playlist's menu opens the editor on that playlist.
#[test]
fn edit_playlist_in_the_menu_opens_the_editor() {
    let mut app = test_app();
    let rows = vec![
        playlist_entry("pl_1", "First", "", ""),
        playlist_entry("pl_2", "Second", "Its comment", ""),
    ];
    app.library.playlists.append_page(rows, 2);

    let edit = crate::views::playlists::PlaylistContextEntry::EditPlaylist;
    let picked = crate::views::PlaylistsMessage::PlaylistContextAction(1, edit);
    for message in ready(app.update(Message::Playlists(picked))) {
        let _ = app.update(message);
    }

    let editor = app.playlist_editor.as_ref().expect("an open editor");
    let edit = &editor.edit;
    assert_eq!(edit.playlist_id, "pl_2");
    assert_eq!(edit.playlist_name, "Second");
    assert_eq!(edit.playlist_comment, "Its comment");
    assert!(edit.playlist_public);
    assert_eq!(app.current_view, crate::View::PlaylistEditor);
}

// --- M2a: editor keyboard reorder (Shift+↑/↓) ------------------------------

/// Shift+Down in the editor moves the centered STAGED row (insert-before
/// semantics, same gesture family as the queue's handle_move_track) without
/// touching the live queue — persistence stays the audited Save flow.
#[test]
fn editor_shift_move_reorders_staged_buffer_only() {
    let mut app = test_app();
    seeded_editor(&mut app); // buffer: a, b, c
    app.current_view = crate::View::PlaylistEditor;
    if let Some(editor) = app.playlist_editor.as_mut() {
        editor.common.slot_list.set_offset(0, 3);
    }
    let queue_before: Vec<String> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.id.clone())
        .collect();

    let _ = app.update(Message::Hotkey(
        crate::app_message::HotkeyMessage::MoveTrackDown,
    ));

    assert_eq!(
        app.editor_song_ids(),
        vec!["b", "a", "c"],
        "Shift+Down must move the centered staged row one slot down"
    );
    let queue_after: Vec<String> = app
        .library
        .queue_songs
        .iter()
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(
        queue_before, queue_after,
        "the live queue must stay untouched by an editor reorder"
    );

    let _ = app.update(Message::Hotkey(
        crate::app_message::HotkeyMessage::MoveTrackUp,
    ));
    assert_eq!(
        app.editor_song_ids(),
        vec!["a", "b", "c"],
        "Shift+Up must move the row back"
    );
}

/// An active editor search filters the slot indices, so reorder refuses with
/// the same toast family as the queue (the filtered-indices bug class).
#[test]
fn editor_shift_move_refuses_under_active_search() {
    let mut app = test_app();
    seeded_editor(&mut app);
    app.current_view = crate::View::PlaylistEditor;
    if let Some(editor) = app.playlist_editor.as_mut() {
        editor.common.search_query = "song".into();
        editor.common.slot_list.set_offset(0, 3);
    }

    let _ = app.update(Message::Hotkey(
        crate::app_message::HotkeyMessage::MoveTrackDown,
    ));

    assert_eq!(
        app.editor_song_ids(),
        vec!["a", "b", "c"],
        "no reorder may happen while a search filter is active"
    );
    assert_eq!(
        app.toast.toasts.back().map(|t| t.level),
        Some(nokkvi_data::types::toast::ToastLevel::Info),
        "the refusal surfaces the info toast"
    );
}

// --- Deferred-create "New Playlist" flow -----------------------------------

/// A blank-create session (no server row yet) refuses Save with an empty name:
/// the server keys the row on the name, so an unnamed create is a mistake. The
/// session stays mounted and no row is minted.
#[test]
fn create_save_blocks_on_empty_name() {
    let mut app = test_app();
    let edit = PlaylistEditState::new(
        String::new(),
        String::new(),
        String::new(),
        false,
        Vec::new(),
    );
    app.playlist_editor = Some(PlaylistEditorState::new_create(edit));

    let _ = app.update(Message::SplitView(SplitViewMessage::SavePlaylistEdits));

    let editor = app.playlist_editor.as_ref().expect("editor still mounted");
    assert!(
        editor.edit.playlist_id.is_empty(),
        "no row minted for an empty name"
    );
    assert_eq!(
        app.toast.toasts.back().map(|t| t.level),
        Some(nokkvi_data::types::toast::ToastLevel::Warning)
    );
}

/// PlaylistCreated (the first Save's outcome) adopts the new server id — the
/// session becomes an ordinary edit and rebaselines its dirty snapshot +
/// concurrency token so a second Save updates rather than re-creates.
#[test]
fn playlist_created_adopts_the_id_and_rebaselines() {
    let mut app = test_app();
    let edit = PlaylistEditState::new(
        String::new(),
        "My New Mix".into(),
        String::new(),
        false,
        Vec::new(),
    );
    app.playlist_editor = Some(PlaylistEditorState::new_create(edit));

    let _ = app.update(Message::SplitView(SplitViewMessage::PlaylistCreated {
        id: "new-42".into(),
        updated_at: "T1".into(),
    }));

    let editor = app.playlist_editor.as_ref().expect("editor still mounted");
    assert_eq!(
        editor.edit.playlist_id, "new-42",
        "session adopted the new id"
    );
    assert!(
        !editor.edit.is_name_dirty(),
        "the name rebaselined as saved (a second Save won't re-send it)"
    );
    assert_eq!(
        editor.edit.loaded_updated_at(),
        "T1",
        "concurrency token seeded from the created row"
    );
}

/// Setting a cover on an unsaved create session is gated (no upload target
/// yet) — it toasts "save first" and leaves the session untouched, rather
/// than opening a file picker against an empty id.
#[test]
fn cover_set_gated_on_unsaved_create() {
    let mut app = test_app();
    let edit = PlaylistEditState::new(
        String::new(),
        "New Mix".into(),
        String::new(),
        false,
        Vec::new(),
    );
    app.playlist_editor = Some(PlaylistEditorState::new_create(edit));

    let _ = app.update(Message::Editor(EditorMessage::SetCover));

    assert!(app.playlist_editor.is_some(), "session untouched");
    assert_eq!(
        app.toast.toasts.back().map(|t| t.level),
        Some(nokkvi_data::types::toast::ToastLevel::Info),
        "gated with a save-first hint"
    );
}

/// The first Save on a deferred-create session marks it in-flight (creating),
/// and a second Save while in-flight is refused — so a double-click can't mint
/// duplicate playlists (the id isn't adopted until the async create returns).
#[test]
fn deferred_create_save_guards_against_double_submit() {
    let mut app = test_app();
    let edit = PlaylistEditState::new(
        String::new(),
        "My Mix".into(),
        String::new(),
        false,
        Vec::new(),
    );
    app.playlist_editor = Some(PlaylistEditorState::new_create(edit));

    let _ = app.update(Message::SplitView(SplitViewMessage::SavePlaylistEdits));
    assert!(
        app.playlist_editor.as_ref().unwrap().creating,
        "first Save marks the create in-flight"
    );

    // A second Save while creating is a no-op — still creating, still no id.
    let _ = app.update(Message::SplitView(SplitViewMessage::SavePlaylistEdits));
    let e = app.playlist_editor.as_ref().unwrap();
    assert!(e.creating);
    assert!(e.edit.playlist_id.is_empty());
}

/// PlaylistCreated clears the in-flight flag as it adopts the id.
#[test]
fn playlist_created_clears_the_creating_flag() {
    let mut app = test_app();
    let edit = PlaylistEditState::new(
        String::new(),
        "My Mix".into(),
        String::new(),
        false,
        Vec::new(),
    );
    let mut state = PlaylistEditorState::new_create(edit);
    state.creating = true;
    app.playlist_editor = Some(state);

    let _ = app.update(Message::SplitView(SplitViewMessage::PlaylistCreated {
        id: "new-9".into(),
        updated_at: "T1".into(),
    }));

    let e = app.playlist_editor.as_ref().unwrap();
    assert!(!e.creating, "create finished");
    assert_eq!(e.edit.playlist_id, "new-9");
}

/// A create failure clears the flag (so a retry is possible) and toasts.
#[test]
fn create_failed_clears_the_creating_flag() {
    let mut app = test_app();
    let edit = PlaylistEditState::new(
        String::new(),
        "My Mix".into(),
        String::new(),
        false,
        Vec::new(),
    );
    let mut state = PlaylistEditorState::new_create(edit);
    state.creating = true;
    app.playlist_editor = Some(state);

    let _ = app.update(Message::SplitView(SplitViewMessage::PlaylistCreateFailed(
        "boom".into(),
    )));

    let e = app.playlist_editor.as_ref().unwrap();
    assert!(!e.creating, "flag cleared so the user can retry");
    assert!(e.edit.playlist_id.is_empty(), "still a create session");
    assert_eq!(
        app.toast.toasts.back().map(|t| t.level),
        Some(nokkvi_data::types::toast::ToastLevel::Error)
    );
}

/// Discard is refused while a create is in flight — the async create can't
/// complete after teardown and mint an orphan the user thinks they discarded.
#[test]
fn discard_refused_while_creating() {
    let mut app = test_app();
    let edit = PlaylistEditState::new(
        String::new(),
        "My Mix".into(),
        String::new(),
        false,
        Vec::new(),
    );
    let mut state = PlaylistEditorState::new_create(edit);
    state.creating = true;
    app.playlist_editor = Some(state);

    let _ = app.update(Message::SplitView(SplitViewMessage::ExitEditMode));

    assert!(
        app.playlist_editor.is_some(),
        "discard refused while creating — session stays mounted"
    );
    assert_eq!(
        app.toast.toasts.back().map(|t| t.level),
        Some(nokkvi_data::types::toast::ToastLevel::Warning)
    );
}

// --- Drag/drop fixes ported from the Queue (a1c39327) -----------------------

/// Dropping a row into the empty area past the last row APPENDS it, instead of
/// snapping back (the queue does this; the editor silently no-op'd). A past-end
/// target maps to None → unwrap_or(total) → append.
#[test]
fn editor_drop_past_last_row_appends() {
    let mut app = test_app();
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "pl".into(),
        "P".into(),
        String::new(),
        true,
        Vec::new(),
    )));
    let rows: Vec<_> = (0..5)
        .map(|i| make_queue_song(&format!("s{i}"), &format!("T{i}"), "A", "Al"))
        .collect();
    let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(rows)));
    // Default slot_count 9 > 5 songs → top-packs (slot N → item N).
    let pick_id = app.playlist_editor.as_ref().unwrap().songs[0].id.clone();

    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Picked { index: 0 },
    )));
    // Release over slot 8 — an empty padding slot past the 5 rows.
    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Dropped {
            index: 0,
            target_index: 8,
        },
    )));

    let songs = &app.playlist_editor.as_ref().unwrap().songs;
    assert_eq!(songs.len(), 5, "no row lost");
    assert_eq!(
        songs.last().map(|s| s.id.as_str()),
        Some(pick_id.as_str()),
        "the dragged row appended to the end instead of snapping back"
    );
}

/// Entering edit mode sizes the editor's stored slot_count to its real render
/// (the drag mapper reads it) — NOT the stale SlotListView default of 9, which
/// mis-mapped every drag off a >9-track or scrolled playlist.
#[test]
fn entering_edit_mode_resyncs_editor_slot_count_off_the_default() {
    let mut app = test_app();
    app.window.width = 1600.0;
    app.window.height = 1000.0;

    let _ = app.update(Message::SplitView(SplitViewMessage::EnterEditMode {
        playlist_id: "pl".into(),
        playlist_name: "P".into(),
        playlist_comment: String::new(),
        playlist_public: true,
    }));

    let editor = app.playlist_editor.as_ref().expect("editor mounted");
    assert!(
        editor.common.slot_list.slot_count > 9,
        "resync sized the editor to its real render ({}), not the stale default 9",
        editor.common.slot_list.slot_count
    );
}

// --- Remove Duplicates -----------------------------------------------------

/// Seed a clean, loaded editor whose buffer holds one row per id in `ids`
/// (repeats become duplicate rows with their own entry_ids). Titles are
/// `Song <id>` so a search can target one song.
fn seeded_editor_with(app: &mut crate::Nokkvi, ids: &[&str]) {
    app.playlist_editor = Some(PlaylistEditorState::new(PlaylistEditState::new(
        "pl_1".into(),
        "Test Playlist".into(),
        String::new(),
        false,
        Vec::new(),
    )));
    let rows = ids
        .iter()
        .map(|id| make_queue_song(id, &format!("Song {id}"), "Artist", "Album"))
        .collect();
    let _ = app.update(Message::Editor(EditorMessage::SongsLoaded(rows)));
}

fn editor_entry_ids(app: &crate::Nokkvi) -> Vec<u64> {
    app.playlist_editor
        .as_ref()
        .expect("editor session present")
        .songs
        .iter()
        .map(|s| s.entry_id)
        .collect()
}

fn last_toast_text(app: &crate::Nokkvi) -> Option<(nokkvi_data::types::toast::ToastLevel, String)> {
    app.toast
        .toasts
        .back()
        .map(|t| (t.level, t.message.clone()))
}

#[test]
fn editor_remove_duplicates_keeps_first_copies() {
    let mut app = test_app();
    seeded_editor_with(&mut app, &["a", "b", "a", "c", "b"]);
    let entry_ids = editor_entry_ids(&app);

    let _ = app.update(Message::Editor(EditorMessage::RemoveDuplicates));

    assert_eq!(editor_ids(&app), vec!["a", "b", "c"]);
    assert_eq!(
        editor_entry_ids(&app),
        vec![entry_ids[0], entry_ids[1], entry_ids[3]],
        "the first copy of each song stays"
    );
}

#[test]
fn editor_remove_duplicates_marks_the_session_dirty() {
    let mut app = test_app();
    seeded_editor_with(&mut app, &["a", "b", "a"]);
    assert!(
        !app.playlist_editor
            .as_ref()
            .unwrap()
            .edit
            .is_dirty(&app.editor_song_ids()),
        "a freshly-loaded editor starts clean"
    );

    let _ = app.update(Message::Editor(EditorMessage::RemoveDuplicates));

    assert!(
        app.playlist_editor
            .as_ref()
            .unwrap()
            .edit
            .is_dirty(&app.editor_song_ids()),
        "a de-dupe stages a track change, so Save overwrites the tracks"
    );
}

#[test]
fn editor_remove_duplicates_ignores_the_search() {
    // The search shows only b; the hidden second a still goes.
    let mut app = test_app();
    seeded_editor_with(&mut app, &["a", "b", "a"]);
    if let Some(editor) = app.playlist_editor.as_mut() {
        editor.common.search_query = "song b".to_string();
    }
    assert_eq!(
        app.filter_editor_songs().len(),
        1,
        "the search shows one row"
    );

    let _ = app.update(Message::Editor(EditorMessage::RemoveDuplicates));

    assert_eq!(editor_ids(&app), vec!["a", "b"]);
}

#[test]
fn editor_remove_duplicates_with_none_found_says_so() {
    use nokkvi_data::types::toast::ToastLevel;

    let mut app = test_app();
    seeded_editor_with(&mut app, &["a", "b", "c"]);
    let before = editor_entry_ids(&app);

    let _ = app.update(Message::Editor(EditorMessage::RemoveDuplicates));

    assert_eq!(editor_entry_ids(&app), before, "nothing removed");
    assert_eq!(
        last_toast_text(&app),
        Some((ToastLevel::Info, "No duplicates found".to_string()))
    );
    assert!(
        !app.playlist_editor
            .as_ref()
            .unwrap()
            .edit
            .is_dirty(&app.editor_song_ids()),
        "a no-op de-dupe leaves the session clean"
    );
}

#[test]
fn editor_remove_duplicates_clears_selection_and_clamps_viewport() {
    let ids: Vec<String> = (0..10).map(|i| format!("s{}", i % 5)).collect();
    let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let mut app = test_app();
    seeded_editor_with(&mut app, &id_refs);
    if let Some(editor) = app.playlist_editor.as_mut() {
        let slot_list = &mut editor.common.slot_list;
        slot_list.selected_indices.insert(7);
        slot_list.selected_indices.insert(8);
        slot_list.anchor_index = Some(7);
        slot_list.selected_offset = Some(9);
        slot_list.viewport_offset = 9;
    }

    let _ = app.update(Message::Editor(EditorMessage::RemoveDuplicates));

    let editor = app.playlist_editor.as_ref().unwrap();
    assert_eq!(editor.songs.len(), 5);
    let slot_list = &editor.common.slot_list;
    assert!(slot_list.selected_indices.is_empty(), "selection cleared");
    assert_eq!(slot_list.anchor_index, None, "anchor cleared");
    assert_eq!(slot_list.selected_offset, None, "focus cursor cleared");
    assert!(
        slot_list.viewport_offset < editor.songs.len(),
        "viewport offset {} clamped into the shrunk buffer",
        slot_list.viewport_offset
    );
}

#[test]
fn editor_remove_duplicates_is_inert_while_loading_or_failed() {
    use crate::state::EditorLoadState;

    for state in [EditorLoadState::Loading, EditorLoadState::Failed] {
        let mut app = test_app();
        seeded_editor_with(&mut app, &["a", "b", "a"]);
        if let Some(editor) = app.playlist_editor.as_mut() {
            editor.load_state = state;
        }

        let _ = app.update(Message::Editor(EditorMessage::RemoveDuplicates));

        assert_eq!(
            editor_ids(&app),
            vec!["a", "b", "a"],
            "a {state:?} session's buffer is unreliable; the de-dupe must not touch it"
        );
    }
}

#[test]
fn editor_remove_duplicates_is_inert_in_a_rules_session() {
    use nokkvi_data::types::smart_criteria::ServerCaps;

    let mut app = test_app();
    app.rules_editor.caps_state =
        crate::state::CapsState::Fetched(ServerCaps::from_version_str("0.63.2"));
    app.session_user_id = "user-9".into();
    let _ = app.update(Message::SplitView(SplitViewMessage::EnterRulesMode {
        target: crate::app_message::RulesEntryTarget::Create,
    }));
    let editor = app.playlist_editor.as_mut().expect("rules session mounted");
    assert!(editor.rules_session().is_some());
    editor.songs = vec![
        make_queue_song("a", "Song a", "Artist", "Album"),
        make_queue_song("a", "Song a", "Artist", "Album"),
    ]
    .into();

    let _ = app.update(Message::Editor(EditorMessage::RemoveDuplicates));

    assert_eq!(
        editor_ids(&app),
        vec!["a", "a"],
        "rules sessions have no track buffer"
    );
}

#[test]
fn editor_remove_duplicates_clears_a_drag_in_progress() {
    let mut app = test_app();
    seeded_editor_with(&mut app, &["a", "b", "a"]);
    let _ = app.update(Message::Editor(EditorMessage::DragReorder(
        DragEvent::Picked { index: 2 },
    )));
    assert!(app.playlist_editor.as_ref().unwrap().drag_source.is_some());

    let _ = app.update(Message::Editor(EditorMessage::RemoveDuplicates));

    assert!(
        app.playlist_editor.as_ref().unwrap().drag_source.is_none(),
        "the picked row may be gone; a later drop must not replay it"
    );
}

#[test]
fn editor_remove_duplicates_toast_counts() {
    let mut app = test_app();
    seeded_editor_with(&mut app, &["a", "b", "a"]);
    let _ = app.update(Message::Editor(EditorMessage::RemoveDuplicates));
    assert_eq!(
        last_toast_text(&app).map(|(_, m)| m),
        Some("Removed 1 duplicate".to_string())
    );

    let mut app = test_app();
    seeded_editor_with(&mut app, &["a", "a", "a", "b", "b"]);
    let _ = app.update(Message::Editor(EditorMessage::RemoveDuplicates));
    assert_eq!(
        last_toast_text(&app).map(|(_, m)| m),
        Some("Removed 3 duplicates".to_string())
    );
}

#[test]
fn editor_hover_skips_the_prefetch_but_still_lands() {
    // Hover returns before the viewport prefetch (it arrives on every cursor
    // move), so the bookkeeping must still reach the editor's page state.
    use crate::widgets::{HoveredSlot, SlotListPageMessage};

    let mut app = test_app();
    seeded_editor(&mut app);
    let hover = HoveredSlot::Item {
        slot_index: 1,
        item_index: 1,
        items_len: 3,
    };
    let hovered = |app: &crate::Nokkvi| {
        app.playlist_editor
            .as_ref()
            .unwrap()
            .common
            .slot_list
            .hovered_slot
    };

    let _ = app.update(Message::Editor(EditorMessage::SlotList(
        SlotListPageMessage::HoverEnterSlot(hover),
    )));
    assert_eq!(hovered(&app), Some(hover));

    let _ = app.update(Message::Editor(EditorMessage::SlotList(
        SlotListPageMessage::HoverExitSlot(hover),
    )));
    assert_eq!(hovered(&app), None);
}

/// A return to the Tracks editor (a view switch) re-plans its rows' covers
/// like the other views, so a Track Artwork flip made in Settings, or a
/// resize while away, is drawn on the way back instead of after the first
/// scroll.
#[tokio::test]
async fn a_return_to_the_tracks_editor_warms_its_rows() {
    let (mut app, db_path) = crate::update::tests::library::test_app_with_shell().await;
    let mut editor = PlaylistEditorState::new(PlaylistEditState::new(
        "pl_1".into(),
        "Test Playlist".into(),
        String::new(),
        false,
        Vec::new(),
    ));
    editor.songs = make_queue_songs_with_art(3).into();
    app.playlist_editor = Some(editor);
    app.current_view = crate::View::Settings;

    let _ = app.handle_switch_view(crate::View::PlaylistEditor);

    assert!(
        app.artwork.album_art_pending.contains("album_s0"),
        "the rows' covers are claimed: {:?}",
        app.artwork.album_art_pending
    );
    drop(app);
    let _ = std::fs::remove_file(&db_path);
}

/// A rules session keeps its rows in its preview, not the Tracks buffer, so
/// the same return re-plans those: under Track's Own Cover each row's own
/// key is fetched, which nothing else does until the next rule edit.
#[tokio::test]
async fn a_return_to_the_rules_editor_warms_the_preview_rows() {
    use nokkvi_data::types::{
        player_settings::TrackArtwork,
        rules_session::RulesTarget,
        smart_criteria::{ServerCaps, SmartRules},
    };

    use crate::state::RulesSessionUi;

    let (mut app, db_path) = crate::update::tests::library::test_app_with_shell().await;
    let session = RulesSessionUi::open(
        RulesTarget::Create,
        SmartRules::new_empty(),
        ServerCaps::default(),
    );
    let mut editor = PlaylistEditorState::new_rules(
        PlaylistEditState::new(
            String::new(),
            "New".into(),
            String::new(),
            false,
            Vec::new(),
        ),
        session,
    );
    let mut row = make_queue_song("s1", "Song", "Artist", "Album");
    row.own_cover = Some("mf-s1".into());
    editor
        .rules_session_mut()
        .expect("a rules session")
        .preview
        .rows = vec![row];
    app.playlist_editor = Some(editor);
    app.settings.track_artwork = TrackArtwork::OwnCover;
    app.current_view = crate::View::Settings;

    let _ = app.handle_switch_view(crate::View::PlaylistEditor);

    assert!(
        app.artwork.album_art_pending.contains("mf-s1"),
        "the preview rows' own covers are claimed: {:?}",
        app.artwork.album_art_pending
    );
    drop(app);
    let _ = std::fs::remove_file(&db_path);
}
