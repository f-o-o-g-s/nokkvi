//! `HotkeyAction` — every bindable action.
//!
//! All per-variant metadata (display name, description, category, default
//! binding, TOML storage key) is declared once via the `define_hotkey_actions!`
//! macro. Adding a hotkey is a single-site edit.

use serde::{Deserialize, Serialize};

use super::{KeyCode, KeyCombo};

/// Generates [`HotkeyAction`] and its metadata methods from a single declarative
/// table. The macro emits:
///
/// - the `pub enum HotkeyAction { … }` definition
/// - `HotkeyAction::ALL` (configurable variants in declaration order)
/// - `HotkeyAction::RESERVED` (reserved variants — fixed bindings, hidden from
///   the settings editor)
/// - `display_name()`, `description()`, `category()`, `default_binding()`,
///   `to_toml_key()`, `from_toml_key()` — each delegated to per-variant data
///
/// Reserved variants always report `"Global"` as their category. Compiler
/// exhaustiveness on every match arm catches missing variants at build time;
/// `from_toml_key` returns `None` for unknown strings.
macro_rules! define_hotkey_actions {
    (
        configurable: [
            $($variant:ident {
                display: $display:literal,
                description: $description:literal,
                category: $category:literal,
                toml_key: $toml_key:literal,
                settings_key: $settings_key:literal,
                default: $default:expr,
            }),* $(,)?
        ],
        reserved: [
            $($reserved:ident {
                display: $r_display:literal,
                description: $r_description:literal,
                toml_key: $r_toml_key:literal,
                settings_key: $r_settings_key:literal,
                default: $r_default:expr,
            }),* $(,)?
        ]
        $(,)?
    ) => {
        /// Every action that can be bound to a hotkey.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum HotkeyAction {
            $($variant,)*
            $($reserved,)*
        }

        impl HotkeyAction {
            /// All user-configurable variants in display order.
            pub const ALL: &'static [HotkeyAction] = &[$(HotkeyAction::$variant,)*];

            /// Reserved actions that are NOT user-configurable but still need
            /// bindings for `lookup()` to find them. These are excluded from
            /// `ALL` so they don't appear in the settings hotkey editor, but
            /// they must be present in the `HotkeyConfig::bindings` map.
            pub const RESERVED: &'static [HotkeyAction] = &[$(HotkeyAction::$reserved,)*];

            /// Human-readable name for display in settings UI.
            pub fn display_name(&self) -> &'static str {
                match self {
                    $(HotkeyAction::$variant => $display,)*
                    $(HotkeyAction::$reserved => $r_display,)*
                }
            }

            /// Brief description of what this action does (shown as subtext in settings).
            pub fn description(&self) -> &'static str {
                match self {
                    $(HotkeyAction::$variant => $description,)*
                    $(HotkeyAction::$reserved => $r_description,)*
                }
            }

            /// Category label for grouping in the settings slot list.
            /// Reserved actions always report `"Global"`.
            pub fn category(&self) -> &'static str {
                match self {
                    $(HotkeyAction::$variant => $category,)*
                    $(HotkeyAction::$reserved => "Global",)*
                }
            }

            /// Default key binding for this action.
            pub fn default_binding(&self) -> KeyCombo {
                match self {
                    $(HotkeyAction::$variant => $default,)*
                    $(HotkeyAction::$reserved => $r_default,)*
                }
            }

            /// Convert to a snake_case TOML key string.
            pub fn to_toml_key(self) -> &'static str {
                match self {
                    $(HotkeyAction::$variant => $toml_key,)*
                    $(HotkeyAction::$reserved => $r_toml_key,)*
                }
            }

            /// Settings UI key string (e.g. `"hotkey.toggle_play"`).
            pub fn settings_key(&self) -> &'static str {
                match self {
                    $(HotkeyAction::$variant => $settings_key,)*
                    $(HotkeyAction::$reserved => $r_settings_key,)*
                }
            }

            /// Parse from a snake_case TOML key string. Returns None for unknown keys.
            pub fn from_toml_key(s: &str) -> Option<HotkeyAction> {
                Some(match s {
                    $($toml_key => HotkeyAction::$variant,)*
                    $($r_toml_key => HotkeyAction::$reserved,)*
                    _ => return None,
                })
            }
        }
    };
}

define_hotkey_actions! {
    configurable: [
        // --- Views ---
        SwitchToQueue {
            display: "Queue",
            description: "Switch to the queue view",
            category: "Views",
            toml_key: "switch_to_queue",
            settings_key: "hotkey.switch_to_queue",
            default: KeyCombo::key(KeyCode::Char('1')),
        },
        SwitchToAlbums {
            display: "Albums",
            description: "Switch to the albums view",
            category: "Views",
            toml_key: "switch_to_albums",
            settings_key: "hotkey.switch_to_albums",
            default: KeyCombo::key(KeyCode::Char('2')),
        },
        SwitchToArtists {
            display: "Artists",
            description: "Switch to the artists view",
            category: "Views",
            toml_key: "switch_to_artists",
            settings_key: "hotkey.switch_to_artists",
            default: KeyCombo::key(KeyCode::Char('3')),
        },
        SwitchToSongs {
            display: "Songs",
            description: "Switch to the songs view",
            category: "Views",
            toml_key: "switch_to_songs",
            settings_key: "hotkey.switch_to_songs",
            default: KeyCombo::key(KeyCode::Char('4')),
        },
        SwitchToGenres {
            display: "Genres",
            description: "Switch to the genres view",
            category: "Views",
            toml_key: "switch_to_genres",
            settings_key: "hotkey.switch_to_genres",
            default: KeyCombo::key(KeyCode::Char('5')),
        },
        SwitchToPlaylists {
            display: "Playlists",
            description: "Switch to the playlists view",
            category: "Views",
            toml_key: "switch_to_playlists",
            settings_key: "hotkey.switch_to_playlists",
            default: KeyCombo::key(KeyCode::Char('6')),
        },
        SwitchToRadios {
            display: "Radios",
            description: "Switch to the internet radios view",
            category: "Views",
            toml_key: "switch_to_radios",
            settings_key: "hotkey.switch_to_radios",
            default: KeyCombo::key(KeyCode::Char('7')),
        },
        SwitchToHistory {
            display: "History",
            description: "Switch to the history view: every play, day by day",
            category: "Views",
            toml_key: "switch_to_history",
            settings_key: "hotkey.switch_to_history",
            default: KeyCombo::key(KeyCode::Char('9')),
        },
        SwitchToStats {
            display: "Stats",
            description: "Switch to the stats view: what your plays add up to",
            category: "Views",
            toml_key: "switch_to_stats",
            settings_key: "hotkey.switch_to_stats",
            default: KeyCombo::key(KeyCode::Char('0')),
        },
        SwitchToHarbour {
            display: "Harbour",
            description: "Switch to the Harbour home view",
            category: "Views",
            toml_key: "switch_to_harbour",
            settings_key: "hotkey.switch_to_harbour",
            default: KeyCombo::key(KeyCode::Char('8')),
        },
        SwitchToSettings {
            display: "Settings",
            description: "Open the settings panel",
            category: "Views",
            toml_key: "switch_to_settings",
            settings_key: "hotkey.switch_to_settings",
            default: KeyCombo::key(KeyCode::Char('`')),
        },
        ToggleTheater {
            display: "Theater Mode",
            description: "Show only the now-playing panel; the player slides in when the mouse moves",
            category: "Views",
            toml_key: "toggle_theater",
            settings_key: "hotkey.toggle_theater",
            default: KeyCombo::key(KeyCode::F11),
        },
        SwitchAccount {
            display: "Switch Account",
            description: "Open the account switcher: your saved servers and users",
            category: "Views",
            toml_key: "switch_account",
            settings_key: "hotkey.switch_account",
            default: KeyCombo::shift(KeyCode::Char('u')),
        },
        // Window zoom (the Interface Scale). `=` covers the key that types
        // `+` shifted and the numpad's `+`, which binds as `=` by the US
        // shift map; the Shift chord is the reserved `ZoomInShifted`.
        ZoomIn {
            display: "Zoom In",
            description: "Draw the whole window 10% bigger (Interface Scale, up to 200%)",
            category: "Views",
            toml_key: "zoom_in",
            settings_key: "hotkey.zoom_in",
            default: KeyCombo::ctrl(KeyCode::Char('=')),
        },
        ZoomOut {
            display: "Zoom Out",
            description: "Draw the whole window 10% smaller (Interface Scale, down to 50%)",
            category: "Views",
            toml_key: "zoom_out",
            settings_key: "hotkey.zoom_out",
            default: KeyCombo::ctrl(KeyCode::Char('-')),
        },
        ZoomReset {
            display: "Reset Zoom",
            description: "Draw the window at its normal size again (Interface Scale 100%)",
            category: "Views",
            toml_key: "zoom_reset",
            settings_key: "hotkey.zoom_reset",
            default: KeyCombo::ctrl(KeyCode::Char('0')),
        },

        // --- Playback ---
        TogglePlay {
            display: "Play / Pause",
            description: "Play or pause the current track",
            category: "Playback",
            toml_key: "toggle_play",
            settings_key: "hotkey.toggle_play",
            default: KeyCombo::key(KeyCode::Space),
        },
        ToggleRandom {
            display: "Toggle Random",
            description: "Toggle random/shuffle mode",
            category: "Playback",
            toml_key: "toggle_random",
            settings_key: "hotkey.toggle_random",
            default: KeyCombo::key(KeyCode::Char('x')),
        },
        ToggleRepeat {
            display: "Toggle Repeat",
            description: "Cycle repeat mode (off → one → queue)",
            category: "Playback",
            toml_key: "toggle_repeat",
            settings_key: "hotkey.toggle_repeat",
            default: KeyCombo::key(KeyCode::Char('z')),
        },
        ToggleConsume {
            display: "Toggle Consume",
            description: "Toggle consume mode (remove after play)",
            category: "Playback",
            toml_key: "toggle_consume",
            settings_key: "hotkey.toggle_consume",
            default: KeyCombo::key(KeyCode::Char('c')),
        },
        ToggleAutoplay {
            display: "Toggle Autoplay",
            description: "Toggle Autoplay (add similar songs when the queue runs low)",
            category: "Playback",
            toml_key: "toggle_autoplay",
            settings_key: "hotkey.toggle_autoplay",
            default: KeyCombo::key(KeyCode::Char('a')),
        },
        TogglePrivateMode {
            display: "Private Mode",
            description: "Stop reporting what you play (scrobbles, play counts, now playing, Discord) until you turn it off or quit",
            category: "Playback",
            toml_key: "toggle_private_mode",
            settings_key: "hotkey.toggle_private_mode",
            default: KeyCombo::ctrl(KeyCode::Char('p')),
        },
        ToggleSoundEffects {
            display: "Toggle SFX",
            description: "Enable or disable sound effects",
            category: "Playback",
            toml_key: "toggle_sound_effects",
            settings_key: "hotkey.toggle_sfx",
            default: KeyCombo::key(KeyCode::Char('s')),
        },
        CycleVisualization {
            display: "Cycle Visualizer",
            description: "Cycle visualizer (off → bars → lines → scope → MilkDrop)",
            category: "Playback",
            toml_key: "cycle_visualization",
            settings_key: "hotkey.cycle_vis",
            default: KeyCombo::key(KeyCode::Char('v')),
        },
        NextVisualizerPreset {
            display: "Next Preset",
            description: "MilkDrop: jump to another preset",
            category: "Playback",
            toml_key: "next_visualizer_preset",
            settings_key: "hotkey.next_preset",
            default: KeyCombo::key(KeyCode::Char('n')),
        },
        PreviousVisualizerPreset {
            display: "Previous Preset",
            description: "MilkDrop: go back to the preset before this one",
            category: "Playback",
            toml_key: "previous_visualizer_preset",
            settings_key: "hotkey.previous_preset",
            default: KeyCombo::key(KeyCode::Char('p')),
        },
        ToggleVisualizerPresetLock {
            display: "Lock Preset",
            description: "MilkDrop: keep the current preset until unlocked",
            category: "Playback",
            toml_key: "toggle_visualizer_preset_lock",
            settings_key: "hotkey.lock_preset",
            default: KeyCombo::shift(KeyCode::Char('m')),
        },
        ChooseVisualizerPreset {
            display: "Choose Preset",
            description: "MilkDrop: pick a preset from the full list",
            category: "Playback",
            toml_key: "choose_visualizer_preset",
            settings_key: "hotkey.choose_preset",
            default: KeyCombo::key(KeyCode::Char('m')),
        },
        ToggleEqModal {
            display: "Toggle Equalizer",
            description: "Open or close the 10-band graphic equalizer",
            category: "Playback",
            toml_key: "toggle_eq_modal",
            settings_key: "hotkey.toggle_eq_modal",
            default: KeyCombo::key(KeyCode::Char('q')),
        },
        OpenTrawl {
            display: "Open Trawl",
            description: "Open the Trawl mix-builder modal",
            category: "Playback",
            toml_key: "open_trawl",
            settings_key: "hotkey.open_trawl",
            default: KeyCombo::key(KeyCode::Char('t')),
        },
        ToggleCrossfade {
            display: "Toggle Crossfade",
            description: "Enable or disable gapless crossfading",
            category: "Playback",
            toml_key: "toggle_crossfade",
            settings_key: "hotkey.toggle_crossfade",
            default: KeyCombo::key(KeyCode::Char('f')),
        },
        ToggleLyrics {
            display: "Toggle Lyrics",
            description: "Show or hide lyrics over the Queue cover (in Auto, for the playing song only)",
            category: "Playback",
            toml_key: "toggle_lyrics",
            settings_key: "hotkey.toggle_lyrics",
            default: KeyCombo::key(KeyCode::Char('l')),
        },
        ToggleBitPerfect {
            display: "Toggle Bit-Perfect",
            description: "Enable or disable bit-perfect output (disables crossfade)",
            category: "Playback",
            toml_key: "toggle_bit_perfect",
            settings_key: "hotkey.toggle_bit_perfect",
            default: KeyCombo::key(KeyCode::Char('b')),
        },
        SeekBackward {
            display: "Seek Backward",
            description: "Jump back by the seek step · previous value in Settings and on the picked Trawl filter",
            category: "Playback",
            toml_key: "seek_backward",
            settings_key: "hotkey.seek_backward",
            default: KeyCombo::key(KeyCode::ArrowLeft),
        },
        SeekForward {
            display: "Seek Forward",
            description: "Jump ahead by the seek step · next value in Settings and on the picked Trawl filter",
            category: "Playback",
            toml_key: "seek_forward",
            settings_key: "hotkey.seek_forward",
            default: KeyCombo::key(KeyCode::ArrowRight),
        },

        // --- Slot list navigation (category: "Navigation") ---
        SlotListUp {
            display: "List Up",
            description: "Move up in the list",
            category: "Navigation",
            toml_key: "slot_list_up",
            settings_key: "hotkey.slot_list_up",
            default: KeyCombo::key(KeyCode::Backspace),
        },
        SlotListDown {
            display: "List Down",
            description: "Move down in the list",
            category: "Navigation",
            toml_key: "slot_list_down",
            settings_key: "hotkey.slot_list_down",
            default: KeyCombo::key(KeyCode::Tab),
        },
        Activate {
            display: "Activate / Enter",
            description: "Activate the focused item",
            category: "Navigation",
            toml_key: "activate",
            settings_key: "hotkey.activate",
            default: KeyCombo::key(KeyCode::Enter),
        },
        ExpandCenter {
            display: "Expand / Collapse",
            description: "Expand/collapse item. Works in albums/artists/playlists/genres/harbour only.",
            category: "Navigation",
            toml_key: "expand_center",
            settings_key: "hotkey.expand_center",
            default: KeyCombo::shift(KeyCode::Enter),
        },
        ShufflePlay {
            display: "Shuffle Play",
            description: "Shuffle-play the focused item or selection (forced shuffle, ignores the Enter setting).",
            category: "Navigation",
            toml_key: "shuffle_play",
            settings_key: "hotkey.shuffle_play",
            default: KeyCombo::ctrl(KeyCode::Enter),
        },
        FocusNavigation {
            display: "Focus Navigation",
            description: "Highlight the view tabs: arrows move, Enter opens, Escape returns (a TV remote's Menu button)",
            category: "Navigation",
            toml_key: "focus_navigation",
            settings_key: "hotkey.focus_navigation",
            default: KeyCombo::key(KeyCode::Menu),
        },

        // --- Browse / panel actions (category: "Navigation") ---
        ToggleBrowsingPanel {
            display: "Library Browser",
            description: "Toggle library browser beside queue",
            category: "Navigation",
            toml_key: "toggle_browsing_panel",
            settings_key: "hotkey.toggle_browsing_panel",
            default: KeyCombo::ctrl(KeyCode::Char('e')),
        },
        EditLayout {
            display: "Edit Layout",
            description: "Open or close the layout editor: split the window into panes and pin views and panels to them",
            category: "Navigation",
            toml_key: "edit_layout",
            settings_key: "hotkey.edit_layout",
            default: KeyCombo::ctrl(KeyCode::Char('l')),
        },
        FocusPaneLeft {
            display: "Focus Pane Left",
            description: "Move the keyboard to the pane on the left (pane layouts)",
            category: "Navigation",
            toml_key: "focus_pane_left",
            settings_key: "hotkey.focus_pane_left",
            default: KeyCombo::ctrl(KeyCode::ArrowLeft),
        },
        FocusPaneRight {
            display: "Focus Pane Right",
            description: "Move the keyboard to the pane on the right (pane layouts)",
            category: "Navigation",
            toml_key: "focus_pane_right",
            settings_key: "hotkey.focus_pane_right",
            default: KeyCombo::ctrl(KeyCode::ArrowRight),
        },
        FocusPaneUp {
            display: "Focus Pane Up",
            description: "Move the keyboard to the pane above (pane layouts)",
            category: "Navigation",
            toml_key: "focus_pane_up",
            settings_key: "hotkey.focus_pane_up",
            default: KeyCombo::ctrl(KeyCode::ArrowUp),
        },
        FocusPaneDown {
            display: "Focus Pane Down",
            description: "Move the keyboard to the pane below (pane layouts)",
            category: "Navigation",
            toml_key: "focus_pane_down",
            settings_key: "hotkey.focus_pane_down",
            default: KeyCombo::ctrl(KeyCode::ArrowDown),
        },
        NextPaneTab {
            display: "Next Pane Tab",
            description: "Show the next tab of a pane that holds several panels (pane layouts)",
            category: "Navigation",
            toml_key: "next_pane_tab",
            settings_key: "hotkey.next_pane_tab",
            default: KeyCombo::ctrl(KeyCode::Tab),
        },
        PrevPaneTab {
            display: "Previous Pane Tab",
            description: "Show the previous tab of a pane that holds several panels (pane layouts)",
            category: "Navigation",
            toml_key: "prev_pane_tab",
            settings_key: "hotkey.prev_pane_tab",
            default: KeyCombo {
                shift: true,
                ..KeyCombo::ctrl(KeyCode::Tab)
            },
        },
        CenterOnPlaying {
            display: "Center on Playing",
            description: "Scroll to the currently playing track",
            category: "Navigation",
            toml_key: "center_on_playing",
            settings_key: "hotkey.center_playing",
            default: KeyCombo::shift(KeyCode::Char('c')),
        },
        FocusSearch {
            display: "Search",
            description: "Focus the search input field",
            category: "Navigation",
            toml_key: "focus_search",
            settings_key: "hotkey.focus_search",
            default: KeyCombo::key(KeyCode::Char('/')),
        },

        // --- Item actions ---
        ToggleStar {
            display: "Toggle Love",
            description: "Love/unlove · Navidrome star API",
            category: "Item Actions",
            toml_key: "toggle_star",
            settings_key: "hotkey.toggle_star",
            default: KeyCombo::shift(KeyCode::Char('l')),
        },
        AddToQueue {
            display: "Add to Queue",
            description: "Add focused album/song to the queue",
            category: "Item Actions",
            toml_key: "add_to_queue",
            settings_key: "hotkey.add_to_queue",
            default: KeyCombo::shift(KeyCode::Char('a')),
        },
        RemoveFromQueue {
            display: "Remove from Queue",
            description: "Remove the focused or selected songs from the queue, or from the playlist being edited",
            category: "Item Actions",
            toml_key: "remove_from_queue",
            settings_key: "hotkey.remove_from_queue",
            default: KeyCombo::ctrl(KeyCode::Char('d')),
        },
        ClearQueue {
            display: "Clear Queue",
            description: "Clear the entire queue",
            category: "Item Actions",
            toml_key: "clear_queue",
            settings_key: "hotkey.clear_queue",
            default: KeyCombo::shift(KeyCode::Char('d')),
        },
        IncreaseRating {
            display: "Increase Rating",
            description: "Increase rating by one star",
            category: "Item Actions",
            toml_key: "increase_rating",
            settings_key: "hotkey.increase_rating",
            default: KeyCombo::key(KeyCode::Char('=')),
        },
        DecreaseRating {
            display: "Decrease Rating",
            description: "Decrease rating by one star",
            category: "Item Actions",
            toml_key: "decrease_rating",
            settings_key: "hotkey.decrease_rating",
            default: KeyCombo::key(KeyCode::Char('-')),
        },
        GetInfo {
            display: "Get Info",
            description: "Show info for the focused item",
            category: "Item Actions",
            toml_key: "get_info",
            settings_key: "hotkey.get_info",
            default: KeyCombo::shift(KeyCode::Char('i')),
        },
        FindSimilar {
            display: "Find Similar",
            description: "Find similar songs for the playing track",
            category: "Item Actions",
            toml_key: "find_similar",
            settings_key: "hotkey.find_similar",
            default: KeyCombo::shift(KeyCode::Char('s')),
        },
        FindTopSongs {
            display: "Top Songs",
            description: "Show top songs for the playing track's artist",
            category: "Item Actions",
            toml_key: "find_top_songs",
            settings_key: "hotkey.find_top_songs",
            default: KeyCombo::shift(KeyCode::Char('t')),
        },
        SimilarArtists {
            display: "Similar Artists",
            description: "Show similar artists for the focused item's artist",
            category: "Item Actions",
            toml_key: "similar_artists",
            settings_key: "hotkey.similar_artists",
            default: KeyCombo::shift(KeyCode::Char('r')),
        },
        InstantMix {
            display: "Instant Mix",
            description: "Play a mix of songs like the focused item, or like the selection",
            category: "Item Actions",
            toml_key: "instant_mix",
            settings_key: "hotkey.instant_mix",
            default: KeyCombo::ctrl(KeyCode::Char('m')),
        },
        MoveTrackUp {
            display: "Move Track Up",
            description: "Move centered track up in queue",
            category: "Item Actions",
            toml_key: "move_track_up",
            settings_key: "hotkey.move_track_up",
            default: KeyCombo::shift(KeyCode::ArrowUp),
        },
        MoveTrackDown {
            display: "Move Track Down",
            description: "Move centered track down in queue",
            category: "Item Actions",
            toml_key: "move_track_down",
            settings_key: "hotkey.move_track_down",
            default: KeyCombo::shift(KeyCode::ArrowDown),
        },
        SaveQueueAsPlaylist {
            display: "Save Queue as Playlist",
            description: "Open save-as-playlist dialog for the queue",
            category: "Item Actions",
            toml_key: "save_queue_as_playlist",
            settings_key: "hotkey.save_queue_as_playlist",
            default: KeyCombo::ctrl(KeyCode::Char('s')),
        },
        TrawlSaveAsPlaylist {
            display: "Trawl: Save Mix as Playlist",
            description: "Save the Trawl mix as an ordinary playlist (mix builder only)",
            category: "Item Actions",
            toml_key: "trawl_save_as_playlist",
            settings_key: "hotkey.trawl_save_as_playlist",
            default: KeyCombo::shift(KeyCode::Char('p')),
        },
        NewSmartPlaylist {
            display: "New Smart Playlist",
            description: "Open the smart-playlist rules editor on a new playlist",
            category: "Item Actions",
            toml_key: "new_smart_playlist",
            settings_key: "hotkey.new_smart_playlist",
            default: KeyCombo::shift(KeyCode::Char('n')),
        },
        EditCenteredPlaylist {
            display: "Edit Centered Playlist",
            description: "Edit the centered playlist · rules editor for smart, track editor for regular",
            category: "Item Actions",
            toml_key: "edit_centered_playlist",
            settings_key: "hotkey.edit_centered_playlist",
            default: KeyCombo::key(KeyCode::Char('e')),
        },

        // --- Sort & view ---
        PrevSortMode {
            display: "Previous Sort Mode",
            description: "Cycle sort mode backward · previous value on the picked Trawl filter",
            category: "Sort & View",
            toml_key: "prev_sort_mode",
            settings_key: "hotkey.cycle_view_left",
            default: KeyCombo::shift(KeyCode::ArrowLeft),
        },
        NextSortMode {
            display: "Next Sort Mode",
            description: "Cycle sort mode forward · next value on the picked Trawl filter",
            category: "Sort & View",
            toml_key: "next_sort_mode",
            settings_key: "hotkey.cycle_view_right",
            default: KeyCombo::shift(KeyCode::ArrowRight),
        },
        ToggleSortOrder {
            display: "Sort Asc / Desc",
            description: "Toggle ascending/descending sort",
            category: "Sort & View",
            toml_key: "toggle_sort_order",
            settings_key: "hotkey.toggle_sort_order",
            default: KeyCombo::key(KeyCode::PageUp),
        },
        RefreshView {
            display: "Refresh View",
            description: "Reload current view data from the server",
            category: "Sort & View",
            toml_key: "refresh_view",
            settings_key: "hotkey.refresh_view",
            default: KeyCombo::key(KeyCode::Char('r')),
        },
        Roulette {
            display: "Roulette",
            description: "Spin the wheel and play a random item from the current view",
            category: "Sort & View",
            toml_key: "roulette",
            settings_key: "hotkey.roulette",
            default: KeyCombo::ctrl(KeyCode::Char('r')),
        },

        // --- Settings edit ---
        EditUp {
            display: "Edit Value Up",
            description: "Toggle setting on · enable field · elsewhere, move up the list",
            category: "Settings Edit",
            toml_key: "edit_up",
            settings_key: "hotkey.edit_up",
            default: KeyCombo::key(KeyCode::ArrowUp),
        },
        EditDown {
            display: "Edit Value Down",
            description: "Toggle setting off · disable field · elsewhere, move down the list",
            category: "Settings Edit",
            toml_key: "edit_down",
            settings_key: "hotkey.edit_down",
            default: KeyCombo::key(KeyCode::ArrowDown),
        },
        SettingsCategoryNext {
            display: "Next Settings Category",
            description: "Move to the next settings category · pick the next Trawl filter",
            category: "Navigation",
            toml_key: "settings_category_next",
            settings_key: "hotkey.settings_category_next",
            default: KeyCombo::shift(KeyCode::Tab),
        },
        SettingsCategoryPrev {
            display: "Previous Settings Category",
            description: "Move to the previous settings category · pick the previous Trawl filter",
            category: "Navigation",
            toml_key: "settings_category_prev",
            settings_key: "hotkey.settings_category_prev",
            default: KeyCombo::shift(KeyCode::Backspace),
        },
    ],
    reserved: [
        Escape {
            display: "Escape / Back",
            description: "Close overlay, clear search, or go back",
            toml_key: "escape",
            settings_key: "hotkey.escape",
            default: KeyCombo::key(KeyCode::Escape),
        },
        ResetToDefault {
            display: "Reset to Default",
            description: "Reset focused setting to its default value",
            toml_key: "reset_to_default",
            settings_key: "hotkey.reset_to_default",
            default: KeyCombo::key(KeyCode::Delete),
        },
        // The media keys and a remote's Home key. Each has one meaning, so
        // they're fixed like Escape. A desktop that binds the media keys
        // itself (Plasma, GNOME, a compositor keybind) keeps them, and nokkvi
        // gets the press through MPRIS instead.
        MediaPlayPause {
            display: "Play / Pause (media key)",
            description: "Toggle playback from a media keyboard or remote",
            toml_key: "media_play_pause",
            settings_key: "hotkey.media_play_pause",
            default: KeyCombo::key(KeyCode::MediaPlayPause),
        },
        MediaPause {
            display: "Pause (media key)",
            description: "Pause playback from a media keyboard or remote",
            toml_key: "media_pause",
            settings_key: "hotkey.media_pause",
            default: KeyCombo::key(KeyCode::MediaPause),
        },
        MediaStop {
            display: "Stop (media key)",
            description: "Stop playback from a media keyboard or remote",
            toml_key: "media_stop",
            settings_key: "hotkey.media_stop",
            default: KeyCombo::key(KeyCode::MediaStop),
        },
        MediaNextTrack {
            display: "Next Track (media key)",
            description: "Skip to the next track from a media keyboard or remote",
            toml_key: "media_next_track",
            settings_key: "hotkey.media_next_track",
            default: KeyCombo::key(KeyCode::MediaNext),
        },
        MediaPreviousTrack {
            display: "Previous Track (media key)",
            description: "Go to the previous track from a media keyboard or remote",
            toml_key: "media_previous_track",
            settings_key: "hotkey.media_previous_track",
            default: KeyCombo::key(KeyCode::MediaPrevious),
        },
        // Ctrl+Shift+= is what "Ctrl and +" is on a US keyboard, the chord
        // browsers also take for zooming in, fixed beside the configurable
        // Zoom In like the media keys beside Play / Pause.
        ZoomInShifted {
            display: "Zoom In (Ctrl+Shift+=)",
            description: "Draw the whole window 10% bigger",
            toml_key: "zoom_in_shifted",
            settings_key: "hotkey.zoom_in_shifted",
            default: KeyCombo {
                shift: true,
                ..KeyCombo::ctrl(KeyCode::Char('='))
            },
        },
        GoHome {
            display: "Home (remote)",
            description: "Go to Harbour from a remote's Home key",
            toml_key: "go_home",
            settings_key: "hotkey.go_home",
            default: KeyCombo::key(KeyCode::HomePage),
        },
    ]
}
