//! M1 smart-awareness safety-layer handler tests.
//!
//! Every write path that would 403 against a smart playlist must refuse
//! politely BEFORE any editor mounts or network fires: the EditPlaylist
//! action, the queue-banner pencil, and the quick-add default-playlist
//! bypass. Driven through the full dispatcher (`app.update`) so each test
//! covers the real routing chain, asserting observable state only (editor
//! mount, dialog visibility, toast level/copy).

use nokkvi_data::types::toast::ToastLevel;

use crate::{
    Message,
    test_helpers::{home_app, test_app},
    views::{self, playlists::PlaylistContextEntry},
};

/// A library-list playlist entry with controllable smartness/ownership.
pub(super) fn playlist_row(
    id: &str,
    name: &str,
    smart: bool,
) -> nokkvi_data::backend::playlists::PlaylistUIViewData {
    nokkvi_data::backend::playlists::PlaylistUIViewData {
        is_starred: false,
        rating: None,
        id: id.into(),
        name: name.into(),
        comment: String::new(),
        duration: 0.0,
        song_count: 3,
        owner_name: "foogs".into(),
        public: true,
        updated_at: "T0".into(),
        artwork_album_ids: vec![],
        uploaded_image: None,
        is_smart: smart,
        rules: smart
            .then(|| serde_json::json!({ "all": [ { "is": { "loved": true } } ], "limit": 10 })),
        evaluated_at: smart.then(|| "2026-07-01T10:00:00Z".into()),
        is_file_backed: false,
        sync: false,
        owner_id: "user-9".into(),
        searchable_lower: name.to_lowercase(),
        image: Default::default(),
    }
}

fn seed_playlists(app: &mut crate::Nokkvi, rows: Vec<(&str, &str, bool)>) {
    let entries: Vec<_> = rows
        .into_iter()
        .map(|(id, name, smart)| playlist_row(id, name, smart))
        .collect();
    let count = entries.len();
    app.library.playlists.append_page(entries, count);
}

fn last_toast(app: &crate::Nokkvi) -> Option<(ToastLevel, String)> {
    app.toast
        .toasts
        .back()
        .map(|t| (t.level, t.message.clone()))
}

// --- EditPlaylist smart gate (dispatch site 1) ----------------------------

/// The Playlists-view EditPlaylist action on a smart row must never mount
/// the TRACKS editor — since M4 it routes into the RULES session instead
/// (the M1 interim toast was the placeholder for exactly this routing).
/// Without caps the refusal is the version toast; with caps + ownership
/// the rules session mounts.
#[test]
fn edit_playlist_on_smart_row_routes_to_rules() {
    // Caps unknown: refused with the version toast, nothing mounts.
    let mut app = test_app();
    seed_playlists(&mut app, vec![("sp1", "Never Played", true)]);
    let _ = app.update(Message::Playlists(
        views::PlaylistsMessage::PlaylistContextAction(0, PlaylistContextEntry::EditPlaylist),
    ));
    assert!(app.playlist_editor.is_none());
    assert_eq!(
        last_toast(&app).map(|(l, _)| l),
        Some(ToastLevel::Warning),
        "caps-unknown refusal is a warning"
    );

    // Caps fetched + owned: the RULES session mounts (never Tracks).
    let mut app = test_app();
    app.rules_editor.caps_state = crate::state::CapsState::Fetched(
        nokkvi_data::types::smart_criteria::ServerCaps::from_version_str("0.63.2"),
    );
    app.session_user_id = "user-9".into();
    seed_playlists(&mut app, vec![("sp1", "Never Played", true)]);
    let _ = app.update(Message::Playlists(
        views::PlaylistsMessage::PlaylistContextAction(0, PlaylistContextEntry::EditPlaylist),
    ));
    assert!(
        app.rules_session().is_some(),
        "a smart row's edit routes into the rules session"
    );
}

/// The same action on a regular row passes the gate silently (no refusal
/// toast), and the chained EnterEditMode still mounts the editor — the gate
/// must not over-block. (The mount rides a `Task::done` the test harness
/// doesn't execute, so the chained message is driven directly.)
#[test]
fn edit_playlist_on_regular_row_still_mounts_editor() {
    let mut app = test_app();
    seed_playlists(&mut app, vec![("pl1", "Road Trip", false)]);

    let _ = app.update(Message::Playlists(
        views::PlaylistsMessage::PlaylistContextAction(0, PlaylistContextEntry::EditPlaylist),
    ));
    assert!(
        app.toast.toasts.is_empty(),
        "the smart gate must stay silent on a regular row"
    );

    let _ = app.update(Message::SplitView(
        crate::app_message::SplitViewMessage::EnterEditMode {
            playlist_id: "pl1".into(),
            playlist_name: "Road Trip".into(),
            playlist_comment: String::new(),
            playlist_public: true,
        },
    ));
    assert!(
        app.playlist_editor.is_some(),
        "a regular playlist must still open the Tracks editor"
    );
}

/// The central backstop: even a direct EnterEditMode dispatch (the chained
/// create path) refuses a smart id.
#[test]
fn enter_edit_mode_backstop_refuses_smart_id() {
    let mut app = test_app();
    seed_playlists(&mut app, vec![("sp1", "Never Played", true)]);

    let _ = app.update(Message::SplitView(
        crate::app_message::SplitViewMessage::EnterEditMode {
            playlist_id: "sp1".into(),
            playlist_name: "Never Played".into(),
            playlist_comment: String::new(),
            playlist_public: true,
        },
    ));

    assert!(
        app.playlist_editor.is_none(),
        "the EnterEditMode backstop must refuse a smart id"
    );
    assert_eq!(
        last_toast(&app).map(|(l, _)| l),
        Some(ToastLevel::Warning),
        "the backstop refusal surfaces a warn toast"
    );
}

// --- Queue-banner pencil (dispatch site 2) --------------------------------

/// Banner pencil with a KNOWN-smart active playlist (fresh library hit):
/// since M4, routes into the RULES session — a Tracks editor never mounts
/// on a smart playlist.
#[test]
fn banner_pencil_on_known_smart_routes_to_rules() {
    let mut app = test_app();
    app.rules_editor.caps_state = crate::state::CapsState::Fetched(
        nokkvi_data::types::smart_criteria::ServerCaps::from_version_str("0.63.2"),
    );
    app.session_user_id = "user-9".into();
    seed_playlists(&mut app, vec![("sp1", "Never Played", true)]);
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::minimal(
        "sp1".into(),
        "Never Played".into(),
        String::new(),
    ));

    let _ = app.update(Message::Queue(views::QueueMessage::EditPlaylist));

    assert!(
        app.rules_session().is_some(),
        "the pencil on a known-smart playlist lands in the rules session"
    );
}

/// Banner pencil with `smart: None` and no library hit (Harbour-played /
/// restored session): the M4 just-in-time meta fetch disambiguates BEFORE
/// routing — nothing mounts synchronously and no refusal toast fires (the
/// M1 interim refusal was replaced by this lane).
#[test]
fn banner_pencil_with_unknown_smartness_fetches_before_routing() {
    let mut app = test_app();
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::minimal(
        "mystery".into(),
        "Played From Harbour".into(),
        String::new(),
    ));

    let _ = app.update(Message::Queue(views::QueueMessage::EditPlaylist));

    assert!(
        app.playlist_editor.is_none(),
        "unknown smartness must never mount ANY editor synchronously — the \
         JIT fetch resolves the kind first (no late 403s)"
    );
    assert!(
        app.toast.toasts.is_empty(),
        "the fetch lane refuses nothing up front"
    );
}

/// Banner pencil with a known-REGULAR playlist keeps working (fresh library
/// hit says regular even though the context itself is minimal): no refusal
/// toast fires, and the chained EnterEditMode mounts.
#[test]
fn banner_pencil_on_known_regular_still_opens_editor() {
    let mut app = test_app();
    seed_playlists(&mut app, vec![("pl1", "Road Trip", false)]);
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::minimal(
        "pl1".into(),
        "Road Trip".into(),
        String::new(),
    ));

    let _ = app.update(Message::Queue(views::QueueMessage::EditPlaylist));
    assert!(
        app.toast.toasts.is_empty(),
        "a known-regular pencil press must not toast a refusal"
    );

    let _ = app.update(Message::SplitView(
        crate::app_message::SplitViewMessage::EnterEditMode {
            playlist_id: "pl1".into(),
            playlist_name: "Road Trip".into(),
            playlist_comment: String::new(),
            playlist_public: true,
        },
    ));
    assert!(
        app.playlist_editor.is_some(),
        "a known-regular active playlist must still open the editor"
    );
}

// --- Quick-add default-playlist bypass ------------------------------------

/// Quick-add with a SMART default playlist: the bypass refuses with the
/// smart-specific toast and falls through to the (smart-filtered) dialog.
#[test]
fn quick_add_smart_default_toasts_and_opens_dialog() {
    let mut app = test_app();
    app.settings.quick_add_to_playlist = true;
    app.settings.default_playlist_id = Some("sp1".into());
    app.settings.default_playlist_name = "Never Played".into();

    let triples = vec![
        ("sp1".to_owned(), "Never Played".to_owned(), true),
        ("pl1".to_owned(), "Road Trip".to_owned(), false),
    ];
    let _ = app.update(Message::PlaylistsFetchedForAddToPlaylist {
        playlists: triples,
        song_ids: vec!["song1".into()],
        quick_add: app.quick_add_target(),
    });

    let (level, msg) = last_toast(&app).expect("smart-default toast expected");
    assert_eq!(level, ToastLevel::Warning);
    assert!(
        msg.contains("smart"),
        "the smart case must be labeled as smart, got: {msg}"
    );
    assert!(
        app.text_input_dialog.visible,
        "the picker dialog must open so the add can still complete"
    );
}

/// Quick-add whose default id is ABSENT from the fetched list: the
/// distinguishable "unavailable" toast (never mislabeled as smart) + dialog.
#[test]
fn quick_add_missing_default_toasts_unavailable() {
    let mut app = test_app();
    app.settings.quick_add_to_playlist = true;
    app.settings.default_playlist_id = Some("gone".into());
    app.settings.default_playlist_name = "Deleted One".into();

    let triples = vec![("pl1".to_owned(), "Road Trip".to_owned(), false)];
    let _ = app.update(Message::PlaylistsFetchedForAddToPlaylist {
        playlists: triples,
        song_ids: vec!["song1".into()],
        quick_add: app.quick_add_target(),
    });

    let (level, msg) = last_toast(&app).expect("unavailable toast expected");
    assert_eq!(level, ToastLevel::Warning);
    assert!(
        msg.contains("unavailable"),
        "the missing case must say unavailable, got: {msg}"
    );
    assert!(
        !msg.contains("smart"),
        "the missing case must never be mislabeled as smart, got: {msg}"
    );
    assert!(app.text_input_dialog.visible);
}

// --- File-backed honesty copy ---------------------------------------------

/// Deleting a file-backed playlist extends the confirm with the honest
/// resurrect note; a regular playlist's confirm stays note-free.
#[test]
fn delete_confirm_notes_file_backed_resurrection() {
    let mut app = test_app();
    let mut file_backed = playlist_row("fb1", "Movie Soundtracks", true);
    file_backed.is_file_backed = true;
    file_backed.sync = true;
    app.library.playlists.append_page(vec![file_backed], 1);

    let _ = app.update(Message::Playlists(
        views::PlaylistsMessage::PlaylistContextAction(0, PlaylistContextEntry::Delete),
    ));
    assert!(app.text_input_dialog.visible);
    let note = app
        .text_input_dialog
        .note
        .as_deref()
        .expect("file-backed delete must carry the resurrect note");
    assert!(note.contains("return on the next scan"), "got: {note}");

    // Regular playlist: no note.
    let mut app = test_app();
    seed_playlists(&mut app, vec![("pl1", "Road Trip", false)]);
    let _ = app.update(Message::Playlists(
        views::PlaylistsMessage::PlaylistContextAction(0, PlaylistContextEntry::Delete),
    ));
    assert!(app.text_input_dialog.visible);
    assert_eq!(
        app.text_input_dialog.note, None,
        "a regular delete confirm carries no file note"
    );
}

/// Renaming a synced file-backed playlist carries the truthful residual
/// note (rules re-sync) — and NEVER a false resurrection warning.
#[test]
fn rename_dialog_notes_rules_resync_for_synced_file() {
    let mut app = test_app();
    let mut file_backed = playlist_row("fb1", "Movie Soundtracks", true);
    file_backed.is_file_backed = true;
    file_backed.sync = true;
    app.library.playlists.append_page(vec![file_backed], 1);

    let _ = app.update(Message::Playlists(
        views::PlaylistsMessage::PlaylistContextAction(0, PlaylistContextEntry::Rename),
    ));
    assert!(app.text_input_dialog.visible);
    let note = app
        .text_input_dialog
        .note
        .as_deref()
        .expect("synced file-backed rename must carry the residual note");
    assert!(
        note.contains("rules keep overwriting"),
        "the note states the TRUE residual (rules re-sync), got: {note}"
    );
    assert!(
        !note.contains("return"),
        "rename must never claim resurrection — scan re-sync preserves the API-set name"
    );

    // A detached (sync=false) file-backed playlist renames without the note.
    let mut app = test_app();
    let mut detached = playlist_row("fb2", "Detached", true);
    detached.is_file_backed = true;
    detached.sync = false;
    app.library.playlists.append_page(vec![detached], 1);
    let _ = app.update(Message::Playlists(
        views::PlaylistsMessage::PlaylistContextAction(0, PlaylistContextEntry::Rename),
    ));
    assert_eq!(app.text_input_dialog.note, None);
}

// --- Editor comment reserved-prefix strip ---------------------------------

/// Typing a comment that begins with the draft-marker prefix strips it and
/// surfaces the reserved-prefix diagnostic; prose mentions elsewhere in the
/// comment are untouched.
#[test]
fn editor_comment_strips_reserved_prefix() {
    let mut app = test_app();
    app.playlist_editor = Some(crate::state::PlaylistEditorState::new(
        nokkvi_data::types::playlist_edit::PlaylistEditState::new(
            "pl1".into(),
            "Road Trip".into(),
            String::new(),
            true,
            Vec::new(),
        ),
    ));

    let _ = app.update(Message::Editor(
        crate::app_message::EditorMessage::CommentChanged("nokkvi-draft/1 pid=1 ts=2".into()),
    ));
    let editor = app.playlist_editor.as_ref().expect("editor stays mounted");
    assert_eq!(
        editor.edit.playlist_comment, "1 pid=1 ts=2",
        "the reserved prefix must be stripped from the stored comment"
    );
    let (level, msg) = last_toast(&app).expect("reserved-prefix diagnostic expected");
    assert_eq!(level, ToastLevel::Info);
    assert!(msg.contains("reserved"), "got: {msg}");

    // A prose mention that does not LEAD the comment is untouched.
    let _ = app.update(Message::Editor(
        crate::app_message::EditorMessage::CommentChanged("about nokkvi-draft/ markers".into()),
    ));
    let editor = app.playlist_editor.as_ref().expect("editor stays mounted");
    assert_eq!(editor.edit.playlist_comment, "about nokkvi-draft/ markers");
}

// --- M2b/c: expansion child context menus + remove-from-playlist -----------

use crate::{test_helpers::make_song, widgets::context_menu::LibraryContextEntry};

/// Seed an expanded playlist (index 0 in the library) with three children.
/// Flattened rows: [parent pl, child s1, child s2, child s3].
fn seed_expanded_playlist(app: &mut crate::Nokkvi, smart: bool) {
    seed_playlists(app, vec![("pl1", "Road Trip", smart)]);
    app.playlists_page.expansion.expanded_id = Some("pl1".into());
    app.playlists_page.expansion.children = vec![
        make_song("s1", "Song One", "Artist"),
        make_song("s2", "Song Two", "Artist"),
        make_song("s3", "Song Three", "Artist"),
    ]
    .into();
}

/// Child AddToPlaylist resolves the batch and returns the add-to-playlist
/// row action — the arm that shipped as a rendered no-op before M2.
#[test]
fn child_add_to_playlist_returns_batch_action() {
    let mut app = test_app();
    seed_expanded_playlist(&mut app, false);
    let playlists: Vec<_> = app.library.playlists.iter().cloned().collect();

    let (_task, action) = app.playlists_page.update(
        views::PlaylistsMessage::ContextMenuAction(1, LibraryContextEntry::AddToPlaylist),
        playlists.len(),
        &playlists,
    );

    match action {
        views::PlaylistsAction::Row(views::RowAction::AddToPlaylist(payload)) => {
            assert_eq!(payload.items.len(), 1, "one clicked child → one batch item");
        }
        other => panic!("expected an add-to-playlist row action, got {other:?}"),
    }
}

/// Child AddToMix seeds the Trawl crate through the full dispatcher —
/// the playlists CHILD lane (the parent lane is pinned in trawl_menu.rs).
#[test]
fn child_add_to_mix_seeds_crate() {
    let mut app = test_app();
    seed_expanded_playlist(&mut app, false);

    let _ = app.update(Message::Playlists(
        views::PlaylistsMessage::ContextMenuAction(2, LibraryContextEntry::AddToMix),
    ));

    let keys: Vec<_> = app
        .trawl
        .mix
        .seeds
        .iter()
        .map(|s| s.key().1.to_string())
        .collect();
    assert_eq!(keys, vec!["s2"], "the clicked child must seed the crate");
}

/// RemoveFromPlaylist resolves the parent id + the 1-based ORDINAL (never
/// the song id — duplicates make ids ambiguous) + the verify-read token.
#[test]
fn child_remove_from_playlist_resolves_ordinal_position() {
    let mut app = test_app();
    seed_expanded_playlist(&mut app, false);
    let playlists: Vec<_> = app.library.playlists.iter().cloned().collect();

    let (_task, action) = app.playlists_page.update(
        views::PlaylistsMessage::ContextMenuAction(3, LibraryContextEntry::RemoveFromPlaylist),
        playlists.len(),
        &playlists,
    );

    match action {
        views::PlaylistsAction::RemoveTrackFromPlaylist {
            playlist_id,
            song_id,
            position,
        } => {
            assert_eq!(playlist_id, "pl1");
            assert_eq!(song_id, "s3", "the verify-read token is the clicked song");
            assert_eq!(
                position, 3,
                "flattened row 3 = child ordinal 2 = wire position 3"
            );
        }
        other => panic!("expected RemoveTrackFromPlaylist, got {other:?}"),
    }
}

/// The settle lane toasts by outcome: removed ⇒ success; changed ⇒ the
/// "refresh and retry" warning. Both refresh (task shape not asserted).
#[test]
fn track_removal_settled_toasts_by_outcome() {
    let mut app = test_app();
    seed_expanded_playlist(&mut app, false);
    let _ = app.update(Message::Playlists(
        views::PlaylistsMessage::TrackRemovalSettled {
            playlist_id: "pl1".into(),
            removed: true,
        },
    ));
    assert_eq!(
        last_toast(&app).map(|(l, _)| l),
        Some(ToastLevel::Success),
        "a confirmed removal toasts success"
    );

    let mut app = test_app();
    seed_expanded_playlist(&mut app, false);
    let _ = app.update(Message::Playlists(
        views::PlaylistsMessage::TrackRemovalSettled {
            playlist_id: "pl1".into(),
            removed: false,
        },
    ));
    let (level, msg) = last_toast(&app).expect("changed lane must toast");
    assert_eq!(level, ToastLevel::Warning);
    assert!(msg.contains("refresh and retry"), "got: {msg}");
}

/// `playlist_child_entries` hides the destructive entry for smart parents
/// and keeps the shared entries in both forms.
#[test]
fn playlist_child_entries_gate_remove_on_smart_parent() {
    use crate::widgets::context_menu::playlist_child_entries;
    let regular = playlist_child_entries(false);
    assert!(
        regular
            .iter()
            .any(|e| matches!(e, LibraryContextEntry::RemoveFromPlaylist)),
        "regular parents offer Remove from Playlist"
    );
    let smart = playlist_child_entries(true);
    assert!(
        !smart
            .iter()
            .any(|e| matches!(e, LibraryContextEntry::RemoveFromPlaylist)),
        "smart parents must never offer Remove from Playlist (server rejects it)"
    );
    for entries in [&regular, &smart] {
        for required in [
            entries
                .iter()
                .any(|e| matches!(e, LibraryContextEntry::ShufflePlay)),
            entries
                .iter()
                .any(|e| matches!(e, LibraryContextEntry::AddToQueue)),
            entries
                .iter()
                .any(|e| matches!(e, LibraryContextEntry::AddToPlaylist)),
            entries
                .iter()
                .any(|e| matches!(e, LibraryContextEntry::AddToMix)),
            entries
                .iter()
                .any(|e| matches!(e, LibraryContextEntry::GetInfo)),
        ] {
            assert!(required, "shared child entries must survive in both forms");
        }
    }
}

// --- M2d: duplicate-name warning on create dialogs -------------------------

/// Typing an existing name (any case, padded) into a playlist-create dialog
/// surfaces the dimmed duplicate note; a fresh name clears it. Warn-only —
/// submission stays possible (a duplicate name is legal server-side).
#[test]
fn create_dialog_warns_on_duplicate_name() {
    let mut app = test_app();
    app.text_input_dialog
        .open_save_playlist(&[("pl1".to_owned(), "Road Trip".to_owned(), false)]);

    let _ = app.update(Message::TextInputDialog(
        crate::widgets::text_input_dialog::TextInputDialogMessage::ValueChanged(
            "  road trip ".into(),
        ),
    ));
    let note = app
        .text_input_dialog
        .note
        .as_deref()
        .expect("duplicate name must surface the note");
    assert!(note.contains("Road Trip"), "got: {note}");

    let _ = app.update(Message::TextInputDialog(
        crate::widgets::text_input_dialog::TextInputDialogMessage::ValueChanged(
            "Fresh Name".into(),
        ),
    ));
    assert_eq!(
        app.text_input_dialog.note, None,
        "a fresh name clears the warning"
    );
}

// --- Ask before adding songs a playlist already has --------------------------

fn conflict(song_ids: &[&str], present: &[&str]) -> Message {
    Message::PlaylistAppendConflict {
        playlist_id: "pl1".into(),
        playlist_name: "Road Trip".into(),
        song_ids: song_ids.iter().map(|id| (*id).to_string()).collect(),
        present: present.iter().map(|id| (*id).to_string()).collect(),
    }
}

#[test]
fn append_conflict_opens_the_confirm_with_the_box_checked() {
    let mut app = home_app();

    let _ = app.update(conflict(&["a", "b", "c", "d", "e"], &["b", "d"]));

    let dialog = &app.text_input_dialog;
    assert!(dialog.visible && dialog.confirmation_only);
    assert_eq!(dialog.title, "Add to Playlist");
    assert_eq!(
        dialog.confirmation_message,
        "2 of 5 songs are already in \"Road Trip\"."
    );
    assert!(dialog.skip_duplicates, "the box starts checked");
    assert_eq!(dialog.skip_duplicates_offer(), Some(2));
    assert_eq!(dialog.submit_label(), "Add");
    assert!(!dialog.is_destructive());
}

#[test]
fn append_conflict_with_every_song_there_offers_add_anyway() {
    let mut app = home_app();
    let _ = app.update(conflict(
        &["a", "b", "c", "d", "e"],
        &["a", "b", "c", "d", "e"],
    ));
    assert_eq!(
        app.text_input_dialog.confirmation_message,
        "All 5 songs are already in \"Road Trip\"."
    );
    assert_eq!(app.text_input_dialog.skip_duplicates_offer(), None);
    assert_eq!(app.text_input_dialog.submit_label(), "Add anyway");

    let mut app = home_app();
    let _ = app.update(conflict(&["a"], &["a"]));
    assert_eq!(
        app.text_input_dialog.confirmation_message,
        "This song is already in \"Road Trip\"."
    );
    assert_eq!(app.text_input_dialog.submit_label(), "Add anyway");
}

#[test]
fn append_conflict_box_toggles() {
    use crate::widgets::text_input_dialog::TextInputDialogMessage;

    let mut app = home_app();
    let _ = app.update(conflict(&["a", "b"], &["a"]));

    let _ = app.update(Message::TextInputDialog(
        TextInputDialogMessage::SkipDuplicatesToggled(false),
    ));
    assert!(!app.text_input_dialog.skip_duplicates);
    let _ = app.update(Message::TextInputDialog(
        TextInputDialogMessage::SkipDuplicatesToggled(true),
    ));
    assert!(app.text_input_dialog.skip_duplicates);
}

#[test]
fn append_conflict_cancel_adds_nothing() {
    use crate::widgets::text_input_dialog::TextInputDialogMessage;

    let mut app = home_app();
    let _ = app.update(conflict(&["a", "b"], &["a"]));
    assert!(app.text_input_dialog.visible, "the confirm opened");

    let _ = app.update(Message::TextInputDialog(TextInputDialogMessage::Cancel));

    assert!(!app.text_input_dialog.visible);
    assert!(app.text_input_dialog.action.is_none(), "no add left behind");
}

/// A conflict that arrives while the user works in another dialog never
/// replaces it: a click meant for that dialog would confirm the add.
#[test]
fn append_conflict_leaves_an_open_dialog_alone() {
    let mut app = home_app();
    app.text_input_dialog
        .open_delete_confirmation("pl9".into(), "Old Mix".into(), false);

    let _ = app.update(conflict(&["a", "b"], &["a"]));

    assert_eq!(app.text_input_dialog.title, "Delete Playlist");
    assert!(matches!(
        app.text_input_dialog.action,
        Some(crate::widgets::text_input_dialog::TextInputDialogAction::DeletePlaylist(..))
    ));
    let (level, message) = last_toast(&app).expect("a toast says nothing was added");
    assert_eq!(level, ToastLevel::Warning);
    assert_eq!(
        message,
        "Nothing added to 'Road Trip': some of the songs are already there"
    );
}

/// Dialogs draw over every other modal, so a conflict that lands over one
/// (EQ, a picker, Trawl, ...) would put its Add button where the user was
/// about to click: it only toasts, whichever modal is up.
#[test]
fn append_conflict_never_opens_over_another_modal() {
    for modal in crate::update::modals::ActiveModal::STACK {
        let mut app = home_app();
        super::modals::open_modal(&mut app, modal);

        let _ = app.update(conflict(&["a", "b"], &["a"]));

        assert_eq!(app.top_modal(), Some(modal), "{modal:?} stays on top");
        let (level, message) = last_toast(&app).expect("a toast says nothing was added");
        assert_eq!(level, ToastLevel::Warning, "over {modal:?}");
        assert_eq!(
            message,
            "Nothing added to 'Road Trip': some of the songs are already there"
        );
    }
}

/// A conflict that lands after a logout opens nothing on the login screen.
#[test]
fn append_conflict_after_logout_is_dropped() {
    let mut app = test_app();
    assert_eq!(app.screen, crate::Screen::Login);

    let _ = app.update(conflict(&["a", "b"], &["a"]));

    assert!(!app.text_input_dialog.visible);
}

/// A regular default playlist takes the quick-add path with no dialog: the
/// duplicate check runs in the add task and only a conflict opens one.
#[test]
fn quick_add_to_a_regular_default_opens_no_dialog() {
    let mut app = test_app();
    app.settings.quick_add_to_playlist = true;
    app.settings.default_playlist_id = Some("pl1".into());
    app.settings.default_playlist_name = "Road Trip".into();

    let triples = vec![("pl1".to_owned(), "Road Trip".to_owned(), false)];
    let _ = app.update(Message::PlaylistsFetchedForAddToPlaylist {
        playlists: triples,
        song_ids: vec!["song1".into()],
        quick_add: app.quick_add_target(),
    });

    assert!(!app.text_input_dialog.visible);
    assert!(last_toast(&app).is_none(), "no warning on the happy path");
}

#[test]
fn appended_toast_counts_songs_and_skips() {
    use crate::app_message::PlaylistMutation;

    let appended = |added, skipped| {
        PlaylistMutation::Appended {
            name: "Road Trip".into(),
            id: "pl1".into(),
            added,
            skipped,
        }
        .to_string()
    };
    assert_eq!(appended(3, 0), "Added 3 songs to 'Road Trip'");
    assert_eq!(appended(1, 0), "Added 1 song to 'Road Trip'");
    assert_eq!(
        appended(3, 2),
        "Added 3 songs to 'Road Trip' (2 already there)"
    );
    assert_eq!(
        appended(1, 1),
        "Added 1 song to 'Road Trip' (1 already there)"
    );
    // The confirm's skip can find every song there by add time.
    assert_eq!(
        appended(0, 2),
        "Nothing added to 'Road Trip' (2 already there)"
    );
}

// --- Two adds to one playlist never check at the same time -------------------

/// What the views draw their row menus from: Quick Add's playlist is there only
/// while it is on and a default is set.
#[test]
fn row_menus_name_the_quick_add_playlist() {
    let mut app = test_app();
    for (on, id, named) in [
        (true, Some("pl1"), Some("Road Trip")),
        (false, Some("pl1"), None),
        (true, None, None),
    ] {
        app.settings.quick_add_to_playlist = on;
        app.settings.default_playlist_id = id.map(str::to_owned);
        app.settings.default_playlist_name = "Road Trip".into();
        assert_eq!(app.row_menus().quick_add, named, "on: {on}, id: {id:?}");
    }
}

/// The default playlist renamed on the server: the next load of the list
/// brings the new name into the menus, and it is saved.
#[test]
fn a_renamed_default_playlist_keeps_its_name_up_to_date() {
    use crate::app_message::PlaylistsLoaderMessage;
    let mut session = crate::test_session::Session::start();
    let app = &mut session.app;
    app.settings.quick_add_to_playlist = true;
    app.settings.default_playlist_id = Some("pl2".into());
    app.settings.default_playlist_name = "Road Trip".into();
    seed_playlists(
        app,
        vec![("pl1", "Other", false), ("pl2", "Long Drive", false)],
    );
    let rows: Vec<_> = app.library.playlists.iter().cloned().collect();
    app.current_view = crate::View::Settings;
    app.settings_page.active_category = crate::views::settings::SettingsTab::Playback;
    session.send(Message::PlaylistsLoader(PlaylistsLoaderMessage::Loaded(
        Ok(rows),
        2,
        None,
        true,
    )));
    assert_eq!(session.app.row_menus().quick_add, Some("Long Drive"));
    let shown = format!("{:?}", session.app.settings_page.cached_entries);
    assert!(shown.contains("Long Drive"), "the open Settings page");
    session.until("the new name is saved", |s| {
        let saved = s.saved();
        saved.default_playlist_id.as_deref() == Some("pl2")
            && saved.default_playlist_name == "Long Drive"
    });
}

/// An add reads the whole list of playlists, so a new name is noticed there
/// too, and the add goes by it.
#[test]
fn an_add_notices_that_the_default_playlist_was_renamed() {
    let mut app = home_app();
    app.settings.quick_add_to_playlist = true;
    app.settings.default_playlist_id = Some("pl1".into());
    app.settings.default_playlist_name = "Old Name".into();
    let landing = Message::PlaylistsFetchedForAddToPlaylist {
        playlists: vec![
            ("pl2".to_owned(), "Gym".to_owned(), false),
            ("pl1".to_owned(), "Road Trip".to_owned(), false),
        ],
        song_ids: vec!["song1".into()],
        quick_add: app.quick_add_target(),
    };
    // The second add waits for the first, and shows what it goes by.
    let _ = app.update(landing.clone());
    let _ = app.update(landing);
    assert_eq!(app.row_menus().quick_add, Some("Road Trip"));
    let waiting = format!("{:?}", app.playlist_appends);
    assert!(
        waiting.contains(r#"playlist_name: "Road Trip""#),
        "{waiting}"
    );
}

/// Quick-add `song_ids` to the default playlist "pl1" (the add task itself
/// needs a live session, so tests drive the bookkeeping around it).
fn quick_add(app: &mut crate::Nokkvi, song_ids: &[&str]) {
    app.settings.quick_add_to_playlist = true;
    app.settings.default_playlist_id = Some("pl1".into());
    app.settings.default_playlist_name = "Road Trip".into();
    let triples = vec![("pl1".to_owned(), "Road Trip".to_owned(), false)];
    let _ = app.update(Message::PlaylistsFetchedForAddToPlaylist {
        playlists: triples,
        song_ids: song_ids.iter().map(|id| (*id).to_string()).collect(),
        quick_add: app.quick_add_target(),
    });
}

fn finished(ticket: u64, then: Message) -> Message {
    Message::PlaylistAppendFinished {
        playlist_id: "pl1".into(),
        ticket,
        then: Box::new(then),
    }
}

/// Two fast quick-adds of the same song: the second must not run its own
/// duplicate check while the first is still in flight (both would pass and
/// the song would land twice). It waits, and starts once the first is done,
/// so its check sees the first add.
#[test]
fn a_second_quick_add_waits_for_the_first_to_finish() {
    let mut app = home_app();
    quick_add(&mut app, &["song1"]);
    let first = app
        .playlist_appends
        .running_ticket("pl1")
        .expect("the first add is in flight");

    quick_add(&mut app, &["song1"]);
    assert_eq!(
        app.playlist_appends.running_ticket("pl1"),
        Some(first),
        "the second add must not start while the first runs"
    );
    let waiting = app.playlist_appends.waiting("pl1");
    assert_eq!(waiting.len(), 1, "the second add is deferred");
    assert_eq!(waiting[0].song_ids, vec!["song1".to_string()]);

    // The first add lands; its outcome is handled and the second starts.
    let _ = app.update(finished(first, Message::NoOp));
    let second = app
        .playlist_appends
        .running_ticket("pl1")
        .expect("the deferred add now runs");
    assert_ne!(second, first);
    assert!(app.playlist_appends.waiting("pl1").is_empty());

    let _ = app.update(finished(second, Message::NoOp));
    assert_eq!(app.playlist_appends.running_ticket("pl1"), None);
}

/// The picker dialog's Add takes the same gate as quick-add.
#[test]
fn the_picker_add_waits_behind_a_running_quick_add() {
    use crate::widgets::text_input_dialog::{PlaylistOption, TextInputDialogMessage};

    let mut app = home_app();
    quick_add(&mut app, &["song1"]);
    let first = app
        .playlist_appends
        .running_ticket("pl1")
        .expect("in flight");

    app.text_input_dialog.open_add_to_playlist(
        &[("pl1".to_owned(), "Road Trip".to_owned(), false)],
        vec!["song1".into()],
    );
    let _ = app.update(Message::TextInputDialog(
        TextInputDialogMessage::PlaylistSelected(PlaylistOption::Existing {
            id: "pl1".into(),
            name: "Road Trip".into(),
        }),
    ));
    let _ = app.update(Message::TextInputDialog(TextInputDialogMessage::Submit));
    assert!(!app.text_input_dialog.visible, "the picker closed on Add");

    assert_eq!(app.playlist_appends.running_ticket("pl1"), Some(first));
    assert_eq!(app.playlist_appends.waiting("pl1").len(), 1);
}

/// An add whose outcome is an expired session drops the adds waiting behind
/// it: the session they were asked in is gone.
#[test]
fn a_session_expired_outcome_drops_the_waiting_adds() {
    let mut app = home_app();
    quick_add(&mut app, &["song1"]);
    let first = app
        .playlist_appends
        .running_ticket("pl1")
        .expect("in flight");
    quick_add(&mut app, &["song2"]);

    let _ = app.update(finished(first, Message::SessionExpired));

    assert_eq!(app.screen, crate::Screen::Login);
    assert_eq!(app.playlist_appends.running_ticket("pl1"), None);
    assert!(app.playlist_appends.waiting("pl1").is_empty());
}

/// The outcome carried by the finish message is still handled: a conflict
/// opens the confirm as before.
#[test]
fn a_finished_add_still_handles_its_outcome() {
    let mut app = home_app();
    quick_add(&mut app, &["a", "b"]);
    let first = app
        .playlist_appends
        .running_ticket("pl1")
        .expect("in flight");

    let _ = app.update(finished(first, conflict(&["a", "b"], &["a"])));

    assert!(app.text_input_dialog.visible, "the confirm opens");
    assert_eq!(app.playlist_appends.running_ticket("pl1"), None);
}

/// The confirm's "Add" with the skip box checked goes through the same
/// queued add as every other path: it waits for an add already running on
/// the playlist and re-checks at add time, so a song that other add put
/// there while the confirm was open is not added again.
#[test]
fn a_confirmed_skip_add_waits_its_turn_and_rechecks() {
    use crate::{state::DuplicatePolicy, widgets::text_input_dialog::TextInputDialogMessage};

    let mut app = home_app();
    // Add #1's check found "a" there and asks.
    let _ = app.update(conflict(&["a", "b"], &["a"]));
    assert!(app.text_input_dialog.visible, "the confirm is open");
    // Meanwhile add #2 (a quick-add of "b") starts on the same playlist.
    quick_add(&mut app, &["b"]);
    let running = app
        .playlist_appends
        .running_ticket("pl1")
        .expect("add #2 is in flight");

    // The user confirms with the box checked.
    assert!(app.text_input_dialog.skip_duplicates);
    let _ = app.update(Message::TextInputDialog(TextInputDialogMessage::Submit));
    assert!(!app.text_input_dialog.visible, "the confirm closed");

    assert_eq!(
        app.playlist_appends.running_ticket("pl1"),
        Some(running),
        "add #2 keeps running; the confirmed add must not write beside it"
    );
    let waiting = app.playlist_appends.waiting("pl1");
    assert_eq!(waiting.len(), 1, "the confirmed add waits its turn");
    assert_eq!(waiting[0].policy, DuplicatePolicy::Skip);
    assert_eq!(
        waiting[0].song_ids,
        vec!["a".to_string(), "b".to_string()],
        "the whole batch goes in: the check at add time decides what to skip"
    );
}

/// "Add anyway" (everything already there) and "Add" with the box unchecked
/// both add every song, through the same gate.
#[test]
fn add_anyway_and_an_unchecked_box_add_everything_through_the_gate() {
    use crate::{state::DuplicatePolicy, widgets::text_input_dialog::TextInputDialogMessage};

    let mut app = home_app();
    quick_add(&mut app, &["z"]);
    let _ = app.update(conflict(&["a"], &["a"]));
    assert_eq!(app.text_input_dialog.submit_label(), "Add anyway");
    let _ = app.update(Message::TextInputDialog(TextInputDialogMessage::Submit));
    let waiting = app.playlist_appends.waiting("pl1");
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].policy, DuplicatePolicy::AddAll);
    assert_eq!(waiting[0].song_ids, vec!["a".to_string()]);

    let mut app = home_app();
    quick_add(&mut app, &["z"]);
    let _ = app.update(conflict(&["a", "b"], &["a"]));
    let _ = app.update(Message::TextInputDialog(
        TextInputDialogMessage::SkipDuplicatesToggled(false),
    ));
    let _ = app.update(Message::TextInputDialog(TextInputDialogMessage::Submit));
    let waiting = app.playlist_appends.waiting("pl1");
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].policy, DuplicatePolicy::AddAll);
    assert_eq!(waiting[0].song_ids, vec!["a".to_string(), "b".to_string()]);
}

/// A playlist fetch that lands after logout must not start an add: with no
/// session the add task is never sent, so no finish would ever free the
/// playlist and every later add to it would wait forever.
#[test]
fn a_quick_add_landing_after_logout_starts_nothing() {
    let mut app = test_app();
    app.screen = crate::Screen::Login;

    quick_add(&mut app, &["song1"]);

    assert_eq!(app.playlist_appends.running_ticket("pl1"), None);
    assert!(app.playlist_appends.waiting("pl1").is_empty());
}

/// Remove from Playlist takes out the song that was clicked. When the songs
/// moved on the server since, another one stands at that place: nothing is
/// removed. A song whose file is missing isn't on show, but the server counts
/// it: the third song shown is stored fourth, and the one before it went.
#[test]
fn remove_from_playlist_takes_no_other_song_than_the_one_clicked() {
    use crate::test_session::Session;

    const GONE: &str = "gone";
    for (stored, removes) in [
        (vec!["s1", "s2", "s3"], Some("3")),
        (vec!["s3", "s1", "s2"], None),
        (vec![GONE, "s1", "s2", "s3"], Some("4")),
        (vec!["s1", "s2"], None),
    ] {
        let rows = stored.clone();
        let mut session = Session::answering(move |request| {
            if request.is("GET", "/api/playlist/pl1/tracks") {
                assert_eq!(request.param("missing").as_deref(), Some("false"));
                let at = |key| request.param(key).and_then(|v| v.parse::<usize>().ok());
                let (start, end) = (at("_start").unwrap(), at("_end").unwrap());
                let shown: Vec<_> = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, id)| **id != GONE)
                    .skip(start)
                    .take(end - start)
                    .map(|(i, id)| {
                        serde_json::json!({
                            "id": (i + 1).to_string(), "mediaFileId": id, "title": id
                        })
                    })
                    .collect();
                return Some(serde_json::json!(shown).to_string());
            }
            // Navidrome echoes the position it removed.
            (request.method == "DELETE")
                .then(|| serde_json::json!({ "id": request.param("id") }).to_string())
        });
        seed_expanded_playlist(&mut session.app, false);

        let clicked = LibraryContextEntry::RemoveFromPlaylist;
        let sent = session.send(Message::Playlists(
            views::PlaylistsMessage::ContextMenuAction(3, clicked),
        ));

        let removed = sent.iter().find_map(|message| match message {
            Message::Playlists(views::PlaylistsMessage::TrackRemovalSettled {
                removed, ..
            }) => Some(*removed),
            _ => None,
        });
        assert_eq!(removed, Some(removes.is_some()), "{stored:?}: {sent:?}");
        let deleted: Vec<_> = session
            .server
            .requests()
            .iter()
            .filter(|request| request.method == "DELETE")
            .map(|request| (request.path.clone(), request.param("id")))
            .collect();
        let expected: Vec<_> = removes
            .map(|at| ("/api/playlist/pl1/tracks".to_owned(), Some(at.to_owned())))
            .into_iter()
            .collect();
        assert_eq!(deleted, expected, "{stored:?}");
    }
}
