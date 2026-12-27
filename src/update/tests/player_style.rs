//! Player Style: what the player is, and what a pick changes
//! (`update/player_style.rs`).

use nokkvi_data::types::{
    pane_layout::{PaneLayout, PanelKind, SHIPPED_LAYOUT, SavedLayouts},
    player_settings::{
        NavLayout, PlayerBarStyle, PlayerStyle, RoundedMode, SeekbarStyle, TrackInfoDisplay,
    },
};

use super::bar_over_cover::BarGuard;
use crate::{
    Nokkvi, View,
    app_message::Message,
    test_helpers::*,
    theme::{self, PlayerFace},
    views::settings::items::SettingValue,
};

const STYLES: [PlayerStyle; 3] = [PlayerStyle::Card, PlayerStyle::Bar, PlayerStyle::MiniPlayer];

/// A flat top bar, no metadata strip and the shipped seek bars, whatever
/// another test left.
struct Look {
    nav: NavLayout,
    rounded: RoundedMode,
    _bar: BarGuard,
}

impl Look {
    fn take() -> Self {
        let bar = BarGuard::take();
        let look = Self {
            nav: theme::nav_layout(),
            rounded: theme::rounded_mode(),
            _bar: bar,
        };
        theme::set_nav_layout(NavLayout::Top);
        theme::set_rounded_mode(RoundedMode::Off);
        theme::set_track_info_display(TrackInfoDisplay::Off);
        theme::set_player_bar_style(PlayerBarStyle::Standard);
        look
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        theme::set_nav_layout(self.nav);
        theme::set_rounded_mode(self.rounded);
    }
}

/// A signed-in app at 1600 by 900 with `spec` for panes and `pick` stored.
fn app_with(spec: &str, pick: PlayerStyle) -> Nokkvi {
    // Each app keeps a record of what it told the theme: one test runs several.
    theme::set_player_dock(theme::PlayerDock::Bar);
    theme::set_player_bar_style(PlayerBarStyle::Standard);
    let mut app = home_app();
    app.settings.pick_player_style(pick);
    app.current_view = View::Albums;
    app.sync_main_view();
    let _ = app.handle_window_resized(1600.0, 900.0);
    let _ = app.apply_pane_layout(&PaneLayout::parse(spec).expect("a spec"));
    settle(&mut app);
    app
}

fn pick(app: &mut Nokkvi, style: PlayerStyle) {
    let _ = app.pick_player_style(style);
    settle(app);
}

fn spec(app: &Nokkvi) -> String {
    app.layout.layout().to_spec()
}

/// The pane says what the player is, behind a tab too; the pick where none
/// holds it.
#[test]
fn a_pane_says_what_the_player_is_before_the_pick() {
    let _look = Look::take();
    for stored in STYLES {
        assert_eq!(app_with("main", stored).player_style(), stored);
        for card in [
            "col(-24px, main, now-playing-card)",
            "row(60, main, tabs(*lyrics, now-playing-card))",
        ] {
            let app = app_with(card, stored);
            assert_eq!(app.player_style(), PlayerStyle::Card, "{card}");
        }
        let bar = app_with("col(-24px, main, player-bar)", stored).player_style();
        let want = match stored {
            PlayerStyle::Card | PlayerStyle::Bar => PlayerStyle::Bar,
            PlayerStyle::MiniPlayer => PlayerStyle::MiniPlayer,
        };
        assert_eq!(bar, want, "a Player Bar pane shows the bar that is stored");
    }
}

/// The docked face, the theme's bar and the seek bar's look follow the player
/// there is: with a card pane over a Mini Player pick, the card's seek bar is
/// the usual one and not the Mini Player's.
#[test]
fn the_theme_follows_the_player_there_is() {
    let _look = Look::take();
    let seek = (theme::seekbar_style(), theme::mini_player_seekbar_style());
    theme::set_seekbar_style(SeekbarStyle::Line);
    theme::set_mini_player_seekbar_style(SeekbarStyle::Capsule);

    let mut app = app_with("main", PlayerStyle::MiniPlayer);
    assert!(theme::is_mini_player());
    assert_eq!(app.docked_face(), PlayerFace::Bar);
    assert_eq!(theme::active_seekbar_style(), SeekbarStyle::Capsule);

    let gallery = PaneLayout::parse(SHIPPED_LAYOUT).expect("a layout");
    let _ = app.apply_pane_layout(&gallery);
    settle(&mut app);
    assert_eq!(app.docked_face(), PlayerFace::Card);
    assert!(!theme::is_mini_player());
    assert_eq!(theme::active_seekbar_style(), SeekbarStyle::Line);

    let _ = app.apply_pane_layout(&PaneLayout::default());
    settle(&mut app);
    assert!(theme::is_mini_player(), "the pick is what is left");

    theme::set_seekbar_style(seek.0);
    theme::set_mini_player_seekbar_style(seek.1);
}

/// With no pane for the player a pick is the two stored keys, and the player
/// docks as what was picked.
#[test]
fn a_pick_with_no_pane_docks_the_player_picked() {
    let _look = Look::take();
    let mut app = app_with("row(60, main, queue)", PlayerStyle::Bar);
    for style in STYLES {
        pick(&mut app, style);
        assert_eq!(app.player_style(), style);
        assert_eq!(app.settings.player_style(), style);
        assert_eq!(
            app.docked_face() == PlayerFace::Card,
            style == PlayerStyle::Card
        );
        assert_eq!(theme::is_mini_player(), style == PlayerStyle::MiniPlayer);
        assert_eq!(spec(&app), "row(60, main, queue)");
    }
}

/// A pick while a pane holds the player changes that pane, and there and back
/// (the keyboard goes by Bar on its way to the Mini Player) is the layout as
/// it was, to the letter.
#[test]
fn a_pick_swaps_the_players_pane_and_back() {
    let _look = Look::take();
    for card in [
        SHIPPED_LAYOUT,
        // At the card's own least, under it (as the owner's), dragged taller,
        // and a share of the window.
        "col(-24px, main, now-playing-card)",
        "col(-135px, main, now-playing-card)",
        "col(-260px, main, now-playing-card)",
        "col(70, main, now-playing-card)",
        // A tab, shown and not, and a bar docked on the player's pane.
        "col(60, main, tabs(now-playing-card, *lyrics))",
        "col(60, main, tabs(*now-playing-card, lyrics))",
        "col(60, main, over(now-playing-card, nav))",
        "col(-135px, main, row(50, now-playing-card, track-info))",
    ] {
        let mut app = app_with(card, PlayerStyle::Card);
        let start = spec(&app);
        let held = app.layout.pane_of(PanelKind::NowPlayingCard).is_some();
        assert!(held, "{card}");
        pick(&mut app, PlayerStyle::Bar);
        let bar = spec(&app);
        assert!(bar.contains("player-bar"), "{card}: {bar}");
        assert!(!bar.contains("now-playing-card"), "{card}: {bar}");
        assert_eq!(app.player_style(), PlayerStyle::Bar);
        assert_eq!(app.settings.pane_layout, app.layout.layout().to_setting());
        pick(&mut app, PlayerStyle::MiniPlayer);
        assert_eq!(app.player_style(), PlayerStyle::MiniPlayer);
        pick(&mut app, PlayerStyle::Bar);
        assert_eq!(spec(&app), bar, "{card}: through the Mini Player");
        pick(&mut app, PlayerStyle::MiniPlayer);
        pick(&mut app, PlayerStyle::Card);
        assert_eq!(spec(&app), start, "{card}: and back");
        assert_eq!(app.settings.player_style(), PlayerStyle::Card);
    }
}

/// The player picked comes at its own height, whatever height the other one's
/// pane had: a bar is never blown up to fill a tall card's, and a card comes
/// at its least. A pane the player shares, by a tab or side by side, keeps the
/// height its neighbour has.
#[test]
fn the_player_picked_comes_at_its_own_height() {
    let _look = Look::take();
    let bar = crate::widgets::player_bar::player_bar_height().round();
    for (card, want) in [
        (
            "col(-135px, main, now-playing-card)",
            "col(-{bar}px, main, player-bar)",
        ),
        (
            "col(-24px, main, now-playing-card)",
            "col(-{bar}px, main, player-bar)",
        ),
        (
            "col(-260px, main, now-playing-card)",
            "col(-{bar}px, main, player-bar)",
        ),
        (
            "col(70, main, now-playing-card, line)",
            "col(-{bar}px, main, player-bar, line)",
        ),
        (
            "col(200px, queue, now-playing-card)",
            "col(-{bar}px, queue, player-bar)",
        ),
        (
            "col(square, now-playing, now-playing-card)",
            "col(square, now-playing, player-bar)",
        ),
        (
            "col(-135px, main, row(50, now-playing-card, track-info))",
            "col(-{bar}px, main, row(50, player-bar, track-info))",
        ),
        (
            "col(60, main, row(50, now-playing-card, lyrics))",
            "col(60, main, row(50, player-bar, lyrics))",
        ),
        (
            "col(60, main, tabs(now-playing-card, *lyrics))",
            "col(60, main, tabs(player-bar, *lyrics))",
        ),
    ] {
        let mut app = app_with(card, PlayerStyle::Card);
        pick(&mut app, PlayerStyle::Bar);
        let want = want.replace("{bar}", &bar.to_string());
        assert_eq!(spec(&app), want, "{card}");
        // With the layout changed since, there is nothing to go back to.
        let mut other = app_with(&want, PlayerStyle::Bar);
        pick(&mut other, PlayerStyle::Card);
        let back = spec(&other);
        assert_eq!(
            back,
            want.replace(&format!("-{bar}px"), "-135px")
                .replace("player-bar", "now-playing-card")
        );
    }
}

/// The way back is the text that was there, as it was typed, also with the
/// bar over a cover meanwhile, and only while nothing else changed the panes.
#[test]
fn the_way_back_is_the_text_that_was_there() {
    let _look = Look::take();
    let typed =
        "row( -square, col(-24px, over(main, nav), now-playing-card, line), browsing-art, line )";
    let mut app = app_with(typed, PlayerStyle::Bar);
    app.settings.player_bar_over_cover = true;
    app.layout.saved_spec = typed.to_string();
    app.settings.pane_layout = typed.to_string();
    settle(&mut app);
    for style in [PlayerStyle::Bar, PlayerStyle::MiniPlayer] {
        pick(&mut app, style);
        assert_ne!(app.settings.pane_layout, typed);
        pick(&mut app, PlayerStyle::Card);
        assert_eq!(app.settings.pane_layout, typed, "{style:?}");
        assert_eq!(app.layout.saved_spec, typed, "{style:?}");
    }
    pick(&mut app, PlayerStyle::Bar);
    let moved = "row(60, main, col(-72px, queue, player-bar))";
    let _ = app.apply_pane_layout(&PaneLayout::parse(moved).expect("a spec"));
    settle(&mut app);
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(
        spec(&app),
        "row(60, main, col(-135px, queue, now-playing-card))"
    );
}

/// The owner's layout: a bar picked on the card is on screen in the card's
/// place at once and after a restart, in the wide window with no room for the
/// cover and in a narrow tile.
#[test]
fn a_bar_picked_on_a_card_pane_is_on_screen() {
    let _look = Look::take();
    let own =
        "row(-square, col(-24px, over(main, nav), now-playing-card, line), browsing-art, line)";
    for (width, height) in [
        (1280.0, 900.0),
        (900.0, 900.0),
        (564.0, 1000.0),
        (1848.0, 1000.0),
    ] {
        let mut app = app_with(own, PlayerStyle::Card);
        app.settings.player_bar_over_cover = true;
        let _ = app.handle_window_resized(width, height);
        settle(&mut app);
        pick(&mut app, PlayerStyle::Bar);
        let picked = spec(&app);
        let mut again = app_with(&picked, PlayerStyle::Bar);
        again.settings.player_bar_over_cover = true;
        let _ = again.handle_window_resized(width, height);
        settle(&mut again);
        for app in [&app, &again] {
            let lifted = app.lifted_bar_box().is_some();
            let docked = app.chrome_rect(nokkvi_data::types::pane_layout::Chrome::PlayerBar);
            assert!(
                lifted || docked.height >= 71.0,
                "{width} x {height}: {picked}, {docked:?}"
            );
        }
    }
}

/// The choice that is lit already is stored too: a card pane shows the card
/// whatever is stored, and the player stays a card once that layout is gone.
#[test]
fn picking_the_lit_style_stores_it() {
    let _look = Look::take();
    let mut app = app_with("col(-135px, main, now-playing-card)", PlayerStyle::Bar);
    assert_eq!(app.player_style(), PlayerStyle::Card);
    let before = spec(&app);
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(app.settings.player_style(), PlayerStyle::Card);
    assert_eq!(spec(&app), before);
}

/// Where the card has no room in the player's pane the pick changes nothing,
/// here or in what would be saved, and says what would help.
#[test]
fn a_pick_with_no_room_changes_nothing() {
    let _look = Look::take();
    let mut app = app_with("col(-56px, main, player-bar)", PlayerStyle::Bar);
    // Every pane has its room in this one, but not with a card 230 px wide.
    let _ = app.handle_window_resized(200.0, 420.0);
    settle(&mut app);
    assert!(app.layout_fits(), "the bar has its room");
    let (before, saved) = (spec(&app), app.settings.pane_layout.clone());
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(spec(&app), before);
    assert_eq!(app.settings.pane_layout, saved);
    assert_eq!(app.settings.player_style(), PlayerStyle::Bar);
    assert_eq!(app.player_style(), PlayerStyle::Bar);
    let toast = app.toast.toasts.back().expect("a toast").message.clone();
    assert!(toast.starts_with("No room for the card"), "{toast}");
}

/// In a low window the card's pane is short, whatever height it is kept at:
/// the bar's is as low as it goes, and the way back is the layout as it was.
#[test]
fn a_pick_in_a_low_window_keeps_the_least_height() {
    let _look = Look::take();
    let bar = crate::widgets::player_bar::player_bar_height().round();
    for height in [420.0, 480.0, 560.0, 700.0] {
        let mut app = app_with("col(-135px, main, now-playing-card)", PlayerStyle::Card);
        let _ = app.handle_window_resized(1600.0, height);
        settle(&mut app);
        pick(&mut app, PlayerStyle::Bar);
        let low = format!("col(-{bar}px, main, player-bar)");
        assert_eq!(spec(&app), low, "at {height}");
        pick(&mut app, PlayerStyle::Card);
        assert_eq!(
            spec(&app),
            "col(-135px, main, now-playing-card)",
            "at {height}"
        );
    }
}

/// A pick never makes the panes go: with no room for the player picked, on a
/// dock or in its pane, nothing changes.
#[test]
fn no_pick_makes_the_panes_go() {
    let _look = Look::take();
    let mut refused = 0;
    for (spec_of, width) in [
        ("col(50, main, queue)", 1600.0),
        ("col(-135px, main, player-bar)", 1600.0),
        ("row(200px, under(queue, player-bar), main)", 390.0),
    ] {
        // Around where each has room for the bar and not for the card.
        for height in [260, 300, 340, 380, 436, 440, 520] {
            for from in STYLES {
                for to in STYLES.into_iter().filter(|to| *to != from) {
                    let mut app = app_with(spec_of, from);
                    let _ = app.handle_window_resized(width, height as f32);
                    settle(&mut app);
                    let (fitted, before) = (app.layout_fits(), app.player_style());
                    pick(&mut app, to);
                    if !fitted {
                        continue;
                    }
                    let on = format!("{spec_of} at {height}: {from:?} to {to:?}");
                    assert!(app.layout_fits(), "{on}");
                    if app.player_style() != to {
                        assert_eq!(app.player_style(), before, "{on}");
                        assert!(app.toast.toasts.back().is_some(), "{on}");
                        refused += 1;
                    }
                }
            }
        }
    }
    assert!(refused > 0, "some window was too small for one of them");
}

/// Over the Cover hides the bar's pane. The pane picked in its place is
/// measured as one on screen, or the room for a docked card was asked for too.
#[test]
fn a_pick_over_a_pane_that_stepped_aside_has_its_room() {
    let _look = Look::take();
    let mut app = app_with(
        "col(-72px, row(50, main, now-playing), player-bar)",
        PlayerStyle::Bar,
    );
    app.settings.player_bar_over_cover = true;
    let _ = app.handle_window_resized(1600.0, 310.0);
    settle(&mut app);
    assert!(
        !app.layout.collapsed.is_empty(),
        "the bar is over the cover"
    );
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(app.player_style(), PlayerStyle::Card);
    assert!(app.layout_fits());
}

/// A saved layout nokkvi can't read stays in config.toml for the user to put
/// right: a pick saves the panes only where it changed them, and never over
/// that text.
#[test]
fn a_pick_leaves_a_layout_it_cannot_read() {
    let _look = Look::take();
    let typo = "row(60, main, queue";
    for panes in ["main", "col(-135px, main, now-playing-card)"] {
        let mut app = app_with(panes, PlayerStyle::Card);
        app.layout.saved_spec = typo.to_string();
        app.settings.pane_layout = typo.to_string();
        for style in [PlayerStyle::Bar, PlayerStyle::Card] {
            pick(&mut app, style);
            assert_eq!(app.player_style(), style, "{panes}");
            assert_eq!(app.layout.saved_spec, typo, "{panes}");
            assert_eq!(app.settings.pane_layout, typo, "{panes}");
        }
    }
}

/// The owner's window: Gallery, and at 788 px or less the saved "narrow".
const OWN: &str =
    "row(-square, col(-24px, over(main, nav), now-playing-card, line), browsing-art, line)";
const OWN_SAVED: [&str; 2] = [
    "wide: row(37.1, col(-square, navigation, under(now-playing, player-bar), line), main, line)",
    "narrow: col(95.2, queue, now-playing-card, line)",
];

/// An app whose config.toml has these texts, in a window `width` wide.
fn app_ruled(own: &str, saved: &[&str], rules: &[&str], stored: PlayerStyle, width: f32) -> Nokkvi {
    let mut app = app_with("main", stored);
    let texts = |list: &[&str]| list.iter().map(ToString::to_string).collect::<Vec<_>>();
    app.settings.saved_layouts = texts(saved);
    app.settings.layout_rules = texts(rules);
    app.settings.pane_layout = own.to_string();
    let _ = app.pane_layout_setting_loaded(own, false);
    app.sync_player_style();
    settle(&mut app);
    cross(&mut app, width);
    app
}

/// The window `width` wide, rested, with the size rules read.
fn cross(app: &mut Nokkvi, width: f32) {
    let _ = app.handle_window_resized(width, 1000.0);
    let _ = app.settle_auto_layout();
    settle(app);
}

/// What config.toml says of the panes: `pane_layout`, then the saved ones.
fn texts(app: &Nokkvi) -> (String, Vec<String>) {
    (
        app.layout.saved_spec.clone(),
        app.settings.saved_layouts.clone(),
    )
}

/// One pick, at either width, is the player at both, and the way back gives
/// every text back to the letter, whichever width it is taken at (the owner's
/// own config).
#[test]
fn one_pick_holds_in_every_layout_the_window_switches_between() {
    let _look = Look::take();
    let widths = [1852.0, 564.0];
    for over_cover in [false, true] {
        for picked_at in widths {
            for back_at in widths {
                for style in [PlayerStyle::Bar, PlayerStyle::MiniPlayer] {
                    let on = format!("{style:?} at {picked_at}, back at {back_at}");
                    let mut app = app_ruled(
                        OWN,
                        &OWN_SAVED,
                        &["w<=788: narrow"],
                        PlayerStyle::Bar,
                        picked_at,
                    );
                    app.settings.player_bar_over_cover = over_cover;
                    settle(&mut app);
                    let typed = texts(&app);
                    assert_eq!(typed.0, OWN);
                    pick(&mut app, style);
                    let picked = texts(&app);
                    for width in [564.0, 1852.0, 564.0, 1852.0, back_at] {
                        cross(&mut app, width);
                        assert_eq!(app.player_style(), style, "{on}, seen at {width}");
                        assert_eq!(texts(&app), picked, "a crossing writes nothing: {on}");
                    }
                    assert_eq!(picked.1[0], OWN_SAVED[0], "no rule names \"wide\"");
                    pick(&mut app, PlayerStyle::Card);
                    assert_eq!(texts(&app), typed, "{on}");
                    for width in widths {
                        cross(&mut app, width);
                        assert_eq!(app.player_style(), PlayerStyle::Card, "{on}");
                        assert_eq!(texts(&app), typed, "{on}");
                    }
                }
            }
        }
    }
}

/// The bar and the card in different layouts stay so until a pick; the first
/// one holds in both, also where its choice was lit already.
#[test]
fn a_pick_ends_two_players_in_two_layouts() {
    let _look = Look::take();
    let narrow = "narrow: col( -72px, queue, player-bar )";
    let mut app = app_ruled(
        OWN,
        &[narrow],
        &["w<=788: narrow"],
        PlayerStyle::Bar,
        1600.0,
    );
    for (width, style) in [(700.0, PlayerStyle::Bar), (1600.0, PlayerStyle::Card)] {
        cross(&mut app, width);
        assert_eq!(app.player_style(), style, "as they were set up");
    }
    assert_eq!(texts(&app), (OWN.to_string(), vec![narrow.to_string()]));
    // Lit already, and a pick all the same.
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(texts(&app).0, OWN);
    cross(&mut app, 700.0);
    assert_eq!(app.player_style(), PlayerStyle::Card);
    assert_eq!(spec(&app), "col(-135px, queue, now-playing-card)");
    // Back to the bar there: the text it was typed in.
    pick(&mut app, PlayerStyle::Bar);
    assert_eq!(app.settings.saved_layouts, [narrow]);
    cross(&mut app, 1600.0);
    assert_eq!(app.player_style(), PlayerStyle::Bar);
}

/// Only what a rule can bring up changes: a layout named twice changes once,
/// whatever the case it is named in, and a rule for a layout that is gone or
/// can't be read leaves every text as it was typed.
#[test]
fn a_pick_leaves_every_other_text_as_typed() {
    let _look = Look::take();
    let saved = [
        "broken: col(50, queue, now-playing-card",
        "Spare:  col( -135px, main, now-playing-card )",
        "Tall: col( -140px, main, now-playing-card )",
        "no colon here",
        "tall: col(-200px, queue, now-playing-card)",
        "Plain: row( 60, main, queue )",
    ];
    let rules = [
        "w<=500: broken",
        "w<=600: gone",
        "w<=788: tall",
        "portrait: TALL",
        "h<=300: Plain",
    ];
    let own = "col( -135px, main, now-playing-card )";
    for width in [1600.0, 700.0] {
        let mut app = app_ruled(own, &saved, &rules, PlayerStyle::Card, width);
        let bar = crate::widgets::player_bar::player_bar_height().round();
        pick(&mut app, PlayerStyle::Bar);
        let (own_now, saved_now) = texts(&app);
        assert_eq!(own_now, format!("col(-{bar}px, main, player-bar)"));
        for (at, text) in saved.iter().enumerate() {
            if at == 2 {
                assert_eq!(
                    saved_now[at],
                    format!("Tall: col(-{bar}px, main, player-bar)")
                );
            } else {
                assert_eq!(saved_now[at], *text);
            }
        }
        cross(&mut app, 2300.0 - width);
        pick(&mut app, PlayerStyle::Card);
        assert_eq!(texts(&app).0, own);
        assert_eq!(app.settings.saved_layouts, saved);
    }
}

/// A layout with no pane for the player shows the pick; the one with a pane
/// changes with it, whichever of the two is on screen.
#[test]
fn a_pick_reaches_the_pane_from_a_layout_without_one() {
    let _look = Look::take();
    let narrow = "narrow: col(-135px, main, now-playing-card)";
    let own = "row( 60, main, queue )";
    for width in [1600.0, 700.0] {
        let mut app = app_ruled(
            own,
            &[narrow],
            &["w<=788: narrow"],
            PlayerStyle::Card,
            width,
        );
        pick(&mut app, PlayerStyle::MiniPlayer);
        for width in [700.0, 1600.0] {
            cross(&mut app, width);
            assert_eq!(app.player_style(), PlayerStyle::MiniPlayer, "{width}");
        }
        assert_eq!(texts(&app).0, own, "nothing there to change");
        pick(&mut app, PlayerStyle::Card);
        assert_eq!(texts(&app), (own.to_string(), vec![narrow.to_string()]));
    }
}

/// Where the player picked has no room in the layout on screen nothing changes
/// in the others either.
#[test]
fn a_pick_with_no_room_changes_no_other_layout() {
    let _look = Look::take();
    let saved = ["narrow: col(-56px, main, player-bar)"];
    let own = "row(60, main, col(-72px, queue, player-bar))";
    let mut app = app_ruled(own, &saved, &["w<=788: narrow"], PlayerStyle::Bar, 700.0);
    let _ = app.handle_window_resized(200.0, 420.0);
    settle(&mut app);
    assert!(app.layout_fits(), "the bar has its room");
    let before = texts(&app);
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(texts(&app), before);
    assert_eq!(app.settings.player_style(), PlayerStyle::Bar);
    cross(&mut app, 1600.0);
    assert_eq!(app.player_style(), PlayerStyle::Bar);
    assert_eq!(spec(&app), own);
}

/// A layout picked by hand under a rule is kept nowhere, and the pick of the
/// player holds in it, in the rule's and in the one before the rules.
#[test]
fn a_pick_over_a_layout_picked_by_hand_reaches_the_kept_ones() {
    let _look = Look::take();
    let mut app = app_ruled(
        OWN,
        &OWN_SAVED,
        &["w<=788: narrow"],
        PlayerStyle::Card,
        700.0,
    );
    let typed = texts(&app);
    let by_hand = "row(50, main, col(-150px, queue, now-playing-card))";
    let _ = app.pick_pane_layout(&PaneLayout::parse(by_hand).expect("a spec"));
    settle(&mut app);
    assert!(app.layout.auto.picked);
    pick(&mut app, PlayerStyle::Bar);
    assert_eq!(app.player_style(), PlayerStyle::Bar);
    assert!(app.layout.auto.picked, "still the one picked by hand");
    let picked = texts(&app);
    assert!(picked.0.contains("player-bar"), "{picked:?}");
    assert!(picked.1[1].contains("player-bar"), "{picked:?}");
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(spec(&app), by_hand);
    assert_eq!(texts(&app), typed);
    pick(&mut app, PlayerStyle::Bar);
    for width in [1600.0, 700.0] {
        cross(&mut app, width);
        assert_eq!(app.player_style(), PlayerStyle::Bar, "{width}");
    }
}

/// A view opened from the navigation in the rule's layout takes a pane there;
/// the pick keeps that on screen and saves the layout with its view pinned.
#[test]
fn a_pick_keeps_the_view_a_nav_tab_opened_under_a_rule() {
    let _look = Look::take();
    let mut app = app_ruled(
        OWN,
        &OWN_SAVED,
        &["w<=788: narrow"],
        PlayerStyle::Card,
        564.0,
    );
    let typed = texts(&app);
    let _ = app.handle_switch_view(View::Albums);
    settle(&mut app);
    assert_eq!(spec(&app), "col(95.2, main, now-playing-card, line)");
    assert_eq!(texts(&app), typed);
    let bar = crate::widgets::player_bar::player_bar_height().round();
    pick(&mut app, PlayerStyle::Bar);
    assert_eq!(spec(&app), format!("col(-{bar}px, main, player-bar, line)"));
    assert_eq!(app.layout.main_view, View::Albums);
    assert_eq!(
        texts(&app).1[1],
        format!("narrow: col(-{bar}px, queue, player-bar, line)")
    );
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(spec(&app), "col(95.2, main, now-playing-card, line)");
    assert_eq!(texts(&app), typed);
}

/// Each text has a way back of its own: one edited between two picks gets the
/// new player at its own height, and the other its old text all the same.
#[test]
fn a_hand_edit_of_one_layout_leaves_the_others_way_back() {
    let _look = Look::take();
    let mut app = app_ruled(
        OWN,
        &OWN_SAVED,
        &["w<=788: narrow"],
        PlayerStyle::Card,
        1852.0,
    );
    pick(&mut app, PlayerStyle::Bar);
    // config.toml edited: the narrow layout shows Albums from here on.
    app.settings.saved_layouts[1] = "narrow: col(-72px, albums, player-bar)".to_string();
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(texts(&app).0, OWN);
    assert_eq!(
        app.settings.saved_layouts[1],
        "narrow: col(-135px, albums, now-playing-card)"
    );
    // And the own one edited while the rule's is on screen.
    pick(&mut app, PlayerStyle::Bar);
    cross(&mut app, 564.0);
    let edited = "col(-72px, main, player-bar)";
    app.settings.pane_layout = edited.to_string();
    let _ = app.pane_layout_setting_loaded(edited, false);
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(
        app.settings.saved_layouts[1],
        "narrow: col(-135px, albums, now-playing-card)"
    );
    cross(&mut app, 1852.0);
    assert_eq!(spec(&app), "col(-135px, main, now-playing-card)");
}

/// A `pane_layout` nokkvi can't read is left as typed on a crossing and by a
/// pick at either width, and the panes that stand in for it change.
#[test]
fn a_layout_it_cannot_read_outlives_a_pick_under_a_rule() {
    let _look = Look::take();
    let typo = "row(60, main, queue";
    let mut app = app_ruled(
        "col(-135px, main, now-playing-card)",
        &OWN_SAVED,
        &["w<=788: narrow"],
        PlayerStyle::Card,
        1600.0,
    );
    app.settings.pane_layout = typo.to_string();
    let _ = app.pane_layout_setting_loaded(typo, false);
    for (width, style) in [
        (564.0, PlayerStyle::Bar),
        (1600.0, PlayerStyle::Card),
        (1600.0, PlayerStyle::Bar),
        (564.0, PlayerStyle::Card),
    ] {
        cross(&mut app, width);
        pick(&mut app, style);
        assert_eq!(app.player_style(), style);
        assert_eq!(app.layout.saved_spec, typo, "{style:?} at {width}");
    }
    assert_eq!(app.settings.saved_layouts, OWN_SAVED);
}

/// There and back over many texts, by many ways round: every text is the one
/// that was typed, and each style on the way holds at every width.
#[test]
fn there_and_back_is_every_text_to_the_letter() {
    let _look = Look::take();
    let cards = [
        OWN,
        "col(95.2, queue, now-playing-card, line)",
        "col(-24px, main, now-playing-card)",
        "col(-260px, main, now-playing-card)",
        "col( 70 , main, card, line )",
        "col(200px, card, main)",
        "col(-135px, main, row(50, now-playing-card, track-info))",
        "col(60, main, tabs(now-playing-card, *lyrics))",
        "over(col(-140px, row(50, main, queue), player-card), nav)",
        "col(-135px, main, row(50, col(-30px, now-playing-card, seek-bar), metadata-strip))",
        "row(60, main, queue)",
        "",
    ];
    let walks: [&[(PlayerStyle, f32)]; 4] = [
        &[(PlayerStyle::Bar, 1852.0), (PlayerStyle::Card, 564.0)],
        &[(PlayerStyle::MiniPlayer, 564.0), (PlayerStyle::Card, 564.0)],
        &[
            (PlayerStyle::Bar, 564.0),
            (PlayerStyle::MiniPlayer, 1100.0),
            (PlayerStyle::Bar, 1852.0),
            (PlayerStyle::Card, 1100.0),
        ],
        &[
            (PlayerStyle::MiniPlayer, 1852.0),
            (PlayerStyle::Bar, 1852.0),
            (PlayerStyle::Card, 1852.0),
            (PlayerStyle::Bar, 564.0),
            (PlayerStyle::Card, 1852.0),
        ],
    ];
    for (at, own) in cards.iter().enumerate() {
        for walk in walks {
            let (narrow, middle) = (cards[(at + 1) % cards.len()], cards[(at + 5) % cards.len()]);
            let (narrow, middle) = (format!("n: {narrow}"), format!("Mid dle : {middle}"));
            let mut app = app_ruled(
                own,
                &[&narrow, &middle],
                &["w<=788: n", "w<=1200: mid dle", "w<=1300: N"],
                PlayerStyle::Card,
                1852.0,
            );
            let typed = texts(&app);
            for &(style, width) in walk {
                cross(&mut app, width);
                pick(&mut app, style);
                for seen in [564.0, 1100.0, 1852.0] {
                    cross(&mut app, seen);
                    assert_eq!(app.player_style(), style, "{typed:?} {walk:?} at {seen}");
                }
            }
            assert_eq!(texts(&app), typed, "{walk:?}");
        }
    }
}

/// The Settings row and the menus go through the pick.
#[test]
fn the_settings_row_is_a_pick() {
    let _look = Look::take();
    let mut app = app_with("col(-135px, main, now-playing-card)", PlayerStyle::Card);
    let _ = app.handle_settings_general(
        "general.player_bar_style".to_string(),
        SettingValue::Enum {
            val: "Bar".to_string(),
            options: PlayerStyle::LABELS.to_vec(),
        },
    );
    settle(&mut app);
    assert_eq!(app.player_style(), PlayerStyle::Bar);
    assert!(app.layout.pane_of(PanelKind::PlayerBar).is_some());
}

/// The first frame of a resumed session has the player the settings load will
/// find, for each of the three, with a pane for it and without.
#[test]
fn the_first_frame_has_the_player() {
    let _look = Look::take();
    for layout in ["", "row(60, main, queue)", SHIPPED_LAYOUT] {
        for style in STYLES {
            theme::set_player_dock(theme::PlayerDock::Bar);
            theme::set_player_bar_style(PlayerBarStyle::Standard);
            let mut startup = nokkvi_data::services::settings_tables::shipped_live_settings();
            startup.pick_player_style(style);
            startup.pane_layout = layout.to_string();
            let mut app = test_app();
            theme::apply_settings_look(&startup);
            app.start_on_saved_look(&startup);
            app.window.width = 1600.0;
            app.window.height = 900.0;
            let first = (
                app.player_style(),
                app.docked_face(),
                theme::is_mini_player(),
            );
            let want = if layout == SHIPPED_LAYOUT {
                PlayerStyle::Card
            } else {
                style
            };
            assert_eq!(first.0, want, "{layout:?} {style:?}");
            app.screen = crate::Screen::Home;
            let _ = app.update(Message::NoOp);
            let _ = app.handle_player_settings_loaded(startup);
            settle(&mut app);
            let then = (
                app.player_style(),
                app.docked_face(),
                theme::is_mini_player(),
            );
            assert_eq!(first, then, "{layout:?} {style:?}");
        }
    }
}

/// Bar picked on the card where it sits over a cover makes the Over the Cover
/// Style the bar too: the bar would come up as the same card. So does a pick on
/// the card at its dock, for the next cover. And the stored settings are what
/// the app shows, through the load that follows each save.
#[test]
fn a_bar_picked_on_the_lifted_card_comes_up_as_a_bar() {
    use nokkvi_data::types::player_settings::OverCoverStyle;

    use crate::{
        app_message::LayoutMessage,
        update::{
            bar_over_cover::CardSite,
            pane_settings::{PaneSetting, PaneSettingValue},
        },
    };
    let _look = Look::take();
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (mut app, path) = runtime.block_on(super::library::test_app_with_shell());
    let _entered = runtime.enter();
    app.start_view_applied = true;
    app.screen = crate::Screen::Home;
    app.current_view = View::Albums;
    app.sync_main_view();
    let _ = app.handle_window_resized(1600.0, 900.0);
    let set = |app: &mut Nokkvi, setting, value| {
        let _ = app.update(Message::Layout(LayoutMessage::SetPaneSetting(
            setting, value,
        )));
        settle(app);
    };
    use PaneSettingValue::{Choice, Toggle};
    for (layout, over) in [
        ("row(50, main, now-playing)", true),
        ("row(50, main, queue)", false),
    ] {
        set(&mut app, PaneSetting::BarStyle, Choice("Card"));
        set(&mut app, PaneSetting::BarOverCoverStyle, Choice("Card"));
        set(&mut app, PaneSetting::BarOverCover, Toggle(true));
        let _ = app.apply_pane_layout(&PaneLayout::parse(layout).expect("a spec"));
        settle(&mut app);
        assert_eq!(app.player_style(), PlayerStyle::Card);
        assert_eq!(
            matches!(app.card_site(), Some(CardSite::Cover(_))),
            over,
            "{layout}"
        );
        set(&mut app, PaneSetting::BarStyle, Choice("Bar"));
        assert_eq!(app.player_style(), PlayerStyle::Bar);
        assert!(
            app.cover_card_place().is_none(),
            "{layout}: no card is left"
        );
        // A cover the next layout brings up has the bar as well.
        let want = OverCoverStyle::Bar;
        assert_eq!(app.settings.player_bar_over_cover_style, want, "{layout}");
        let stored = app
            .app_service
            .as_ref()
            .expect("a backend")
            .settings()
            .settings_manager()
            .blocking_lock()
            .get_player_settings();
        assert_eq!(stored.player_style(), PlayerStyle::Bar);
        assert_eq!(stored.player_bar_over_cover_style, want);
    }
    // The test config as a fresh install has it, for the tests after this.
    set(&mut app, PaneSetting::BarStyle, Choice("Card"));
    set(&mut app, PaneSetting::BarOverCoverStyle, Choice("Card"));
    set(&mut app, PaneSetting::BarOverCover, Toggle(false));
    drop(app);
    let _ = std::fs::remove_file(path);
}

/// Bar picked on a card that stands in its pane is a bar over the cover too,
/// also one only the next layout has; the card again leaves the Over the Cover
/// Style as it was, wherever it is picked.
#[test]
fn a_bar_picked_on_a_standing_card_is_a_bar_over_the_cover() {
    use nokkvi_data::types::player_settings::OverCoverStyle;

    use crate::{
        app_message::LayoutMessage,
        update::{
            bar_over_cover::BarPlace,
            pane_settings::{
                PaneSetting,
                PaneSettingValue::{Choice, Toggle},
            },
        },
    };
    let _look = Look::take();
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (mut app, path) = runtime.block_on(super::library::test_app_with_shell());
    let _entered = runtime.enter();
    app.start_view_applied = true;
    app.screen = crate::Screen::Home;
    app.current_view = View::Albums;
    app.sync_main_view();
    let _ = app.handle_window_resized(1600.0, 900.0);
    let set = |app: &mut Nokkvi, setting, value| {
        let _ = app.update(Message::Layout(LayoutMessage::SetPaneSetting(
            setting, value,
        )));
        settle(app);
    };
    let stored = |app: &Nokkvi| {
        let shell = app.app_service.as_ref().expect("a backend").settings();
        shell
            .settings_manager()
            .blocking_lock()
            .get_player_settings()
            .player_bar_over_cover_style
    };
    for (spec, over_at_once) in [(OWN, true), ("col(80, main, now-playing-card)", false)] {
        for (label, back_in_settings) in [("Bar", false), ("Mini Player", true)] {
            set(&mut app, PaneSetting::BarStyle, Choice("Card"));
            set(&mut app, PaneSetting::BarOverCoverStyle, Choice("Card"));
            set(&mut app, PaneSetting::BarOverCover, Toggle(true));
            let _ = app.apply_pane_layout(&PaneLayout::parse(spec).expect("a spec"));
            settle(&mut app);
            assert!(!app.bar_is_lifted(), "{spec}: a card in its pane stays");
            set(&mut app, PaneSetting::BarStyle, Choice(label));
            assert_ne!(app.player_style(), PlayerStyle::Card);
            assert_eq!(app.bar_is_lifted(), over_at_once, "{spec}");
            assert!(app.cover_card_place().is_none(), "{spec}: a card came up");
            assert_eq!(stored(&app), OverCoverStyle::Bar);
            if !over_at_once {
                let wider = PaneLayout::parse("row(50, main, now-playing)").expect("a spec");
                let _ = app.apply_pane_layout(&wider);
                settle(&mut app);
                assert!(matches!(app.bar_place(), BarPlace::OverCover(_)));
                assert!(app.cover_card_place().is_none(), "{spec}: a card came up");
            }
            if back_in_settings {
                pick(&mut app, PlayerStyle::Card);
            } else {
                set(&mut app, PaneSetting::BarStyle, Choice("Card"));
            }
            assert_eq!(app.player_style(), PlayerStyle::Card);
            assert_eq!(
                app.settings.player_bar_over_cover_style,
                OverCoverStyle::Card,
                "{spec}: as it was"
            );
            assert_eq!(stored(&app), OverCoverStyle::Card, "{spec}: as it was");
        }
    }
    // Over the Cover off, nothing says how a bar comes up there.
    set(&mut app, PaneSetting::BarOverCover, Toggle(false));
    set(&mut app, PaneSetting::BarStyle, Choice("Bar"));
    assert_eq!(stored(&app), OverCoverStyle::Card);
    // The test config as a fresh install has it, for the tests after this.
    set(&mut app, PaneSetting::BarStyle, Choice("Card"));
    drop(app);
    let _ = std::fs::remove_file(path);
}

/// A pick that changes no player in a layout writes nothing of it: the lit
/// choice leaves a line that is not what its panes are.
#[test]
fn the_lit_choice_leaves_a_line_edited_by_hand() {
    let _look = Look::take();
    let mut app = app_ruled(
        OWN,
        &OWN_SAVED,
        &["w<=788: narrow"],
        PlayerStyle::Card,
        564.0,
    );
    let edited = "narrow: col(80, queue, now-playing-card, line)";
    app.settings.saved_layouts[1] = edited.to_string();
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(
        texts(&app),
        (OWN.to_string(), vec![OWN_SAVED[0].into(), edited.into()])
    );
}

/// A saved layout brought up by its chip, with no rule in force, after a pick
/// changed its line: the way back gives the panes on screen what the line gets,
/// so the chip stays lit and no height a person set is lost.
#[test]
fn a_layout_brought_up_by_hand_goes_back_with_its_line() {
    let _look = Look::take();
    let mut app = app_ruled(
        OWN,
        &OWN_SAVED,
        &["w<=788: narrow"],
        PlayerStyle::Card,
        1852.0,
    );
    pick(&mut app, PlayerStyle::Bar);
    let line = app.settings.saved_layouts[1].clone();
    let narrow = SavedLayouts::read(&line).expect("a saved layout");
    let _ = app.pick_pane_layout(&narrow.layout);
    settle(&mut app);
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(app.settings.saved_layouts, OWN_SAVED.map(String::from));
    let narrow = SavedLayouts::read(OWN_SAVED[1]).expect("a saved layout");
    assert_eq!(spec(&app), narrow.layout.to_spec());
}

/// The card Over the Cover draws for a player that is a bar (a v0.37 setup)
/// has the Player Style in its menu too: Card is lit, since a card is what is
/// there, and a bar picked is a bar there.
#[test]
fn a_bars_card_on_a_cover_has_the_player_style_in_its_menu() {
    use nokkvi_data::types::player_settings::OverCoverStyle;

    use crate::{
        app_message::LayoutMessage,
        update::{
            bar_over_cover::{BarPlace, CardSite},
            pane_settings::{
                PaneSetting,
                PaneSettingValue::{Choice, Toggle},
            },
        },
    };
    let _look = Look::take();
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (mut app, path) = runtime.block_on(super::library::test_app_with_shell());
    let _entered = runtime.enter();
    app.start_view_applied = true;
    app.screen = crate::Screen::Home;
    app.current_view = View::Albums;
    app.sync_main_view();
    // In step with its store, as a login leaves it: the layout below is saved
    // on a task, and a settings row's reload from before that save is told by
    // the text it replaced.
    let stored = {
        let shell = app.app_service.as_ref().expect("a backend");
        let manager = shell.settings().settings_manager();
        let manager = manager.blocking_lock();
        manager.get_player_settings()
    };
    let _ = app.handle_player_settings_loaded(stored);
    let _ = app.handle_window_resized(1600.0, 900.0);
    let set = |app: &mut Nokkvi, setting, value| {
        let _ = app.update(Message::Layout(LayoutMessage::SetPaneSetting(
            setting, value,
        )));
        settle(app);
    };
    let layout = PaneLayout::parse("row(50, main, now-playing)").expect("a spec");
    let _ = app.apply_pane_layout(&layout);
    settle(&mut app);
    for (label, style) in [
        ("Bar", PlayerStyle::Bar),
        ("Mini Player", PlayerStyle::MiniPlayer),
        ("Card", PlayerStyle::Card),
    ] {
        // A bar at the dock, the card over a cover.
        set(&mut app, PaneSetting::BarOverCover, Toggle(false));
        set(&mut app, PaneSetting::BarStyle, Choice("Bar"));
        set(&mut app, PaneSetting::BarOverCoverStyle, Choice("Card"));
        assert_eq!(app.pane_setting_now(PaneSetting::BarStyle), Choice("Bar"));
        set(&mut app, PaneSetting::BarOverCover, Toggle(true));
        assert!(matches!(app.card_site(), Some(CardSite::Cover(_))));
        assert_eq!(app.player_style(), PlayerStyle::Bar);

        let listed = app.cover_card_menu_settings();
        assert_eq!(
            listed[..3],
            [
                PaneSetting::BarStyle,
                PaneSetting::BarOverCover,
                PaneSetting::CardSurface
            ],
            "one group says which player it is"
        );
        assert_eq!(app.pane_setting_now(PaneSetting::BarStyle), Choice("Card"));

        set(&mut app, PaneSetting::BarStyle, Choice(label));
        assert_eq!(app.player_style(), style, "{label}");
        assert_eq!(app.settings.player_style(), style, "{label}");
        assert!(matches!(app.bar_place(), BarPlace::OverCover(_)), "{label}");
        let card = style == PlayerStyle::Card;
        assert_eq!(
            app.cover_card_place().is_some(),
            card,
            "{label} is what is there now"
        );
        let over = if card {
            OverCoverStyle::Card
        } else {
            OverCoverStyle::Bar
        };
        assert_eq!(app.settings.player_bar_over_cover_style, over, "{label}");
        assert_eq!(app.pane_setting_now(PaneSetting::BarStyle), Choice(label));
    }
    // The test config as a fresh install has it, for the tests after this.
    set(&mut app, PaneSetting::BarStyle, Choice("Card"));
    set(&mut app, PaneSetting::BarOverCoverStyle, Choice("Card"));
    set(&mut app, PaneSetting::BarOverCover, Toggle(false));
    drop(app);
    let _ = std::fs::remove_file(path);
}

/// Over the Cover brings the card up as the card, whatever style is stored
/// for a bar, and a bar in its stored one.
#[test]
fn over_the_cover_keeps_the_card_a_card() {
    use nokkvi_data::types::player_settings::OverCoverStyle;
    let _look = Look::take();
    for style in STYLES {
        for stored in [OverCoverStyle::Card, OverCoverStyle::Bar] {
            let mut app = app_with("row(50, main, now-playing)", style);
            app.settings.player_bar_over_cover = true;
            app.settings.player_bar_over_cover_style = stored;
            settle(&mut app);
            let card = style == PlayerStyle::Card || stored == OverCoverStyle::Card;
            assert_eq!(
                app.cover_card_place().is_some(),
                card,
                "{style:?} {stored:?}"
            );
            assert_eq!(app.settings.player_bar_over_cover_style, stored);
        }
    }
}

/// The song menu's "Player Style…" opens Settings on that row, from another
/// view and from inside Settings with a search up.
#[test]
fn the_song_menus_player_style_opens_its_row() {
    use crate::{
        views::settings::{SettingsTab, items::SettingsEntry},
        widgets::PlayerBarMessage,
    };
    let _look = Look::take();
    let mut app = app_with("main", PlayerStyle::Card);
    for query in ["", "crossfade"] {
        app.settings_page.search_query = query.to_string();
        app.settings_page.active_category = SettingsTab::Hotkeys;
        let _ = app.update(Message::PlayerBar(PlayerBarMessage::OpenPlayerStyle));
        assert_eq!(app.current_view, View::Settings);
        assert_eq!(app.settings_page.active_category, SettingsTab::Interface);
        assert!(app.settings_page.search_query.is_empty());
        let row = app.settings_page.focused_detail_row().expect("a row");
        assert!(
            matches!(&app.settings_page.cached_entries[row], SettingsEntry::Item(item)
                if item.key == "general.player_bar_style"),
            "row {row}"
        );
    }
}

/// The same entry on a bar that comes up over the cover as the card opens the
/// Over the Cover Style: Player Style says Bar there already.
#[test]
fn the_song_menus_player_style_on_a_bars_card_opens_the_style_over_the_cover() {
    use nokkvi_data::types::player_settings::OverCoverStyle;

    use crate::{views::settings::items::SettingsEntry, widgets::PlayerBarMessage};
    let _look = Look::take();
    let mut app = app_with("row(50, main, now-playing)", PlayerStyle::Bar);
    app.settings.player_bar_over_cover = true;
    app.settings.player_bar_over_cover_style = OverCoverStyle::Card;
    settle(&mut app);
    let _ = app.update(Message::PlayerBar(PlayerBarMessage::OpenPlayerStyle));
    let row = app.settings_page.focused_detail_row().expect("a row");
    assert!(
        matches!(&app.settings_page.cached_entries[row], SettingsEntry::Item(item)
            if item.key == "general.player_bar_over_cover_style"),
        "row {row}"
    );
}

/// A jump to the row lets go of a hotkey that waits for its new key: the next
/// key pressed would have become it, with its row out of sight.
#[test]
fn a_jump_to_a_row_ends_a_hotkey_capture() {
    use nokkvi_data::types::hotkey_config::HotkeyAction;

    use crate::widgets::PlayerBarMessage;
    let _look = Look::take();
    let mut app = app_with("main", PlayerStyle::Card);
    app.settings_page.capturing_hotkey = Some(HotkeyAction::ToggleTheater);
    let _ = app.update(Message::PlayerBar(PlayerBarMessage::OpenPlayerStyle));
    assert_eq!(app.settings_page.capturing_hotkey, None);
}

/// "Split right" and "Split down" on the docked player's handle make the pane
/// of the player there is, the docked card's as high as it stood.
#[test]
fn a_split_makes_the_docked_players_pane() {
    use nokkvi_data::types::pane_layout::SplitAxis;

    use crate::app_message::LayoutMessage;
    let _look = Look::take();
    for (style, kind) in [
        (PlayerStyle::Card, "now-playing-card"),
        (PlayerStyle::Bar, "player-bar"),
        (PlayerStyle::MiniPlayer, "player-bar"),
    ] {
        for axis in [SplitAxis::Row, SplitAxis::Column] {
            let mut app = app_with("row(60, main, queue)", style);
            let _ = app.handle_toggle_layout_editor();
            let _ = app.update(Message::Layout(LayoutMessage::SplitPlayerBar(axis)));
            settle(&mut app);
            assert!(
                spec(&app).contains(kind),
                "{style:?} {axis:?}: {}",
                spec(&app)
            );
            assert_eq!(app.player_style(), style);
        }
    }
}

/// In a layout with a pane for the player, both menus list Over the Cover
/// where it would move the player and nowhere else: a pane of the layout has a
/// cover for a bar, or one view fills the window with the player docked.
#[test]
fn both_menus_say_the_same_about_over_the_cover() {
    use crate::update::pane_settings::PaneSetting;
    let _look = Look::take();
    let listed = |app: &Nokkvi| {
        let panel = match app.player_style() {
            PlayerStyle::Card => PanelKind::NowPlayingCard,
            PlayerStyle::Bar | PlayerStyle::MiniPlayer => PanelKind::PlayerBar,
        };
        app.pane_menu_settings(panel)
            .contains(&PaneSetting::BarOverCover)
    };
    for (panes, over) in [
        ("main", true),
        ("row(60, main, queue)", true),
        ("col(70, main, tabs(*queue, now-playing-card))", false),
        ("col(-135px, main, now-playing-card)", false),
    ] {
        let mut app = app_with(panes, PlayerStyle::Card);
        for style in [PlayerStyle::Card, PlayerStyle::Bar, PlayerStyle::MiniPlayer] {
            pick(&mut app, style);
            assert_eq!(app.player_style(), style);
            assert_eq!(listed(&app), over, "{panes}, {style:?}");
            app.current_view = View::Settings;
            settle(&mut app);
            assert!(listed(&app), "{panes}, {style:?}, docked under Settings");
            app.current_view = View::Albums;
            settle(&mut app);
        }
    }
}

/// A few search results sit at the top of Settings, as high as they are: a
/// player of another height picked there leaves the row under the pointer.
#[tokio::test]
async fn a_searched_row_stays_under_the_pointer() {
    let _look = Look::take();
    let mut app = app_with("main", PlayerStyle::Bar);
    app.current_view = View::Settings;
    let _ = app.handle_settings(crate::views::SettingsMessage::SearchChanged(
        "player style".to_string(),
    ));
    let renderer = software_renderer().await;
    // Where a press on the row's choices is taken, down the page.
    let taken = |app: &Nokkvi, height: f32| -> Vec<u32> {
        (0..height as u32)
            .step_by(6)
            .filter(|y| {
                let page = app.settings_page.view(1600.0, 1600.0, 900.0);
                let room = iced::Size::new(1600.0, height);
                press(&renderer, page, room, (1500.0, *y as f32)).captured
            })
            .collect()
    };
    let (under_the_bar, under_the_card) = (taken(&app, 790.0), taken(&app, 723.0));
    assert!(!under_the_bar.is_empty(), "the row is on the page");
    assert_eq!(under_the_bar, under_the_card);
}

/// The plain view has no panes to lose: a pick is never refused there, however
/// low the window is.
#[test]
fn a_pick_in_the_plain_view_is_never_refused() {
    let _look = Look::take();
    // Around where one player has room over a view and another has not.
    for height in (264..300).step_by(6).chain([200, 420]) {
        for from in STYLES {
            for to in STYLES {
                let mut app = app_with("main", from);
                let _ = app.handle_window_resized(1600.0, height as f32);
                settle(&mut app);
                pick(&mut app, to);
                assert_eq!(app.player_style(), to, "at {height}: {from:?} to {to:?}");
            }
        }
    }
}

/// A control of the Mini Player taken away in a search takes its rows with it,
/// also from above: the cursor stays on Visible Controls and the keys go on.
#[test]
fn the_cursor_stays_on_a_row_that_moved() {
    use crate::views::{SettingsMessage, settings::items::SettingsEntry};
    let _look = Look::take();
    let shown = theme::mini_player_show_volume();
    theme::set_mini_player_show_volume(true);
    let mut app = app_with("main", PlayerStyle::MiniPlayer);
    app.current_view = View::Settings;
    let _ = app.handle_settings(SettingsMessage::SearchChanged("volume".to_string()));
    let at = |app: &Nokkvi, key: &str| {
        app.settings_page
            .cached_entries
            .iter()
            .position(|entry| matches!(entry, SettingsEntry::Item(item) if item.key == key))
    };
    let controls = "__toggle_mini_player_controls";
    let row = at(&app, controls).expect("the row");
    assert!(at(&app, "general.horizontal_volume").expect("a row") < row);
    app.settings_page.slot_list.viewport_offset = row;
    app.settings_page.toggle_cursor = Some(1);

    theme::set_mini_player_show_volume(false);
    app.settings_page.config_dirty = true;
    app.refresh_settings_entries_if_dirty();
    let now = at(&app, controls).expect("the row");
    assert_ne!(now, row, "a row above it went, and its section moved");
    assert_eq!(app.settings_page.focused_detail_row(), Some(now));
    assert_eq!(app.settings_page.toggle_cursor, Some(1));

    // The row itself gone: nothing is held on to.
    app.settings_page.search_query = "horizontal volume".to_string();
    app.settings_page.config_dirty = true;
    app.refresh_settings_entries_if_dirty();
    assert_eq!(at(&app, controls), None, "the search leaves it out");
    assert_eq!(app.settings_page.toggle_cursor, None);
    theme::set_mini_player_show_volume(shown);
}

/// A window made lower between two picks: the bar comes at its own height all
/// the same, in a pane of its own and in one it shares, and so does the Mini
/// Player.
#[test]
fn a_window_made_lower_between_two_picks_leaves_no_tall_bar() {
    let _look = Look::take();
    for (start, height) in [
        ("col(-72px, main, player-bar)", 520.0),
        ("col(-72px, main, row(50, player-bar, track-info))", 520.0),
        ("col(-72px, main, player-bar)", 900.0),
    ] {
        for (then, known) in [
            (PlayerStyle::Bar, true),
            (PlayerStyle::Bar, false),
            (PlayerStyle::MiniPlayer, false),
        ] {
            let mut app = app_with(start, PlayerStyle::Bar);
            pick(&mut app, PlayerStyle::Card);
            assert!(spec(&app).contains("-135px"), "{}", spec(&app));
            let _ = app.handle_window_resized(1000.0, height);
            settle(&mut app);
            if !known {
                app.layout.player_texts.clear();
            }
            pick(&mut app, then);
            // The text that was there, or else the height the bar has now.
            let bar = crate::widgets::player_bar::player_bar_height().round();
            let new = start.replace("72", &bar.to_string());
            let want = if known { start } else { &new };
            assert_eq!(spec(&app), want, "{then:?}, known: {known}");
        }
    }
}

/// Round the three styles and back leaves the stored keys as they were, by the
/// arrow keys either way: the card's way by the Mini Player too. What comes
/// back is the bar that stood under the card, not the last one passed: going
/// from the card to Bar and back leaves a Mini Player's key as it was.
#[test]
fn round_the_styles_and_back_leaves_the_keys_as_they_were() {
    use PlayerStyle::{Bar, Card, MiniPlayer};
    let _look = Look::take();
    for bar in [PlayerBarStyle::Standard, PlayerBarStyle::MiniPlayer] {
        for walk in [
            &[MiniPlayer, Card][..],
            &[Bar, Card],
            &[Bar, MiniPlayer, Card],
            &[MiniPlayer, Bar, Card],
            &[Bar, Card, MiniPlayer, Card],
        ] {
            let mut app = app_with("main", Card);
            app.settings.player_bar_style = bar;
            settle(&mut app);
            for &style in walk {
                pick(&mut app, style);
                assert_eq!(app.settings.player_style(), style);
            }
            assert!(app.settings.player_bar_card);
            assert_eq!(app.settings.player_bar_style, bar, "{walk:?}");
        }
    }
}

/// A settings load as config.toml saved by hand brings it: what the app holds,
/// with `edit` in it.
fn load(app: &mut Nokkvi, edit: impl FnOnce(&mut crate::app_message::LivePlayerSettings)) {
    app.start_view_applied = true;
    let mut settings = app.settings.clone();
    settings.pane_layout.clone_from(&app.layout.saved_spec);
    edit(&mut settings);
    let _ = app.handle_player_settings_loaded(settings);
    settle(app);
}

/// The divider of the first split dragged to `ratio`, let go and saved.
fn drag_the_first_divider(app: &mut Nokkvi, ratio: f32) {
    let split = *app.layout.grid.layout().splits().next().expect("a split");
    drag_a_divider(app, split, ratio);
}

/// The divider of `split` dragged to `ratio`, let go and saved.
fn drag_a_divider(app: &mut Nokkvi, split: iced::widget::pane_grid::Split, ratio: f32) {
    use crate::app_message::LayoutMessage;
    let moved = iced::widget::pane_grid::ResizeEvent { split, ratio };
    let _ = app.update(Message::Layout(LayoutMessage::Resized(moved)));
    let generation = app.layout.resize_generation;
    let _ = app.update(Message::Layout(LayoutMessage::ResizeSettled(generation)));
}

/// The owner's setup in a window where their size rule holds.
fn in_the_narrow_window() -> Nokkvi {
    let mut app = app_ruled(
        OWN,
        &OWN_SAVED,
        &["w<=788: narrow"],
        PlayerStyle::Card,
        564.0,
    );
    app.start_view_applied = true;
    app
}

/// The line of the layout a size rule has on screen, edited by hand: it is on
/// screen at once, as an edited `pane_layout` is, so the next pick or divider
/// starts from it. The old panes would be written over what was typed.
#[test]
fn a_line_edited_by_hand_under_its_rule_is_on_screen() {
    let _look = Look::take();
    let edited = "narrow: col( 80 , albums, now-playing-card, line )";
    let panes = "col(80, albums, now-playing-card, line)";
    let mut app = in_the_narrow_window();
    load(&mut app, |s| s.saved_layouts[1] = edited.to_string());
    assert_eq!(spec(&app), panes);
    let typed = (OWN.to_string(), vec![OWN_SAVED[0].into(), edited.into()]);
    assert_eq!(texts(&app), typed, "a load writes nothing");
    for style in [PlayerStyle::Bar, PlayerStyle::MiniPlayer] {
        pick(&mut app, style);
        assert!(
            app.settings.saved_layouts[1].contains("albums"),
            "{style:?}"
        );
        pick(&mut app, PlayerStyle::Card);
        assert_eq!(texts(&app), typed, "{style:?} and back");
    }
    // Over the limit and back, and a divider: an edit of what was typed.
    cross(&mut app, 1852.0);
    cross(&mut app, 564.0);
    assert_eq!(texts(&app), typed);
    drag_the_first_divider(&mut app, 0.6);
    assert_eq!(
        app.settings.saved_layouts[1],
        "narrow: col(60, albums, now-playing-card, line)"
    );
}

/// A line a pick wrote, spelled another way by hand, is the person's from there
/// on: it comes back as they spelled it, and so does the one before it.
#[test]
fn a_line_spelled_another_way_comes_back_so() {
    let _look = Look::take();
    let mut app = in_the_narrow_window();
    pick(&mut app, PlayerStyle::Bar);
    let bar = app.settings.saved_layouts[1].replace(", ", " , ");
    load(&mut app, |s| s.saved_layouts[1].clone_from(&bar));
    pick(&mut app, PlayerStyle::MiniPlayer);
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(app.settings.saved_layouts, OWN_SAVED);
    pick(&mut app, PlayerStyle::Bar);
    assert_eq!(app.settings.saved_layouts[1], bar);
}

/// A line edited by hand to a layout this window has no room for: the rule
/// lets go and a toast says why, so the window shows what it would after a
/// crossing or a restart, and no edit of it is written into that line. A
/// window with room has it.
#[test]
fn a_line_edited_past_the_windows_room_lets_the_rule_go() {
    let _look = Look::take();
    let own = PaneLayout::parse(OWN).expect("a spec").to_spec();
    let edited =
        "narrow: row(50, col(50, albums, queue), row(50, artists, row(50, songs, genres)))";
    let mut app = in_the_narrow_window();
    load(&mut app, |s| s.saved_layouts[1] = edited.to_string());
    let said = app.toast.toasts.back().expect("a toast").message.clone();
    assert!(
        said.contains("too small") && said.contains("\"narrow\""),
        "{said}"
    );
    assert_eq!(spec(&app), own);
    pick(&mut app, PlayerStyle::Bar);
    pick(&mut app, PlayerStyle::Card);
    cross(&mut app, 1852.0);
    cross(&mut app, 564.0);
    assert_eq!(spec(&app), own);
    assert_eq!(
        texts(&app),
        (OWN.to_string(), vec![OWN_SAVED[0].into(), edited.into()])
    );
    load(&mut app, |s| {
        s.layout_rules = vec!["w<=1400: narrow".into()];
    });
    cross(&mut app, 1390.0);
    assert_eq!(format!("narrow: {}", spec(&app)), edited);
}

/// In the middle of a divider's drag and in the open layout editor with a pane
/// in hand, what was typed holds.
#[test]
fn a_line_edited_by_hand_in_the_middle_of_an_edit_holds() {
    use crate::app_message::LayoutMessage;
    let _look = Look::take();
    let edited = "narrow: col(80, albums, now-playing-card, line)";

    let mut app = in_the_narrow_window();
    let split = *app.layout.grid.layout().splits().next().expect("a split");
    let moved = iced::widget::pane_grid::ResizeEvent { split, ratio: 0.5 };
    let _ = app.update(Message::Layout(LayoutMessage::Resized(moved)));
    let generation = app.layout.resize_generation;
    load(&mut app, |s| s.saved_layouts[1] = edited.to_string());
    let _ = app.update(Message::Layout(LayoutMessage::ResizeSettled(generation)));
    assert_eq!(app.settings.saved_layouts[1], edited, "a divider held");

    let mut app = in_the_narrow_window();
    let _ = app.handle_toggle_layout_editor();
    app.layout.dragging = app.layout.grid.iter().next().map(|(pane, _)| *pane);
    load(&mut app, |s| s.saved_layouts[1] = edited.to_string());
    assert_eq!(app.layout.dragging, None, "the pane in hand is gone");
    assert!(app.layout.editing, "the editor stays open");
    let _ = app.handle_toggle_layout_editor();
    settle(&mut app);
    assert_eq!(app.settings.saved_layouts[1], edited, "the editor closed");
    assert_eq!(format!("narrow: {}", spec(&app)), edited);
}

/// A line that can't be read leaves the panes and the rule as they are and
/// says so. Nothing is written over it: not by a pick, a divider or another
/// layout saved. Put right, it is on screen.
#[test]
fn a_line_that_cannot_be_read_waits_to_be_put_right() {
    let _look = Look::take();
    let typo = "narrow: col(80, albums, now-playing-card";
    let mut app = in_the_narrow_window();
    let before = spec(&app);
    load(&mut app, |s| s.saved_layouts[1] = typo.to_string());
    let _ = app.settle_auto_layout();
    settle(&mut app);
    assert_eq!(spec(&app), before, "the panes stay");
    let said = app.toast.toasts.back().expect("a toast").message.clone();
    assert!(said.contains("\"narrow\""), "{said}");
    let shown = app.toast.toasts.len();
    load(&mut app, |s| s.sfx_volume = 0.3);
    assert_eq!(app.toast.toasts.len(), shown, "said once");

    pick(&mut app, PlayerStyle::Bar);
    drag_the_first_divider(&mut app, 0.6);
    assert_eq!(app.settings.saved_layouts[1], typo);
    assert!(app.save_layout_as("desk").is_some());
    assert!(app.delete_saved_layout("wide"));
    assert_eq!(app.settings.saved_layouts[0], typo);
    pick(&mut app, PlayerStyle::Card);

    load(&mut app, |s| s.saved_layouts[0] = format!("{typo})"));
    assert_eq!(spec(&app), "col(80, albums, now-playing-card)");
    // One the rule names no more is let go of, typo or not.
    load(&mut app, |s| s.saved_layouts[0] = typo.to_string());
    cross(&mut app, 1852.0);
    let own = PaneLayout::parse(OWN).expect("a spec").to_spec();
    assert_eq!(spec(&app), own);
}

/// The layout renamed or deleted by hand, or its rule: the rule lets go when
/// the rules are read next, the user's own layout is back and no text changes.
#[test]
fn a_layout_or_rule_gone_by_hand_lets_go() {
    let _look = Look::take();
    let own = PaneLayout::parse(OWN).expect("a spec").to_spec();
    let wide = OWN_SAVED[0].to_string();
    let renamed = OWN_SAVED[1].replace("narrow", "small");
    let kept = OWN_SAVED.map(String::from).to_vec();
    for (lines, rules) in [
        (vec![wide.clone(), renamed.clone()], vec!["w<=788: narrow"]),
        (vec![wide.clone()], vec!["w<=788: narrow"]),
        (kept.clone(), vec![]),
        (kept, vec!["w<=400: narrow"]),
    ] {
        let mut app = in_the_narrow_window();
        load(&mut app, |s| {
            s.saved_layouts.clone_from(&lines);
            s.layout_rules = rules.iter().map(ToString::to_string).collect();
        });
        let _ = app.settle_auto_layout();
        settle(&mut app);
        assert_eq!(spec(&app), own, "{lines:?} {rules:?}");
        assert_eq!(texts(&app), (OWN.to_string(), lines), "{rules:?}");
    }
    // Renamed in the rule too, it is the same layout.
    let mut app = in_the_narrow_window();
    let before = spec(&app);
    load(&mut app, |s| {
        s.saved_layouts[1].clone_from(&renamed);
        s.layout_rules = vec!["w<=788: small".to_string()];
    });
    let _ = app.settle_auto_layout();
    settle(&mut app);
    assert_eq!(spec(&app), before);
    cross(&mut app, 1852.0);
    assert_eq!(texts(&app), (OWN.to_string(), vec![wide, renamed]));
}

/// A line that says what is on screen already, in other words, moves nothing;
/// nor does one of a layout that is not on screen, or of the rule's own while
/// the user has another layout up.
#[test]
fn a_line_edited_to_what_is_shown_moves_nothing() {
    use crate::app_message::{ContextMenuId, OpenMenu};
    let _look = Look::take();
    let same = "narrow:  col( 95.2 , queue, card, line )";
    let mut app = in_the_narrow_window();
    let menu = Some(OpenMenu::Context {
        id: ContextMenuId::CoverCard,
        position: iced::Point::ORIGIN,
    });
    app.open_menu.clone_from(&menu);
    load(&mut app, |s| {
        s.saved_layouts = vec!["wide: row(50, main, queue)".to_string(), same.to_string()];
    });
    assert_eq!(app.settings.saved_layouts[1], same);
    assert_eq!(app.open_menu, menu, "the panes were left alone");

    let picked = PaneLayout::parse("row(50, main, queue)").expect("a spec");
    let _ = app.pick_pane_layout(&picked);
    settle(&mut app);
    let edited = "narrow: col(80, albums, now-playing-card, line)";
    load(&mut app, |s| s.saved_layouts[1] = edited.to_string());
    assert_eq!(spec(&app), picked.to_spec());
    pick(&mut app, PlayerStyle::Bar);
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(app.settings.saved_layouts[1], edited);
}

/// A settings load that left before the last save still carries the lines that
/// save replaced: it takes no divider back, on screen or in the text. The same
/// lines later are an edit by hand.
#[test]
fn a_load_older_than_the_last_save_takes_no_line_back() {
    let _look = Look::take();
    let mut app = in_the_narrow_window();
    let before = app.settings.saved_layouts.clone();
    drag_the_first_divider(&mut app, 0.6);
    let (panes, saved) = (spec(&app), app.settings.saved_layouts.clone());
    assert_ne!(saved, before);
    load(&mut app, |s| s.saved_layouts.clone_from(&before));
    assert_eq!(spec(&app), panes);
    assert_eq!(app.settings.saved_layouts, saved);

    let (_, at) = app.layout.superseded_lines.as_mut().expect("a save");
    *at -= crate::state::STALE_LOAD_WINDOW * 2;
    load(&mut app, |s| s.saved_layouts.clone_from(&before));
    assert_eq!(app.settings.saved_layouts, before);
    assert_eq!(format!("narrow: {}", spec(&app)), before[1]);
}

/// A view a nav tab opened in a pane of the rule's layout stays there through
/// an edit of the line, where the edited layout has that pane.
#[test]
fn a_line_edited_by_hand_keeps_the_view_a_nav_tab_opened() {
    let _look = Look::take();
    let mut app = in_the_narrow_window();
    let _ = app.handle_switch_view(View::Songs);
    settle(&mut app);
    assert_eq!(app.layout.main_view, View::Songs);
    let edited = "narrow: col(80, queue, now-playing-card, line)";
    load(&mut app, |s| s.saved_layouts[1] = edited.to_string());
    assert_eq!(spec(&app), "col(80, main, now-playing-card, line)");
    assert_eq!(app.layout.main_view, View::Songs);
    pick(&mut app, PlayerStyle::Bar);
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(app.settings.saved_layouts[1], edited);
}

/// The player at its own height is worked out for the look there is: Bar and
/// back with the strip in the bar, then without it, is the bar without one.
/// A height a person gave it is theirs.
#[test]
fn a_height_worked_out_is_worked_out_again() {
    let _look = Look::take();
    let bar_text = |strip| {
        theme::set_track_info_display(strip);
        let mut app = app_with("col(-135px, main, now-playing-card)", PlayerStyle::Card);
        pick(&mut app, PlayerStyle::Bar);
        spec(&app)
    };
    let (plain, with_strip) = (
        bar_text(TrackInfoDisplay::Off),
        bar_text(TrackInfoDisplay::PlayerBar),
    );
    assert_ne!(plain, with_strip);

    let mut app = app_with("col(-135px, main, now-playing-card)", PlayerStyle::Card);
    pick(&mut app, PlayerStyle::Bar);
    assert_eq!(spec(&app), with_strip);
    theme::set_track_info_display(TrackInfoDisplay::Off);
    settle(&mut app);
    pick(&mut app, PlayerStyle::Card);
    assert_eq!(spec(&app), "col(-135px, main, now-playing-card)");
    pick(&mut app, PlayerStyle::Bar);
    assert_eq!(spec(&app), plain);
    // By way of the third style as well.
    theme::set_track_info_display(TrackInfoDisplay::PlayerBar);
    settle(&mut app);
    pick(&mut app, PlayerStyle::MiniPlayer);
    pick(&mut app, PlayerStyle::Bar);
    assert_eq!(spec(&app), with_strip);
    theme::set_track_info_display(TrackInfoDisplay::Off);
    settle(&mut app);
    pick(&mut app, PlayerStyle::MiniPlayer);
    let mini = {
        let mut app = app_with("col(-135px, main, now-playing-card)", PlayerStyle::Card);
        pick(&mut app, PlayerStyle::MiniPlayer);
        spec(&app)
    };
    assert_eq!(spec(&app), mini);

    // Another divider moved in between makes the height no one's own.
    theme::set_track_info_display(TrackInfoDisplay::PlayerBar);
    let mut app = app_with(
        "col(-135px, row(50, main, queue), now-playing-card)",
        PlayerStyle::Card,
    );
    pick(&mut app, PlayerStyle::Bar);
    let inner = *app.layout.grid.layout().splits().nth(1).expect("a split");
    drag_a_divider(&mut app, inner, 0.3);
    pick(&mut app, PlayerStyle::Card);
    theme::set_track_info_display(TrackInfoDisplay::Off);
    settle(&mut app);
    pick(&mut app, PlayerStyle::Bar);
    assert_eq!(spec(&app), plain.replace("main,", "row(30, main, queue),"));

    let typed = "col(-120px, main, player-bar)";
    let mut app = app_with(typed, PlayerStyle::Bar);
    pick(&mut app, PlayerStyle::Card);
    theme::set_track_info_display(TrackInfoDisplay::PlayerBar);
    settle(&mut app);
    pick(&mut app, PlayerStyle::Bar);
    assert_eq!(spec(&app), typed);
    theme::set_track_info_display(TrackInfoDisplay::Off);
}

/// A layout that is only tried leaves an open Settings page alone: a size rule
/// with no room tries its layout at every resize that comes to rest.
#[test]
fn a_layout_only_tried_leaves_settings_alone() {
    use crate::views::settings::items::SettingsEntry;
    let _look = Look::take();
    let mut app = app_with("main", PlayerStyle::MiniPlayer);
    app.current_view = View::Settings;
    let search = crate::views::SettingsMessage::SearchChanged("volume".to_string());
    let _ = app.handle_settings(search);
    let controls = "__toggle_mini_player_controls";
    let row = app
        .settings_page
        .cached_entries
        .iter()
        .position(|entry| matches!(entry, SettingsEntry::Item(item) if item.key == controls))
        .expect("a row only the Mini Player has");
    app.settings_page.slot_list.viewport_offset = row;
    app.settings_page.toggle_cursor = Some(1);
    let card = PaneLayout::parse("col(-135px, main, now-playing-card)").expect("a spec");
    let _ = app.layout_would_fit(&card);
    assert_eq!(app.settings_page.focused_detail_row(), Some(row));
    assert_eq!(app.settings_page.toggle_cursor, Some(1));
    assert_eq!(app.player_style(), PlayerStyle::MiniPlayer);
    assert!(theme::is_mini_player());
}

/// Nor does it change which mode buttons the bar has folded into its menu, at
/// any width, folded from the narrow side and from the wide one.
#[test]
fn a_layout_only_tried_folds_no_mode_button() {
    use crate::widgets::player_bar::compute_layout;
    let _look = Look::take();
    let seek = PaneLayout::parse("col(80, main, seek-bar)").expect("a spec");
    for shown in ["main", "col(80, main, seek-bar)"] {
        let mut app = app_with(shown, PlayerStyle::Bar);
        for width in (400..1500).step_by(20) {
            for from in [300.0, 3000.0] {
                let _ = app.handle_window_resized(width as f32, 900.0);
                settle(&mut app);
                let folded = compute_layout(from, app.player_bar_layout);
                app.player_bar_layout = compute_layout(app.bar_fold_width(width as f32), folded);
                let before = app.player_bar_layout;
                for tried in [&seek, &PaneLayout::default()] {
                    let _ = app.layout_would_fit(tried);
                    assert_eq!(app.player_bar_layout, before, "{shown} at {width}");
                }
            }
        }
    }
}

/// The Over the Cover Style kept for the way back to the card is dropped once
/// the user sets that style themselves, in its row or by hand in config.toml.
#[test]
fn a_style_over_the_cover_set_by_hand_outlives_the_card() {
    use nokkvi_data::types::player_settings::OverCoverStyle;

    use crate::{
        app_message::LayoutMessage,
        update::pane_settings::{
            PaneSetting,
            PaneSettingValue::{Choice, Toggle},
        },
    };
    let _look = Look::take();
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let (mut app, path) = runtime.block_on(super::library::test_app_with_shell());
    let _entered = runtime.enter();
    app.start_view_applied = true;
    app.screen = crate::Screen::Home;
    app.current_view = View::Albums;
    app.sync_main_view();
    let _ = app.handle_window_resized(1600.0, 900.0);
    let set = |app: &mut Nokkvi, setting, value| {
        let _ = app.update(Message::Layout(LayoutMessage::SetPaneSetting(
            setting, value,
        )));
        settle(app);
    };
    let style = PaneSetting::BarOverCoverStyle;
    for by in ["the row", "the lit choice", "config.toml", "nobody"] {
        set(&mut app, PaneSetting::BarStyle, Choice("Card"));
        set(&mut app, style, Choice("Card"));
        set(&mut app, PaneSetting::BarOverCover, Toggle(true));
        set(&mut app, PaneSetting::BarStyle, Choice("Bar"));
        assert_eq!(
            app.settings.player_bar_over_cover_style,
            OverCoverStyle::Bar
        );
        match by {
            "the row" => {
                set(&mut app, style, Choice("Card"));
                set(&mut app, style, Choice("Bar"));
            }
            "the lit choice" => set(&mut app, style, Choice("Bar")),
            "config.toml" => {
                for typed in [OverCoverStyle::Card, OverCoverStyle::Bar] {
                    load(&mut app, |s| s.player_bar_over_cover_style = typed);
                }
            }
            _ => {}
        }
        set(&mut app, PaneSetting::BarStyle, Choice("Card"));
        let want = if by == "nobody" {
            OverCoverStyle::Card
        } else {
            OverCoverStyle::Bar
        };
        assert_eq!(app.settings.player_bar_over_cover_style, want, "{by}");
    }
    // The test config as a fresh install has it, for the tests after this.
    set(&mut app, PaneSetting::BarStyle, Choice("Card"));
    set(&mut app, style, Choice("Card"));
    set(&mut app, PaneSetting::BarOverCover, Toggle(false));
    drop(app);
    let _ = std::fs::remove_file(path);
}
