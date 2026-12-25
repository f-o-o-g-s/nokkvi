//! The Now Playing card in Theater Mode (`update/theater_card.rs`): whose
//! player it is, where it sits, and what brings it up, holds it and lets it go.
//! Theater Mode itself, and its bar, are `theater.rs`'s.

use std::time::{Duration, Instant};

use iced::{
    Event, Point, Rectangle, Size,
    keyboard::{Key, Modifiers, key::Named},
    mouse,
};
use nokkvi_data::types::{
    hotkey_config::HotkeyAction,
    pane_layout::{PanelKind, SHIPPED_LAYOUT},
    player_settings::{
        CoverCardPosition, CoverCardSurface, OverCoverStyle, PlayerBarStyle, PlayerStyle,
        TheaterControls, VisualizationMode,
    },
    visualizer_config::VisualizerPlacement,
};

use super::{
    bar_over_cover::{BarGuard, styled_app},
    cover_card::card::card_app,
};
use crate::{
    Nokkvi, View,
    app_message::{
        ContextMenuId, CrossPaneDragMessage, LayoutMessage, Message, OpenMenu, TheaterMessage,
    },
    state::{CardHold, SLIDE_DURATION, TransientChrome},
    test_helpers::*,
    theme::{self, PlayerDock},
    update::{
        bar_over_cover::CardSite,
        theater::{HIDE_DELAY, TheaterKeyPolicy, cursor_hidden, tick},
        theater_card::TheaterCard,
    },
    widgets::{
        PlayerBarMessage,
        theater_corner::{CORNER_BUTTON_SIZE, CORNER_INSET},
    },
};

/// `spec` in a `width` x `height` window, a song playing, in Theater Mode.
fn theater(spec: &str, width: f32, height: f32) -> Nokkvi {
    let mut app = card_app(View::Albums, spec, false);
    app.scrobble.tracked_song_id = Some("first".into());
    app.playback.playing = true;
    let _ = app.handle_window_resized(width, height);
    let _ = app.settle_pane_layout();
    app.note_bar_changes();
    let _ = app.update(Message::Theater(TheaterMessage::Toggle));
    assert!(app.theater.active);
    app
}

/// [`theater`] on the layout a new install has, at 1920 x 1080.
fn tv() -> Nokkvi {
    theater(SHIPPED_LAYOUT, 1920.0, 1080.0)
}

/// Long enough after the last activity for the chrome to be gone.
fn later() -> Instant {
    Instant::now() + HIDE_DELAY + Duration::from_millis(50)
}

/// The card gone and at rest, nothing holding it.
fn hidden(app: &mut Nokkvi) {
    app.theater.last_activity = None;
    app.lifted_bar.activity_until = None;
    tick(app, Instant::now());
    assert!(!app.theater.chrome.is_shown(), "nothing holds it");
}

fn card(app: &Nokkvi) -> TheaterCard {
    match app.card_site() {
        Some(CardSite::Theater(card)) => card,
        other => panic!("no card in Theater Mode: {other:?}"),
    }
}

fn send(app: &mut Nokkvi, message: TheaterMessage) {
    let _ = app.update(Message::Theater(message));
}

fn hover(app: &mut Nokkvi, over: bool) {
    let _ = app.update(Message::PlayerBar(PlayerBarMessage::CardHovered(over)));
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

// ── Who has it, and where ──────────────────────────────────────────────

/// The card where the player is one, whatever the layout holds, and the bar
/// for whoever has a bar.
#[test]
fn whoevers_player_is_the_card_has_it_in_theater_mode() {
    let _guard = BarGuard::take();
    for spec in [
        SHIPPED_LAYOUT,
        "row(60, main, tabs(*lyrics, now-playing-card))",
    ] {
        let app = theater(spec, 1920.0, 1080.0);
        assert!(matches!(app.card_site(), Some(CardSite::Theater(_))));
    }
    // The pick, where no pane holds the player.
    let mut app = theater("row(60, main, lyrics)", 1920.0, 1080.0);
    assert_eq!(app.player_style(), PlayerStyle::Bar);
    assert_eq!(app.card_site(), None, "a bar");
    app.settings.pick_player_style(PlayerStyle::Card);
    assert!(app.theater_card().is_some());
    app.settings.pick_player_style(PlayerStyle::MiniPlayer);
    assert_eq!(app.theater_card(), None, "the Mini Player");
    app.settings.pick_player_style(PlayerStyle::Card);
    app.theater.active = false;
    assert_eq!(app.theater_card(), None, "outside Theater Mode");
}

/// A bar that comes up over a cover as the card is still a bar.
#[test]
fn a_bar_lifted_as_the_card_is_the_bar_in_theater_mode() {
    let _guard = BarGuard::take();
    let mut app = styled_app(
        View::Albums,
        "row(50, main, now-playing)",
        true,
        OverCoverStyle::Card,
    );
    assert!(matches!(app.card_site(), Some(CardSite::Cover(_))));
    let _ = app.enter_theater();
    let _ = app.settle_pane_layout();
    assert_eq!(app.card_site(), None);
    assert_eq!(theme::player_dock(), PlayerDock::Bar);
}

/// Bottom centre, 32 px off the edge, larger on a larger window: at its own
/// size up to a 900 px shorter side. Past 1440 px the gap grows with it, so a
/// 4K screen at scale 1 shows the picture a 1440 px one does.
#[test]
fn it_sits_bottom_centre_and_grows_with_the_window() {
    let _guard = BarGuard::take();
    for (width, height, scale, gap) in [
        (1280.0, 720.0, 1.0, 32.0),
        (1920.0, 1080.0, 1.2, 32.0),
        (2560.0, 1440.0, 1.6, 32.0),
        (3840.0, 2160.0, 2.4, 48.0),
        (7680.0, 4320.0, 2.4, 48.0),
        (1080.0, 1920.0, 1.2, 32.0),
        (564.0, 1406.0, 1.0, 32.0),
    ] {
        let app = theater(SHIPPED_LAYOUT, width, height);
        let at = card(&app);
        assert!(close(at.scale, scale), "{width}x{height}: {}", at.scale);
        let rest = at.rest();
        assert!(close(rest.center_x(), width / 2.0), "{width}: {rest:?}");
        assert!(
            close(height - rest.y - rest.height, gap),
            "{width}x{height}: {rest:?}"
        );
        assert!(rest.width <= 616.0 * scale + 0.01, "{rest:?}");
        // Out of sight it is under the window's edge, whole.
        assert!(at.slid(1.0).y * at.scale >= height - 0.01);
    }
}

/// Card Position is the cover's: in Theater Mode the lyrics have the middle.
#[test]
fn it_sits_there_whatever_the_card_position() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let at = card(&app);
    for position in [
        CoverCardPosition::Top,
        CoverCardPosition::Middle,
        CoverCardPosition::Bottom,
    ] {
        app.settings.player_bar_card_position = position;
        assert_eq!(card(&app), at, "{position:?}");
    }
}

/// A window with no room for any card has the bar, and what reads the
/// player's height knows.
#[test]
fn a_window_too_small_for_a_card_has_the_bar() {
    let _guard = BarGuard::take();
    let app = theater(SHIPPED_LAYOUT, 240.0, 500.0);
    assert_eq!(app.card_site(), None);
    assert_eq!(theme::player_dock(), PlayerDock::Bar);
    let app = theater(SHIPPED_LAYOUT, 800.0, 90.0);
    assert_eq!(app.card_site(), None);
}

/// The exit icon keeps the window's corner, rides above a card that covers
/// it, and goes out through the bottom edge with the card.
#[test]
fn the_exit_icon_stays_clear_of_the_card() {
    let _guard = BarGuard::take();
    let icon = |app: &Nokkvi, offset| card(app).corner(offset).expect("room for it");
    for (width, height) in [(1920.0, 1080.0), (2560.0, 1440.0), (1280.0, 720.0)] {
        let app = theater(SHIPPED_LAYOUT, width, height);
        let at = icon(&app, 0.0);
        assert_eq!(at.size(), Size::new(CORNER_BUTTON_SIZE, CORNER_BUTTON_SIZE));
        assert!(close(at.x + at.width, width - CORNER_INSET));
        assert!(close(at.y + at.height, height - CORNER_INSET));
        assert!(!at.intersects(&card(&app).rest()));
        assert!(icon(&app, 1.0).y >= height - 0.01, "gone with the card");
    }
    let app = theater(SHIPPED_LAYOUT, 564.0, 1406.0);
    let at = icon(&app, 0.0);
    let rest = card(&app).rest();
    assert!(close(at.y + at.height + CORNER_INSET, rest.y));
    assert!(
        close(at.x + at.width, rest.x + rest.width),
        "in line with its edge"
    );
    assert!(icon(&app, 1.0).y >= 1406.0 - 0.01);
}

/// A toast goes in the gap under the card, and rides on the card only where
/// that gap is too low for it.
#[test]
fn a_toast_goes_under_the_card() {
    let _guard = BarGuard::take();
    let app = tv();
    assert_eq!(card(&app).toast_reserve(0.0), 0.0);
    assert_eq!(card(&app).toast_reserve(1.0), 0.0);
    assert!(card(&app).toast_goes_under(), "on one line");
    // As wide as the card: across the window it cut the exit icon in half.
    let (left, right) = app.toast_insets();
    let rest = card(&app).rest();
    assert!(close(left, rest.x), "{left}");
    assert!(close(right, 1920.0 - rest.x - rest.width), "{right}");
    let icon = card(&app).corner(0.0).expect("in the window");
    assert!(1920.0 - right <= icon.x, "clear of the icon");
    // A window just high enough for a card, whose gap is the least one.
    let low = (100..400)
        .map(|height| theater(SHIPPED_LAYOUT, 700.0, height as f32))
        .find(|app| app.theater_card().is_some())
        .expect("a height it fits");
    let at = card(&low);
    assert!(!at.toast_goes_under());
    assert!(close(
        at.toast_reserve(0.0),
        low.window.height - at.rest().y
    ));
    assert_eq!(at.toast_reserve(1.0), 0.0, "gone with the card");
}

/// The lists behind Theater Mode keep the height the docked card leaves
/// them, so the row they stood at is where it was on the way back.
#[test]
fn the_pages_behind_it_keep_the_docked_cards_band() {
    let _guard = BarGuard::take();
    let mut app = card_app(View::Settings, SHIPPED_LAYOUT, false);
    assert_eq!(theme::player_dock(), PlayerDock::Card);
    let rows = |app: &Nokkvi| app.albums_page.common.slot_list.slot_count;
    let before = rows(&app);
    send(&mut app, TheaterMessage::Toggle);
    assert!(app.theater_card().is_some());
    assert_eq!(theme::player_dock(), PlayerDock::Card);
    assert_eq!(rows(&app), before);
    send(&mut app, TheaterMessage::Toggle);
    assert!(!app.theater.active);
    assert_eq!(rows(&app), before, "nothing changes on the way back");
}

// ── What holds it up ───────────────────────────────────────────────────

/// The pointer resting on the card holds it; one parked there before the
/// card came does not.
#[test]
fn the_pointer_on_the_card_holds_it() {
    let _guard = BarGuard::take();
    let mut app = tv();
    send(&mut app, TheaterMessage::Activity);
    hover(&mut app, true);
    assert!(app.theater_chrome_target(later()), "aimed at it");
    hover(&mut app, false);
    assert!(!app.theater_chrome_target(later()), "off it");

    hidden(&mut app);
    // A new song slides it in under the pointer, which never moved.
    app.stamp_lifted_bar_activity();
    tick(&mut app, Instant::now());
    hover(&mut app, true);
    assert!(app.theater_chrome_target(Instant::now()));
    assert!(!app.theater_chrome_target(later()), "parked long ago");
    send(&mut app, TheaterMessage::Activity);
    assert!(app.theater_chrome_target(later()), "it moved there");
}

/// A seek or volume drag that leaves the card keeps it up to its release.
#[test]
fn a_drag_that_leaves_the_card_holds_it() {
    let _guard = BarGuard::take();
    let mut app = tv();
    send(&mut app, TheaterMessage::Activity);
    hover(&mut app, true);
    let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
    hover(&mut app, false);
    assert!(app.theater_chrome_target(later()), "held");
    let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Released));
    assert!(!app.theater_chrome_target(later()), "let go");
}

/// The volume keys reach the card in a layout that shows no view: with no list
/// for them the arrows were dropped, as they are at home there.
#[test]
fn the_volume_keys_need_no_list() {
    let _guard = BarGuard::take();
    let mut app = theater("row(60, now-playing, now-playing-card)", 1920.0, 1080.0);
    let arrows = [HotkeyAction::EditUp, HotkeyAction::EditDown];
    for key in arrows {
        assert_eq!(
            app.theater_key_policy_here(key),
            TheaterKeyPolicy::Passthrough
        );
        assert!(!app.lacks_its_list(key), "{key:?} is the volume");
    }
    let _ = app.exit_theater();
    for key in arrows {
        assert!(app.lacks_its_list(key), "{key:?} has no list at home");
    }
}

/// The exit icon can come up under a pointer that never moved, as the card
/// can: neither holds the chrome then.
#[test]
fn a_parked_pointer_under_the_exit_icon_holds_nothing() {
    let _guard = BarGuard::take();
    let mut app = tv();
    hidden(&mut app);
    app.stamp_lifted_bar_activity();
    tick(&mut app, Instant::now());
    send(&mut app, TheaterMessage::CornerHover(true));
    assert!(!app.theater_chrome_target(later()), "parked there");
    send(&mut app, TheaterMessage::Activity);
    assert!(app.theater_chrome_target(later()), "it moved there");
    // The bar and its icon hold the bar as they always have.
    for on in [TheaterMessage::CornerHover, TheaterMessage::BarHover] {
        let mut app = theater("row(60, main, lyrics)", 1920.0, 1080.0);
        send(&mut app, on(true));
        assert!(app.theater_chrome_target(later()));
        send(&mut app, on(false));
        assert!(!app.theater_chrome_target(later()));
    }
}

/// A move over a window without the focus brings no card up, and aims at none.
#[test]
fn a_move_over_an_unfocused_window_is_no_aim() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let _ = app.update(Message::WindowUnfocused);
    send(&mut app, TheaterMessage::Activity);
    assert!(!app.theater.pointer_aims);
    // One that aimed at the card before the focus went aims no more either.
    let mut app = tv();
    hover(&mut app, true);
    send(&mut app, TheaterMessage::Activity);
    assert!(app.theater.pointer_aims);
    let _ = app.update(Message::WindowUnfocused);
    assert!(!app.theater.pointer_aims);
}

/// A window made so low that the exit icon has no room takes the icon from
/// under the pointer, and it sends no leave: it holds the card no more, also
/// once a larger window has an icon again.
#[test]
fn an_exit_icon_that_is_gone_holds_nothing() {
    let _guard = BarGuard::take();
    let mut app = tv();
    send(&mut app, TheaterMessage::CornerHover(true));
    send(&mut app, TheaterMessage::Activity);
    assert!(app.theater_chrome_target(later()));
    app.window.width = 700.0;
    app.window.height = (100..400)
        .map(|height| height as f32)
        .find(|height| {
            app.window.height = *height;
            app.theater_card().is_some()
        })
        .expect("a height it fits");
    let low = app.window.height;
    let _ = app.update(Message::WindowResized(700.0, low));
    assert_eq!(card(&app).corner(0.0), None);
    assert!(!app.theater_chrome_target(later()));
    let _ = app.update(Message::WindowResized(1920.0, 1080.0));
    send(&mut app, TheaterMessage::Activity);
    assert!(card(&app).corner(0.0).is_some());
    assert!(
        !app.theater_chrome_target(later()),
        "the pointer is elsewhere"
    );
}

/// A player that turns into the card in Theater Mode (a layout picked from
/// outside) sends no leave for the bar the pointer was on.
#[test]
fn a_bar_that_turns_into_the_card_leaves_no_hover() {
    let _guard = BarGuard::take();
    let mut app = theater("row(60, main, lyrics)", 1920.0, 1080.0);
    send(&mut app, TheaterMessage::BarHover(true));
    app.settings.pick_player_style(PlayerStyle::Card);
    settle(&mut app);
    assert!(app.theater_card().is_some());
    assert!(!app.theater_chrome_target(later()));
}

/// Let go after longer than the hide delay, it stays for a moment: what the
/// drag set shows only once the button is up.
#[test]
fn a_long_drag_shows_what_it_set() {
    let _guard = BarGuard::take();
    let mut app = tv();
    hover(&mut app, true);
    let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
    hover(&mut app, false);
    let long_ago = Instant::now() - HIDE_DELAY * 2;
    app.theater.last_activity = Some(long_ago);
    app.lifted_bar.activity_until = Some(long_ago);
    let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Released));
    assert!(app.theater_chrome_target(Instant::now()), "for a moment");
    assert!(!app.theater_chrome_target(later()), "and no longer");
    // A release that ends no press on the card brings none up.
    app.lifted_bar.activity_until = Some(long_ago);
    let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Released));
    assert!(!app.theater_chrome_target(Instant::now()));
}

/// An open menu of the card holds it; another window's focus lets all go.
#[test]
fn a_menu_holds_it_and_unfocus_lets_it_go() {
    let _guard = BarGuard::take();
    let mut app = tv();
    let menu = OpenMenu::Context {
        id: ContextMenuId::PlayerBar,
        position: Point::new(900.0, 900.0),
    };
    let _ = app.update(Message::SetOpenMenu(Some(menu)));
    assert!(app.open_menu.is_some());
    assert!(app.theater_chrome_target(later()));
    hover(&mut app, true);
    let _ = app.update(Message::CrossPaneDrag(CrossPaneDragMessage::Pressed));
    let _ = app.update(Message::WindowUnfocused);
    assert_eq!(app.open_menu, None);
    assert!(!app.card_hold.pressed, "another window gets the release");
    assert!(!app.theater_chrome_target(Instant::now()));
}

/// A hover or a press on the home card is not one on this card, nor the
/// other way round.
#[test]
fn coming_and_going_forgets_the_pointer() {
    let _guard = BarGuard::take();
    let mut app = card_app(View::Albums, SHIPPED_LAYOUT, false);
    let clear = |hold: &CardHold| !hold.over && !hold.pressed;
    hover(&mut app, true);
    app.card_hold.pressed = true;
    let _ = app.enter_theater();
    assert!(clear(&app.card_hold), "in");
    let _ = app.settle_pane_layout();
    send(&mut app, TheaterMessage::Activity);
    hover(&mut app, true);
    assert!(app.theater.pointer_aims);
    let _ = app.exit_theater();
    assert!(clear(&app.card_hold), "out");
    assert!(!app.theater.pointer_aims);
    send(&mut app, TheaterMessage::Activity);
    assert!(!app.theater.pointer_aims, "a stray move after it");
}

/// The frames run exactly while the chrome slides or is due to.
#[test]
fn the_frames_know_what_holds_it() {
    let _guard = BarGuard::take();
    let mut app = tv();
    app.playback.playing = false;
    app.theater.chrome = crate::state::ChromeMotion::Shown {
        since: Instant::now() - SLIDE_DURATION * 4,
        from: 1.0,
    };
    send(&mut app, TheaterMessage::Activity);
    hover(&mut app, true);
    let now = later();
    assert!(!app.theater.in_motion(app.theater_chrome_target(now), now));
    tick(&mut app, now);
    assert!(app.theater.chrome.is_shown(), "the step agrees");
    hover(&mut app, false);
    assert!(app.theater.in_motion(app.theater_chrome_target(now), now));
    tick(&mut app, now);
    assert!(!app.theater.chrome.is_shown());
}

// ── What brings it up ──────────────────────────────────────────────────

/// The wheel scrolls the lyrics: it keeps a card that is up and brings none
/// up under the pointer, where the next notch would be the volume's. The bar
/// comes up on it as before.
#[test]
fn the_wheel_brings_no_card_up() {
    let _guard = BarGuard::take();
    let mut app = tv();
    hidden(&mut app);
    send(&mut app, TheaterMessage::Wheel);
    assert!(!app.theater_chrome_target(Instant::now()), "hidden stays");
    app.theater.chrome = crate::state::ChromeMotion::Shown {
        since: Instant::now(),
        from: 0.0,
    };
    send(&mut app, TheaterMessage::Wheel);
    assert!(app.theater_chrome_target(Instant::now()), "shown stays");

    let mut app = theater("row(60, main, lyrics)", 1920.0, 1080.0);
    hidden(&mut app);
    send(&mut app, TheaterMessage::Wheel);
    assert!(app.theater_chrome_target(Instant::now()), "the bar");
}

/// A new song brings the card up for a moment, the cursor left hidden: the
/// card says what plays. The bar names nothing and stays down.
#[test]
fn a_new_song_brings_the_card_up_and_no_cursor() {
    let _guard = BarGuard::take();
    let mut app = tv();
    hidden(&mut app);
    app.scrobble.tracked_song_id = Some("second".into());
    app.note_bar_changes();
    let now = Instant::now();
    assert!(app.theater_chrome_target(now), "a new song");
    assert!(cursor_hidden(&app.theater, now, false));
    assert!(!app.theater_chrome_target(later()), "for a moment");

    let mut app = theater("row(60, main, lyrics)", 1920.0, 1080.0);
    hidden(&mut app);
    app.scrobble.tracked_song_id = Some("second".into());
    app.note_bar_changes();
    assert!(!app.theater_chrome_target(Instant::now()), "the bar");
}

/// Always Hidden stays hidden for everything, Always Shown up.
#[test]
fn theater_controls_say_when_it_shows() {
    let _guard = BarGuard::take();
    let mut app = tv();
    app.settings.theater_controls = TheaterControls::AlwaysHidden;
    app.stamp_lifted_bar_activity();
    send(&mut app, TheaterMessage::Activity);
    hover(&mut app, true);
    assert!(!app.theater_chrome_target(Instant::now()));
    app.settings.theater_controls = TheaterControls::AlwaysShown;
    hover(&mut app, false);
    app.lifted_bar.activity_until = None;
    assert!(app.theater_chrome_target(later()));
}

/// Up and Down are the volume there: a TV remote has them and no wheel. With
/// the bar they leave Theater Mode as they did.
#[test]
fn up_and_down_set_the_volume() {
    let _guard = BarGuard::take();
    let press = |app: &mut Nokkvi, key| {
        let _ = app.handle_raw_key_event(
            Key::Named(key),
            None,
            Modifiers::default(),
            iced::event::Status::Ignored,
        );
    };
    for key in [Named::ArrowUp, Named::ArrowDown] {
        let mut app = tv();
        press(&mut app, key);
        assert!(app.theater.active, "{key:?} stays");
        let mut app = theater("row(60, main, lyrics)", 1920.0, 1080.0);
        press(&mut app, key);
        assert!(!app.theater.active, "{key:?} with the bar");
    }
    let mut app = tv();
    assert!(app.theater_volume_key(true).is_some());
    app.theater.active = false;
    assert!(app.theater_volume_key(true).is_none(), "a list's keys");
    // What a remote's other keys do there stands: play, skip and the way out.
    for key in [
        Named::Space,
        Named::MediaPlayPause,
        Named::MediaTrackNext,
        Named::MediaTrackPrevious,
        Named::ArrowLeft,
        Named::ArrowRight,
    ] {
        let mut app = tv();
        press(&mut app, key);
        assert!(app.theater.active, "{key:?}");
    }
    let mut app = tv();
    press(&mut app, Named::Escape);
    assert!(!app.theater.active);
}

// ── What it shows ──────────────────────────────────────────────────────

/// Its ground and its small cover are read there as anywhere.
#[test]
fn it_reads_the_playing_cover() {
    let _guard = BarGuard::take();
    let mut app = tv();
    super::cover_card::card::playing_station(&mut app, "s", true);
    app.settings.player_bar_card_surface = CoverCardSurface::Tinted;
    assert!(app.cover_card_tint_task().is_some());
    app.settings.player_bar_card_surface = CoverCardSurface::Frosted;
    assert!(app.cover_card_frost_task().is_some());
}

/// The window is the picture there: a visualizer placed on the card plays
/// over the cover, and the card's menu lists no place for it, nor anything
/// else that would do nothing there.
#[test]
fn a_visualizer_on_the_card_plays_over_the_cover() {
    let _guard = BarGuard::take();
    let mut app = tv();
    app.settings.visualizer.bars.placement = VisualizerPlacement::NowPlayingCard;
    app.settings.visualizer.lines.placement = VisualizerPlacement::NowPlayingCard;
    *app.visualizer_config.write() = app.settings.visualizer.clone();
    for mode in [
        VisualizationMode::Bars,
        VisualizationMode::Lines,
        VisualizationMode::Scope,
        VisualizationMode::Milkdrop,
    ] {
        app.settings.visualization_mode = mode;
        let slots = app.visualizer_slots(&app.settings.visualizer);
        assert!(slots.card.is_none(), "{mode:?}");
        assert!(slots.over_art.is_some(), "{mode:?}");
    }
    use crate::update::pane_settings::PaneSetting as S;
    app.settings.visualization_mode = VisualizationMode::Bars;
    let listed = app.pane_menu_settings(PanelKind::NowPlayingCard);
    assert_eq!(
        listed,
        [
            S::CardSurface,
            S::CardCorners,
            S::CardModeKeys,
            S::CardRating,
            S::SeekbarStyle,
        ]
    );
    let _ = app.exit_theater();
    let listed = app.pane_menu_settings(PanelKind::NowPlayingCard);
    assert!(listed.contains(&S::BarStyle) && listed.contains(&S::VisualizerPlacement));
}

// ── The rest of the window ─────────────────────────────────────────────

/// Theater Mode may resize the window (Theater Fills the Screen): the layout
/// rules read its size once it is back, not while it is hidden behind it.
#[tokio::test]
async fn the_layout_rules_wait_for_the_way_back() {
    let _guard = BarGuard::take();
    let mut app = card_app(View::Albums, SHIPPED_LAYOUT, false);
    app.settings.saved_layouts = vec!["Compact: row(50, main, queue)".to_string()];
    app.settings.layout_rules = vec!["w<=900: Compact".to_string()];
    let _ = app.update(Message::Theater(TheaterMessage::Toggle));
    let _ = app.handle_window_resized(800.0, 1000.0);
    let before = app.layout.layout();
    let generation = app.layout.auto.generation;
    let _ = app.update(Message::Layout(LayoutMessage::AutoLayoutSettled(
        generation,
    )));
    assert_eq!(app.layout.layout(), before, "they wait");
    assert_eq!(app.layout.auto.active, None);
    let _ = app.update(Message::Theater(TheaterMessage::Toggle));
    assert_ne!(app.layout.auto.generation, generation, "the wait starts");
    let generation = app.layout.auto.generation;
    let _ = app.update(Message::Layout(LayoutMessage::AutoLayoutSettled(
        generation,
    )));
    assert_eq!(app.layout.auto.active.as_deref(), Some("Compact"));
}

/// The song menu's Player Style row opens Settings, behind Theater Mode too.
#[test]
fn the_player_style_row_leaves_theater_mode() {
    let _guard = BarGuard::take();
    for view in [View::Albums, View::Settings] {
        let mut app = card_app(view, SHIPPED_LAYOUT, false);
        send(&mut app, TheaterMessage::Toggle);
        let _ = app.update(Message::PlayerBar(PlayerBarMessage::OpenPlayerStyle));
        assert!(!app.theater.active, "{view:?}");
        assert_eq!(app.current_view, View::Settings);
    }
}

/// Drawn larger, it answers the pointer where it is drawn: on it the wheel is
/// the volume, beside it the lyrics', and hidden it takes neither.
#[tokio::test]
async fn it_answers_the_pointer_where_it_is_drawn() {
    let sizes = [(1280.0, 720.0), (1920.0, 1080.0), (2560.0, 1440.0)];
    let mut renderers = Vec::new();
    for _ in sizes {
        renderers.push(software_renderer().await);
    }
    let _guard = BarGuard::take();
    theme::set_player_bar_style(PlayerBarStyle::Standard);
    let notch = Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
    });
    let volume = |sent: Vec<Message>| {
        sent.iter()
            .any(|m| matches!(m, Message::PlayerBar(PlayerBarMessage::ScrollVolume(_))))
    };
    for ((width, height), renderer) in sizes.into_iter().zip(renderers) {
        let mut app = theater(SHIPPED_LAYOUT, width, height);
        app.playback.title = "A song".into();
        let rest: Rectangle = card(&app).rest();
        app.theater.chrome = crate::state::ChromeMotion::Shown {
            since: Instant::now() - SLIDE_DURATION * 4,
            from: 1.0,
        };
        let mut ui = Ui::under_held_lock(app, renderer);
        let inside = [
            Point::new(rest.x + 20.0, rest.y + 8.0),
            Point::new(rest.x + rest.width - 20.0, rest.y + rest.height - 8.0),
        ];
        for at in inside {
            let moved = Event::Mouse(mouse::Event::CursorMoved { position: at });
            ui.send(moved, at);
            assert!(ui.app.card_hold.over, "{width}: {at:?}");
            assert!(volume(ui.sent_by(&notch, at)), "{width}: {at:?}");
        }
        for at in [
            Point::new(rest.x - 8.0, rest.center_y()),
            Point::new(rest.center_x(), rest.y - 8.0),
            Point::new(rest.center_x(), rest.y + rest.height + 8.0),
        ] {
            let moved = Event::Mouse(mouse::Event::CursorMoved { position: at });
            ui.send(moved, at);
            assert!(!ui.app.card_hold.over, "{width}: {at:?}");
            assert!(!volume(ui.sent_by(&notch, at)), "{width}: {at:?}");
        }
        ui.app.theater.chrome = crate::state::ChromeMotion::Hidden {
            since: Instant::now() - SLIDE_DURATION * 4,
            from: 0.0,
        };
        assert!(!volume(ui.sent_by(&notch, inside[0])), "hidden");
    }
}
