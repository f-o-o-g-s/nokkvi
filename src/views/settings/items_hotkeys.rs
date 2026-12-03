//! Hotkeys tab setting entries and key/action mapping helpers

use nokkvi_data::types::hotkey_config::{HotkeyAction, HotkeyConfig, KeyCombo};

use super::{
    items::{SettingItem, SettingMeta, SettingValue, SettingsEntry},
    sentinel::SentinelKind,
};
use crate::{
    hotkeys::{by_tab_order, number_key, numbered_tab},
    widgets::nav_bar::{NavView, ShownTabs},
};

/// Reverse-lookup a settings key string (e.g. "hotkey.toggle_play") to its `HotkeyAction`.
pub(crate) fn key_to_hotkey_action(key: &str) -> Option<HotkeyAction> {
    for action in HotkeyAction::ALL {
        if action.settings_key() == key {
            return Some(*action);
        }
    }
    None
}

/// The keys a hotkey row takes, in every row's subtitle but a shadowed one's.
const REBIND_KEYS: &str = "Enter to rebind · Esc cancel · Del reset";

/// The numbers a view row is about while the number keys follow the tab order:
/// what the number it is bound to opens, and the number that opens the view
/// itself, its tab's place among the tabs on screen (named for a row on any
/// other key too, since a free number works with no row of its own; a hidden
/// tab has no place, so no number is promised for it). `None` when there is
/// neither (not a tab's row, another action holds the numbers, a hidden tab
/// on a key that keeps its view) and when the row's own key fires something
/// else, which the shadowed line says instead.
fn tab_number_note(
    config: &HotkeyConfig,
    action: HotkeyAction,
    order: &ShownTabs,
) -> Option<String> {
    let opens = |combo: &KeyCombo| by_tab_order(combo, config.lookup_combo(combo), order);
    let view = NavView::from_hotkey_action(action)?;
    let bound = config.get_binding(&action);
    let own = (1..)
        .zip(order.views())
        .find(|(_, v)| **v == view)
        .map(|(number, _)| number_key(number));

    let on_number = numbered_tab(&bound, order).map(NavView::hotkey_action);
    // A row whose own key fires something else leads with that warning: a
    // number another action took, or any other key another action wins.
    let fires_as_shown = match on_number {
        Some(_) => opens(&bound) == on_number,
        None => config.shadowed_by(&action).is_none(),
    };
    if !fires_as_shown {
        return None;
    }
    let mut parts = Vec::new();
    if let Some(opened) = on_number {
        parts.push((bound.clone(), opened));
    }
    if let Some(own) = own
        && own != bound
        && opens(&own) == Some(action)
    {
        parts.push((own, action));
    }
    if parts.is_empty() {
        return None;
    }
    let parts: Vec<String> = parts
        .iter()
        .map(|(key, opened)| format!("{} opens {}", key.display(), opened.display_name()))
        .collect();
    Some(format!(
        "Number keys follow the tab order: {}.",
        parts.join(", ")
    ))
}

/// The subtitle for one hotkey row.
///
/// A row whose combo another action wins never fires: Settings showed the key
/// with no marker at all, and the only notice was a `warn!` in the log. When
/// that is the case the line leads with it, because the usual rebind hint is
/// advice the user cannot act on until the collision is settled.
///
/// `tab_numbers` is the tab order while the number keys follow it: a tab's row
/// then leads with what its numbers open ([`tab_number_note`]).
///
/// "Rebind one of the two" names both rows deliberately. On the canonical
/// shadowed row — one sitting on its own newly-shipped default, which is the
/// case `HotkeyConfig::normalize` cannot carry forward — Del resets it to the
/// value it already has and re-capturing the same key is
/// [`CapturePlan::Blocked`], so the only move that works may be on the OTHER
/// row.
///
/// [`CapturePlan::Blocked`]: nokkvi_data::types::hotkey_config::CapturePlan::Blocked
fn hotkey_subtitle(
    config: &HotkeyConfig,
    action: &HotkeyAction,
    tab_numbers: Option<&ShownTabs>,
) -> String {
    if let Some(note) = tab_numbers.and_then(|order| tab_number_note(config, *action, order)) {
        return format!("{note} {REBIND_KEYS} — {}", action.description());
    }
    match config.shadowed_by(action) {
        Some(winner) => format!(
            "Does nothing right now: {} fires {}. Rebind one of the two.",
            config.get_binding(action).display(),
            tab_numbers
                .and_then(|order| by_tab_order(&config.get_binding(action), Some(winner), order))
                .unwrap_or(winner)
                .display_name()
        ),
        None => format!("{REBIND_KEYS} — {}", action.description()),
    }
}

/// Build settings entries for the Hotkeys tab from live hotkey config.
///
/// Groups actions by category (Views, Settings, Playback, Navigation, Item Actions, Sort)
/// and displays each action's bound key combo.
pub(crate) fn build_hotkeys_items(
    config: &HotkeyConfig,
    tab_numbers: Option<&ShownTabs>,
) -> Vec<SettingsEntry> {
    // Per-category icons
    const NAV: &str = "assets/icons/compass.svg";
    const PLAY: &str = "assets/icons/disc-3.svg";
    const NAVIGATION: &str = "assets/icons/unfold-vertical.svg";
    const ITEM: &str = "assets/icons/library-big.svg";
    const SORT: &str = "assets/icons/list-filter.svg";
    const EDIT: &str = "assets/icons/settings.svg";

    /// Map category label to its icon path
    fn cat_icon(cat: &str) -> &'static str {
        match cat {
            "Playback" => PLAY,
            "Navigation" => NAVIGATION,
            "Item Actions" => ITEM,
            "Sort & View" => SORT,
            "Settings Edit" => EDIT,
            // "Views", and any category without an icon of its own.
            _ => NAV,
        }
    }

    // Display order for the hotkey sections. This list is the ONLY thing that
    // decides which categories render, so a `category:` string in
    // `define_hotkey_actions!` that is missing here silently drops its rows.

    let categories = [
        "Views",
        "Playback",
        "Navigation",
        "Item Actions",
        "Sort & View",
        "Settings Edit",
    ];

    let mut entries = Vec::new();
    let mut restore_pushed = false;

    for &cat in &categories {
        let icon = cat_icon(cat);
        entries.push(SettingsEntry::Header { label: cat, icon });

        // Place restore defaults as the first item (under the first header)
        if !restore_pushed {
            restore_pushed = true;
            entries.push(SettingItem::text(
                SettingMeta::new(SentinelKind::RestoreAllHotkeys.to_key(), "⟲ Restore Defaults", cat)
                    .with_subtitle(
                        "Restore all hotkey bindings to their defaults. Does not affect other settings.",
                    ),
                "Press Enter",
                "Press Enter",
            ));
        }

        for action in HotkeyAction::ALL {
            if action.category() != cat {
                continue;
            }

            let combo_display = config.get_binding(action).display();
            let default_display = action.default_binding().display();

            let subtitle = hotkey_subtitle(config, action, tab_numbers);
            let mut entry = SettingItem::from_meta(
                SettingMeta::new(action.settings_key(), action.display_name(), cat)
                    .with_subtitle(subtitle),
                SettingValue::Hotkey(combo_display),
                SettingValue::Hotkey(default_display),
            );

            // Set inline label icons for star/rating actions
            if let SettingsEntry::Item(ref mut item) = entry {
                match action {
                    HotkeyAction::ToggleStar => {
                        item.label_icon = Some("assets/icons/heart.svg");
                    }
                    HotkeyAction::IncreaseRating | HotkeyAction::DecreaseRating => {
                        item.label_icon = Some("assets/icons/star.svg");
                    }
                    _ => {}
                }
            }

            entries.push(entry);
        }
    }

    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.18.x layout a user kept: Previous Sort Mode still on Left (its retired
    /// default) because their own binding holds Shift+Left, so `resolve` hands
    /// Left to it and Seek Backward never fires.
    fn shadowed_config() -> HotkeyConfig {
        let map: std::collections::BTreeMap<String, String> = [
            ("prev_sort_mode".to_string(), "Left".to_string()),
            ("move_track_up".to_string(), "Shift + Left".to_string()),
        ]
        .into_iter()
        .collect();
        HotkeyConfig::from_toml_map(&map)
    }

    #[test]
    fn shadowed_row_subtitle_says_the_key_does_nothing() {
        let config = shadowed_config();
        let subtitle = hotkey_subtitle(&config, &HotkeyAction::SeekBackward, None);
        assert!(
            subtitle.starts_with("Does nothing right now:"),
            "a row that never fires must say so first, got {subtitle:?}",
        );
        assert!(
            subtitle.contains("Previous Sort Mode"),
            "and must name the action that wins the key, got {subtitle:?}",
        );
        // The remedy has to point at BOTH rows. On the canonical shadowed row —
        // one sitting on its own newly-shipped default — Del resets it to the
        // value it already has and re-capturing the same key is `Blocked`, so
        // advice aimed only at this row would be advice that does nothing.
        assert!(
            subtitle.contains("Rebind one of the two"),
            "got {subtitle:?}",
        );
        assert!(
            !subtitle.contains("Del to reset"),
            "Del is a no-op on a row already on its default, got {subtitle:?}",
        );
    }

    #[test]
    fn unshadowed_row_subtitle_keeps_the_rebind_hint() {
        let config = shadowed_config();
        // Previous Sort Mode is the one that WINS Left, so its own row is fine.
        let subtitle = hotkey_subtitle(&config, &HotkeyAction::PrevSortMode, None);
        assert!(subtitle.starts_with("Enter to rebind"), "got {subtitle:?}");
    }

    #[test]
    fn every_row_of_a_default_config_keeps_the_rebind_hint() {
        let config = HotkeyConfig::default();
        for action in HotkeyAction::ALL {
            assert!(
                hotkey_subtitle(&config, action, None).starts_with("Enter to rebind"),
                "{action:?} should not be marked shadowed on a default config",
            );
        }
    }

    /// Radios first, Queue third.
    fn dragged() -> ShownTabs {
        dragged_hiding(&[])
    }

    /// [`dragged`] with `hidden` left out.
    fn dragged_hiding(hidden: &[NavView]) -> ShownTabs {
        use crate::widgets::nav_bar::{NavHidden, NavItem, NavTabOrder};
        let hidden = hidden.iter().fold(NavHidden::default(), |set, view| {
            set.with(NavItem::Tab(*view), true)
        });
        NavTabOrder::from_keys(&["radio", "albums", "queue"].map(str::to_string)).shown(&hidden)
    }

    /// Radios hidden: albums, queue, artists, ... The Queue row (on 1) says
    /// 1 opens the first tab that shows, and 2 its own.
    #[test]
    fn the_note_counts_only_the_tabs_that_show() {
        let config = HotkeyConfig::default();
        let tabs = dragged_hiding(&[NavView::Radios]);
        let subtitle = hotkey_subtitle(&config, &HotkeyAction::SwitchToQueue, Some(&tabs));
        assert!(subtitle.contains("1 opens Albums"), "got {subtitle:?}");
        assert!(subtitle.contains("2 opens Queue"), "got {subtitle:?}");
    }

    /// A hidden tab has no place: its row still says what the number it is
    /// bound to opens, and promises no number for its own view.
    #[test]
    fn a_hidden_tabs_row_says_what_its_number_opens_and_names_no_place() {
        let config = HotkeyConfig::default();
        // Queue (bound to 1) hidden: radio, albums, artists, ...
        let tabs = dragged_hiding(&[NavView::Queue]);
        let subtitle = hotkey_subtitle(&config, &HotkeyAction::SwitchToQueue, Some(&tabs));
        assert!(subtitle.contains("1 opens Radios"), "got {subtitle:?}");
        assert!(!subtitle.contains("opens Queue"), "got {subtitle:?}");
    }

    /// With two tabs hidden, 7 is past the last shown tab and keeps its view:
    /// the Radios row (bound to 7 by default) has nothing to add.
    #[test]
    fn a_row_on_a_number_past_the_shown_tabs_keeps_the_rebind_hint() {
        let config = HotkeyConfig::default();
        let seven = config.get_binding(&HotkeyAction::SwitchToRadios);
        assert_eq!(seven, number_key(7), "the default this test leans on");
        let tabs = dragged_hiding(&[NavView::Radios, NavView::Genres]);
        assert_eq!(
            hotkey_subtitle(&config, &HotkeyAction::SwitchToRadios, Some(&tabs)),
            hotkey_subtitle(&config, &HotkeyAction::SwitchToRadios, None),
        );
    }

    #[test]
    fn a_tab_row_on_a_number_says_what_the_number_opens() {
        let config = HotkeyConfig::default();
        let subtitle = hotkey_subtitle(&config, &HotkeyAction::SwitchToQueue, Some(&dragged()));
        assert!(subtitle.contains("1 opens Radios"), "got {subtitle:?}");
        assert!(subtitle.contains("Enter to rebind"), "got {subtitle:?}");
        // Queue is third, so its own number is named too.
        assert!(subtitle.contains("3 opens Queue"), "got {subtitle:?}");
    }

    #[test]
    fn a_tab_whose_place_matches_its_number_is_named_once() {
        let config = HotkeyConfig::default();
        let subtitle = hotkey_subtitle(&config, &HotkeyAction::SwitchToAlbums, Some(&dragged()));
        assert_eq!(
            subtitle.matches("opens Albums").count(),
            1,
            "got {subtitle:?}"
        );
    }

    #[test]
    fn a_place_another_action_took_is_not_promised() {
        let mut config = HotkeyConfig::default();
        let three = config.get_binding(&HotkeyAction::SwitchToArtists);
        config.set_binding(HotkeyAction::SwitchToArtists, "Shift + Y".parse().unwrap());
        config.set_binding(HotkeyAction::TogglePlay, three);
        let subtitle = hotkey_subtitle(&config, &HotkeyAction::SwitchToQueue, Some(&dragged()));
        assert!(subtitle.contains("1 opens Radios"), "got {subtitle:?}");
        assert!(!subtitle.contains("3 opens"), "got {subtitle:?}");
    }

    #[test]
    fn a_tab_on_another_key_names_the_number_of_its_place() {
        let mut config = HotkeyConfig::default();
        config.set_binding(HotkeyAction::SwitchToQueue, "Shift + Y".parse().unwrap());
        let subtitle = hotkey_subtitle(&config, &HotkeyAction::SwitchToQueue, Some(&dragged()));
        assert!(
            subtitle.contains("order: 3 opens Queue."),
            "got {subtitle:?}"
        );
        // The freed 1 is named on the row of the tab it opens.
        let radios = hotkey_subtitle(&config, &HotkeyAction::SwitchToRadios, Some(&dragged()));
        assert!(radios.contains("1 opens Radios"), "got {radios:?}");
    }

    #[test]
    fn rows_that_are_no_tab_keep_the_rebind_hint() {
        let config = HotkeyConfig::default();
        for action in HotkeyAction::ALL {
            if NavView::from_hotkey_action(*action).is_none() {
                assert_eq!(
                    hotkey_subtitle(&config, action, Some(&dragged())),
                    hotkey_subtitle(&config, action, None),
                );
            }
        }
    }

    /// Settings search reads the subtitle, so the note keeps the description.
    #[test]
    fn the_note_keeps_the_description() {
        let config = HotkeyConfig::default();
        for view in NavView::ALL {
            let action = view.hotkey_action();
            let subtitle = hotkey_subtitle(&config, &action, Some(&dragged()));
            assert!(subtitle.ends_with(action.description()), "got {subtitle:?}");
        }
    }

    /// A hand-edited config: Radios and Toggle Play both on 1. Radios wins the
    /// key, and the tab order makes it open the first tab.
    #[test]
    fn a_row_shadowed_by_a_tab_names_the_tab_that_opens() {
        let mut config = HotkeyConfig::default();
        config.set_binding(HotkeyAction::SwitchToRadios, "1".parse().unwrap());
        config.set_binding(HotkeyAction::TogglePlay, "1".parse().unwrap());
        config.set_binding(HotkeyAction::SwitchToQueue, "Shift + Y".parse().unwrap());
        let order = ShownTabs::default();
        let subtitle = hotkey_subtitle(&config, &HotkeyAction::TogglePlay, Some(&order));
        assert!(subtitle.contains("1 fires Queue"), "got {subtitle:?}");
    }

    #[test]
    fn a_tab_row_whose_number_another_action_won_still_says_so() {
        let mut config = HotkeyConfig::default();
        config.set_binding(HotkeyAction::TogglePlay, "1".parse().unwrap());
        let subtitle = hotkey_subtitle(&config, &HotkeyAction::SwitchToQueue, Some(&dragged()));
        assert!(
            subtitle.starts_with("Does nothing right now:"),
            "got {subtitle:?}"
        );
    }

    /// Queue and Albums both on Shift+Y: Queue wins it. The note about Albums'
    /// number must not hide that the key the row shows does nothing.
    #[test]
    fn a_tab_row_shadowed_on_a_custom_key_still_says_so() {
        let mut config = HotkeyConfig::default();
        config.set_binding(HotkeyAction::SwitchToQueue, "Shift + Y".parse().unwrap());
        config.set_binding(HotkeyAction::SwitchToAlbums, "Shift + Y".parse().unwrap());
        let subtitle = hotkey_subtitle(&config, &HotkeyAction::SwitchToAlbums, Some(&dragged()));
        assert!(
            subtitle.starts_with("Does nothing right now: Shift + Y fires Queue"),
            "got {subtitle:?}"
        );
    }
}
