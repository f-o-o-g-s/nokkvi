//! Player Style: what the player is, and what a pick changes
//! (`update/player_style.rs`).

use nokkvi_data::types::{
    pane_layout::{PaneLayout, PanelKind, SHIPPED_LAYOUT},
    player_settings::{NavLayout, PlayerBarStyle, PlayerStyle, RoundedMode, SeekbarStyle},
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

/// A flat top bar and the shipped seek bars, whatever another test left.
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
        // At the card's own least, dragged taller, and a share of the window.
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

/// A card pane as low as it goes is a bar's pane as low as that goes.
#[test]
fn a_pane_at_the_least_height_stays_at_it() {
    let _look = Look::take();
    let mut app = app_with("col(-135px, main, now-playing-card)", PlayerStyle::Card);
    pick(&mut app, PlayerStyle::Bar);
    let bar = crate::widgets::player_bar::player_bar_height().round();
    assert_eq!(spec(&app), format!("col(-{bar}px, main, player-bar)"));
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

/// Under a size rule the pick is an edit of the rule's layout, and what was
/// there before the rule stays as it was.
#[test]
fn a_pick_under_a_rule_is_kept_in_the_rules_layout() {
    let _look = Look::take();
    let own = "row(60, main, col(-135px, queue, now-playing-card))";
    let mut app = app_with(own, PlayerStyle::Bar);
    app.settings.saved_layouts = vec!["narrow: col(-135px, main, now-playing-card)".to_string()];
    app.settings.layout_rules = vec!["w<=788: narrow".to_string()];
    let size = |app: &mut Nokkvi, width: f32| {
        let _ = app.handle_window_resized(width, 900.0);
        let _ = app.settle_auto_layout();
        settle(app);
    };
    size(&mut app, 700.0);
    assert_eq!(app.layout.auto.active.as_deref(), Some("narrow"));
    pick(&mut app, PlayerStyle::Bar);
    let narrow = spec(&app);
    assert!(narrow.contains("player-bar"), "{narrow}");
    assert_eq!(app.settings.saved_layouts, [format!("narrow: {narrow}")]);
    assert_eq!(app.settings.pane_layout, own, "the wide window's own");
    for _ in 0..2 {
        size(&mut app, 1600.0);
        assert_eq!(spec(&app), own);
        assert_eq!(app.player_style(), PlayerStyle::Card);
        size(&mut app, 700.0);
        assert_eq!(spec(&app), narrow);
        assert_eq!(app.player_style(), PlayerStyle::Bar);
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
/// Style the bar too: the bar would come up as the same card. A pick on the
/// card at its dock leaves that style alone. And the stored settings are what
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
        let want = if over {
            OverCoverStyle::Bar
        } else {
            OverCoverStyle::Card
        };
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
