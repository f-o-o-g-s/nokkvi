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
//! The Player section shows ONE of its two Seekbar Style rows
//! (`general.mini_player_seekbar_style` in MiniPlayer mode,
//! `general.seekbar_style` otherwise). A MiniPlayer-only "Visible Controls"
//! ToggleSet (`__toggle_mini_player_controls` → the data-only
//! `general.mini_player_show_artwork` / `_show_volume` / `_show_modes`
//! settings) is hand-inserted beneath the mini Seekbar Style row only when
//! the Player Style is Mini Player. Over the Cover's macro rows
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
            ArtworkColumnMode, ArtworkStretchFit, NavLayout, OverCoverStyle, PlayerStyle,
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
    const LISTS: &str = "assets/icons/list.svg";
    const FONT: &str = "assets/icons/type.svg";
    const STRIP: &str = "assets/icons/radio-tower.svg";
    const ARTWORK_OVERLAYS: &str = "assets/icons/layout-grid.svg";
    const ARTWORK_COL: &str = "assets/icons/panel-right-open.svg";
    const THEATER: &str = "assets/icons/maximize-2.svg";

    let font_display = crate::theme::font_family_label(&data.font_family);

    // The tabs' order and the hidden items as the bars read them.
    let nav_tab_order = NavTabOrder::from_keys(&data.nav_tab_order);
    let nav_hidden = NavHidden::from_keys(&data.nav_hidden_items);

    let mut macro_rows = MacroRows::new(build_interface_tab_settings_items(data));
    // Reads `data` rather than the live player, so which rows show is
    // deterministic in tests.
    let style = PlayerStyle::from_label(data.player_style.as_ref());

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
        // --- Lists: what a view is, the three that size its rows, the rest ---
        SettingsEntry::Header {
            label: "Lists",
            icon: LISTS,
        },
        macro_rows.take("general.queue_layout"),
        // One badge per view, lit where it is a list.
        SettingItem::toggle_set(
            SettingMeta::new("__toggle_library_lists", "Show as a List", "Lists").with_subtitle(
                "On: the view scrolls freely · Off: slots, rows that fill the height, one at a time",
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
        macro_rows.take("general.slot_row_height"),
        macro_rows.take("general.list_row_height"),
        macro_rows.take("general.list_spacing"),
        macro_rows.take("general.slot_text_links"),
        macro_rows.take("general.scrollbar_visibility"),
        macro_rows.take("general.toolbar_style"),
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
        with_note(
            macro_rows.take("general.track_info_display"),
            (style != PlayerStyle::Bar).then_some(
                "The player names the song itself, so the Player Bar places add nothing.",
            ),
        ),
        SettingItem::toggle_set(
            SettingMeta::new("__toggle_strip_fields", "Visible Fields", "Metadata Strip")
                .with_subtitle(
                    "What the strip shows. Format Info is the Now Playing card's quality line too.",
                ),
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

    // The Player section goes in above Font & Icons.
    let at = items
        .iter()
        .position(|e| matches!(e, SettingsEntry::Header { label, .. } if *label == "Font & Icons"))
        .unwrap_or(items.len());
    items.splice(at..at, player_rows(data, style, &mut macro_rows));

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

/// `row` with `note` after its subtitle.
fn with_note(mut row: SettingsEntry, note: Option<&'static str>) -> SettingsEntry {
    if let (SettingsEntry::Item(item), Some(note)) = (&mut row, note) {
        item.subtitle = Some(match item.subtitle.take() {
            Some(subtitle) => format!("{}. {note}", subtitle.trim_end_matches('.')).into(),
            None => note.into(),
        });
    }
    row
}

/// The Player section: the style, then the rows of the player it is, then Over
/// the Cover and what comes up there. Only rows that change something now are
/// listed: the card has no mode buttons, a bar no surface. Every row is taken
/// and only some are kept (`MacroRows::finish`).
fn player_rows(
    data: &InterfaceSettingsData,
    style: PlayerStyle,
    macro_rows: &mut MacroRows,
) -> Vec<SettingsEntry> {
    const PLAYER: &str = "assets/icons/audio-waveform.svg";
    let card = style == PlayerStyle::Card;
    let mini = style == PlayerStyle::MiniPlayer;
    let over = data.player_bar_over_cover;
    // A card with a pane of its own stays there beside any cover of the panes.
    let card_pane = card && data.player_in_pane;
    // A bar that comes up over the cover as the card.
    let lifted_card = !card
        && over
        && OverCoverStyle::from_label(data.player_bar_over_cover_style.as_ref())
            == OverCoverStyle::Card;
    // The mode buttons a bar keeps in its overflow menu only.
    let menu_modes = MenuModes::from_keys(&data.player_bar_menu_modes);

    let card_rows = [
        "general.player_bar_card_surface",
        "general.player_bar_card_corners",
        "general.player_bar_card_rating",
        "general.player_bar_card_keys",
    ]
    .map(|key| macro_rows.take(key));
    // The mode buttons, one badge each, in the two groups the bar's overflow
    // menu lists them in.
    let volume_row = macro_rows.take("general.horizontal_volume");
    let mode_rows = [
        SettingItem::toggle_set(
            SettingMeta::new("__toggle_bar_modes_queue", "Queue Mode Buttons", "Player")
                .with_subtitle("Off moves a button into the bar's ⋮ menu."),
            mode_badges(KEBAB_GROUPS[0], menu_modes),
        ),
        SettingItem::toggle_set(
            SettingMeta::new("__toggle_bar_modes_audio", "Audio Mode Buttons", "Player")
                .with_subtitle("The same, for the sound and display modes."),
            mode_badges(KEBAB_GROUPS[1], menu_modes),
        ),
        macro_rows.take("general.player_bar_show_active_modes"),
    ];
    // One "Seekbar Style" row, editing the player that is on: the Mini Player
    // has a look of its own.
    let bar_seek = macro_rows.take("general.seekbar_style");
    let mini_seek = macro_rows.take("general.mini_player_seekbar_style");
    let mini_controls = SettingItem::toggle_set(
        SettingMeta::new(
            "__toggle_mini_player_controls",
            "Visible Controls",
            "Player",
        )
        .with_subtitle("What the Mini Player shows beside the song."),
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
    let mut over_row = macro_rows.take("general.player_bar_over_cover");
    if card_pane && let SettingsEntry::Item(item) = &mut over_row {
        item.subtitle =
            Some("On, the card leaves its pane only while the Queue fills the window.".into());
    }
    let over_style = macro_rows.take("general.player_bar_over_cover_style");
    let position = macro_rows.take("general.player_bar_card_position");
    let auto_hide = macro_rows.take("general.player_bar_over_cover_auto_hide");

    let mut rows = vec![
        SettingsEntry::Header {
            label: "Player",
            icon: PLAYER,
        },
        with_note(
            macro_rows.take("general.player_bar_style"),
            data.player_in_pane
                .then_some("This layout has the player in a pane: picking changes it there."),
        ),
    ];
    let mut card_rows = Some(card_rows);
    if card {
        rows.extend(card_rows.take().into_iter().flatten());
    } else {
        // What the Mini Player leaves out has no rows below it.
        rows.extend(mini.then_some(mini_controls));
        rows.extend((!mini || data.mini_player_show_volume).then_some(volume_row));
        if !mini || data.mini_player_show_modes {
            rows.extend(mode_rows);
        }
    }
    rows.push(if mini { mini_seek } else { bar_seek });
    rows.push(over_row);
    // Also for a card with a pane of its own: over the Queue that fills the
    // window it is up on the cover, at that place.
    if over {
        rows.extend((!card).then_some(over_style));
        if lifted_card {
            rows.extend(card_rows.take().into_iter().flatten());
        }
        rows.extend((card || lifted_card).then_some(position));
        rows.push(auto_hide);
    }
    rows
}

#[cfg(test)]
mod tests {
    use nokkvi_data::types::player_settings::{OverCoverStyle, PlayerStyle, TrackInfoDisplay};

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
            player_style: PlayerStyle::MiniPlayer.as_label().into(),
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

    /// The Metadata Strip row offers places only: the mini player is no place
    /// for a strip.
    #[test]
    fn the_mini_player_is_a_player_style_not_a_strip_place() {
        use nokkvi_data::types::setting_value::SettingValue;
        let items = build_interface_items(&InterfaceSettingsData::default());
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

    const STYLE: &str = "general.player_bar_style";
    const OVER: &str = "general.player_bar_over_cover";
    const OVER_STYLE: &str = "general.player_bar_over_cover_style";
    const POSITION: &str = "general.player_bar_card_position";
    const AUTO_HIDE: &str = "general.player_bar_over_cover_auto_hide";
    const SEEK: &str = "general.seekbar_style";
    const CARD: [&str; 4] = [
        "general.player_bar_card_surface",
        "general.player_bar_card_corners",
        "general.player_bar_card_rating",
        "general.player_bar_card_keys",
    ];
    const BAR: [&str; 4] = [
        "general.horizontal_volume",
        "__toggle_bar_modes_queue",
        "__toggle_bar_modes_audio",
        "general.player_bar_show_active_modes",
    ];

    /// The Player section's rows for a player of `style`, in a pane of its own
    /// or not, with Over the Cover (`over`) off or on in a style.
    fn player_section(
        style: PlayerStyle,
        in_pane: bool,
        over: Option<OverCoverStyle>,
    ) -> Vec<crate::views::settings::items::SettingItem> {
        let items = build_interface_items(&InterfaceSettingsData {
            player_style: style.as_label().into(),
            player_in_pane: in_pane,
            player_bar_over_cover: over.is_some(),
            player_bar_over_cover_style: over.unwrap_or_default().as_label().into(),
            ..Default::default()
        });
        items
            .into_iter()
            .skip_while(|e| {
                !matches!(
                    e,
                    SettingsEntry::Header {
                        label: "Player",
                        ..
                    }
                )
            })
            .skip(1)
            .map_while(|e| match e {
                SettingsEntry::Item(item) => Some(item),
                SettingsEntry::Header { .. } => None,
            })
            .collect()
    }

    fn keys_of(items: &[crate::views::settings::items::SettingItem]) -> Vec<&str> {
        items.iter().map(|item| item.key.as_ref()).collect()
    }

    /// The Player section lists the rows of the player it is, and none that
    /// would change nothing.
    #[test]
    fn the_player_section_follows_the_player() {
        use PlayerStyle::{Bar, Card, MiniPlayer};
        let rows = |style, pane, over| {
            keys_of(&player_section(style, pane, over))
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        fn joined(parts: &[&[&'static str]]) -> Vec<&'static str> {
            parts.concat()
        }
        assert_eq!(
            rows(Card, false, None),
            joined(&[&[STYLE], &CARD, &[SEEK, OVER]])
        );
        assert_eq!(
            rows(Bar, false, None),
            joined(&[&[STYLE], &BAR, &[SEEK, OVER]])
        );
        let controls = "__toggle_mini_player_controls";
        let mini_seek = "general.mini_player_seekbar_style";
        assert_eq!(
            rows(MiniPlayer, false, None),
            joined(&[&[STYLE, controls], &BAR, &[mini_seek, OVER]])
        );
        // Over the Cover: the card comes up as the card, whatever style is
        // stored for a bar.
        for stored in [OverCoverStyle::Card, OverCoverStyle::Bar] {
            assert_eq!(
                rows(Card, false, Some(stored)),
                joined(&[&[STYLE], &CARD, &[SEEK, OVER, POSITION, AUTO_HIDE]])
            );
        }
        // A bar that comes up as the card has the card's rows for it.
        assert_eq!(
            rows(Bar, false, Some(OverCoverStyle::Card)),
            joined(&[
                &[STYLE],
                &BAR,
                &[SEEK, OVER, OVER_STYLE],
                &CARD,
                &[POSITION, AUTO_HIDE]
            ])
        );
        assert_eq!(
            rows(Bar, false, Some(OverCoverStyle::Bar)),
            joined(&[&[STYLE], &BAR, &[SEEK, OVER, OVER_STYLE, AUTO_HIDE]])
        );
        // A card with a pane of its own leaves it where the Queue fills the
        // window, and both act there.
        assert_eq!(
            rows(Card, true, Some(OverCoverStyle::Bar)),
            joined(&[&[STYLE], &CARD, &[SEEK, OVER, POSITION, AUTO_HIDE]])
        );
    }

    /// What the rows say while a pane holds the player.
    #[test]
    fn the_player_rows_say_what_a_pane_changes() {
        let said = |style, pane, key: &str| {
            player_section(style, pane, None)
                .into_iter()
                .find(|item| item.key == key)
                .and_then(|item| item.subtitle)
                .unwrap_or_default()
                .into_owned()
        };
        let card = PlayerStyle::Card;
        assert_eq!(
            said(card, false, STYLE),
            "How the player looks, in every view."
        );
        assert_eq!(
            said(card, true, STYLE),
            "How the player looks, in every view. This layout has the player in a pane: \
             picking changes it there."
        );
        assert_eq!(
            said(card, true, OVER),
            "On, the card leaves its pane only while the Queue fills the window."
        );
        assert_ne!(said(card, false, OVER), said(card, true, OVER));
        assert_eq!(
            said(PlayerStyle::Bar, false, OVER),
            said(PlayerStyle::Bar, true, OVER),
            "a bar leaves its pane for the cover"
        );
    }

    /// The Metadata Strip's two Player Bar places show nothing under a player
    /// that names the song, and the row says so only then.
    #[test]
    fn the_strip_row_says_when_the_player_names_the_song() {
        for (style, noted) in [
            (PlayerStyle::Card, true),
            (PlayerStyle::Bar, false),
            (PlayerStyle::MiniPlayer, true),
        ] {
            let items = build_interface_items(&InterfaceSettingsData {
                player_style: style.as_label().into(),
                ..Default::default()
            });
            let at = key_pos(&items, "general.track_info_display").expect("the strip row");
            let SettingsEntry::Item(row) = &items[at] else {
                panic!("a row")
            };
            let says = row.subtitle.as_deref().unwrap_or_default();
            assert_eq!(says.contains("names the song itself"), noted, "{style:?}");
        }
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
