//! Interface tab setting entries — navigation, lists, player bar, font, and
//! metadata strip.
//!
//! Most rows come from `define_settings!` via `build_interface_tab_settings_items`,
//! in the schema's order. One Strip's row shows only under Top navigation with
//! the Compact toolbar, Single View Button's under it only while One Strip is
//! on. The three auto-hide sub-controls (`autohide_collapsed_appearance` /
//! `autohide_toolbar_height` / `autohide_toolbar_grip`) are inserted beneath the
//! Auto-hide Toolbar toggle only while it's enabled (height + grip only for the
//! Hairline appearance).
//! The Player Bar section shows ONE of its two Seekbar Style rows
//! (`general.mini_player_seekbar_style` in MiniPlayer mode,
//! `general.seekbar_style` otherwise). A MiniPlayer-only "Visible Controls"
//! ToggleSet (`__toggle_mini_player_controls` → the data-only
//! `general.mini_player_show_artwork` / `_show_volume` / `_show_modes`
//! settings) is hand-inserted beneath the mini Seekbar Style row only when
//! the Player Bar Style is Mini Player. Over the Cover's macro rows
//! (`general.player_bar_over_cover_style`, then
//! `general.player_bar_card_surface`, `general.player_bar_card_corners`,
//! `general.player_bar_card_position` and
//! `general.player_bar_card_rating` for the Card style only, then
//! `general.player_bar_over_cover_auto_hide`)
//! are inserted beneath its toggle only while it is on. The card's
//! `general.player_bar_card_keys` shows with its other rows, but under the
//! bar's own mode button rows. Section headers, the
//! eight ToggleSet rows (`__toggle_nav_tabs`, `__toggle_nav_buttons`,
//! `__toggle_library_lists`, `__toggle_bar_modes_queue`,
//! `__toggle_bar_modes_audio` (the player bar's mode buttons: one list,
//! `player_bar_menu_modes`, like the nav's hidden items),
//! `__toggle_artwork_overlays`, `__toggle_strip_fields`,
//! `__toggle_mini_player_controls`), the Reset Tab Order action row, the
//! theme-routed `font_family` text row, and
//! the conditional `general.artwork_column_stretch_fit` knob (shown when
//! `ArtworkColumnMode::is_stretched()` — i.e. either horizontal or vertical
//! stretched mode) stay hand-written.

// See `items_general.rs` for why the data struct lives in the data crate.
pub(crate) use nokkvi_data::types::settings_data::InterfaceSettingsData;
use nokkvi_data::{
    services::settings_tables::interface::build_interface_tab_settings_items,
    types::{
        library_lists::LibraryList,
        name_set::Named as _,
        player_settings::{
            ArtworkColumnMode, ArtworkStretchFit, NavLayout, OverCoverStyle, PlayerBarStyle,
            ToolbarStyle,
        },
    },
};

use super::{
    items::{ActivateKind, MacroRows, SettingItem, SettingMeta, SettingsEntry},
    sentinel::SentinelKind,
};
use crate::widgets::{
    nav_bar::{NavHidden, NavItem, NavTabOrder},
    player_bar::{KEBAB_GROUPS, MenuModes, ModeId},
};

/// One badge of the Visible Tabs / Visible Buttons rows: the item's name, the
/// key its click writes through (`NavItem::setting_key`), and on while the
/// bars show the item.
fn nav_badge(item: NavItem, hidden: &NavHidden) -> (String, String, bool) {
    (
        item.label().to_string(),
        item.setting_key().to_string(),
        !hidden.hides(item),
    )
}

/// The badges of one Mode Buttons row: each mode's name, the key its click
/// writes through (`ModeId::setting_key`), and on while the player bar shows
/// its button (off = kept in the bar's overflow menu only).
fn mode_badges(modes: &[ModeId], in_menu: MenuModes) -> Vec<(String, String, bool)> {
    modes
        .iter()
        .map(|mode| {
            (
                mode.name().to_string(),
                mode.setting_key().to_string(),
                !in_menu.contains(*mode),
            )
        })
        .collect()
}

/// Build settings entries for the Interface tab.
pub(crate) fn build_interface_items(data: &InterfaceSettingsData) -> Vec<SettingsEntry> {
    const NAVIGATION: &str = "assets/icons/compass.svg";
    const SLOT_LIST: &str = "assets/icons/list-filter.svg";
    const PLAYER_BAR: &str = "assets/icons/audio-waveform.svg";
    const FONT: &str = "assets/icons/type.svg";
    const STRIP: &str = "assets/icons/radio-tower.svg";
    const ARTWORK_OVERLAYS: &str = "assets/icons/layout-grid.svg";
    const ARTWORK_COL: &str = "assets/icons/panel-right-open.svg";
    const THEATER: &str = "assets/icons/maximize-2.svg";

    let font_display = crate::theme::font_family_label(&data.font_family);

    // The tabs' order and the hidden items as the bars read them.
    let nav_tab_order = NavTabOrder::from_keys(&data.nav_tab_order);
    let nav_hidden = NavHidden::from_keys(&data.nav_hidden_items);
    // The mode buttons the player bar keeps in its overflow menu only.
    let menu_modes = MenuModes::from_keys(&data.player_bar_menu_modes);

    let mut macro_rows = MacroRows::new(build_interface_tab_settings_items(data));
    // Reads `data.player_bar_style` rather than the live theme atomic, so the
    // mini player's rows are deterministic in tests.
    let is_mini_player =
        PlayerBarStyle::from_label(data.player_bar_style.as_ref()) == PlayerBarStyle::MiniPlayer;

    let mut items: Vec<SettingsEntry> = vec![
        // --- Navigation ---
        SettingsEntry::Header {
            label: "Navigation",
            icon: NAVIGATION,
        },
        macro_rows.take("general.nav_layout"),
        macro_rows.take("general.nav_display_mode"),
        // One badge per tab and Harbour's, in the order the bars draw them;
        // the library picker, which has no place in it, gets a row of its own.
        SettingItem::toggle_set(
            SettingMeta::new("__toggle_nav_tabs", "Visible Tabs", "Navigation").with_subtitle(
                "The tabs, Harbour among them, that the top bar, the sidebar, a Navigation pane \
                 and the Single View Button's menu show. A hidden one keeps its place in the \
                 order, and its view still opens from its hotkey. Right-click a tab to hide it.",
            ),
            nav_tab_order
                .items(&NavHidden::default())
                .iter()
                .map(|item| nav_badge(item.item(), &nav_hidden))
                .collect(),
        ),
        SettingItem::toggle_set(
            SettingMeta::new("__toggle_nav_buttons", "Visible Buttons", "Navigation")
                .with_subtitle(
                    "Library Picker: chooses which libraries are listed, on servers with more \
                     than one; hiding it keeps the libraries chosen. The app menu button (the \
                     longship) always stays.",
                ),
            vec![nav_badge(NavItem::Libraries, &nav_hidden)],
        ),
        macro_rows.take("general.nav_menu_at_end"),
        macro_rows.take("general.number_keys_follow_tab_order"),
        SettingItem::text(
            SettingMeta::new(
                SentinelKind::ResetTabOrder.to_key(),
                "⟲ Reset Tab Order",
                "Navigation",
            )
            .with_subtitle(
                "Puts the tabs back in their original order, with Harbour last. Drag a tab or \
                 Harbour along the top bar, the sidebar or a Navigation pane to move it.",
            ),
            "Press Enter",
            "Press Enter",
        ),
        SettingItem::text(
            SettingMeta::new(
                SentinelKind::EditLayout.to_key(),
                "Edit Layout…",
                "Navigation",
            )
            .with_subtitle(
                "Splits the window into panes. The main view keeps following the tabs; the \
                 queue, a library view or Now Playing can be pinned beside it, or pick a \
                 built-in layout. Ctrl+L opens it from any view.",
            ),
            "Press Enter",
            "Press Enter",
        ),
        macro_rows.take("general.lock_pane_sizes"),
        // --- Slot List ---
        SettingsEntry::Header {
            label: "Slot List",
            icon: SLOT_LIST,
        },
        macro_rows.take("general.slot_row_height"),
        macro_rows.take("general.slot_text_links"),
        macro_rows.take("general.queue_layout"),
        // One badge per view, lit where it is a list.
        SettingItem::toggle_set(
            SettingMeta::new("__toggle_library_lists", "Show as a List", "Slot List")
                .with_subtitle(
                    "Lit views scroll freely, like the Queue's List · the others keep their slots",
                ),
            LibraryList::ALL
                .iter()
                .map(|view| {
                    (
                        view.label().to_string(),
                        view.setting_key().to_string(),
                        data.library_lists.has(*view),
                    )
                })
                .collect(),
        ),
        macro_rows.take("general.list_row_height"),
        macro_rows.take("general.list_spacing"),
        macro_rows.take("general.scrollbar_visibility"),
        macro_rows.take("general.toolbar_style"),
        // --- Player Bar ---
        SettingsEntry::Header {
            label: "Player Bar",
            icon: PLAYER_BAR,
        },
        // The bar's shape first: the mini player was a choice of the Metadata
        // Strip row once, though it changes the bar and places no strip.
        macro_rows.take("general.player_bar_style"),
        // Where the bar lives, beside what it looks like.
        macro_rows.take("general.player_bar_over_cover"),
        macro_rows.take("general.horizontal_volume"),
        // One "Seekbar Style" row, editing whichever bar is on screen: the mini
        // player's value in the Mini Player style, the Standard bar's otherwise. Both
        // rows are taken unconditionally so consumption stays data-independent.
        {
            let bar = macro_rows.take("general.seekbar_style");
            let mini = macro_rows.take("general.mini_player_seekbar_style");
            if is_mini_player { mini } else { bar }
        },
        // The bar's mode buttons, one badge each, in the two groups its
        // overflow menu lists them in.
        SettingItem::toggle_set(
            SettingMeta::new(
                "__toggle_bar_modes_queue",
                "Queue Mode Buttons",
                "Player Bar",
            )
            .with_subtitle(
                "The player bar's buttons for Shuffle, Repeat, Consume and Autoplay. A \
                     button turned off here leaves the bar and stays in the bar's overflow \
                     menu (the three dots), where it still shows whether it is on and still \
                     toggles. Turn every button off, in this row and the next, to keep only \
                     the menu. The Now Playing card has Card Mode Keys instead.",
            ),
            mode_badges(KEBAB_GROUPS[0], menu_modes),
        ),
        SettingItem::toggle_set(
            SettingMeta::new(
                "__toggle_bar_modes_audio",
                "Audio Mode Buttons",
                "Player Bar",
            )
            .with_subtitle(
                "The same for Crossfade, Bit-Perfect, EQ, Visualizer, SFX and Lyrics. A \
                     narrow bar still folds the buttons that are on into the menu, the \
                     rightmost first; with fewer buttons on, the rest stay in the bar in a \
                     narrower window.",
            ),
            mode_badges(KEBAB_GROUPS[1], menu_modes),
        ),
        macro_rows.take("general.player_bar_show_active_modes"),
        // The MiniPlayer-only "Visible Controls" ToggleSet is conditionally
        // appended below (only in MiniPlayer mode) — see the trailing block.
        // --- Font & Icons (font row theme-routed + hand-written; the
        //     Interface Scale and icon set are macro rows) ---
        SettingsEntry::Header {
            label: "Font & Icons",
            icon: FONT,
        },
        macro_rows.take("general.ui_scale"),
        SettingItem::text(
            SettingMeta::new("font_family", "Font Family", "Font & Icons")
                .with_subtitle("Enter to browse installed fonts"),
            &font_display,
            crate::theme::BUILT_IN_FONT_LABEL,
        )
        .with_enter_hint()
        .with_activate(ActivateKind::FontPicker),
        macro_rows.take("general.icon_set"),
        // --- Metadata Strip ---
        SettingsEntry::Header {
            label: "Metadata Strip",
            icon: STRIP,
        },
        macro_rows.take("general.track_info_display"),
        SettingItem::toggle_set(
            SettingMeta::new("__toggle_strip_fields", "Visible Fields", "Metadata Strip")
                .with_subtitle("Choose which metadata fields appear in the strip"),
            vec![
                (
                    "Title".to_string(),
                    "general.strip_show_title".to_string(),
                    data.strip_show_title,
                ),
                (
                    "Artist".to_string(),
                    "general.strip_show_artist".to_string(),
                    data.strip_show_artist,
                ),
                (
                    "Album".to_string(),
                    "general.strip_show_album".to_string(),
                    data.strip_show_album,
                ),
                (
                    "Format Info".to_string(),
                    "general.strip_show_format_info".to_string(),
                    data.strip_show_format_info,
                ),
            ],
        ),
        macro_rows.take("general.strip_merged_mode"),
        macro_rows.take("general.strip_show_labels"),
        macro_rows.take("general.strip_separator"),
        macro_rows.take("general.strip_click_action"),
        // --- Artwork Overlays ---
        SettingsEntry::Header {
            label: "Artwork Overlays",
            icon: ARTWORK_OVERLAYS,
        },
        SettingItem::toggle_set(
            SettingMeta::new(
                "__toggle_artwork_overlays",
                "Text Overlay On Artwork",
                "Artwork Overlays",
            )
            .with_subtitle("Show the metadata text overlay on the large artwork in each view"),
            vec![
                (
                    "Albums".to_string(),
                    "general.albums_artwork_overlay".to_string(),
                    data.albums_artwork_overlay,
                ),
                (
                    "Artists".to_string(),
                    "general.artists_artwork_overlay".to_string(),
                    data.artists_artwork_overlay,
                ),
                (
                    "Songs".to_string(),
                    "general.songs_artwork_overlay".to_string(),
                    data.songs_artwork_overlay,
                ),
                (
                    "Playlists".to_string(),
                    "general.playlists_artwork_overlay".to_string(),
                    data.playlists_artwork_overlay,
                ),
            ],
        ),
        // --- Artwork Column ---
        SettingsEntry::Header {
            label: "Artwork Column",
            icon: ARTWORK_COL,
        },
        macro_rows.take("general.artwork_column_mode"),
        macro_rows.take("general.artwork_cover"),
        macro_rows.take("general.cover_pane_fit"),
        macro_rows.take("general.cover_extend_edges"),
        macro_rows.take("general.artwork_auto_max_pct"),
        macro_rows.take("general.artwork_vertical_height_pct"),
        // --- Theater ---
        SettingsEntry::Header {
            label: "Theater",
            icon: THEATER,
        },
        macro_rows.take("general.theater_cover_fit"),
        macro_rows.take("general.theater_controls"),
        macro_rows.take("general.theater_window_fullscreen"),
    ];

    // MiniPlayer-only controls: the volume slider and the mode-toggle / kebab
    // menu can each be hidden independently in the mini-player bar, so a
    // "Visible Controls" ToggleSet (mirroring the metadata strip's "Visible
    // Fields") is shown only while the Player Bar Style is Mini Player.
    // Inserted directly beneath `horizontal_volume` in the Player Bar section.
    // The two settings are data-only (no standalone macro row); the ToggleSet
    // references their keys + current values directly. Reads
    // `data.player_bar_style` (mirroring the `artwork_column_mode` conditional
    // below) rather than the live theme atomic, so the gate is deterministic in
    // tests.
    if is_mini_player {
        let controls_row = SettingItem::toggle_set(
            SettingMeta::new(
                "__toggle_mini_player_controls",
                "Visible Controls",
                "Player Bar",
            )
            .with_subtitle("Choose which controls appear in the mini-player bar"),
            vec![
                (
                    "Artwork".to_string(),
                    "general.mini_player_show_artwork".to_string(),
                    data.mini_player_show_artwork,
                ),
                (
                    "Volume".to_string(),
                    "general.mini_player_show_volume".to_string(),
                    data.mini_player_show_volume,
                ),
                (
                    "Mode Menu".to_string(),
                    "general.mini_player_show_modes".to_string(),
                    data.mini_player_show_modes,
                ),
            ],
        );
        let insert_at = items
            .iter()
            .position(|e| {
                matches!(e, SettingsEntry::Item(it) if it.key.as_ref() == "general.mini_player_seekbar_style")
            })
            .map_or(items.len(), |pos| pos + 1);
        items.insert(insert_at, controls_row);
    }

    // Over the Cover's own rows sit right under its toggle and show only
    // while it is on: what it draws over the cover, then, for the Card style
    // only, what the card is drawn on, its corners, where it sits and
    // whether it draws the song's stars, then whether it hides when idle
    // (both styles). A Now Playing Card pane has the surface, the corners and
    // the stars with none of that on, so those three rows show for one too.
    // So does Card Mode Keys, which sits under the bar's three rows for the
    // same buttons: who looks there for the card's finds it.
    // Taken unconditionally and pushed conditionally (`MacroRows::finish`).
    // Reads `data` rather than `Nokkvi.settings`, so the gate is
    // deterministic in tests.
    let over_cover_style_row = macro_rows.take("general.player_bar_over_cover_style");
    let card_surface_row = macro_rows.take("general.player_bar_card_surface");
    let card_corners_row = macro_rows.take("general.player_bar_card_corners");
    let card_position_row = macro_rows.take("general.player_bar_card_position");
    let card_rating_row = macro_rows.take("general.player_bar_card_rating");
    let card_keys_row = macro_rows.take("general.player_bar_card_keys");
    let auto_hide_row = macro_rows.take("general.player_bar_over_cover_auto_hide");
    let over = data.player_bar_over_cover;
    let card = over
        && OverCoverStyle::from_label(data.player_bar_over_cover_style.as_ref())
            == OverCoverStyle::Card;
    if over || data.layout_holds_card {
        let insert_at = items
            .iter()
            .position(|e| {
                matches!(e, SettingsEntry::Item(it) if it.key.as_ref() == "general.player_bar_over_cover")
            })
            .map_or(items.len(), |pos| pos + 1);
        let rows = [
            over.then_some(over_cover_style_row),
            (card || data.layout_holds_card).then_some(card_surface_row),
            (card || data.layout_holds_card).then_some(card_corners_row),
            card.then_some(card_position_row),
            (card || data.layout_holds_card).then_some(card_rating_row),
            over.then_some(auto_hide_row),
        ];
        items.splice(insert_at..insert_at, rows.into_iter().flatten());
    }
    if card || data.layout_holds_card {
        let insert_at = items
            .iter()
            .position(|e| {
                matches!(e, SettingsEntry::Item(it) if it.key.as_ref() == "general.player_bar_show_active_modes")
            })
            .map_or(items.len(), |pos| pos + 1);
        items.insert(insert_at, card_keys_row);
    }

    // One Strip puts the top bar and the Compact toolbar on one line, so its
    // row shows only while both are in use, right after the navigation's. Taken
    // unconditionally and pushed conditionally (`MacroRows::finish`). Single
    // View Button is about that line's tabs: its row follows while it is on.
    let one_strip_row = macro_rows.take("general.nav_one_strip");
    let view_button_row = macro_rows.take("general.nav_view_button");
    if NavLayout::from_label(data.nav_layout.as_ref()) == NavLayout::Top
        && ToolbarStyle::from_label(data.toolbar_style.as_ref()) == ToolbarStyle::Compact
    {
        let insert_at = items
            .iter()
            .position(
                |e| matches!(e, SettingsEntry::Item(it) if it.key.as_ref() == "general.nav_layout"),
            )
            .map_or(items.len(), |pos| pos + 1);
        let rows = [
            Some(one_strip_row),
            data.nav_one_strip.then_some(view_button_row),
        ];
        items.splice(insert_at..insert_at, rows.into_iter().flatten());
    }

    // Stretched-only knob: image fit applies only when the column is
    // stretched (horizontal or vertical).
    if ArtworkColumnMode::from_label(data.artwork_column_mode.as_ref()).is_stretched() {
        items.push(SettingItem::enum_val(
            SettingMeta::new(
                "general.artwork_column_stretch_fit",
                "Stretch Fit",
                "Artwork Column",
            )
            .with_subtitle(
                "Cover: crop to fill, preserve aspect · Fill: true stretch, distorts \
                 album art",
            ),
            data.artwork_column_stretch_fit.as_ref(),
            "Cover",
            ArtworkStretchFit::LABELS.to_vec(),
        ));
    }

    // Auto-hide toolbar sub-controls render directly beneath the toggle and
    // only while it's enabled. The "Collapsed appearance" picker always shows;
    // the height + grip refinements apply only to the Hairline appearance.
    // The three rows are taken unconditionally and pushed conditionally so
    // `finish()` can assert full consumption regardless of data — rows not
    // pushed just drop, emitting the same UI as before.
    //
    // Auto-hide itself belongs to the Full toolbar: the Compact one is a strip
    // of fixed height with nothing to hide, so its row (and the refinements)
    // show only under Full, right after the Toolbar Style row.
    let autohide_row = macro_rows.take("general.autohide_toolbar");
    let appearance_row = macro_rows.take("general.autohide_collapsed_appearance");
    let height_row = macro_rows.take("general.autohide_toolbar_height");
    let grip_row = macro_rows.take("general.autohide_toolbar_grip");
    {
        use nokkvi_data::types::player_settings::CollapsedAppearance;
        let full = ToolbarStyle::from_label(data.toolbar_style.as_ref()) == ToolbarStyle::Full;
        let insert_at = items
            .iter()
            .position(|e| {
                matches!(e, SettingsEntry::Item(it) if it.key.as_ref() == "general.toolbar_style")
            })
            .map_or(items.len(), |pos| pos + 1);
        if full {
            items.insert(insert_at, autohide_row);
            if data.autohide_toolbar {
                items.insert(insert_at + 1, appearance_row);
                if CollapsedAppearance::from_label(data.autohide_collapsed_appearance.as_ref())
                    == CollapsedAppearance::Hairline
                {
                    items.insert(insert_at + 2, height_row);
                    items.insert(insert_at + 3, grip_row);
                }
            }
        }
    }

    macro_rows.finish();
    items
}

#[cfg(test)]
mod tests {
    use nokkvi_data::types::player_settings::{PlayerBarStyle, TrackInfoDisplay};

    use super::{InterfaceSettingsData, SettingsEntry, build_interface_items};
    use crate::{
        views::settings::items::SettingValue,
        widgets::nav_bar::{NavItem, NavView},
    };

    fn data_for(mode: &'static str) -> InterfaceSettingsData {
        InterfaceSettingsData {
            track_info_display: mode.into(),
            ..Default::default()
        }
    }

    /// The Mini Player bar style, whatever the strip's place.
    fn mini_data() -> InterfaceSettingsData {
        InterfaceSettingsData {
            player_bar_style: PlayerBarStyle::MiniPlayer.as_label().into(),
            ..Default::default()
        }
    }

    fn key_pos(items: &[SettingsEntry], key: &str) -> Option<usize> {
        items
            .iter()
            .position(|e| matches!(e, SettingsEntry::Item(it) if it.key.as_ref() == key))
    }

    /// The badges of the ToggleSet row `key`: `(label, badge key, on)`.
    fn badges(items: &[SettingsEntry], key: &str) -> Vec<(String, String, bool)> {
        let row = items
            .iter()
            .find_map(|e| match e {
                SettingsEntry::Item(it) if it.key.as_ref() == key => Some(it),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the {key} row"));
        let SettingValue::ToggleSet(badges) = &row.value else {
            panic!("{key} is a ToggleSet");
        };
        badges.clone()
    }

    #[test]
    fn the_mode_buttons_rows_list_every_mode_with_the_menu_ones_off() {
        let data = InterfaceSettingsData {
            player_bar_menu_modes: strings(&["repeat", "sfx", "lyrics"]),
            ..InterfaceSettingsData::default()
        };
        let items = build_interface_items(&data);
        let row = |key: &str| -> Vec<(String, bool)> {
            badges(&items, key)
                .into_iter()
                .map(|(label, _, on)| (label, on))
                .collect()
        };
        let named = |pairs: &[(&str, bool)]| -> Vec<(String, bool)> {
            pairs
                .iter()
                .map(|(l, on)| ((*l).to_string(), *on))
                .collect()
        };
        assert_eq!(
            row("__toggle_bar_modes_queue"),
            named(&[
                ("Shuffle", true),
                ("Repeat", false),
                ("Consume", true),
                ("Autoplay", true)
            ])
        );
        assert_eq!(
            row("__toggle_bar_modes_audio"),
            named(&[
                ("Crossfade", true),
                ("Bit-Perfect", true),
                ("EQ", true),
                ("Visualizer", true),
                ("SFX", false),
                ("Lyrics", false)
            ])
        );
        // Each badge writes through its own mode's key.
        for (_, key, _) in badges(&items, "__toggle_bar_modes_audio") {
            assert!(
                crate::widgets::player_bar::ModeId::from_setting_key(&key).is_some(),
                "{key}"
            );
        }
        // Both rows sit in the Player Bar section, after the Seekbar Style.
        let style = key_pos(&items, "general.seekbar_style").expect("the Seekbar Style row");
        assert_eq!(key_pos(&items, "__toggle_bar_modes_queue"), Some(style + 1));
        assert_eq!(key_pos(&items, "__toggle_bar_modes_audio"), Some(style + 2));
    }

    fn strings(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|key| (*key).to_string()).collect()
    }

    /// Show as a List: a badge per view that can be one, dark until it is.
    #[test]
    fn show_as_a_list_lights_the_views_that_are_lists() {
        let lit = |data: &InterfaceSettingsData| -> Vec<(String, bool)> {
            badges(&build_interface_items(data), "__toggle_library_lists")
                .into_iter()
                .map(|(label, _, on)| (label, on))
                .collect()
        };
        let all = |on: fn(&str) -> bool| {
            [
                "Albums",
                "Artists",
                "Songs",
                "Genres",
                "Playlists",
                "Similar",
                "Radios",
                "Playlist Editor",
            ]
            .map(|label| (label.to_string(), on(label)))
            .to_vec()
        };
        assert_eq!(lit(&InterfaceSettingsData::default()), all(|_| false));
        let some = InterfaceSettingsData {
            library_lists: nokkvi_data::types::name_set::NameSet(strings(&[
                "songs", "radios", "bogus",
            ])),
            ..Default::default()
        };
        assert_eq!(
            lit(&some),
            all(|label| ["Songs", "Radios"].contains(&label))
        );
    }

    /// Visible Tabs: one badge per tab and Harbour's after them, every one on,
    /// in the built-in order until the user drags one.
    #[test]
    fn visible_tabs_has_a_badge_per_tab_all_on_by_default() {
        let items = build_interface_items(&InterfaceSettingsData::default());
        let badges = badges(&items, "__toggle_nav_tabs");
        let labels: Vec<&str> = badges.iter().map(|(label, _, _)| label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Queue",
                "Albums",
                "Artists",
                "Songs",
                "Genres",
                "Playlists",
                "Radio",
                "Harbour"
            ]
        );
        assert!(badges.iter().all(|(_, _, on)| *on));
        for ((_, key, _), view) in badges.iter().zip(NavView::ALL) {
            assert_eq!(key, NavItem::Tab(view).setting_key());
        }
    }

    /// The badges follow the user's tab order, and a hidden tab's reads off
    /// in its place.
    #[test]
    fn visible_tabs_follows_the_users_order_and_the_hidden_list() {
        let items = build_interface_items(&InterfaceSettingsData {
            nav_tab_order: strings(&["radio", "albums", "harbour", "queue"]),
            nav_hidden_items: strings(&["albums", "genres", "harbour"]),
            ..Default::default()
        });
        let shown: Vec<(String, bool)> = badges(&items, "__toggle_nav_tabs")
            .into_iter()
            .map(|(label, _, on)| (label, on))
            .collect();
        let expect = [
            ("Radio", true),
            ("Albums", false),
            ("Harbour", false),
            ("Queue", true),
            ("Artists", true),
            ("Songs", true),
            ("Genres", false),
            ("Playlists", true),
        ]
        .map(|(label, on)| (label.to_string(), on));
        assert_eq!(shown, expect);
    }

    /// Visible Buttons: the library picker, and never the app menu, which
    /// always stays.
    #[test]
    fn visible_buttons_lists_the_library_picker() {
        for (hidden, on) in [(&[][..], true), (&["libraries", "queue"][..], false)] {
            let items = build_interface_items(&InterfaceSettingsData {
                nav_hidden_items: strings(hidden),
                ..Default::default()
            });
            assert_eq!(
                badges(&items, "__toggle_nav_buttons"),
                [(
                    "Library Picker".to_string(),
                    NavItem::Libraries.setting_key().to_string(),
                    on
                )]
            );
        }
    }

    /// Between them the two rows hold a badge for every item, each once.
    #[test]
    fn the_two_rows_cover_every_nav_item_once() {
        let items = build_interface_items(&InterfaceSettingsData::default());
        let mut keys: Vec<String> = badges(&items, "__toggle_nav_tabs")
            .into_iter()
            .chain(badges(&items, "__toggle_nav_buttons"))
            .map(|(_, key, _)| key)
            .collect();
        keys.sort();
        let mut all: Vec<String> = NavItem::ALL
            .map(|item| item.setting_key().to_string())
            .to_vec();
        all.sort();
        assert_eq!(keys, all);
    }

    /// The rows sit under the bar's layout and style, above the rows about
    /// the tabs' order.
    #[test]
    fn the_visibility_rows_sit_in_the_navigation_section() {
        let items = build_interface_items(&InterfaceSettingsData::default());
        let mode = key_pos(&items, "general.nav_display_mode").expect("display mode row");
        assert_eq!(key_pos(&items, "__toggle_nav_tabs"), Some(mode + 1));
        assert_eq!(key_pos(&items, "__toggle_nav_buttons"), Some(mode + 2));
        // Where the two buttons sit, right under which of them show.
        assert_eq!(key_pos(&items, "general.nav_menu_at_end"), Some(mode + 3));
        assert_eq!(
            key_pos(&items, "general.number_keys_follow_tab_order"),
            Some(mode + 4)
        );
    }

    /// The MiniPlayer-only "Visible Controls" ToggleSet renders directly after
    /// the mini player's Seekbar Style row, which follows horizontal volume.
    /// Guards the position(...).map_or(append) insert against a silent
    /// append-to-end if either key is ever renamed.
    #[test]
    fn visible_controls_toggleset_sits_after_the_mini_seekbar_style() {
        let items = build_interface_items(&mini_data());
        let hv =
            key_pos(&items, "general.horizontal_volume").expect("horizontal_volume row present");
        let style = key_pos(&items, "general.mini_player_seekbar_style")
            .expect("mini Seekbar Style row present in MiniPlayer mode");
        let ts = key_pos(&items, "__toggle_mini_player_controls")
            .expect("Visible Controls ToggleSet present in MiniPlayer mode");
        assert_eq!(style, hv + 1, "Seekbar Style sits after horizontal_volume");
        assert_eq!(ts, style + 1, "ToggleSet sits after Seekbar Style");
    }

    /// One Seekbar Style row, editing the bar that is on screen: the mini
    /// player's value in MiniPlayer mode, the normal bar's in every other mode.
    #[test]
    fn seekbar_style_row_edits_the_bar_on_screen() {
        let mini = build_interface_items(&mini_data());
        assert!(key_pos(&mini, "general.mini_player_seekbar_style").is_some());
        assert!(key_pos(&mini, "general.seekbar_style").is_none());
        for mode in [
            TrackInfoDisplay::Off,
            TrackInfoDisplay::PlayerBar,
            TrackInfoDisplay::PlayerBarAbove,
            TrackInfoDisplay::TopBar,
            TrackInfoDisplay::TopBarUnder,
        ] {
            let items = build_interface_items(&data_for(mode.as_label()));
            assert!(
                key_pos(&items, "general.seekbar_style").is_some(),
                "{mode:?}: normal Seekbar Style row shown"
            );
            assert!(
                key_pos(&items, "general.mini_player_seekbar_style").is_none(),
                "{mode:?}: mini Seekbar Style row hidden"
            );
        }
    }

    /// Visible Controls leads with Artwork, so the cover can be hidden like
    /// the volume slider and mode menu.
    #[test]
    fn visible_controls_offers_artwork_first() {
        use nokkvi_data::types::setting_value::SettingValue;
        let items = build_interface_items(&mini_data());
        let row = items
            .iter()
            .find_map(|e| match e {
                SettingsEntry::Item(it) if it.key.as_ref() == "__toggle_mini_player_controls" => {
                    Some(it)
                }
                _ => None,
            })
            .expect("Visible Controls present");
        let SettingValue::ToggleSet(chips) = &row.value else {
            panic!("Visible Controls is a ToggleSet");
        };
        let keys: Vec<&str> = chips.iter().map(|(_, key, _)| key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "general.mini_player_show_artwork",
                "general.mini_player_show_volume",
                "general.mini_player_show_modes",
            ]
        );
    }

    /// The Player Bar section opens with the bar's style, and the Metadata
    /// Strip row offers places only: the mini player is no place for a strip.
    #[test]
    fn the_mini_player_is_a_player_bar_style_not_a_strip_place() {
        use nokkvi_data::types::setting_value::SettingValue;
        let items = build_interface_items(&InterfaceSettingsData::default());
        let style = key_pos(&items, "general.player_bar_style").expect("the style row");
        let volume = key_pos(&items, "general.horizontal_volume").expect("the volume row");
        let over = key_pos(&items, "general.player_bar_over_cover").expect("Over the Cover");
        assert_eq!(style + 1, over, "the style opens the Player Bar section");
        assert_eq!(
            over + 1,
            volume,
            "where the bar lives, beside what it looks like"
        );
        let strip = items
            .iter()
            .find_map(|e| match e {
                SettingsEntry::Item(it) if it.key.as_ref() == "general.track_info_display" => {
                    Some(it)
                }
                _ => None,
            })
            .expect("the Metadata Strip row");
        let SettingValue::Enum { options, .. } = &strip.value else {
            panic!("the Metadata Strip row is a choice");
        };
        assert!(!options.contains(&"Mini Player"), "{options:?}");
        // A strip place and the mini player together: the mini rows show.
        let both = InterfaceSettingsData {
            track_info_display: TrackInfoDisplay::TopBar.as_label().into(),
            ..mini_data()
        };
        let items = build_interface_items(&both);
        assert!(key_pos(&items, "__toggle_mini_player_controls").is_some());
    }

    /// Over the Cover's style row shows only while it is on, right under its
    /// toggle; the Card Surface, Card Corners, Card Position and Rating Stars
    /// rows follow it only for the Card style, then Auto-Hide for both styles.
    /// Card Mode Keys shows with the card's rows, under Show Active Mode
    /// Buttons.
    #[test]
    fn the_over_the_cover_rows_show_under_its_toggle_while_it_is_on() {
        use nokkvi_data::types::player_settings::OverCoverStyle;
        const STYLE: &str = "general.player_bar_over_cover_style";
        const SURFACE: &str = "general.player_bar_card_surface";
        const CORNERS: &str = "general.player_bar_card_corners";
        const POSITION: &str = "general.player_bar_card_position";
        const STARS: &str = "general.player_bar_card_rating";
        const MODE_KEYS: &str = "general.player_bar_card_keys";
        const SHOW_ACTIVE: &str = "general.player_bar_show_active_modes";
        let under_show_active = |items: &[SettingsEntry]| {
            let above = key_pos(items, SHOW_ACTIVE).expect("Show Active Mode Buttons");
            key_pos(items, MODE_KEYS) == Some(above + 1)
        };
        const AUTO_HIDE: &str = "general.player_bar_over_cover_auto_hide";

        let off = build_interface_items(&InterfaceSettingsData::default());
        assert!(key_pos(&off, STARS).is_none(), "off: no stars row");
        assert!(key_pos(&off, MODE_KEYS).is_none(), "off: no mode keys row");
        assert!(key_pos(&off, STYLE).is_none(), "off: no style row");
        assert!(key_pos(&off, SURFACE).is_none(), "off: no surface row");
        assert!(key_pos(&off, CORNERS).is_none(), "off: no corners row");
        assert!(key_pos(&off, POSITION).is_none(), "off: no position row");
        assert!(key_pos(&off, AUTO_HIDE).is_none(), "off: no Auto-Hide row");

        let card = build_interface_items(&InterfaceSettingsData {
            player_bar_over_cover: true,
            player_bar_over_cover_style: OverCoverStyle::Card.as_label().into(),
            ..Default::default()
        });
        let over = key_pos(&card, "general.player_bar_over_cover").expect("Over the Cover");
        assert_eq!(key_pos(&card, STYLE), Some(over + 1));
        assert_eq!(key_pos(&card, SURFACE), Some(over + 2));
        assert_eq!(key_pos(&card, CORNERS), Some(over + 3));
        assert_eq!(key_pos(&card, POSITION), Some(over + 4));
        assert_eq!(key_pos(&card, STARS), Some(over + 5));
        assert_eq!(key_pos(&card, AUTO_HIDE), Some(over + 6));
        assert!(under_show_active(&card));
        assert_eq!(
            key_pos(&card, "general.horizontal_volume"),
            Some(over + 7),
            "the rest of the section follows"
        );

        let bar = build_interface_items(&InterfaceSettingsData {
            player_bar_over_cover: true,
            player_bar_over_cover_style: OverCoverStyle::Bar.as_label().into(),
            ..Default::default()
        });
        let over = key_pos(&bar, "general.player_bar_over_cover").expect("Over the Cover");
        assert_eq!(key_pos(&bar, STYLE), Some(over + 1));
        assert!(key_pos(&bar, SURFACE).is_none(), "Bar: no surface row");
        assert!(key_pos(&bar, CORNERS).is_none(), "Bar: no corners row");
        assert!(key_pos(&bar, POSITION).is_none(), "Bar: no position row");
        assert!(key_pos(&bar, STARS).is_none(), "Bar: no stars row");
        assert!(key_pos(&bar, MODE_KEYS).is_none(), "Bar: no mode keys row");
        assert_eq!(key_pos(&bar, AUTO_HIDE), Some(over + 2), "both styles hide");

        // A Now Playing Card pane has its surface, its corners, its stars and
        // its mode keys whatever Over the Cover says, so those rows are there
        // for it, and only those.
        let pane = build_interface_items(&InterfaceSettingsData {
            layout_holds_card: true,
            ..Default::default()
        });
        let over = key_pos(&pane, "general.player_bar_over_cover").expect("Over the Cover");
        assert_eq!(key_pos(&pane, SURFACE), Some(over + 1));
        assert_eq!(key_pos(&pane, CORNERS), Some(over + 2));
        assert_eq!(key_pos(&pane, STARS), Some(over + 3));
        assert!(under_show_active(&pane));
        for gone in [STYLE, POSITION, AUTO_HIDE] {
            assert!(key_pos(&pane, gone).is_none(), "{gone}");
        }
        let pane_and_bar = build_interface_items(&InterfaceSettingsData {
            player_bar_over_cover: true,
            player_bar_over_cover_style: OverCoverStyle::Bar.as_label().into(),
            layout_holds_card: true,
            ..Default::default()
        });
        let over = key_pos(&pane_and_bar, "general.player_bar_over_cover").expect("the toggle");
        assert_eq!(key_pos(&pane_and_bar, SURFACE), Some(over + 2));
        assert_eq!(key_pos(&pane_and_bar, CORNERS), Some(over + 3));
        assert_eq!(key_pos(&pane_and_bar, STARS), Some(over + 4));
        assert!(under_show_active(&pane_and_bar));
        assert!(
            key_pos(&pane_and_bar, POSITION).is_none(),
            "no card on a cover"
        );
    }

    /// The ToggleSet appears ONLY in MiniPlayer mode.
    #[test]
    fn visible_controls_toggleset_absent_outside_mini_player() {
        for mode in [
            TrackInfoDisplay::Off,
            TrackInfoDisplay::PlayerBar,
            TrackInfoDisplay::PlayerBarAbove,
            TrackInfoDisplay::TopBar,
        ] {
            let items = build_interface_items(&data_for(mode.as_label()));
            assert!(
                key_pos(&items, "__toggle_mini_player_controls").is_none(),
                "{mode:?}: no Visible Controls ToggleSet outside MiniPlayer",
            );
        }
    }

    /// One Strip needs the top bar and the Compact toolbar: its row follows
    /// Navigation Layout with both, and shows with nothing else.
    #[test]
    fn one_strip_shows_with_the_top_bar_and_the_compact_toolbar() {
        let rows = |nav: &'static str, toolbar: &'static str| {
            build_interface_items(&InterfaceSettingsData {
                nav_layout: nav.into(),
                toolbar_style: toolbar.into(),
                ..Default::default()
            })
        };
        let both = rows("Top", "Compact");
        let nav = key_pos(&both, "general.nav_layout").expect("the layout's row");
        assert_eq!(key_pos(&both, "general.nav_one_strip"), Some(nav + 1));
        assert_eq!(key_pos(&both, "general.nav_view_button"), Some(nav + 2));
        for (nav, toolbar) in [("Top", "Full"), ("Side", "Compact"), ("None", "Compact")] {
            let items = rows(nav, toolbar);
            assert_eq!(
                key_pos(&items, "general.nav_one_strip"),
                None,
                "{nav} {toolbar}"
            );
            assert_eq!(
                key_pos(&items, "general.nav_view_button"),
                None,
                "{nav} {toolbar}"
            );
        }
    }

    /// Single View Button is about One Strip's line: with One Strip off its
    /// row goes and One Strip's stays.
    #[test]
    fn the_single_view_button_shows_only_with_one_strip_on() {
        for (on, shows) in [(true, true), (false, false)] {
            let items = build_interface_items(&InterfaceSettingsData {
                nav_layout: "Top".into(),
                toolbar_style: "Compact".into(),
                nav_one_strip: on,
                nav_view_button: true,
                ..Default::default()
            });
            assert!(key_pos(&items, "general.nav_one_strip").is_some());
            assert_eq!(key_pos(&items, "general.nav_view_button").is_some(), shows);
        }
    }

    /// Auto-hide belongs to the Full toolbar: it follows the Toolbar Style row
    /// under Full, and under Compact neither it nor its refinements show.
    #[test]
    fn the_compact_toolbar_hides_the_autohide_rows() {
        let full = build_interface_items(&InterfaceSettingsData {
            toolbar_style: "Full".into(),
            ..Default::default()
        });
        let style = key_pos(&full, "general.toolbar_style").expect("style row present");
        assert_eq!(key_pos(&full, "general.autohide_toolbar"), Some(style + 1));

        let compact = build_interface_items(&InterfaceSettingsData {
            toolbar_style: "Compact".into(),
            autohide_toolbar: true,
            autohide_collapsed_appearance: "Hairline".into(),
            ..Default::default()
        });
        assert!(key_pos(&compact, "general.toolbar_style").is_some());
        for key in [
            "general.autohide_toolbar",
            "general.autohide_collapsed_appearance",
            "general.autohide_toolbar_height",
            "general.autohide_toolbar_grip",
        ] {
            assert!(
                key_pos(&compact, key).is_none(),
                "{key} shows under Compact"
            );
        }
    }

    /// Auto-hide sub-controls render beneath the toggle only while enabled, and
    /// the height + grip refinements appear only for the Hairline appearance.
    #[test]
    fn autohide_subcontrols_track_toggle_and_appearance() {
        // Disabled (default): no sub-controls at all.
        let off = build_interface_items(&InterfaceSettingsData::default());
        assert!(key_pos(&off, "general.autohide_collapsed_appearance").is_none());
        assert!(key_pos(&off, "general.autohide_toolbar_height").is_none());
        assert!(key_pos(&off, "general.autohide_toolbar_grip").is_none());

        // Hairline: appearance, then height, then grip directly after the toggle.
        // Auto-hide's rows show under the Full toolbar only.
        let hairline = build_interface_items(&InterfaceSettingsData {
            toolbar_style: "Full".into(),
            autohide_toolbar: true,
            autohide_collapsed_appearance: "Hairline".into(),
            ..Default::default()
        });
        let toggle = key_pos(&hairline, "general.autohide_toolbar").expect("toggle present");
        assert_eq!(
            key_pos(&hairline, "general.autohide_collapsed_appearance"),
            Some(toggle + 1),
            "appearance picker directly after the toggle"
        );
        assert_eq!(
            key_pos(&hairline, "general.autohide_toolbar_height"),
            Some(toggle + 2),
        );
        assert_eq!(
            key_pos(&hairline, "general.autohide_toolbar_grip"),
            Some(toggle + 3),
        );

        // Hidden / Count strip: appearance picker shows, but no height/grip.
        for mode in ["Hidden", "Count strip"] {
            let items = build_interface_items(&InterfaceSettingsData {
                toolbar_style: "Full".into(),
                autohide_toolbar: true,
                autohide_collapsed_appearance: mode.into(),
                ..Default::default()
            });
            assert!(
                key_pos(&items, "general.autohide_collapsed_appearance").is_some(),
                "{mode}: appearance picker present"
            );
            assert!(
                key_pos(&items, "general.autohide_toolbar_height").is_none(),
                "{mode}: no height refinement"
            );
            assert!(
                key_pos(&items, "general.autohide_toolbar_grip").is_none(),
                "{mode}: no grip refinement"
            );
        }
    }
}
