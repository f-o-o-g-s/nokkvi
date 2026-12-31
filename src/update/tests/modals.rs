//! Root modal registry tests: the stacking order and `top_modal()`.
//!
//! Assertions target observable `Nokkvi` state only (`test_app()` has no
//! `AppService`).

use crate::{
    Nokkvi,
    test_helpers::{make_album, test_app},
    update::modals::ActiveModal,
    widgets::EqModalMessage,
};

/// Open `modal` the way its own state reads open.
pub(super) fn open_modal(app: &mut Nokkvi, modal: ActiveModal) {
    match modal {
        ActiveModal::TextInputDialog => app.text_input_dialog.visible = true,
        ActiveModal::Eq => app.eq_modal.open = true,
        ActiveModal::About => app.about_modal.visible = true,
        ActiveModal::Info => app.info_modal.open(
            nokkvi_data::types::info_modal::InfoModalItem::from_album_view_data(
                &make_album("a1", "One", "X"),
                None,
            ),
        ),
        ActiveModal::SimilarArtists => {
            app.similar_artists_modal = Some(
                crate::widgets::similar_artists_modal::SimilarArtistsModalState::new(
                    "a1".into(),
                    "Artist 1".into(),
                    crate::widgets::similar_artists_modal::SimilarArtistsStatus::Loading,
                ),
            );
        }
        ActiveModal::AccountPicker => {
            app.accounts.picker = Some(crate::widgets::account_picker::AccountPickerState::new(
                &app.accounts,
            ));
        }
        ActiveModal::DefaultPlaylistPicker => {
            app.default_playlist_picker =
                Some(crate::widgets::default_playlist_picker::DefaultPlaylistPickerState::new(&[]));
        }
        ActiveModal::MilkdropPicker => {
            app.milkdrop.picker = Some(crate::widgets::milkdrop_picker::MilkdropPickerState::new(
                &app.milkdrop.library,
                None,
                false,
            ));
        }
        ActiveModal::Trawl => {
            app.trawl.modal = Some(crate::widgets::trawl_modal::TrawlModalState::default());
        }
        ActiveModal::Recap => {
            app.recap.open = Some(crate::state::OpenRecap::new(Default::default()));
        }
    }
}

/// A Home-screen app on the Queue view with every root modal open.
pub(super) fn app_with_every_modal_open() -> Nokkvi {
    let mut app = test_app();
    app.current_view = crate::View::Queue;
    app.screen = crate::Screen::Home;
    for modal in ActiveModal::STACK {
        open_modal(&mut app, modal);
    }
    app
}

#[test]
fn stack_order_is_pinned() {
    // The order is a UX decision (2026-10-03): the smaller, more transient
    // surface sits higher. A new modal fails to compile in `open_modal` above
    // until it is handled; give it a place here AND in `ActiveModal::STACK`.
    assert_eq!(
        ActiveModal::STACK,
        [
            ActiveModal::TextInputDialog,
            ActiveModal::Eq,
            ActiveModal::About,
            ActiveModal::Info,
            ActiveModal::SimilarArtists,
            ActiveModal::AccountPicker,
            ActiveModal::DefaultPlaylistPicker,
            ActiveModal::MilkdropPicker,
            ActiveModal::Trawl,
            ActiveModal::Recap,
        ]
    );
}

#[test]
fn each_modal_open_alone_is_the_top_modal() {
    for modal in ActiveModal::STACK {
        let mut app = test_app();
        open_modal(&mut app, modal);
        assert_eq!(app.top_modal(), Some(modal), "{modal:?} alone");
    }
}

#[test]
fn the_highest_open_modal_is_top() {
    // Open every modal, then drop them from the top down: each time the next
    // one in STACK takes over.
    let mut app = app_with_every_modal_open();
    for (i, &modal) in ActiveModal::STACK.iter().enumerate() {
        assert_eq!(app.top_modal(), Some(modal), "after {i} closed");
        match modal {
            ActiveModal::TextInputDialog => app.text_input_dialog.visible = false,
            ActiveModal::Eq => app.eq_modal.open = false,
            ActiveModal::About => app.about_modal.visible = false,
            ActiveModal::Info => app.info_modal.visible = false,
            ActiveModal::SimilarArtists => app.similar_artists_modal = None,
            ActiveModal::AccountPicker => app.accounts.picker = None,
            ActiveModal::DefaultPlaylistPicker => app.default_playlist_picker = None,
            ActiveModal::MilkdropPicker => app.milkdrop.picker = None,
            ActiveModal::Trawl => app.trawl.modal = None,
            ActiveModal::Recap => app.recap.open = None,
        }
    }
    assert_eq!(app.top_modal(), None);
}

#[test]
fn each_open_modal_draws_its_own_overlay_and_no_other() {
    // The draw order comes from STACK by construction; this pins that each
    // arm of `modal_overlay` draws the modal it names.
    for modal in ActiveModal::STACK {
        let mut app = test_app();
        open_modal(&mut app, modal);
        for other in ActiveModal::STACK {
            assert_eq!(
                app.modal_overlay(other).is_some(),
                other == modal,
                "{other:?}'s overlay with {modal:?} open"
            );
        }
    }
}

// ----------------------------------------------------------------------------
// Escape
// ----------------------------------------------------------------------------

fn escape(app: &mut Nokkvi) {
    let _ = app.update(crate::Message::RawKeyEvent(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        None,
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Ignored,
        false,
        None,
    ));
}

#[test]
fn escape_closes_the_modals_top_down() {
    let mut app = app_with_every_modal_open();
    for (i, &modal) in ActiveModal::STACK.iter().enumerate() {
        escape(&mut app);
        assert!(
            !app.modal_is_open(modal),
            "Escape {} closes {modal:?}",
            i + 1
        );
        for &below in &ActiveModal::STACK[i + 1..] {
            assert!(
                app.modal_is_open(below),
                "Escape {} leaves {below:?} open",
                i + 1
            );
        }
    }
}

#[test]
fn escape_on_eq_drops_the_preset_name_prompt() {
    // Escape used to set `open = false` directly, skipping Close, so the
    // half-typed preset-name prompt came back on the next open.
    let mut app = test_app();
    app.current_view = crate::View::Queue;
    app.screen = crate::Screen::Home;
    let _ = app.handle_eq_modal(EqModalMessage::Open);
    let _ = app.handle_eq_modal(EqModalMessage::SavePreset);
    assert!(app.eq_modal.save_mode);

    escape(&mut app);
    assert!(!app.eq_modal.open);
    let _ = app.handle_eq_modal(EqModalMessage::Open);

    assert!(
        !app.eq_modal.save_mode,
        "reopening EQ shows the sliders, not the stale prompt"
    );
}

#[test]
fn escape_closes_a_modal_before_the_roulette_spin_under_it() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = crate::View::Albums;
    app.library.albums.set_from_vec(vec![
        make_album("a1", "One", "X"),
        make_album("a2", "Two", "X"),
        make_album("a3", "Three", "X"),
        make_album("a4", "Four", "X"),
    ]);
    let _ = app.handle_roulette_message(crate::app_message::RouletteMessage::Start(
        crate::View::Albums,
    ));
    assert!(app.roulette.is_some(), "spin armed");
    open_modal(&mut app, ActiveModal::Trawl);

    escape(&mut app);

    assert!(
        app.trawl.modal.is_none(),
        "the modal on screen closes first"
    );
    assert!(
        app.roulette.is_some(),
        "the spin under it keeps going until the next Escape"
    );
}

// ----------------------------------------------------------------------------
// List keys (the key gate + the slot-list routing)
// ----------------------------------------------------------------------------

fn picker_offset(app: &Nokkvi) -> Option<usize> {
    app.default_playlist_picker
        .as_ref()
        .map(|p| p.list.slot_list.viewport_offset)
}

/// A playlist picker with one row under its Clear entry, so a step moves it.
fn open_picker_with_a_row(app: &mut Nokkvi) {
    let playlist = nokkvi_data::backend::playlists::PlaylistUIViewData {
        is_starred: false,
        rating: None,
        id: "p1".to_string(),
        name: "One".to_string(),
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
        searchable_lower: String::new(),
        image: Default::default(),
    };
    app.default_playlist_picker =
        Some(crate::widgets::default_playlist_picker::DefaultPlaylistPickerState::new(&[playlist]));
}

#[test]
fn list_keys_stay_with_a_modal_above_the_picker() {
    // Tab steps the picker when it is on top; with EQ over it, the key
    // belongs to EQ (which takes none) and the hidden picker stays put.
    let mut app = test_app();
    app.current_view = crate::View::Queue;
    app.screen = crate::Screen::Home;
    open_picker_with_a_row(&mut app);
    open_modal(&mut app, ActiveModal::Eq);
    let before = picker_offset(&app);

    let _ = app.update(crate::Message::RawKeyEvent(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Tab),
        None,
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Ignored,
        false,
        None,
    ));

    assert_eq!(picker_offset(&app), before, "the picker under EQ stays put");
}

#[test]
fn enter_reaches_the_modal_over_a_roulette_spin() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = crate::View::Albums;
    app.library.albums.set_from_vec(vec![
        make_album("a1", "One", "X"),
        make_album("a2", "Two", "X"),
        make_album("a3", "Three", "X"),
        make_album("a4", "Four", "X"),
    ]);
    let _ = app.handle_roulette_message(crate::app_message::RouletteMessage::Start(
        crate::View::Albums,
    ));
    open_modal(&mut app, ActiveModal::DefaultPlaylistPicker);

    let _ = app.handle_slot_list_message(crate::app_message::SlotListMessage::ActivateCenter);

    assert!(
        app.default_playlist_picker.is_none(),
        "Enter chose the picker's centered entry"
    );
    assert!(
        app.roulette.as_ref().is_some_and(|r| r.decel.is_none()),
        "the spin under the picker keeps cruising"
    );
}

#[test]
fn list_timers_reach_the_view_under_a_modal() {
    // The scrollbar fade timer is bookkeeping for the view, not a key: a
    // modal opened before it fired must not strand the scrollbar visible.
    for modal in ActiveModal::STACK {
        let mut app = test_app();
        app.current_view = crate::View::Queue;
        app.screen = crate::Screen::Home;
        let slot_list = &mut app.queue_page.common.slot_list;
        slot_list.last_scrolled = Some(std::time::Instant::now());
        slot_list.scroll_generation_id = 5;
        open_modal(&mut app, modal);

        let _ = app.handle_slot_list_message(
            crate::app_message::SlotListMessage::ScrollbarFadeComplete(crate::View::Queue, 5),
        );

        assert!(
            app.queue_page.common.slot_list.last_scrolled.is_none(),
            "the fade lands under {modal:?}"
        );
    }
}

// ----------------------------------------------------------------------------
// Logout
// ----------------------------------------------------------------------------

#[test]
fn logout_closes_every_modal() {
    let _sse = super::sse_slot_guard();
    let mut app = app_with_every_modal_open();

    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);

    for modal in ActiveModal::STACK {
        assert!(!app.modal_is_open(modal), "{modal:?} closed at logout");
    }
}

#[test]
fn discarding_the_trawl_save_dialog_leaves_trawl_closed() {
    // The dialog's Cancel reopens Trawl (the user backed out of naming, not
    // out of the mix); a logout discard must not.
    let mut app = test_app();
    app.text_input_dialog.open(
        "Save Mix as Playlist",
        "",
        "Playlist name...",
        crate::widgets::text_input_dialog::TextInputDialogAction::CreatePlaylistFromTrawl(vec![
            "s1".to_string(),
        ]),
    );

    app.discard_modal(ActiveModal::TextInputDialog);

    assert!(!app.text_input_dialog.visible);
    assert!(app.trawl.modal.is_none(), "no Trawl reopened at logout");
}

#[test]
fn discarding_eq_drops_the_typed_preset_name() {
    // Close only leaves save mode; a discard resets the whole state, so a
    // half-typed name doesn't greet the next login.
    let mut app = test_app();
    let _ = app.handle_eq_modal(EqModalMessage::Open);
    let _ = app.handle_eq_modal(EqModalMessage::SavePreset);
    let _ = app.handle_eq_modal(EqModalMessage::SavePresetNameChanged("Bass".into()));

    app.discard_modal(ActiveModal::Eq);

    assert!(!app.eq_modal.open && !app.eq_modal.save_mode);
    assert!(app.eq_modal.save_name.is_empty(), "the typed name is gone");
}

// ----------------------------------------------------------------------------
// A modal's own key
// ----------------------------------------------------------------------------

fn press(app: &mut Nokkvi, ch: &str, modifiers: iced::keyboard::Modifiers) {
    let _ = app.update(crate::Message::RawKeyEvent(
        iced::keyboard::Key::Character(ch.into()),
        None,
        modifiers,
        iced::event::Status::Ignored,
        false,
        None,
    ));
}

fn home_app() -> Nokkvi {
    let mut app = test_app();
    app.current_view = crate::View::Queue;
    app.screen = crate::Screen::Home;
    app
}

#[test]
fn the_eq_key_closes_eq() {
    // `q` opens EQ; with EQ on top it closes it again (through Toggle, so a
    // half-typed preset name goes too).
    let mut app = home_app();
    let _ = app.handle_eq_modal(EqModalMessage::Open);
    let _ = app.handle_eq_modal(EqModalMessage::SavePreset);

    press(&mut app, "q", iced::keyboard::Modifiers::empty());

    assert!(!app.eq_modal.open, "q closes EQ");
    assert!(!app.eq_modal.save_mode);
}

#[test]
fn shift_i_closes_get_info() {
    let mut app = home_app();
    open_modal(&mut app, ActiveModal::Info);

    press(&mut app, "i", iced::keyboard::Modifiers::SHIFT);

    assert!(!app.info_modal.visible, "Shift+I closes Get Info");
}

#[test]
fn a_modals_own_key_does_nothing_under_another_modal() {
    let mut app = home_app();
    open_modal(&mut app, ActiveModal::Info);
    press(&mut app, "q", iced::keyboard::Modifiers::empty());
    assert!(!app.eq_modal.open, "q opens no EQ over Get Info");
    assert!(app.info_modal.visible, "and leaves Get Info open");

    let mut app = home_app();
    open_modal(&mut app, ActiveModal::Eq);
    open_modal(&mut app, ActiveModal::Info);
    // EQ is above Info in STACK: Shift+I belongs to EQ, which takes no such key.
    press(&mut app, "i", iced::keyboard::Modifiers::SHIFT);
    assert!(app.info_modal.visible, "Get Info under EQ stays open");
    assert!(app.eq_modal.open);
}

// ----------------------------------------------------------------------------
// Trawl's own routes stand down under a higher modal
// ----------------------------------------------------------------------------

/// Trawl open (crate empty, search unfocused) with EQ above it.
fn trawl_under_eq() -> Nokkvi {
    let mut app = home_app();
    open_modal(&mut app, ActiveModal::Trawl);
    open_modal(&mut app, ActiveModal::Eq);
    assert_eq!(app.top_modal(), Some(ActiveModal::Eq));
    app
}

fn crate_empty_toasted(app: &Nokkvi) -> bool {
    app.toast
        .toasts
        .iter()
        .any(|t| t.message.contains("crate is empty"))
}

#[test]
fn the_arrows_are_not_trawls_under_a_higher_modal() {
    let app = trawl_under_eq();
    assert_eq!(
        app.horizontal_arrow_owner(),
        crate::update::hotkeys::navigation::HorizontalArrowOwner::View
    );
}

#[test]
fn trawl_routes_leave_a_hidden_trawl_alone() {
    let mut app = trawl_under_eq();

    let _ = app.handle_focus_search();
    assert_eq!(
        app.trawl.modal.as_ref().map(|t| t.search_input_focused),
        Some(false),
        "`/` focuses no hidden search"
    );

    let _ = app.handle_settings_category_motion(true);
    assert_eq!(
        app.trawl.modal.as_ref().map(|t| t.tray_cursor),
        Some(None),
        "no hidden tray ring moves"
    );

    let _ = app.handle_add_to_queue();
    assert!(
        !crate_empty_toasted(&app),
        "add leaves the hidden mix alone"
    );

    let _ = app.handle_trawl_save_as_playlist_hotkey();
    assert!(
        !crate_empty_toasted(&app),
        "save leaves the hidden mix alone"
    );
}

/// Trawl takes `TRAWL_TRAY_ACTIONS` plus exactly the list keys, Ctrl+Enter,
/// `/` and the media keys every modal takes. Not the bare arrows: its list
/// keys leave its search field, so the letters typed next would fire keys.
/// Those stay out of the tray list on purpose: the tray list is also what a
/// Captured key may not do a second time, and a captured `/` or list key has
/// already been dropped (or, for Tab, is never captured).
#[test]
fn trawl_takes_the_tray_keys_plus_the_list_keys_and_search() {
    use nokkvi_data::types::hotkey_config::HotkeyAction as A;

    use crate::update::modals::{ActiveModal, TRAWL_TRAY_ACTIONS};

    let beyond_tray: Vec<A> = A::ALL
        .iter()
        .chain(A::RESERVED)
        .copied()
        .filter(|a| ActiveModal::Trawl.takes_action(*a) && !TRAWL_TRAY_ACTIONS.contains(a))
        .collect();
    let expected = [
        A::SlotListUp,
        A::SlotListDown,
        A::Activate,
        A::ShufflePlay,
        A::FocusSearch,
        A::MediaPlayPause,
        A::MediaPause,
        A::MediaStop,
        A::MediaNextTrack,
        A::MediaPreviousTrack,
        A::ZoomIn,
        A::ZoomInShifted,
        A::ZoomOut,
        A::ZoomReset,
    ];
    assert!(
        beyond_tray.len() == expected.len() && expected.iter().all(|a| beyond_tray.contains(a)),
        "{beyond_tray:?}"
    );
}
