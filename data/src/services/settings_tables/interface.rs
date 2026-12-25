//! Interface-tab settings table.
//!
//! Layout / Views / Strip / Artwork Column knobs and the four ToggleSet sub-keys
//! (`strip_show_*`, `*_artwork_overlay`) live here. Theme-atomic re-sync after
//! a setter runs is handled by `PlayerSettingsLoaded` in the UI crate, so this
//! table only persists the values via `SettingsManager`.
//!
//! `font_family` is intentionally absent — it routes through `SettingsAction::WriteFontFamily`,
//! not `handle_settings_general`. The pixel-drag-driven `artwork_column_width_pct`
//! the drag-driven `nav_tab_order` and the badge-driven `nav_hidden_items` are
//! also absent: each has a setter but no UI dispatch arm.

use crate::{
    define_settings,
    types::{
        player_settings::{
            ARTWORK_AUTO_MAX_PCT_MAX, ARTWORK_AUTO_MAX_PCT_MIN, ARTWORK_VERTICAL_HEIGHT_PCT_MAX,
            ARTWORK_VERTICAL_HEIGHT_PCT_MIN, AUTOHIDE_TOOLBAR_HEIGHT_MAX,
            AUTOHIDE_TOOLBAR_HEIGHT_MIN, ArtworkColumnMode, ArtworkCover, ArtworkStretchFit,
            CollapsedAppearance, CoverCardCorners, CoverCardKeys, CoverCardPosition,
            CoverCardSurface, CoverPaneFit, IconSet, ListRowHeight, ListSpacing, NavDisplayMode,
            NavLayout, OverCoverStyle, PlayerBarStyle, QueueLayout, ScrollbarVisibility,
            SeekbarStyle, SlotRowHeight, StripClickAction, StripSeparator, TheaterControls,
            ToolbarStyle, TrackInfoDisplay, UI_SCALE_MAX, UI_SCALE_MIN, UI_SCALE_SLIDER_STEP,
        },
        setting_def::Tab,
        settings_data::InterfaceSettingsData,
    },
};

/// The two Seekbar Style rows (normal bar, mini player) share their choices
/// (`SeekbarStyle::LABELS`) and copy, so the row reads the same whichever bar
/// it is editing.
const SEEKBAR_STYLE_SUBTITLE: &str = "Classic: a track with a drag handle · Line: a thin track \
     that shows its handle under the cursor · Capsule: a solid block with the times inside · \
     Cells: a row of blocks · Waveform: the song's shape, worked out once per song";

define_settings! {
    tab: Tab::Interface,
    data_type: InterfaceSettingsData,
    mgr_type: crate::services::settings::SettingsManager,
    items_fn: build_interface_tab_settings_items,
    settings_const: TAB_INTERFACE_SETTINGS,
    contains_fn: tab_interface_contains,
    dispatch_fn: dispatch_interface_tab_setting,
    apply_fn: apply_toml_interface_tab,
    dump_fn: dump_interface_tab_player_settings,
    write_fn: write_interface_tab_toml,
    shipped: crate::types::settings_data::InterfaceSettingsData::from_live(
        &crate::services::settings_tables::shipped_live_settings(),
    ),
    settings: [
        // --- Layout ---
        NavLayoutSetting {
            key: "general.nav_layout",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_nav_layout(NavLayout::from_label(&v)),
            toml_apply: |ts, p| p.nav_layout = ts.nav_layout,
            read: |src, out| out.nav_layout = src.nav_layout,
            write: |ps, ts| ts.nav_layout = ps.nav_layout,
            ui_meta: {
                label: "Navigation Layout",
                category: "Layout",
                subtitle: Some(
                    "Top bar tabs, vertical sidebar, or no navigation chrome. A Navigation pane in the layout takes the bar's place",
                ),
                options: NavLayout::LABELS,
                read_field: |d| d.nav_layout.as_ref(),
            },
        },
        NavOneStrip {
            key: "general.nav_one_strip",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_nav_one_strip(v),
            toml_apply: |ts, p| p.nav_one_strip = ts.nav_one_strip,
            read: |src, out| out.nav_one_strip = src.nav_one_strip,
            write: |ps, ts| ts.nav_one_strip = ps.nav_one_strip,
            ui_meta: {
                label: "One Strip",
                category: "Navigation",
                subtitle: Some(
                    "On: the tabs and the toolbar of the list under them share one line, and \
                     the list gets the room. Two strips stay where no list is right under the \
                     tabs: lists side by side, song info in the top bar, artwork above the \
                     list. Off: always two strips.",
                ),
                read_field: |d| d.nav_one_strip,
            },
        },
        NavViewButton {
            key: "general.nav_view_button",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_nav_view_button(v),
            toml_apply: |ts, p| p.nav_view_button = ts.nav_view_button,
            read: |src, out| out.nav_view_button = src.nav_view_button,
            write: |ps, ts| ts.nav_view_button = ps.nav_view_button,
            ui_meta: {
                label: "Single View Button",
                category: "Navigation",
                subtitle: Some(
                    "On: One Strip shows one button with the current view's name in place of the \
                     tabs. Click it for a menu of the views, Harbour included; more of the \
                     toolbar's buttons fit beside it. Off: a tab for every view.",
                ),
                read_field: |d| d.nav_view_button,
            },
        },
        NavDisplayModeSetting {
            key: "general.nav_display_mode",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_nav_display_mode(NavDisplayMode::from_label(&v)),
            toml_apply: |ts, p| p.nav_display_mode = ts.nav_display_mode,
            read: |src, out| out.nav_display_mode = src.nav_display_mode,
            write: |ps, ts| ts.nav_display_mode = ps.nav_display_mode,
            ui_meta: {
                label: "Nav Display",
                category: "Layout",
                subtitle: Some("Show text, icons, or both in navigation tabs"),
                options: NavDisplayMode::LABELS,
                read_field: |d| d.nav_display_mode.as_ref(),
            },
        },
        NumberKeysFollowTabOrder {
            key: "general.number_keys_follow_tab_order",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_number_keys_follow_tab_order(v),
            toml_apply: |ts, p| p.number_keys_follow_tab_order = ts.number_keys_follow_tab_order,
            read: |src, out| out.number_keys_follow_tab_order = src.number_keys_follow_tab_order,
            write: |ps, ts| ts.number_keys_follow_tab_order = ps.number_keys_follow_tab_order,
            ui_meta: {
                label: "Number Keys Follow Tab Order",
                category: "Layout",
                subtitle: Some(
                    "On: 1 to 7 open the first to seventh tab, wherever you dragged them; \
                     Harbour is not counted. Off: each number keeps its view. A number bound to \
                     anything but a tab keeps it.",
                ),
                read_field: |d| d.number_keys_follow_tab_order,
            },
        },
        PlayerBarShowActiveModes {
            key: "general.player_bar_show_active_modes",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_player_bar_show_active_modes(v),
            toml_apply: |ts, p| p.player_bar_show_active_modes = ts.player_bar_show_active_modes,
            read: |src, out| out.player_bar_show_active_modes = src.player_bar_show_active_modes,
            write: |ps, ts| ts.player_bar_show_active_modes = ps.player_bar_show_active_modes,
            ui_meta: {
                label: "Show Active Mode Buttons",
                category: "Player Bar",
                subtitle: Some(
                    "On: a mode button turned off in the two rows above comes back to the \
                     player bar while its mode is on, and leaves again when the mode is \
                     turned off. Off: it stays in the overflow menu, whose button shows a dot \
                     while a mode in it is on. The Now Playing card has Card Mode Keys \
                     instead.",
                ),
                read_field: |d| d.player_bar_show_active_modes,
            },
        },
        PlayerBarCardKeys {
            key: "general.player_bar_card_keys",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_player_bar_card_keys(CoverCardKeys::from_label(&v)),
            toml_apply: |ts, p| p.player_bar_card_keys = ts.player_bar_card_keys,
            read: |src, out| out.player_bar_card_keys = src.player_bar_card_keys,
            write: |ps, ts| ts.player_bar_card_keys = ps.player_bar_card_keys,
            ui_meta: {
                label: "Card Mode Keys",
                category: "Player Bar",
                subtitle: Some(
                    "Which modes have a small key on the Now Playing card (Shuffle and Repeat \
                     have buttons of their own there). All: every one, lit while the mode is \
                     on. Only Active: just the modes that are on. None: no keys. With Only \
                     Active or None, the card's three dots list them all.",
                ),
                options: CoverCardKeys::LABELS,
                read_field: |d| d.player_bar_card_keys.as_ref(),
            },
        },
        LockPaneSizes {
            key: "general.lock_pane_sizes",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_lock_pane_sizes(v),
            toml_apply: |ts, p| p.lock_pane_sizes = ts.lock_pane_sizes,
            read: |src, out| out.lock_pane_sizes = src.lock_pane_sizes,
            write: |ps, ts| ts.lock_pane_sizes = ps.lock_pane_sizes,
            ui_meta: {
                label: "Lock Pane Sizes",
                category: "Layout",
                subtitle: Some(
                    "On: the gaps between panes resize them only while the layout editor is \
                     open. Off: drag a gap at any time.",
                ),
                read_field: |d| d.lock_pane_sizes,
            },
        },
        NavMenuAtEnd {
            key: "general.nav_menu_at_end",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_nav_menu_at_end(v),
            toml_apply: |ts, p| p.nav_menu_at_end = ts.nav_menu_at_end,
            read: |src, out| out.nav_menu_at_end = src.nav_menu_at_end,
            write: |ps, ts| ts.nav_menu_at_end = ps.nav_menu_at_end,
            ui_meta: {
                label: "App Menu Button at End",
                category: "Navigation",
                subtitle: Some(
                    "On: the app menu button (the longship) sits at the right end of the top \
                     bar, or the bottom of the sidebar. Off: at the left end, or the top.",
                ),
                read_field: |d| d.nav_menu_at_end,
            },
        },
        TrackInfoDisplaySetting {
            key: "general.track_info_display",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_track_info_display(TrackInfoDisplay::from_label(&v)),
            toml_apply: |ts, p| p.track_info_display = ts.track_info_display,
            read: |src, out| out.track_info_display = src.track_info_display,
            write: |ps, ts| ts.track_info_display = ps.track_info_display,
            ui_meta: {
                label: "Metadata Strip",
                category: "Layout",
                subtitle: Some("Where to show the now-playing metadata strip"),
                options: TrackInfoDisplay::PLACEMENT_LABELS,
                read_field: |d| d.track_info_display.as_ref(),
            },
        },
        SlotRowHeightSetting {
            key: "general.slot_row_height",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_slot_row_height(SlotRowHeight::from_label(&v)),
            toml_apply: |ts, p| p.slot_row_height = ts.slot_row_height,
            read: |src, out| out.slot_row_height = src.slot_row_height,
            write: |ps, ts| ts.slot_row_height = ps.slot_row_height,
            ui_meta: {
                label: "Row Density",
                category: "Layout",
                subtitle: Some(
                    "Row height and letter size in every list · \
                     Compact: small rows, more of them · \
                     Spacious: tall rows, large covers and letters",
                ),
                options: SlotRowHeight::LABELS,
                read_field: |d| d.slot_row_height.as_ref(),
            },
        },
        HorizontalVolume {
            key: "general.horizontal_volume",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_horizontal_volume(v),
            toml_apply: |ts, p| p.horizontal_volume = ts.horizontal_volume,
            read: |src, out| out.horizontal_volume = src.horizontal_volume,
            write: |ps, ts| ts.horizontal_volume = ps.horizontal_volume,
            ui_meta: {
                label: "Horizontal Volume Controls",
                category: "Layout",
                subtitle: Some("Stack volume sliders horizontally in the player bar"),
                read_field: |d| d.horizontal_volume,
            },
        },
        ToolbarStyleSetting {
            key: "general.toolbar_style",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_toolbar_style(ToolbarStyle::from_label(&v)),
            toml_apply: |ts, p| p.toolbar_style = ts.toolbar_style,
            read: |src, out| out.toolbar_style = src.toolbar_style,
            write: |ps, ts| ts.toolbar_style = ps.toolbar_style,
            ui_meta: {
                label: "Toolbar Style",
                category: "Slot List",
                subtitle: Some(
                    "Full is the tall sort and search bar. Compact is a one-line strip with the same controls that never changes height, so the rows under it never move.",
                ),
                options: ToolbarStyle::LABELS,
                read_field: |d| d.toolbar_style.as_ref(),
            },
        },
        AutohideToolbar {
            key: "general.autohide_toolbar",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_autohide_toolbar(v),
            toml_apply: |ts, p| p.autohide_toolbar = ts.autohide_toolbar,
            read: |src, out| out.autohide_toolbar = src.autohide_toolbar,
            write: |ps, ts| ts.autohide_toolbar = ps.autohide_toolbar,
            ui_meta: {
                label: "Auto-hide Toolbar",
                category: "Slot List",
                subtitle: Some(
                    "Collapse the sort & search bar to a thin line until you hover it or use a sort/search shortcut",
                ),
                read_field: |d| d.autohide_toolbar,
            },
        },
        AutohideToolbarHeight {
            key: "general.autohide_toolbar_height",
            value_type: Int,
            setter: |mgr, v: i64| mgr.set_autohide_toolbar_height(v as u32),
            toml_apply: |ts, p| p.autohide_toolbar_height = ts.autohide_toolbar_height,
            read: |src, out| out.autohide_toolbar_height = src.autohide_toolbar_height,
            write: |ps, ts| ts.autohide_toolbar_height = ps.autohide_toolbar_height,
            ui_meta: {
                label: "Toolbar Hidden Height",
                category: "Slot List",
                subtitle: Some("Height of the collapsed toolbar's hover strip"),
                min: i64::from(AUTOHIDE_TOOLBAR_HEIGHT_MIN),
                max: i64::from(AUTOHIDE_TOOLBAR_HEIGHT_MAX),
                step: 1_i64,
                unit: "px",
                read_field: |d| d.autohide_toolbar_height,
            },
        },
        AutohideToolbarGrip {
            key: "general.autohide_toolbar_grip",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_autohide_toolbar_grip(v),
            toml_apply: |ts, p| p.autohide_toolbar_grip = ts.autohide_toolbar_grip,
            read: |src, out| out.autohide_toolbar_grip = src.autohide_toolbar_grip,
            write: |ps, ts| ts.autohide_toolbar_grip = ps.autohide_toolbar_grip,
            ui_meta: {
                label: "Toolbar Grip Indicator",
                category: "Slot List",
                subtitle: Some(
                    "Show a centered accent bar on the collapsed toolbar as a hover hint",
                ),
                read_field: |d| d.autohide_toolbar_grip,
            },
        },
        AutohideCollapsedAppearance {
            key: "general.autohide_collapsed_appearance",
            value_type: Enum,
            setter: |mgr, v: String| {
                mgr.set_autohide_collapsed_appearance(CollapsedAppearance::from_label(&v))
            },
            toml_apply: |ts, p| p.autohide_collapsed_appearance = ts.autohide_collapsed_appearance,
            read: |src, out| out.autohide_collapsed_appearance = src.autohide_collapsed_appearance,
            write: |ps, ts| ts.autohide_collapsed_appearance = ps.autohide_collapsed_appearance,
            ui_meta: {
                label: "Collapsed Appearance",
                category: "Slot List",
                subtitle: Some("What stays on screen while the bar is hidden"),
                options: CollapsedAppearance::LABELS,
                read_field: |d| d.autohide_collapsed_appearance.as_ref(),
            },
        },
        ScrollbarVisibilitySetting {
            key: "general.scrollbar_visibility",
            value_type: Enum,
            setter: |mgr, v: String| {
                mgr.set_scrollbar_visibility(ScrollbarVisibility::from_label(&v))
            },
            toml_apply: |ts, p| p.scrollbar_visibility = ts.scrollbar_visibility,
            read: |src, out| out.scrollbar_visibility = src.scrollbar_visibility,
            write: |ps, ts| ts.scrollbar_visibility = ps.scrollbar_visibility,
            ui_meta: {
                label: "Scrollbar",
                category: "Slot List",
                subtitle: Some(
                    "On hover: the handle fades in only while you scroll · \
                     Always: a permanent track keeps a column reserved on the right · \
                     Hidden: no scrollbar at all",
                ),
                options: ScrollbarVisibility::LABELS,
                read_field: |d| d.scrollbar_visibility.as_ref(),
            },
        },
        QueueLayoutSetting {
            key: "general.queue_layout",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_queue_layout(QueueLayout::from_label(&v)),
            toml_apply: |ts, p| p.queue_layout = ts.queue_layout,
            read: |src, out| out.queue_layout = src.queue_layout,
            write: |ps, ts| ts.queue_layout = ps.queue_layout,
            ui_meta: {
                label: "Queue Layout",
                category: "Slot List",
                subtitle: Some(
                    "Slots: rows that fill the height, one step at a time · \
                     List: rows at your List Row Height that scroll freely · \
                     Albums: the list, with each album's songs under a header",
                ),
                options: QueueLayout::LABELS,
                read_field: |d| d.queue_layout.as_ref(),
            },
        },
        ListRowHeightSetting {
            key: "general.list_row_height",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_list_row_height(ListRowHeight::from_label(&v)),
            toml_apply: |ts, p| p.list_row_height = ts.list_row_height,
            read: |src, out| out.list_row_height = src.list_row_height,
            write: |ps, ts| ts.list_row_height = ps.list_row_height,
            ui_meta: {
                label: "List Row Height",
                category: "Slot List",
                subtitle: Some(
                    "One Line: short rows, the artist beside the title · \
                     Two Lines: tall rows, the artist under it",
                ),
                options: ListRowHeight::LABELS,
                read_field: |d| d.list_row_height.as_ref(),
            },
        },
        ListSpacingSetting {
            key: "general.list_spacing",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_list_spacing(ListSpacing::from_label(&v)),
            toml_apply: |ts, p| p.list_spacing = ts.list_spacing,
            read: |src, out| out.list_spacing = src.list_spacing,
            write: |ps, ts| ts.list_spacing = ps.list_spacing,
            ui_meta: {
                label: "List Spacing",
                category: "Slot List",
                subtitle: Some(
                    "Every list, the Queue's too · the letters stay · \
                     Tight: the most rows · Roomy: larger covers and more room",
                ),
                options: ListSpacing::LABELS,
                read_field: |d| d.list_spacing.as_ref(),
            },
        },
        IconSetSetting {
            key: "general.icon_set",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_icon_set(IconSet::from_label(&v)),
            toml_apply: |ts, p| p.icon_set = ts.icon_set,
            read: |src, out| out.icon_set = src.icon_set,
            write: |ps, ts| ts.icon_set = ps.icon_set,
            ui_meta: {
                label: "Icon Set",
                category: "Appearance",
                subtitle: Some(
                    "Phosphor: the default solid glyphs (a nod to Claude) · \
                     Lucide: the original thin-outline alternate",
                ),
                options: IconSet::LABELS,
                read_field: |d| d.icon_set.as_ref(),
            },
        },
        MiniPlayerShowVolume {
            key: "general.mini_player_show_volume",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_mini_player_show_volume(v),
            toml_apply: |ts, p| p.mini_player_show_volume = ts.mini_player_show_volume,
            read: |src, out| out.mini_player_show_volume = src.mini_player_show_volume,
            write: |ps, ts| ts.mini_player_show_volume = ps.mini_player_show_volume,
        },
        MiniPlayerShowModes {
            key: "general.mini_player_show_modes",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_mini_player_show_modes(v),
            toml_apply: |ts, p| p.mini_player_show_modes = ts.mini_player_show_modes,
            read: |src, out| out.mini_player_show_modes = src.mini_player_show_modes,
            write: |ps, ts| ts.mini_player_show_modes = ps.mini_player_show_modes,
        },
        MiniPlayerShowArtwork {
            key: "general.mini_player_show_artwork",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_mini_player_show_artwork(v),
            toml_apply: |ts, p| p.mini_player_show_artwork = ts.mini_player_show_artwork,
            read: |src, out| out.mini_player_show_artwork = src.mini_player_show_artwork,
            write: |ps, ts| ts.mini_player_show_artwork = ps.mini_player_show_artwork,
        },
        // The Player Bar section shows ONE "Seekbar Style" row: this one in
        // every strip mode except MiniPlayer, the mini player's below it there.
        PlayerBarStyleSetting {
            key: "general.player_bar_style",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_player_bar_style(PlayerBarStyle::from_label(&v)),
            toml_apply: |ts, p| p.player_bar_style = ts.player_bar_style,
            read: |src, out| out.player_bar_style = src.player_bar_style,
            write: |ps, ts| ts.player_bar_style = ps.player_bar_style,
            ui_meta: {
                label: "Player Bar Style",
                category: "Player Bar",
                subtitle: Some(
                    "Standard: the transport, the seek bar, the mode buttons and the volume in \
                     one row. Mini Player: a cover with the title, artist and album beside the \
                     transport, and the seek bar across the top. The mini player names the \
                     song itself, so a Metadata Strip set to the player bar is not shown with \
                     it.",
                ),
                options: PlayerBarStyle::LABELS,
                read_field: |d| d.player_bar_style.as_ref(),
            },
        },
        PlayerBarOverCover {
            key: "general.player_bar_over_cover",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_player_bar_over_cover(v),
            toml_apply: |ts, p| p.player_bar_over_cover = ts.player_bar_over_cover,
            read: |src, out| out.player_bar_over_cover = src.player_bar_over_cover,
            write: |ps, ts| ts.player_bar_over_cover = ps.player_bar_over_cover,
            ui_meta: {
                label: "Over the Cover",
                category: "Player Bar",
                subtitle: Some(
                    "On: while the Queue's cover or a Now Playing, Browsing Art, Visualizer or \
                     Lyrics pane is on screen, the player bar leaves the bottom edge, and the Now \
                     Playing card (or the bar itself, by its style) comes up over that cover when \
                     you point at it or press a playback key, then goes away. Off: the bar stays \
                     docked where the layout puts it.",
                ),
                read_field: |d| d.player_bar_over_cover,
            },
        },
        PlayerBarOverCoverStyle {
            key: "general.player_bar_over_cover_style",
            value_type: Enum,
            setter: |mgr, v: String| {
                mgr.set_player_bar_over_cover_style(OverCoverStyle::from_label(&v))
            },
            toml_apply: |ts, p| p.player_bar_over_cover_style = ts.player_bar_over_cover_style,
            read: |src, out| out.player_bar_over_cover_style = src.player_bar_over_cover_style,
            write: |ps, ts| ts.player_bar_over_cover_style = ps.player_bar_over_cover_style,
            ui_meta: {
                label: "Over the Cover Style",
                category: "Player Bar",
                subtitle: Some(
                    "Card: a panel inset over the cover with the song, the seek bar, the \
                     transport and the volume. Bar: the player bar itself, across the bottom \
                     of the cover.",
                ),
                options: OverCoverStyle::LABELS,
                read_field: |d| d.player_bar_over_cover_style.as_ref(),
            },
        },
        PlayerBarCardSurface {
            key: "general.player_bar_card_surface",
            value_type: Enum,
            setter: |mgr, v: String| {
                mgr.set_player_bar_card_surface(CoverCardSurface::from_label(&v))
            },
            toml_apply: |ts, p| p.player_bar_card_surface = ts.player_bar_card_surface,
            read: |src, out| out.player_bar_card_surface = src.player_bar_card_surface,
            write: |ps, ts| ts.player_bar_card_surface = ps.player_bar_card_surface,
            ui_meta: {
                label: "Card Surface",
                category: "Player Bar",
                subtitle: Some(
                    "Tinted: the cover's main colour, darkened under light text or lightened \
                     under dark. Frosted: the whole cover, blurred. Theme: the theme's own \
                     raised surface. Where there is room, a small sharp copy of the cover \
                     sits beside the controls on all three.",
                ),
                options: CoverCardSurface::LABELS,
                read_field: |d| d.player_bar_card_surface.as_ref(),
            },
        },
        PlayerBarCardCorners {
            key: "general.player_bar_card_corners",
            value_type: Enum,
            setter: |mgr, v: String| {
                mgr.set_player_bar_card_corners(CoverCardCorners::from_label(&v))
            },
            toml_apply: |ts, p| p.player_bar_card_corners = ts.player_bar_card_corners,
            read: |src, out| out.player_bar_card_corners = src.player_bar_card_corners,
            write: |ps, ts| ts.player_bar_card_corners = ps.player_bar_card_corners,
            ui_meta: {
                label: "Card Corners",
                category: "Player Bar",
                subtitle: Some(
                    "Match App: round only while Rounded Corners is On. Square or Round: the \
                     card and its small cover stay that way whatever the rest of the app does. \
                     The card's buttons and sliders follow Rounded Corners either way.",
                ),
                options: CoverCardCorners::LABELS,
                read_field: |d| d.player_bar_card_corners.as_ref(),
            },
        },
        PlayerBarCardPosition {
            key: "general.player_bar_card_position",
            value_type: Enum,
            setter: |mgr, v: String| {
                mgr.set_player_bar_card_position(CoverCardPosition::from_label(&v))
            },
            toml_apply: |ts, p| p.player_bar_card_position = ts.player_bar_card_position,
            read: |src, out| out.player_bar_card_position = src.player_bar_card_position,
            write: |ps, ts| ts.player_bar_card_position = ps.player_bar_card_position,
            ui_meta: {
                label: "Card Position",
                category: "Player Bar",
                subtitle: Some(
                    "Top: along the cover's top edge. Middle: across its middle. Bottom: along \
                     its bottom edge, or its top edge over a Browsing Art pane following a \
                     library view, whose details sit at the bottom. Where no cover has room \
                     for it, the card comes up from the window's bottom edge instead.",
                ),
                options: CoverCardPosition::LABELS,
                read_field: |d| d.player_bar_card_position.as_ref(),
            },
        },
        PlayerBarCardRating {
            key: "general.player_bar_card_rating",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_player_bar_card_rating(v),
            toml_apply: |ts, p| p.player_bar_card_rating = ts.player_bar_card_rating,
            read: |src, out| out.player_bar_card_rating = src.player_bar_card_rating,
            write: |ps, ts| ts.player_bar_card_rating = ps.player_bar_card_rating,
            ui_meta: {
                label: "Rating Stars",
                category: "Player Bar",
                subtitle: Some(
                    "On: five stars for the playing song beside the card's heart. Click one to \
                     rate it, or the last filled one to take a star off. A card too narrow for \
                     them leaves them out.",
                ),
                read_field: |d| d.player_bar_card_rating,
            },
        },
        PlayerBarOverCoverAutoHide {
            key: "general.player_bar_over_cover_auto_hide",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_player_bar_over_cover_auto_hide(v),
            toml_apply: |ts, p| p.player_bar_over_cover_auto_hide = ts.player_bar_over_cover_auto_hide,
            read: |src, out| out.player_bar_over_cover_auto_hide = src.player_bar_over_cover_auto_hide,
            write: |ps, ts| ts.player_bar_over_cover_auto_hide = ps.player_bar_over_cover_auto_hide,
            ui_meta: {
                label: "Auto-Hide",
                category: "Player Bar",
                subtitle: Some(
                    "On: the card (or the bar) slides away once the pointer rests or leaves the \
                     cover, and comes back when you point at it or press a playback key. Off: \
                     it stays up over the cover, even while the window is in the background.",
                ),
                read_field: |d| d.player_bar_over_cover_auto_hide,
            },
        },
        SeekbarStyleSetting {
            key: "general.seekbar_style",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_seekbar_style(SeekbarStyle::from_label(&v)),
            toml_apply: |ts, p| p.seekbar_style = ts.seekbar_style,
            read: |src, out| out.seekbar_style = src.seekbar_style,
            write: |ps, ts| ts.seekbar_style = ps.seekbar_style,
            ui_meta: {
                label: "Seekbar Style",
                category: "Player Bar",
                subtitle: Some(SEEKBAR_STYLE_SUBTITLE),
                options: SeekbarStyle::LABELS,
                read_field: |d| d.seekbar_style.as_ref(),
            },
        },
        MiniPlayerSeekbarStyleSetting {
            key: "general.mini_player_seekbar_style",
            value_type: Enum,
            setter: |mgr, v: String| {
                mgr.set_mini_player_seekbar_style(SeekbarStyle::from_label(&v))
            },
            toml_apply: |ts, p| p.mini_player_seekbar_style = ts.mini_player_seekbar_style,
            read: |src, out| out.mini_player_seekbar_style = src.mini_player_seekbar_style,
            write: |ps, ts| ts.mini_player_seekbar_style = ps.mini_player_seekbar_style,
            ui_meta: {
                label: "Seekbar Style",
                category: "Player Bar",
                subtitle: Some(SEEKBAR_STYLE_SUBTITLE),
                options: SeekbarStyle::LABELS,
                read_field: |d| d.mini_player_seekbar_style.as_ref(),
            },
        },
        // --- Views ---
        SlotTextLinks {
            key: "general.slot_text_links",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_slot_text_links(v),
            toml_apply: |ts, p| p.slot_text_links = ts.slot_text_links,
            read: |src, out| out.slot_text_links = src.slot_text_links,
            write: |ps, ts| ts.slot_text_links = ps.slot_text_links,
            ui_meta: {
                label: "Slot Text Links",
                category: "Views",
                subtitle: Some(
                    "Make title and artist text clickable to navigate to albums and artists",
                ),
                read_field: |d| d.slot_text_links,
            },
        },
        AlbumsArtworkOverlay {
            key: "general.albums_artwork_overlay",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_albums_artwork_overlay(v),
            toml_apply: |ts, p| p.albums_artwork_overlay = ts.albums_artwork_overlay,
            read: |src, out| out.albums_artwork_overlay = src.albums_artwork_overlay,
            write: |ps, ts| ts.albums_artwork_overlay = ps.albums_artwork_overlay,
        },
        ArtistsArtworkOverlay {
            key: "general.artists_artwork_overlay",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_artists_artwork_overlay(v),
            toml_apply: |ts, p| p.artists_artwork_overlay = ts.artists_artwork_overlay,
            read: |src, out| out.artists_artwork_overlay = src.artists_artwork_overlay,
            write: |ps, ts| ts.artists_artwork_overlay = ps.artists_artwork_overlay,
        },
        SongsArtworkOverlay {
            key: "general.songs_artwork_overlay",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_songs_artwork_overlay(v),
            toml_apply: |ts, p| p.songs_artwork_overlay = ts.songs_artwork_overlay,
            read: |src, out| out.songs_artwork_overlay = src.songs_artwork_overlay,
            write: |ps, ts| ts.songs_artwork_overlay = ps.songs_artwork_overlay,
        },
        PlaylistsArtworkOverlay {
            key: "general.playlists_artwork_overlay",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_playlists_artwork_overlay(v),
            toml_apply: |ts, p| p.playlists_artwork_overlay = ts.playlists_artwork_overlay,
            read: |src, out| out.playlists_artwork_overlay = src.playlists_artwork_overlay,
            write: |ps, ts| ts.playlists_artwork_overlay = ps.playlists_artwork_overlay,
        },
        // --- Strip ---
        StripShowTitle {
            key: "general.strip_show_title",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_strip_show_title(v),
            toml_apply: |ts, p| p.strip_show_title = ts.strip_show_title,
            read: |src, out| out.strip_show_title = src.strip_show_title,
            write: |ps, ts| ts.strip_show_title = ps.strip_show_title,
        },
        StripShowArtist {
            key: "general.strip_show_artist",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_strip_show_artist(v),
            toml_apply: |ts, p| p.strip_show_artist = ts.strip_show_artist,
            read: |src, out| out.strip_show_artist = src.strip_show_artist,
            write: |ps, ts| ts.strip_show_artist = ps.strip_show_artist,
        },
        StripShowAlbum {
            key: "general.strip_show_album",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_strip_show_album(v),
            toml_apply: |ts, p| p.strip_show_album = ts.strip_show_album,
            read: |src, out| out.strip_show_album = src.strip_show_album,
            write: |ps, ts| ts.strip_show_album = ps.strip_show_album,
        },
        StripShowFormatInfo {
            key: "general.strip_show_format_info",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_strip_show_format_info(v),
            toml_apply: |ts, p| p.strip_show_format_info = ts.strip_show_format_info,
            read: |src, out| out.strip_show_format_info = src.strip_show_format_info,
            write: |ps, ts| ts.strip_show_format_info = ps.strip_show_format_info,
        },
        StripMergedMode {
            key: "general.strip_merged_mode",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_strip_merged_mode(v),
            toml_apply: |ts, p| p.strip_merged_mode = ts.strip_merged_mode,
            read: |src, out| out.strip_merged_mode = src.strip_merged_mode,
            write: |ps, ts| ts.strip_merged_mode = ps.strip_merged_mode,
            ui_meta: {
                label: "Merged Mode",
                category: "Metadata Strip",
                subtitle: Some(
                    "Render artist/album/title as a single scrolling unit \
                     with one set of bookends",
                ),
                read_field: |d| d.strip_merged_mode,
            },
        },
        StripShowLabels {
            key: "general.strip_show_labels",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_strip_show_labels(v),
            toml_apply: |ts, p| p.strip_show_labels = ts.strip_show_labels,
            read: |src, out| out.strip_show_labels = src.strip_show_labels,
            write: |ps, ts| ts.strip_show_labels = ps.strip_show_labels,
            ui_meta: {
                label: "Show Labels",
                category: "Metadata Strip",
                subtitle: Some(
                    "Prefix each field with its name (title:, artist:, album:)",
                ),
                read_field: |d| d.strip_show_labels,
            },
        },
        StripSeparatorSetting {
            key: "general.strip_separator",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_strip_separator(StripSeparator::from_label(&v)),
            toml_apply: |ts, p| p.strip_separator = ts.strip_separator,
            read: |src, out| out.strip_separator = src.strip_separator,
            write: |ps, ts| ts.strip_separator = ps.strip_separator,
            ui_meta: {
                label: "Field Separator",
                category: "Metadata Strip",
                subtitle: Some("Character used to join fields in merged mode"),
                options: StripSeparator::LABELS,
                read_field: |d| d.strip_separator.as_ref(),
            },
        },
        StripClickActionSetting {
            key: "general.strip_click_action",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_strip_click_action(StripClickAction::from_label(&v)),
            toml_apply: |ts, p| p.strip_click_action = ts.strip_click_action,
            read: |src, out| out.strip_click_action = src.strip_click_action,
            write: |ps, ts| ts.strip_click_action = ps.strip_click_action,
            ui_meta: {
                label: "Click Action",
                category: "Metadata Strip",
                subtitle: Some("What happens when you click the track info strip"),
                options: StripClickAction::LABELS,
                read_field: |d| d.strip_click_action.as_ref(),
            },
        },
        // --- Artwork Column ---
        ArtworkColumnModeSetting {
            key: "general.artwork_column_mode",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_artwork_column_mode(ArtworkColumnMode::from_label(&v)),
            toml_apply: |ts, p| p.artwork_column_mode = ts.artwork_column_mode,
            read: |src, out| out.artwork_column_mode = src.artwork_column_mode,
            write: |ps, ts| ts.artwork_column_mode = ps.artwork_column_mode,
            ui_meta: {
                label: "Display Mode",
                category: "Artwork Column",
                subtitle: Some(
                    "Auto: hides on narrow windows · Always: drag the handle to resize · \
                     Always (Vertical): stack artwork above the slot list · \
                     Never: hidden everywhere",
                ),
                options: ArtworkColumnMode::LABELS,
                read_field: |d| d.artwork_column_mode.as_ref(),
            },
        },
        // The stretch-fit knob is conditional (only when artwork_column_mode
        // is "Always (Stretched)"); it stays hand-written in the UI items
        // builder so the if-check is colocated with the row construction.
        // No ui_meta here — the macro skips it.
        ArtworkColumnStretchFitSetting {
            key: "general.artwork_column_stretch_fit",
            value_type: Enum,
            setter: |mgr, v: String| {
                mgr.set_artwork_column_stretch_fit(ArtworkStretchFit::from_label(&v))
            },
            toml_apply: |ts, p| p.artwork_column_stretch_fit = ts.artwork_column_stretch_fit,
            read: |src, out| out.artwork_column_stretch_fit = src.artwork_column_stretch_fit,
            write: |ps, ts| ts.artwork_column_stretch_fit = ps.artwork_column_stretch_fit,
        },
        ArtworkCoverSetting {
            key: "general.artwork_cover",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_artwork_cover(ArtworkCover::from_label(&v)),
            toml_apply: |ts, p| p.artwork_cover = ts.artwork_cover,
            read: |src, out| out.artwork_cover = src.artwork_cover,
            write: |ps, ts| ts.artwork_cover = ps.artwork_cover,
            ui_meta: {
                label: "Cover Art",
                category: "Artwork Column",
                subtitle: Some(
                    "Hide swaps the now-playing cover for a plain backdrop (black in dark \
                     mode) so the visualizer stands out; lyrics and the visualizer stay. Hide \
                     in Theater Mode keeps covers in the Queue and Radios columns",
                ),
                options: ArtworkCover::LABELS,
                read_field: |d| d.artwork_cover.as_ref(),
            },
        },
        CoverPaneFitSetting {
            key: "general.cover_pane_fit",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_cover_pane_fit(CoverPaneFit::from_label(&v)),
            toml_apply: |ts, p| p.cover_pane_fit = ts.cover_pane_fit,
            read: |src, out| out.cover_pane_fit = src.cover_pane_fit,
            write: |ps, ts| ts.cover_pane_fit = ps.cover_pane_fit,
            ui_meta: {
                label: "Cover Pane Fit",
                category: "Artwork Column",
                subtitle: Some(
                    "How the Now Playing and Browsing Art panes of a pane layout size the cover, \
                     whatever the artwork column's mode · Native keeps its shape, the space \
                     beside it plain or filled by Extend Cover Edges, Crop to Fill fills the pane and cuts off what does \
                     not fit, Stretch fills it edge to edge · also in the cover's right-click menu",
                ),
                options: CoverPaneFit::LABELS,
                read_field: |d| d.cover_pane_fit.as_ref(),
            },
        },
        CoverExtendEdges {
            key: "general.cover_extend_edges",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_cover_extend_edges(v),
            toml_apply: |ts, p| p.cover_extend_edges = ts.cover_extend_edges,
            read: |src, out| out.cover_extend_edges = src.cover_extend_edges,
            write: |ps, ts| ts.cover_extend_edges = ps.cover_extend_edges,
            ui_meta: {
                label: "Extend Cover Edges",
                category: "Artwork Column",
                subtitle: Some(
                    "With Native Shape, the cover's outer edges stretch across the empty space \
                     beside it and fade into the backdrop, in the Now Playing and Browsing Art \
                     panes and Theater Mode · Off leaves the plain backdrop · also in the \
                     cover's right-click menu",
                ),
                read_field: |d| d.cover_extend_edges,
            },
        },
        TheaterCoverFitSetting {
            key: "general.theater_cover_fit",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_theater_cover_fit(CoverPaneFit::from_label(&v)),
            toml_apply: |ts, p| p.theater_cover_fit = ts.theater_cover_fit,
            read: |src, out| out.theater_cover_fit = src.theater_cover_fit,
            write: |ps, ts| ts.theater_cover_fit = ps.theater_cover_fit,
            ui_meta: {
                label: "Theater Cover Fit",
                category: "Theater",
                subtitle: Some(
                    "How Theater Mode sizes the cover · Native keeps its shape, the space \
                     beside it plain or filled by Extend Cover Edges, Crop to Fill fills the screen and cuts off what does \
                     not fit, Stretch fills it edge to edge · also in Theater Mode's \
                     right-click menu",
                ),
                options: CoverPaneFit::LABELS,
                read_field: |d| d.theater_cover_fit.as_ref(),
            },
        },
        TheaterControlsSetting {
            key: "general.theater_controls",
            value_type: Enum,
            setter: |mgr, v: String| mgr.set_theater_controls(TheaterControls::from_label(&v)),
            toml_apply: |ts, p| p.theater_controls = ts.theater_controls,
            read: |src, out| out.theater_controls = src.theater_controls,
            write: |ps, ts| ts.theater_controls = ps.theater_controls,
            ui_meta: {
                label: "Theater Controls",
                category: "Theater",
                subtitle: Some(
                    "Auto-hide slides the player bar away 2.5 seconds after the last mouse or \
                     key activity and brings it back on any movement. Always shown keeps it on \
                     screen. Always hidden keeps it away; hotkeys still work",
                ),
                options: TheaterControls::LABELS,
                read_field: |d| d.theater_controls.as_ref(),
            },
        },
        TheaterWindowFullscreen {
            key: "general.theater_window_fullscreen",
            value_type: Bool,
            setter: |mgr, v: bool| mgr.set_theater_window_fullscreen(v),
            toml_apply: |ts, p| p.theater_window_fullscreen = ts.theater_window_fullscreen,
            read: |src, out| out.theater_window_fullscreen = src.theater_window_fullscreen,
            write: |ps, ts| ts.theater_window_fullscreen = ps.theater_window_fullscreen,
            ui_meta: {
                label: "Theater Fills the Screen",
                category: "Theater",
                subtitle: Some(
                    "On: entering Theater Mode also makes the window fullscreen and leaving \
                     restores it. Off: only the layout changes; your compositor's fullscreen \
                     key still works on top",
                ),
                read_field: |d| d.theater_window_fullscreen,
            },
        },
        ArtworkAutoMaxPctSetting {
            key: "general.artwork_auto_max_pct",
            value_type: Float,
            setter: |mgr, v: f64| mgr.set_artwork_auto_max_pct(v as f32),
            toml_apply: |ts, p| p.artwork_auto_max_pct = ts.artwork_auto_max_pct,
            read: |src, out| out.artwork_auto_max_pct = src.artwork_auto_max_pct,
            write: |ps, ts| ts.artwork_auto_max_pct = ps.artwork_auto_max_pct,
            ui_meta: {
                label: "Auto-mode artwork size",
                category: "Artwork Column",
                subtitle: Some(
                    "Maximum fraction of the window's short axis the Auto-mode artwork can grow to",
                ),
                min: f64::from(ARTWORK_AUTO_MAX_PCT_MIN),
                max: f64::from(ARTWORK_AUTO_MAX_PCT_MAX),
                step: 0.05_f64, unit: "",
                read_field: |d| d.artwork_auto_max_pct,
            },
        },
        ArtworkVerticalHeightPctSetting {
            key: "general.artwork_vertical_height_pct",
            value_type: Float,
            setter: |mgr, v: f64| mgr.set_artwork_vertical_height_pct(v as f32),
            toml_apply: |ts, p| p.artwork_vertical_height_pct = ts.artwork_vertical_height_pct,
            read: |src, out| out.artwork_vertical_height_pct = src.artwork_vertical_height_pct,
            write: |ps, ts| ts.artwork_vertical_height_pct = ps.artwork_vertical_height_pct,
            ui_meta: {
                label: "Always-Vertical artwork height",
                category: "Artwork Column",
                subtitle: Some(
                    "Fraction of window height used by the stacked artwork in \
                     Always (Vertical Native / Stretched) modes · drag the handle \
                     below the artwork for live resize",
                ),
                min: f64::from(ARTWORK_VERTICAL_HEIGHT_PCT_MIN),
                max: f64::from(ARTWORK_VERTICAL_HEIGHT_PCT_MAX),
                step: 0.05_f64, unit: "",
                read_field: |d| d.artwork_vertical_height_pct,
            },
        },
        UiScaleSetting {
            key: "general.ui_scale",
            value_type: Float,
            setter: |mgr, v: f64| mgr.set_ui_scale(v as f32),
            toml_apply: |ts, p| p.ui_scale = ts.ui_scale,
            read: |src, out| out.ui_scale = src.ui_scale,
            write: |ps, ts| ts.ui_scale = ps.ui_scale,
            ui_meta: {
                label: "Interface Scale",
                category: "Font & Icons",
                subtitle: Some(
                    "Draws the whole window bigger or smaller, like a browser's zoom: text, \
                     icons, rows, bars and gaps. 50% fits twice as much on screen, 200% draws \
                     everything twice as big. Zoom In / Zoom Out (Ctrl+= / Ctrl+- by default) \
                     step it 10%, Reset Zoom (Ctrl+0) goes back to 100%",
                ),
                min: f64::from(UI_SCALE_MIN),
                max: f64::from(UI_SCALE_MAX),
                step: f64::from(UI_SCALE_SLIDER_STEP), unit: "%",
                read_field: |d| d.ui_scale,
            },
        },
    ],
    copy_only_const: TAB_INTERFACE_COPY_ONLY_KEYS,
    copy_only: [
        // Copy-only residuals: apply/dump/write copy-steps ONLY — no setter,
        // no dispatch arm, no ui_meta row. Their write paths live elsewhere
        // (see each entry).
        //
        // `font_family` routes through `SettingsAction::WriteFontFamily` in
        // the UI crate (the font picker modal), not the tab dispatcher.
        FontFamily {
            key: "interface.font_family",
            toml_apply: |ts, p| p.font_family = ts.font_family.clone(),
            read: |src, out| out.font_family = src.font_family.clone(),
            write: |ps, ts| ts.font_family = ps.font_family.clone(),
        },
        // `artwork_column_width_pct` persists from the pixel-drag slider
        // (WriteGeneralSetting) — intentionally no UI dispatch arm; f32 on
        // all three structs. Mirrored to the ui_mode atomic on load.
        ArtworkColumnWidthPct {
            key: "interface.artwork_column_width_pct",
            toml_apply: |ts, p| p.artwork_column_width_pct = ts.artwork_column_width_pct,
            read: |src, out| out.artwork_column_width_pct = src.artwork_column_width_pct,
            write: |ps, ts| ts.artwork_column_width_pct = ps.artwork_column_width_pct,
        },
        // `nav_tab_order` persists from dragging a nav item (`MoveNavItem`). Its one
        // Settings row, Reset Tab Order, is an action and shows no value.
        NavTabOrder {
            key: "interface.nav_tab_order",
            toml_apply: |ts, p| p.nav_tab_order = ts.nav_tab_order.clone(),
            read: |src, out| out.nav_tab_order = src.nav_tab_order.clone(),
            write: |ps, ts| ts.nav_tab_order = ps.nav_tab_order.clone(),
        },
        // `nav_hidden_items` persists from the Visible Tabs / Visible Buttons
        // rows and a tab's Hide Tab menu entry (`NavItem`, UI crate). The rows
        // are hand-written ToggleSets whose badges the UI handles itself.
        NavHiddenItems {
            key: "interface.nav_hidden_items",
            toml_apply: |ts, p| p.nav_hidden_items = ts.nav_hidden_items.clone(),
            read: |src, out| out.nav_hidden_items = src.nav_hidden_items.clone(),
            write: |ps, ts| ts.nav_hidden_items = ps.nav_hidden_items.clone(),
        },
        // `library_lists` persists from a view's layout button and the Show as a
        // List row (`LibraryList`), a hand-written ToggleSet whose badges the UI
        // handles itself.
        LibraryListsSetting {
            key: "interface.library_lists",
            toml_apply: |ts, p| p.library_lists = ts.library_lists.clone(),
            read: |src, out| out.library_lists = src.library_lists.clone(),
            write: |ps, ts| ts.library_lists = ps.library_lists.clone(),
        },
        // The `*_list_columns` persist from the columns menu of a view's list,
        // the Queue's List and Albums among them (`ColumnPersist` of the
        // `ListColumn` enums): no Settings row.
        QueueListColumns {
            key: "interface.queue_list_columns",
            toml_apply: |ts, p| p.queue_list_columns = ts.queue_list_columns.clone(),
            read: |src, out| out.queue_list_columns = src.queue_list_columns.clone(),
            write: |ps, ts| ts.queue_list_columns = ps.queue_list_columns.clone(),
        },
        SongsListColumns {
            key: "interface.songs_list_columns",
            toml_apply: |ts, p| p.songs_list_columns = ts.songs_list_columns.clone(),
            read: |src, out| out.songs_list_columns = src.songs_list_columns.clone(),
            write: |ps, ts| ts.songs_list_columns = ps.songs_list_columns.clone(),
        },
        AlbumsListColumns {
            key: "interface.albums_list_columns",
            toml_apply: |ts, p| p.albums_list_columns = ts.albums_list_columns.clone(),
            read: |src, out| out.albums_list_columns = src.albums_list_columns.clone(),
            write: |ps, ts| ts.albums_list_columns = ps.albums_list_columns.clone(),
        },
        ArtistsListColumns {
            key: "interface.artists_list_columns",
            toml_apply: |ts, p| p.artists_list_columns = ts.artists_list_columns.clone(),
            read: |src, out| out.artists_list_columns = src.artists_list_columns.clone(),
            write: |ps, ts| ts.artists_list_columns = ps.artists_list_columns.clone(),
        },
        GenresListColumns {
            key: "interface.genres_list_columns",
            toml_apply: |ts, p| p.genres_list_columns = ts.genres_list_columns.clone(),
            read: |src, out| out.genres_list_columns = src.genres_list_columns.clone(),
            write: |ps, ts| ts.genres_list_columns = ps.genres_list_columns.clone(),
        },
        PlaylistsListColumns {
            key: "interface.playlists_list_columns",
            toml_apply: |ts, p| p.playlists_list_columns = ts.playlists_list_columns.clone(),
            read: |src, out| out.playlists_list_columns = src.playlists_list_columns.clone(),
            write: |ps, ts| ts.playlists_list_columns = ps.playlists_list_columns.clone(),
        },
        SimilarListColumns {
            key: "interface.similar_list_columns",
            toml_apply: |ts, p| p.similar_list_columns = ts.similar_list_columns.clone(),
            read: |src, out| out.similar_list_columns = src.similar_list_columns.clone(),
            write: |ps, ts| ts.similar_list_columns = ps.similar_list_columns.clone(),
        },
        // `player_bar_menu_modes` persists from the two Mode Buttons rows
        // (`ModeId`, UI crate): hand-written ToggleSets whose badges the UI
        // handles itself, like the nav's.
        PlayerBarMenuModes {
            key: "interface.player_bar_menu_modes",
            toml_apply: |ts, p| p.player_bar_menu_modes = ts.player_bar_menu_modes.clone(),
            read: |src, out| out.player_bar_menu_modes = src.player_bar_menu_modes.clone(),
            write: |ps, ts| ts.player_bar_menu_modes = ps.player_bar_menu_modes.clone(),
        },
        // `pane_layout` persists from the layout editor (`LayoutMessage`): a
        // spec string, no Settings row.
        PaneLayout {
            key: "interface.pane_layout",
            toml_apply: |ts, p| p.pane_layout = ts.pane_layout.clone(),
            read: |src, out| out.pane_layout = src.pane_layout.clone(),
            write: |ps, ts| ts.pane_layout = ps.pane_layout.clone(),
        },
        // `saved_layouts` persists from the layout editor's Save chip and the
        // `layout save` verb: `"<name>: <spec>"` entries, no Settings row.
        SavedLayouts {
            key: "interface.saved_layouts",
            toml_apply: |ts, p| p.saved_layouts = ts.saved_layouts.clone(),
            read: |src, out| out.saved_layouts = src.saved_layouts.clone(),
            write: |ps, ts| ts.saved_layouts = ps.saved_layouts.clone(),
        },
        // `layout_rules` persists from a saved layout's size toggle in the
        // layout editor and the `layout rule` verb: no Settings row.
        LayoutRules {
            key: "interface.layout_rules",
            toml_apply: |ts, p| p.layout_rules = ts.layout_rules.clone(),
            read: |src, out| out.layout_rules = src.layout_rules.clone(),
            write: |ps, ts| ts.layout_rules = ps.layout_rules.clone(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::{
        services::{settings::SettingsManager, state_storage::StateStorage},
        types::{
            setting_item::SettingsEntry, setting_value::SettingValue,
            settings::PersistedPlayerSettings, settings_data::InterfaceSettingsData,
            toml_settings::TomlSettings,
        },
    };

    fn make_test_manager() -> (SettingsManager, TempDir) {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("test_settings.redb");
        let storage = StateStorage::new(path).expect("StateStorage::new");
        (SettingsManager::for_test(storage), tmp)
    }

    fn default_interface_data() -> InterfaceSettingsData {
        InterfaceSettingsData {
            nav_layout: "Top".into(),
            nav_display_mode: "Text Only".into(),
            track_info_display: "Off".into(),
            slot_row_height: "Default".into(),
            horizontal_volume: false,
            autohide_toolbar: false,
            autohide_toolbar_height: 6,
            autohide_toolbar_grip: true,
            autohide_collapsed_appearance: "Hairline".into(),
            toolbar_style: "Compact".into(),
            mini_player_show_volume: true,
            mini_player_show_modes: true,
            mini_player_show_artwork: true,
            seekbar_style: "Classic".into(),
            player_bar_style: "Standard".into(),
            mini_player_seekbar_style: "Capsule".into(),
            slot_text_links: true,
            number_keys_follow_tab_order: true,
            nav_tab_order: Vec::new(),
            nav_hidden_items: Vec::new(),
            player_bar_menu_modes: Vec::new(),
            player_bar_show_active_modes: false,
            player_bar_over_cover: false,
            player_bar_over_cover_style: "Card".into(),
            player_bar_card_surface: "Tinted".into(),
            player_bar_card_corners: "Match App".into(),
            player_bar_card_position: "Bottom".into(),
            player_bar_card_rating: true,
            player_bar_card_keys: "All".into(),
            player_bar_over_cover_auto_hide: true,
            layout_holds_card: false,
            lock_pane_sizes: false,
            nav_one_strip: true,
            nav_view_button: false,
            nav_menu_at_end: false,
            scrollbar_visibility: "Always".into(),
            queue_layout: "Slots".into(),
            list_row_height: "Two Lines".into(),
            list_spacing: "Tight".into(),
            library_lists: Default::default(),
            icon_set: "Phosphor".into(),
            font_family: "".into(),
            strip_show_title: true,
            strip_show_artist: true,
            strip_show_album: true,
            strip_show_format_info: true,
            strip_merged_mode: false,
            strip_show_labels: true,
            strip_separator: "Slash /".into(),
            strip_click_action: "Go to Queue".into(),
            albums_artwork_overlay: true,
            artists_artwork_overlay: true,
            songs_artwork_overlay: true,
            playlists_artwork_overlay: true,
            artwork_column_mode: "Auto".into(),
            artwork_column_stretch_fit: "Cover".into(),
            artwork_cover: "Show".into(),
            cover_pane_fit: "Native".into(),
            theater_cover_fit: "Native".into(),
            cover_extend_edges: true,
            theater_controls: "Auto-hide".into(),
            theater_window_fullscreen: false,
            artwork_auto_max_pct: 0.40,
            artwork_vertical_height_pct: 0.40,
            ui_scale: 1.0,
        }
    }

    /// Every entry with a `ui_meta` emits a row. The mini-player
    /// show-volume/show-modes toggles and the 8 ToggleSet sub-keys
    /// (`strip_show_*`, `*_artwork_overlay`) plus the conditional
    /// `artwork_column_stretch_fit` stay hand-written.
    #[test]
    fn build_interface_tab_settings_items_emits_forty_seven_rows() {
        let data = default_interface_data();
        let entries = build_interface_tab_settings_items(&data);
        assert_eq!(entries.len(), 47);
        for e in &entries {
            assert!(matches!(e, SettingsEntry::Item(_)));
        }
    }

    /// The Field Separator row resets to the shipped
    /// `StripSeparator::default()` label. Pins the 6b179e4 default retune: a
    /// hand-written row default lagged at "Dot ·" while the real default
    /// moved to Slash (rows have had no defaults of their own since
    /// 2026-12-12; `a_fresh_install_reads_every_rows_reset_value`).
    #[test]
    fn strip_separator_resets_to_the_enum_default() {
        use crate::types::player_settings::StripSeparator;
        let item = build_interface_tab_settings_items(&default_interface_data())
            .into_iter()
            .find_map(|e| match e {
                SettingsEntry::Item(it) if it.key == "general.strip_separator" => Some(it),
                _ => None,
            })
            .expect("Field Separator row present");
        assert_eq!(
            item.default.display(),
            StripSeparator::default().as_label(),
            "general.strip_separator must reset to StripSeparator::default()'s label",
        );
    }

    #[test]
    fn dispatch_interface_nav_layout_persists_via_setter() {
        let (mut mgr, _tmp) = make_test_manager();
        // Default is `Top`; flip to `Side` and confirm the setter ran.
        assert_eq!(mgr.get_player_settings().nav_layout, NavLayout::Top);

        let result = dispatch_interface_tab_setting(
            "general.nav_layout",
            SettingValue::Enum {
                val: "Side".to_string(),
                options: vec!["Top", "Side", "None"],
            },
            &mut mgr,
        );

        assert!(matches!(
            result,
            Some(Ok(
                crate::types::settings_side_effect::SettingsSideEffect::None
            ))
        ));
        assert_eq!(mgr.get_player_settings().nav_layout, NavLayout::Side);
    }

    #[test]
    fn dispatch_interface_strip_show_title_persists_via_setter() {
        let (mut mgr, _tmp) = make_test_manager();
        // Default is `true`; flip to `false` and confirm the setter ran.
        assert!(mgr.get_player_settings().strip_show_title);

        let result = dispatch_interface_tab_setting(
            "general.strip_show_title",
            SettingValue::Bool(false),
            &mut mgr,
        );

        assert!(matches!(
            result,
            Some(Ok(
                crate::types::settings_side_effect::SettingsSideEffect::None
            ))
        ));
        assert!(!mgr.get_player_settings().strip_show_title);
    }

    #[test]
    fn dispatch_interface_theater_cover_fit_persists_via_setter() {
        use crate::types::player_settings::CoverPaneFit;
        let (mut mgr, _tmp) = make_test_manager();
        assert_eq!(
            mgr.get_player_settings().theater_cover_fit,
            CoverPaneFit::Native
        );

        let result = dispatch_interface_tab_setting(
            "general.theater_cover_fit",
            SettingValue::Enum {
                val: "Stretch".to_string(),
                options: CoverPaneFit::LABELS.to_vec(),
            },
            &mut mgr,
        );

        assert!(matches!(
            result,
            Some(Ok(
                crate::types::settings_side_effect::SettingsSideEffect::None
            ))
        ));
        let settings = mgr.get_player_settings();
        assert_eq!(settings.theater_cover_fit, CoverPaneFit::Stretch);
        // The panes' fit is its own setting and stays put.
        assert_eq!(settings.cover_pane_fit, CoverPaneFit::Native);
    }

    #[test]
    fn dispatch_interface_cover_pane_fit_persists_via_setter() {
        use crate::types::player_settings::CoverPaneFit;
        let (mut mgr, _tmp) = make_test_manager();
        assert_eq!(
            mgr.get_player_settings().cover_pane_fit,
            CoverPaneFit::Native
        );

        let result = dispatch_interface_tab_setting(
            "general.cover_pane_fit",
            SettingValue::Enum {
                val: "Crop to Fill".to_string(),
                options: CoverPaneFit::LABELS.to_vec(),
            },
            &mut mgr,
        );

        assert!(matches!(
            result,
            Some(Ok(
                crate::types::settings_side_effect::SettingsSideEffect::None
            ))
        ));
        assert_eq!(mgr.get_player_settings().cover_pane_fit, CoverPaneFit::Crop);
        // The artwork column's mode is its own setting and stays put.
        assert_eq!(
            mgr.get_player_settings().artwork_column_mode,
            ArtworkColumnMode::default()
        );
    }

    #[test]
    fn dispatch_interface_artwork_column_mode_persists_via_setter() {
        let (mut mgr, _tmp) = make_test_manager();
        assert_eq!(
            mgr.get_player_settings().artwork_column_mode,
            ArtworkColumnMode::default()
        );

        let result = dispatch_interface_tab_setting(
            "general.artwork_column_mode",
            SettingValue::Enum {
                val: "Always (Stretched)".to_string(),
                options: vec![
                    "Auto",
                    "Always (Native)",
                    "Always (Stretched)",
                    "Always (Vertical Native)",
                    "Always (Vertical Stretched)",
                    "Never",
                ],
            },
            &mut mgr,
        );

        assert!(matches!(
            result,
            Some(Ok(
                crate::types::settings_side_effect::SettingsSideEffect::None
            ))
        ));
        assert_eq!(
            mgr.get_player_settings().artwork_column_mode,
            ArtworkColumnMode::from_label("Always (Stretched)")
        );
    }

    #[test]
    fn dispatch_interface_returns_none_for_unknown_key() {
        let (mut mgr, _tmp) = make_test_manager();
        let result =
            dispatch_interface_tab_setting("nonexistent.key", SettingValue::Bool(false), &mut mgr);
        assert!(result.is_none());
    }

    #[test]
    fn dispatch_interface_returns_err_on_type_mismatch() {
        let (mut mgr, _tmp) = make_test_manager();
        let result = dispatch_interface_tab_setting(
            "general.nav_layout",
            SettingValue::Bool(false),
            &mut mgr,
        );
        assert!(matches!(result, Some(Err(_))));
    }

    #[test]
    fn apply_toml_interface_copies_nav_layout() {
        let mut ts = TomlSettings::default();
        ts.nav_layout = NavLayout::Side;
        let mut p = PersistedPlayerSettings::default();
        p.nav_layout = NavLayout::Top;
        apply_toml_interface_tab(&ts, &mut p);
        assert_eq!(p.nav_layout, NavLayout::Side);
    }

    #[test]
    fn apply_toml_interface_copies_strip_show_title() {
        let mut ts = TomlSettings::default();
        ts.strip_show_title = false;
        let mut p = PersistedPlayerSettings::default();
        p.strip_show_title = true;
        apply_toml_interface_tab(&ts, &mut p);
        assert!(!p.strip_show_title);
    }

    #[test]
    fn apply_toml_interface_copies_artwork_column_mode() {
        let mut ts = TomlSettings::default();
        ts.artwork_column_mode = ArtworkColumnMode::from_label("Never");
        let mut p = PersistedPlayerSettings::default();
        p.artwork_column_mode = ArtworkColumnMode::default();
        apply_toml_interface_tab(&ts, &mut p);
        assert_eq!(
            p.artwork_column_mode,
            ArtworkColumnMode::from_label("Never")
        );
    }

    #[test]
    fn apply_toml_interface_copies_autohide_toolbar() {
        // Drive the source to the OPPOSITE of the shipped default so this
        // verifies the copy itself, independent of what the default is.
        let mut ts = TomlSettings::default();
        ts.autohide_toolbar = false;
        let mut p = PersistedPlayerSettings::default();
        p.autohide_toolbar = true;
        apply_toml_interface_tab(&ts, &mut p);
        assert!(!p.autohide_toolbar);
    }

    #[test]
    fn apply_toml_copies_artwork_cover() {
        use crate::types::player_settings::ArtworkCover;
        let mut ts = TomlSettings::default();
        ts.artwork_cover = ArtworkCover::HideInTheater;
        let mut p = PersistedPlayerSettings::default();
        apply_toml_interface_tab(&ts, &mut p);
        assert_eq!(p.artwork_cover, ArtworkCover::HideInTheater);
    }

    #[test]
    fn apply_toml_copies_the_theater_settings() {
        use crate::types::player_settings::TheaterControls;
        let mut ts = TomlSettings::default();
        ts.theater_controls = TheaterControls::AlwaysShown;
        ts.theater_window_fullscreen = true;
        let mut p = PersistedPlayerSettings::default();
        apply_toml_interface_tab(&ts, &mut p);
        assert_eq!(p.theater_controls, TheaterControls::AlwaysShown);
        assert!(p.theater_window_fullscreen);

        let mut live = crate::types::player_settings::LivePlayerSettings::default();
        live.theater_controls = p.theater_controls;
        live.theater_window_fullscreen = p.theater_window_fullscreen;
        let mut back = TomlSettings::default();
        write_interface_tab_toml(&live, &mut back);
        assert_eq!(back.theater_controls, TheaterControls::AlwaysShown);
        assert!(back.theater_window_fullscreen);
    }

    #[test]
    fn tab_interface_contains_recognizes_declared_keys() {
        assert!(tab_interface_contains("general.nav_layout"));
        assert!(tab_interface_contains("general.strip_show_title"));
        assert!(tab_interface_contains("general.artwork_column_mode"));
        assert!(!tab_interface_contains("general.stable_viewport"));
        assert!(!tab_interface_contains("font_family"));
    }

    #[test]
    fn tab_interface_settings_lists_migrated_keys() {
        let keys: Vec<&str> = TAB_INTERFACE_SETTINGS.iter().map(|d| d.key).collect();
        assert!(keys.contains(&"general.nav_layout"));
        assert!(keys.contains(&"general.nav_one_strip"));
        assert!(keys.contains(&"general.nav_view_button"));
        assert!(keys.contains(&"general.strip_separator"));
        assert!(keys.contains(&"general.playlists_artwork_overlay"));
        assert!(keys.contains(&"general.artwork_auto_max_pct"));
        assert!(keys.contains(&"general.artwork_vertical_height_pct"));
        assert!(keys.contains(&"general.artwork_cover"));
        assert!(keys.contains(&"general.theater_controls"));
        assert!(keys.contains(&"general.theater_window_fullscreen"));
        assert!(keys.contains(&"general.toolbar_style"));
        assert!(keys.contains(&"general.autohide_toolbar"));
        assert!(keys.contains(&"general.autohide_toolbar_height"));
        assert!(keys.contains(&"general.autohide_toolbar_grip"));
        assert!(keys.contains(&"general.autohide_collapsed_appearance"));
        assert!(keys.contains(&"general.scrollbar_visibility"));
        assert!(keys.contains(&"general.queue_layout"));
        assert!(keys.contains(&"general.icon_set"));
        assert!(keys.contains(&"general.seekbar_style"));
        assert!(keys.contains(&"general.mini_player_seekbar_style"));
        assert!(keys.contains(&"general.mini_player_show_artwork"));
        assert!(keys.contains(&"general.number_keys_follow_tab_order"));
        assert!(keys.contains(&"general.cover_pane_fit"));
        assert!(keys.contains(&"general.theater_cover_fit"));
        assert!(keys.contains(&"general.cover_extend_edges"));
        assert!(keys.contains(&"general.lock_pane_sizes"));
        assert!(keys.contains(&"general.nav_menu_at_end"));
        assert!(keys.contains(&"general.player_bar_show_active_modes"));
        assert!(keys.contains(&"general.player_bar_style"));
        assert!(keys.contains(&"general.player_bar_over_cover"));
        assert!(keys.contains(&"general.player_bar_over_cover_style"));
        assert!(keys.contains(&"general.player_bar_card_surface"));
        assert!(keys.contains(&"general.player_bar_card_corners"));
        assert!(keys.contains(&"general.player_bar_card_position"));
        assert!(keys.contains(&"general.player_bar_card_rating"));
        assert!(keys.contains(&"general.player_bar_card_keys"));
        assert!(keys.contains(&"general.player_bar_over_cover_auto_hide"));
        assert!(keys.contains(&"general.ui_scale"));
        assert!(keys.contains(&"general.list_row_height"));
        assert!(keys.contains(&"general.list_spacing"));
        assert_eq!(keys.len(), 59);
    }

    /// Read-side: `dump_interface_tab_player_settings` copies the migrated
    /// fields onto the UI-facing struct. Spot-check one Layout enum, one
    /// Strip bool, one Artwork-overlay bool, and the artwork-column-mode
    /// enum — covers the three field-shape clusters owned by this tab.
    #[test]
    fn dump_interface_round_trip_copies_migrated_fields() {
        let (mgr, _tmp) = make_test_manager();
        let mut ui = mgr.get_player_settings();

        let mut src = PersistedPlayerSettings::default();
        src.nav_layout = NavLayout::Side;
        src.strip_show_title = false;
        src.albums_artwork_overlay = false;
        src.artwork_column_mode = ArtworkColumnMode::from_label("Never");

        dump_interface_tab_player_settings(&src, &mut ui);

        assert_eq!(ui.nav_layout, NavLayout::Side);
        assert!(!ui.strip_show_title);
        assert!(!ui.albums_artwork_overlay);
        assert_eq!(
            ui.artwork_column_mode,
            ArtworkColumnMode::from_label("Never")
        );
    }

    /// Write-side: `write_interface_tab_toml` copies the migrated fields
    /// from the UI-facing struct onto `TomlSettings`. Inverse of
    /// `apply_toml_interface_tab`. The two pct fields are routed through
    /// `round_f32` on serialize; this test only asserts the byte-identical
    /// f32 round-trip pre-serialize.
    #[test]
    fn write_interface_round_trip_copies_migrated_fields_to_toml() {
        let mut ps = crate::types::player_settings::LivePlayerSettings::default();
        ps.nav_layout = NavLayout::Side;
        ps.strip_show_title = false;
        ps.albums_artwork_overlay = false;
        ps.artwork_column_mode = ArtworkColumnMode::from_label("Never");
        ps.artwork_auto_max_pct = 0.55;
        ps.artwork_vertical_height_pct = 0.65;
        ps.ui_scale = 1.25;

        let mut ts = TomlSettings::default();
        write_interface_tab_toml(&ps, &mut ts);

        assert_eq!(ts.nav_layout, NavLayout::Side);
        assert!(!ts.strip_show_title);
        assert!(!ts.albums_artwork_overlay);
        assert_eq!(
            ts.artwork_column_mode,
            ArtworkColumnMode::from_label("Never")
        );
        assert!((ts.artwork_auto_max_pct - 0.55).abs() < f32::EPSILON);
        assert!((ts.artwork_vertical_height_pct - 0.65).abs() < f32::EPSILON);
        assert!((ts.ui_scale - 1.25).abs() < f32::EPSILON);
    }

    /// Each bar starts at the seek bar it shipped with (the handle bar, the
    /// mini player's capsule) on every default path: the redb struct, a sparse
    /// config.toml, and the ui_meta "Restore Default" literal (held to the
    /// struct by the parity guard above).
    /// A config from before the mini player was the player bar's own style
    /// keeps its mini player: the strip's old choice becomes the style, with
    /// no strip, from config.toml and from the saved state alike.
    #[test]
    fn a_mini_player_strip_mode_is_carried_over_to_the_player_bar_style() {
        use crate::types::player_settings::PlayerBarStyle;
        for wire in ["mini_player", "progress_track"] {
            let text = format!("track_info_display = \"{wire}\"\n");
            let ts: TomlSettings = toml::from_str(&text).expect(wire);
            let mut p = PersistedPlayerSettings::default();
            apply_toml_interface_tab(&ts, &mut p);
            p.validate();
            assert_eq!(p.player_bar_style, PlayerBarStyle::MiniPlayer, "{wire}");
            assert_eq!(p.track_info_display, TrackInfoDisplay::Off, "{wire}");
        }

        // The saved state (JSON) from an older build.
        let mut old: PersistedPlayerSettings =
            serde_json::from_str(r#"{"track_info_display":"mini_player"}"#).unwrap();
        assert_eq!(old.player_bar_style, PlayerBarStyle::Standard);
        old.settle_player_bar_style();
        assert_eq!(old.player_bar_style, PlayerBarStyle::MiniPlayer);
        assert_eq!(old.track_info_display, TrackInfoDisplay::Off);

        // A strip mode and a style of the new kind are left as they are, and
        // the two can be combined.
        let ts: TomlSettings = toml::from_str(
            "track_info_display = \"top_bar\"\nplayer_bar_style = \"mini_player\"\n",
        )
        .unwrap();
        let mut p = PersistedPlayerSettings::default();
        apply_toml_interface_tab(&ts, &mut p);
        p.validate();
        assert_eq!(p.player_bar_style, PlayerBarStyle::MiniPlayer);
        assert_eq!(p.track_info_display, TrackInfoDisplay::TopBar);

        // The Metadata Strip row no longer offers it.
        let rows = build_interface_tab_settings_items(&default_interface_data());
        let strip_options = rows.iter().find_map(|entry| match entry {
            SettingsEntry::Item(item) if item.key.as_ref() == "general.track_info_display" => {
                match &item.value {
                    SettingValue::Enum { options, .. } => Some(options.clone()),
                    _ => None,
                }
            }
            _ => None,
        });
        assert_eq!(
            strip_options.as_deref(),
            Some(TrackInfoDisplay::PLACEMENT_LABELS)
        );
    }

    #[test]
    fn seekbar_styles_default_to_each_bars_shipped_look() {
        use crate::types::player_settings::SeekbarStyle;
        let p = PersistedPlayerSettings::default();
        let t = TomlSettings::default();
        assert_eq!(p.seekbar_style, SeekbarStyle::Classic);
        assert_eq!(t.seekbar_style, SeekbarStyle::Classic);
        assert_eq!(p.mini_player_seekbar_style, SeekbarStyle::Capsule);
        assert_eq!(t.mini_player_seekbar_style, SeekbarStyle::Capsule);
        assert!(p.mini_player_show_artwork && t.mini_player_show_artwork);
        // An old redb row without the keys fills the same values.
        let old: PersistedPlayerSettings = serde_json::from_str("{}").expect("empty row");
        assert_eq!(old.seekbar_style, SeekbarStyle::Classic);
        assert_eq!(old.mini_player_seekbar_style, SeekbarStyle::Capsule);
        assert!(old.mini_player_show_artwork);
    }

    /// Extend Cover Edges ships on, and a config.toml or redb row from
    /// before it loads it on.
    #[test]
    fn extend_cover_edges_ships_on_and_an_old_config_loads_it_on() {
        assert!(PersistedPlayerSettings::default().cover_extend_edges);
        assert!(TomlSettings::default().cover_extend_edges);
        let old: PersistedPlayerSettings = serde_json::from_str("{}").expect("empty row");
        assert!(old.cover_extend_edges);
        let old_toml: TomlSettings = toml::from_str("").expect("empty [settings]");
        assert!(old_toml.cover_extend_edges);
    }

    #[test]
    fn dispatch_mini_player_seekbar_style_leaves_the_bar_style_alone() {
        use crate::types::player_settings::SeekbarStyle;
        let (mut mgr, _tmp) = make_test_manager();
        let result = dispatch_interface_tab_setting(
            "general.mini_player_seekbar_style",
            SettingValue::Enum {
                val: "Waveform".into(),
                options: vec![],
            },
            &mut mgr,
        );
        assert!(matches!(result, Some(Ok(_))), "dispatch claimed the key");
        let live = mgr.get_player_settings();
        assert_eq!(live.mini_player_seekbar_style, SeekbarStyle::Waveform);
        assert_eq!(live.seekbar_style, SeekbarStyle::Classic);
    }

    /// Over the Cover Style, Card Surface, Card Corners, Card Position, Rating
    /// Stars, Card Mode Keys and Auto-Hide: a row's value persists through its
    /// setter, and config.toml's values load and write back.
    #[test]
    fn the_card_settings_and_auto_hide_persist_and_round_trip() {
        let (mut mgr, _tmp) = make_test_manager();
        let live = mgr.get_player_settings();
        assert_eq!(live.player_bar_over_cover_style, OverCoverStyle::Card);
        assert_eq!(live.player_bar_card_surface, CoverCardSurface::Theme);
        assert_eq!(live.player_bar_card_corners, CoverCardCorners::Square);
        assert_eq!(live.player_bar_card_position, CoverCardPosition::Bottom);

        for (key, val) in [
            ("general.player_bar_over_cover_style", "Bar"),
            ("general.player_bar_card_surface", "Theme"),
            ("general.player_bar_card_corners", "Square"),
            ("general.player_bar_card_position", "Top"),
            ("general.player_bar_card_keys", "Only Active"),
        ] {
            let result = dispatch_interface_tab_setting(
                key,
                SettingValue::Enum {
                    val: val.into(),
                    options: vec![],
                },
                &mut mgr,
            );
            assert!(matches!(result, Some(Ok(_))), "{key}: dispatch claimed it");
        }
        assert!(live.player_bar_over_cover_auto_hide, "Auto-Hide ships on");
        assert!(live.player_bar_card_rating, "Rating Stars ship on");
        assert_eq!(live.player_bar_card_keys, CoverCardKeys::All, "as shipped");
        for key in [
            "general.player_bar_over_cover_auto_hide",
            "general.player_bar_card_rating",
        ] {
            let result = dispatch_interface_tab_setting(key, SettingValue::Bool(false), &mut mgr);
            assert!(matches!(result, Some(Ok(_))), "{key}: dispatch claimed it");
        }
        let live = mgr.get_player_settings();
        assert_eq!(live.player_bar_over_cover_style, OverCoverStyle::Bar);
        assert_eq!(live.player_bar_card_surface, CoverCardSurface::Theme);
        assert_eq!(live.player_bar_card_corners, CoverCardCorners::Square);
        assert_eq!(live.player_bar_card_position, CoverCardPosition::Top);
        assert!(!live.player_bar_over_cover_auto_hide);
        assert!(!live.player_bar_card_rating);
        assert_eq!(live.player_bar_card_keys, CoverCardKeys::OnlyActive);

        let ts: TomlSettings = toml::from_str(
            "player_bar_over_cover_style = \"bar\"\nplayer_bar_card_surface = \"theme\"\n\
             player_bar_card_corners = \"round\"\nplayer_bar_card_position = \"middle\"\nplayer_bar_over_cover_auto_hide = false\n\
             player_bar_card_rating = false\nplayer_bar_card_keys = \"none\"\n",
        )
        .expect("parse [settings]");
        let mut p = PersistedPlayerSettings::default();
        assert!(p.player_bar_over_cover_auto_hide, "absent, it is on");
        assert!(p.player_bar_card_rating, "absent, the stars are on");
        assert_eq!(p.player_bar_card_keys, CoverCardKeys::All, "absent");
        let absent: TomlSettings = toml::from_str("").expect("parse an empty [settings]");
        assert!(absent.player_bar_card_rating, "absent from config.toml, on");
        assert_eq!(absent.player_bar_card_keys, CoverCardKeys::All, "absent");
        apply_toml_interface_tab(&ts, &mut p);
        assert_eq!(p.player_bar_over_cover_style, OverCoverStyle::Bar);
        assert_eq!(p.player_bar_card_surface, CoverCardSurface::Theme);
        assert_eq!(p.player_bar_card_corners, CoverCardCorners::Round);
        assert_eq!(p.player_bar_card_position, CoverCardPosition::Middle);
        assert!(!p.player_bar_over_cover_auto_hide);
        assert!(!p.player_bar_card_rating);
        assert_eq!(p.player_bar_card_keys, CoverCardKeys::None);

        let mut live = crate::types::player_settings::LivePlayerSettings::default();
        live.player_bar_over_cover_style = p.player_bar_over_cover_style;
        live.player_bar_card_surface = p.player_bar_card_surface;
        live.player_bar_card_corners = p.player_bar_card_corners;
        live.player_bar_card_position = p.player_bar_card_position;
        live.player_bar_over_cover_auto_hide = p.player_bar_over_cover_auto_hide;
        live.player_bar_card_rating = p.player_bar_card_rating;
        live.player_bar_card_keys = p.player_bar_card_keys;
        let mut back = TomlSettings::default();
        write_interface_tab_toml(&live, &mut back);
        assert_eq!(back.player_bar_over_cover_style, OverCoverStyle::Bar);
        assert_eq!(back.player_bar_card_surface, CoverCardSurface::Theme);
        assert_eq!(back.player_bar_card_corners, CoverCardCorners::Round);
        assert_eq!(back.player_bar_card_position, CoverCardPosition::Middle);
        assert!(!back.player_bar_over_cover_auto_hide);
        assert!(!back.player_bar_card_rating);
        assert_eq!(back.player_bar_card_keys, CoverCardKeys::None);

        // Every surface reads back from its own word.
        for (word, surface) in [
            ("tinted", CoverCardSurface::Tinted),
            ("frosted", CoverCardSurface::Frosted),
            ("theme", CoverCardSurface::Theme),
        ] {
            let ts: TomlSettings =
                toml::from_str(&format!("player_bar_card_surface = \"{word}\"\n"))
                    .expect("parse [settings]");
            let mut p = PersistedPlayerSettings::default();
            apply_toml_interface_tab(&ts, &mut p);
            assert_eq!(p.player_bar_card_surface, surface, "{word}");
        }
    }

    /// Player Bar Above is the shipped metadata strip. The shipped layout's
    /// Now Playing card stands in for the bar and names the song itself; the
    /// strip names it wherever the bar is back (Theater Mode, Settings, a
    /// layout with no card). `TomlSettings::default()` decides what a sparse
    /// config.toml leaves out and what a missing key loads as, so it has to
    /// name the same mode as `PersistedPlayerSettings::default()` (the
    /// ui_meta literal is held to that one by the parity guard above).
    #[test]
    fn metadata_strip_defaults_to_player_bar_above() {
        assert_eq!(
            PersistedPlayerSettings::default().track_info_display,
            TrackInfoDisplay::PlayerBarAbove
        );
        assert_eq!(
            TomlSettings::default().track_info_display,
            TrackInfoDisplay::PlayerBarAbove
        );
    }

    /// One Strip ships on: with the Top navigation and the Compact toolbar the
    /// tabs and the list's toolbar share one line unless the user turns it off.
    /// A config.toml without the key reads it on; one that says `false` keeps
    /// it off, and the off survives the round trip.
    #[test]
    fn one_strip_ships_on() {
        let (mut mgr, _tmp) = make_test_manager();
        assert!(
            mgr.get_player_settings().nav_one_strip,
            "a fresh install has it on"
        );
        assert!(
            PersistedPlayerSettings::default().nav_one_strip,
            "absent, it is on"
        );
        let absent: TomlSettings = toml::from_str("").expect("parse an empty [settings]");
        assert!(absent.nav_one_strip, "absent from config.toml, on");
        assert!(
            InterfaceSettingsData::default().nav_one_strip,
            "the Settings row's default"
        );

        let result = dispatch_interface_tab_setting(
            "general.nav_one_strip",
            SettingValue::Bool(false),
            &mut mgr,
        );
        assert!(matches!(result, Some(Ok(_))), "dispatch claimed it");
        let live = mgr.get_player_settings();
        assert!(!live.nav_one_strip);

        let ts: TomlSettings = toml::from_str("nav_one_strip = false\n").expect("parse [settings]");
        let mut p = PersistedPlayerSettings::default();
        apply_toml_interface_tab(&ts, &mut p);
        assert!(!p.nav_one_strip, "a config that says false keeps it off");
        let mut back = TomlSettings::default();
        write_interface_tab_toml(&live, &mut back);
        assert!(!back.nav_one_strip, "off writes back off");
    }

    /// Single View Button ships on: a new install's One Strip has the one
    /// button. An off survives the round trip.
    #[test]
    fn the_single_view_button_ships_on() {
        let (mut mgr, _tmp) = make_test_manager();
        assert!(mgr.get_player_settings().nav_view_button, "a fresh install");
        assert!(PersistedPlayerSettings::default().nav_view_button);
        let absent: TomlSettings = toml::from_str("").expect("parse an empty [settings]");
        assert!(!absent.nav_view_button, "absent from config.toml, off");

        let result = dispatch_interface_tab_setting(
            "general.nav_view_button",
            SettingValue::Bool(false),
            &mut mgr,
        );
        assert!(matches!(result, Some(Ok(_))), "dispatch claimed it");
        let live = mgr.get_player_settings();
        assert!(!live.nav_view_button);

        let ts: TomlSettings =
            toml::from_str("nav_view_button = false\n").expect("parse [settings]");
        let mut p = PersistedPlayerSettings::default();
        apply_toml_interface_tab(&ts, &mut p);
        assert!(!p.nav_view_button, "a config that says false turns it off");
        let mut back = TomlSettings::default();
        write_interface_tab_toml(&live, &mut back);
        assert!(!back.nav_view_button, "off writes back off");
    }

    /// The Compact toolbar ships as the default: the one-line strip that never
    /// changes height. A config.toml without the key reads Compact; one that
    /// says `full` keeps the Full bar, and Full survives the round trip.
    #[test]
    fn compact_toolbar_ships_on() {
        let (mut mgr, _tmp) = make_test_manager();
        assert_eq!(
            mgr.get_player_settings().toolbar_style,
            ToolbarStyle::Compact,
            "a fresh install has it"
        );
        assert_eq!(
            PersistedPlayerSettings::default().toolbar_style,
            ToolbarStyle::Compact,
            "absent from redb, Compact"
        );
        let absent: TomlSettings = toml::from_str("").expect("parse an empty [settings]");
        assert_eq!(
            absent.toolbar_style,
            ToolbarStyle::Compact,
            "absent from config.toml, Compact"
        );
        assert_eq!(
            InterfaceSettingsData::from_live(
                &crate::services::settings_tables::shipped_live_settings()
            )
            .toolbar_style,
            "Compact",
            "the Settings row's Reset to Default"
        );

        let result = dispatch_interface_tab_setting(
            "general.toolbar_style",
            SettingValue::Enum {
                val: "Full".to_string(),
                options: vec![],
            },
            &mut mgr,
        );
        assert!(matches!(result, Some(Ok(_))), "dispatch claimed it");
        let live = mgr.get_player_settings();
        assert_eq!(live.toolbar_style, ToolbarStyle::Full);

        let ts: TomlSettings =
            toml::from_str("toolbar_style = \"full\"\n").expect("parse [settings]");
        let mut p = PersistedPlayerSettings::default();
        apply_toml_interface_tab(&ts, &mut p);
        assert_eq!(
            p.toolbar_style,
            ToolbarStyle::Full,
            "a config that says full keeps Full"
        );
        let mut back = TomlSettings::default();
        write_interface_tab_toml(&live, &mut back);
        assert_eq!(
            back.toolbar_style,
            ToolbarStyle::Full,
            "Full writes back Full"
        );
    }
}
