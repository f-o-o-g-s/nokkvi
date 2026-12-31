//! Number keys that follow the nav tabs' order (the "Number Keys Follow Tab
//! Order" setting): a plain number opens the tab in that place, like a
//! desktop's workspace keys, instead of a fixed view.

use nokkvi_data::types::hotkey_config::{HotkeyAction, HotkeyConfig, KeyCode, KeyCombo};

use crate::widgets::nav_bar::{NavFocus, NavView, ShownTabs};

/// The number keys, by the place among the tabs they open: as they lie on the
/// keyboard, less `8`, which is Harbour's, and Harbour is not counted. So the
/// tabs in their shipped order keep the keys they are bound to.
const PLACES: [char; 9] = ['1', '2', '3', '4', '5', '6', '7', '9', '0'];

/// The tab a plain number key opens by its place among the tabs on screen
/// (`tabs`, the user's order less the hidden ones): `1` the first that
/// shows. `None` for a chord, a number past the last shown tab, or any other
/// key.
pub(crate) fn numbered_tab(combo: &KeyCombo, tabs: &ShownTabs) -> Option<NavView> {
    numbered(tabs)
        .find(|(key, _)| key == combo)
        .map(|(_, view)| view)
}

/// The tabs on screen, each with the number key of its place.
fn numbered(tabs: &ShownTabs) -> impl Iterator<Item = (KeyCombo, NavView)> {
    PLACES
        .map(|number| KeyCombo::key(KeyCode::Char(number)))
        .into_iter()
        .zip(tabs.views().iter().copied())
}

/// `action` (what `combo` is bound to, if anything) with the tab order
/// applied: a plain number that is free or opens a tab opens the tab in that
/// place on screen. A number given to any other action keeps it, and so do a
/// tab on any other key and a number past the last shown tab (with five tabs
/// showing, `6` and `7` open the views they are bound to, hidden or not).
/// Bindings themselves never change.
///
/// Swaps the ACTION, ahead of everything that reads it (the modal gate,
/// theater's key policy, the rules editor), so each of them sees a view switch.
pub(crate) fn by_tab_order(
    combo: &KeyCombo,
    action: Option<HotkeyAction>,
    tabs: &ShownTabs,
) -> Option<HotkeyAction> {
    let follows = action.is_none_or(|a| NavView::from_hotkey_action(a).is_some());
    match numbered_tab(combo, tabs) {
        Some(tab) if follows => Some(tab.hotkey_action()),
        Some(_) | None => action,
    }
}

/// What pressing `combo` does: its binding (the one that wins a shared key),
/// with the tab order applied while the number keys follow it (`tabs`).
pub(crate) fn opened_by(
    config: &HotkeyConfig,
    combo: &KeyCombo,
    tabs: Option<&ShownTabs>,
) -> Option<HotkeyAction> {
    let bound = config.lookup_combo(combo);
    match tabs {
        Some(tabs) => by_tab_order(combo, bound, tabs),
        None => bound,
    }
}

/// The number that opens `view` while the number keys follow the tab order:
/// its tab's place on screen. `None` for a hidden tab, and for a number
/// another action holds.
pub(crate) fn number_that_opens(
    config: &HotkeyConfig,
    view: NavView,
    tabs: &ShownTabs,
) -> Option<KeyCombo> {
    let (key, _) = numbered(tabs).find(|(_, shown)| *shown == view)?;
    (opened_by(config, &key, Some(tabs)) == Some(view.hotkey_action())).then_some(key)
}

/// A key that really opens `item`'s view. While the number keys follow the tab
/// order a tab's is its place's number, as Settings' Hotkeys notes say, so a
/// list of the tabs counts up (Harbour is not counted). Where another action
/// holds the number, or without the order, it is the key the view is bound to,
/// unless something else wins that. `None` when no key does.
pub(crate) fn key_that_opens(
    config: &HotkeyConfig,
    item: NavFocus,
    tabs: Option<&ShownTabs>,
) -> Option<KeyCombo> {
    let number = match item {
        NavFocus::Tab(view) => tabs.and_then(|tabs| number_that_opens(config, view, tabs)),
        NavFocus::Harbour => None,
    };
    number.or_else(|| {
        let action = item.hotkey_action();
        let bound = config.get_binding(&action);
        (opened_by(config, &bound, tabs) == Some(action)).then_some(bound)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::nav_bar::{NavHidden, NavItem, NavTabOrder};

    /// Radios first, Queue third: radio, albums, queue, artists, ...
    fn dragged() -> ShownTabs {
        dragged_hiding(&[])
    }

    /// [`dragged`] with `hidden` left out.
    fn dragged_hiding(hidden: &[NavView]) -> ShownTabs {
        let hidden = hidden.iter().fold(NavHidden::default(), |set, view| {
            set.with(NavItem::Tab(*view), true)
        });
        NavTabOrder::from_keys(&["radio", "albums", "queue"].map(str::to_string)).shown(&hidden)
    }

    fn bare(c: char) -> KeyCombo {
        KeyCombo::key(KeyCode::Char(c))
    }

    #[test]
    fn a_plain_number_names_the_tab_in_that_place() {
        let order = dragged();
        let tabs: Vec<_> = PLACES
            .into_iter()
            .map(|c| numbered_tab(&bare(c), &order))
            .collect();
        let wanted: Vec<_> = order.views().iter().copied().map(Some).collect();
        assert_eq!(tabs, wanted);
    }

    /// Radios and Queue hidden: albums, artists, songs, genres, playlists,
    /// history, stats.
    #[test]
    fn the_numbers_count_only_the_tabs_that_show() {
        let tabs = dragged_hiding(&[NavView::Radios, NavView::Queue]);
        let opened: Vec<_> = "123456790"
            .chars()
            .map(|c| numbered_tab(&bare(c), &tabs))
            .collect();
        assert_eq!(
            opened,
            [
                Some(NavView::Albums),
                Some(NavView::Artists),
                Some(NavView::Songs),
                Some(NavView::Genres),
                Some(NavView::Playlists),
                Some(NavView::History),
                Some(NavView::Stats),
                None,
                None,
            ]
        );
    }

    /// A number past the last shown tab is a number with no tab: it keeps
    /// what it is bound to, a hidden tab's view included.
    #[test]
    fn a_number_past_the_shown_tabs_keeps_its_binding() {
        let tabs = dragged_hiding(&[NavView::Radios, NavView::Queue, NavView::Stats]);
        let radios = Some(HotkeyAction::SwitchToRadios);
        assert_eq!(by_tab_order(&bare('7'), radios, &tabs), radios);
        assert_eq!(by_tab_order(&bare('7'), None, &tabs), None);
        // Inside the shown tabs the place still wins.
        assert_eq!(
            by_tab_order(&bare('1'), Some(HotkeyAction::SwitchToQueue), &tabs),
            Some(HotkeyAction::SwitchToAlbums)
        );
    }

    #[test]
    fn with_every_tab_hidden_no_number_follows_a_place() {
        let tabs = dragged_hiding(&NavView::ALL);
        for (c, view) in PLACES.into_iter().zip(NavView::ALL) {
            assert_eq!(numbered_tab(&bare(c), &tabs), None, "{c}");
            let bound = Some(view.hotkey_action());
            assert_eq!(by_tab_order(&bare(c), bound, &tabs), bound, "{c}");
        }
    }

    #[test]
    fn numbers_past_the_tabs_other_keys_and_chords_name_none() {
        let order = dragged();
        // 8 is Harbour's.
        for c in ['8', 'a', '`'] {
            assert_eq!(numbered_tab(&bare(c), &order), None, "{c}");
        }
        assert_eq!(numbered_tab(&KeyCombo::key(KeyCode::Enter), &order), None);
        for chord in [
            KeyCombo {
                shift: true,
                ..bare('3')
            },
            KeyCombo {
                ctrl: true,
                ..bare('3')
            },
            KeyCombo {
                alt: true,
                ..bare('3')
            },
            KeyCombo {
                logo: true,
                ..bare('3')
            },
        ] {
            assert_eq!(numbered_tab(&chord, &order), None, "{chord}");
        }
    }

    #[test]
    fn a_number_that_is_free_or_on_a_tab_follows_the_order() {
        let order = dragged();
        let queue = Some(HotkeyAction::SwitchToQueue);
        assert_eq!(by_tab_order(&bare('3'), None, &order), queue);
        for view in NavView::ALL {
            let bound = Some(view.hotkey_action());
            assert_eq!(by_tab_order(&bare('3'), bound, &order), queue, "{view:?}");
        }
    }

    #[test]
    fn a_number_given_to_anything_else_keeps_it() {
        let order = dragged();
        for action in HotkeyAction::ALL.iter().chain(HotkeyAction::RESERVED) {
            if NavView::ALL.iter().any(|v| v.hotkey_action() == *action) {
                continue;
            }
            let bound = Some(*action);
            assert_eq!(by_tab_order(&bare('3'), bound, &order), bound);
        }
    }

    /// The key a view's menu row shows is one that opens it: its binding, not
    /// one another action wins, and under the tab order its place's number.
    #[test]
    fn a_view_is_listed_with_a_key_that_opens_it() {
        let mut config = HotkeyConfig::default();
        let key = |config: &HotkeyConfig, view, tabs: Option<&ShownTabs>| {
            key_that_opens(config, NavFocus::Tab(view), tabs)
        };
        let shown = ShownTabs::default();
        for view in NavView::ALL {
            let bound = config.get_binding(&view.hotkey_action());
            assert_eq!(key(&config, view, None), Some(bound), "{view:?}");
        }
        // Radios dragged first: `1` opens it, and `3` opens the Queue.
        let order = dragged();
        assert_eq!(key(&config, NavView::Radios, Some(&order)), Some(bare('1')));
        assert_eq!(key(&config, NavView::Queue, Some(&order)), Some(bare('3')));
        // A key of its own that works under the order too gives way to its
        // place's number, and is what is left where another action holds that.
        let shift_a = KeyCombo {
            shift: true,
            alt: true,
            ctrl: true,
            ..bare('a')
        };
        config.set_binding(HotkeyAction::SwitchToAlbums, shift_a.clone());
        assert_eq!(key(&config, NavView::Albums, Some(&shown)), Some(bare('2')));
        let mut taken = config.clone();
        taken.set_binding(HotkeyAction::ToggleRandom, bare('2'));
        assert_eq!(
            key(&taken, NavView::Albums, Some(&shown)),
            Some(shift_a.clone())
        );
        assert_eq!(key(&config, NavView::Albums, None), Some(shift_a.clone()));
        // Another action on the same key wins it: no key is promised.
        config.set_binding(HotkeyAction::SwitchToGenres, shift_a.clone());
        let opened = config.lookup_combo(&shift_a);
        let listed: Vec<_> = [NavView::Albums, NavView::Genres]
            .into_iter()
            .filter(|view| key(&config, *view, None).is_some())
            .map(|view| Some(view.hotkey_action()))
            .collect();
        assert_eq!(listed, [opened]);
        // Under the order the loser still has its place's number.
        for view in [NavView::Albums, NavView::Genres] {
            assert!(key(&config, view, Some(&shown)).is_some(), "{view:?}");
        }
    }

    /// Harbour is not counted: its row shows its own binding, and none where
    /// another action really wins that key.
    #[test]
    fn harbour_is_listed_with_its_own_key_while_it_wins_it() {
        let mut config = HotkeyConfig::default();
        let bound = config.get_binding(&HotkeyAction::SwitchToHarbour);
        for tabs in [None, Some(&ShownTabs::default())] {
            assert_eq!(
                key_that_opens(&config, NavFocus::Harbour, tabs),
                Some(bound.clone())
            );
        }
        // On a tab's number it keeps the number, order or not.
        config.set_binding(HotkeyAction::SwitchToHarbour, bare('3'));
        config.set_binding(HotkeyAction::SwitchToArtists, bare('9'));
        let shown = ShownTabs::default();
        for tabs in [None, Some(&shown)] {
            assert_eq!(
                key_that_opens(&config, NavFocus::Harbour, tabs),
                Some(bare('3'))
            );
        }
        // A view that wins the same key takes it from Harbour's row.
        config.set_binding(HotkeyAction::SwitchToQueue, bare('3'));
        assert_eq!(
            config.lookup_combo(&bare('3')),
            Some(HotkeyAction::SwitchToQueue)
        );
        assert_eq!(key_that_opens(&config, NavFocus::Harbour, None), None);
    }

    /// A hidden tab leaves its number free, so the last tab's own number opens
    /// it as well: the list still counts the places on screen.
    #[test]
    fn with_a_tab_hidden_the_listed_numbers_run_on() {
        let config = HotkeyConfig::default();
        let hidden = NavHidden::default().with(NavItem::Tab(NavView::Songs), true);
        let tabs = NavTabOrder::default().shown(&hidden);
        let listed: Vec<_> = tabs
            .views()
            .iter()
            .map(|view| key_that_opens(&config, NavFocus::Tab(*view), Some(&tabs)))
            .collect();
        let places: Vec<_> = PLACES[..8].iter().map(|c| Some(bare(*c))).collect();
        assert_eq!(listed, places);
    }

    /// A ninth tab took `9` from History, whose place's number is Harbour's,
    /// and left it without a key.
    #[test]
    fn the_shipped_order_opens_what_the_shipped_keys_open() {
        let config = HotkeyConfig::default();
        for view in NavView::ALL {
            let item = NavFocus::Tab(view);
            let tabs = ShownTabs::default();
            let bound = config.get_binding(&view.hotkey_action());
            assert_eq!(key_that_opens(&config, item, Some(&tabs)), Some(bound));
        }
    }

    #[test]
    fn a_tab_on_any_other_key_keeps_its_view() {
        let order = dragged();
        let albums = Some(HotkeyAction::SwitchToAlbums);
        let shift_a = KeyCombo {
            shift: true,
            ..bare('a')
        };
        for combo in [shift_a, bare('8'), KeyCombo::key(KeyCode::Enter)] {
            assert_eq!(by_tab_order(&combo, albums, &order), albums, "{combo}");
            assert_eq!(by_tab_order(&combo, None, &order), None, "{combo}");
        }
    }
}
