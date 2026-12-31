//! Global Hotkey Handlers
//!
//! Application-wide keyboard shortcuts that work regardless of current view.
//! Uses `HotkeyConfig` for configurable bindings instead of hardcoded match arms.

use iced::{keyboard, widget::pane_grid::Direction};
use nokkvi_data::types::{
    hotkey_config::{HotkeyAction, HotkeyConfig, KeyCode, KeyCombo},
    player_settings::ZoomStep,
};

use crate::{
    Message, View,
    app_message::{
        HotkeyMessage, LayoutMessage, NavigationMessage, PlaybackMessage, SlotListMessage,
        SplitViewMessage,
    },
};

/// Convert an iced keyboard key to our `KeyCode` enum.
/// Returns `None` for keys we don't support binding to.
///
/// By the time a live press gets here, the keyboard subscription has already
/// rewritten a character the active layout can't bind (a Cyrillic letter, an
/// AZERTY digit-row symbol) to the US-QWERTY character at that position
/// (`super::layout_independent_key`), so bindings work on every layout.
///
/// Also maps a US shifted symbol to its base key (`$` → `4`, the US shift
/// map). iced reports the key without modifiers, so a US layout never gets
/// here with one: the table only sees a symbol another Latin layout types
/// unshifted, and there it maps by US positions, so AZERTY's `$` key fires
/// the `4` binding (Songs). Those keys are `KNOWN_MISFIRES` in
/// `layout::xkb_tests`.
pub(crate) fn iced_key_to_keycode(key: &keyboard::Key) -> Option<KeyCode> {
    use keyboard::key;
    match key {
        keyboard::Key::Character(c) => {
            let ch = c.chars().next()?;
            // Map shifted symbols back to their unshifted base key so that
            // bindings like `Shift + 4` work regardless of whether iced
            // reports the character as '4' or '$'.
            let base = match ch {
                '!' => '1',
                '@' => '2',
                '#' => '3',
                '$' => '4',
                '%' => '5',
                '^' => '6',
                '&' => '7',
                '*' => '8',
                '(' => '9',
                ')' => '0',
                '_' => '-',
                '+' => '=',
                '~' => '`',
                '{' => '[',
                '}' => ']',
                '|' => '\\',
                ':' => ';',
                '"' => '\'',
                '<' => ',',
                '>' => '.',
                '?' => '/',
                other => other.to_lowercase().next().unwrap_or(other),
            };
            Some(KeyCode::Char(base))
        }
        keyboard::Key::Named(named) => match named {
            key::Named::Space => Some(KeyCode::Space),
            key::Named::Enter => Some(KeyCode::Enter),
            key::Named::Escape => Some(KeyCode::Escape),
            key::Named::Backspace => Some(KeyCode::Backspace),
            key::Named::Tab => Some(KeyCode::Tab),
            key::Named::ArrowUp => Some(KeyCode::ArrowUp),
            key::Named::ArrowDown => Some(KeyCode::ArrowDown),
            key::Named::ArrowLeft => Some(KeyCode::ArrowLeft),
            key::Named::ArrowRight => Some(KeyCode::ArrowRight),
            key::Named::PageUp => Some(KeyCode::PageUp),
            key::Named::PageDown => Some(KeyCode::PageDown),
            key::Named::Home => Some(KeyCode::Home),
            key::Named::End => Some(KeyCode::End),
            key::Named::Delete => Some(KeyCode::Delete),
            key::Named::Insert => Some(KeyCode::Insert),
            key::Named::F1 => Some(KeyCode::F1),
            key::Named::F2 => Some(KeyCode::F2),
            key::Named::F3 => Some(KeyCode::F3),
            key::Named::F4 => Some(KeyCode::F4),
            key::Named::F5 => Some(KeyCode::F5),
            key::Named::F6 => Some(KeyCode::F6),
            key::Named::F7 => Some(KeyCode::F7),
            key::Named::F8 => Some(KeyCode::F8),
            key::Named::F9 => Some(KeyCode::F9),
            key::Named::F10 => Some(KeyCode::F10),
            key::Named::F11 => Some(KeyCode::F11),
            key::Named::F12 => Some(KeyCode::F12),
            key::Named::ContextMenu => Some(KeyCode::Menu),
            key::Named::BrowserHome | key::Named::GoHome => Some(KeyCode::HomePage),
            key::Named::BrowserSearch => Some(KeyCode::Search),
            key::Named::BrowserFavorites => Some(KeyCode::Favorites),
            key::Named::BrowserForward => Some(KeyCode::Forward),
            key::Named::BrowserRefresh => Some(KeyCode::Refresh),
            // winit's Linux backend reports the usual play/pause key
            // (`XF86AudioPlay`) as MediaPlay.
            key::Named::MediaPlay | key::Named::MediaPlayPause => Some(KeyCode::MediaPlayPause),
            key::Named::MediaPause => Some(KeyCode::MediaPause),
            key::Named::MediaStop => Some(KeyCode::MediaStop),
            key::Named::MediaTrackNext => Some(KeyCode::MediaNext),
            key::Named::MediaTrackPrevious => Some(KeyCode::MediaPrevious),
            key::Named::MediaRewind => Some(KeyCode::MediaRewind),
            key::Named::MediaFastForward => Some(KeyCode::MediaFastForward),
            key::Named::AudioVolumeUp => Some(KeyCode::VolumeUp),
            key::Named::AudioVolumeDown => Some(KeyCode::VolumeDown),
            key::Named::AudioVolumeMute => Some(KeyCode::VolumeMute),
            _ => None,
        },
        keyboard::Key::Unidentified => None,
    }
}

/// [`iced_key_to_keycode`], plus a key iced has no name for, bound by its Linux
/// input-event code (`unnamed`, from [`super::unnamed_key_code`]).
pub(crate) fn key_press_to_keycode(key: &keyboard::Key, unnamed: Option<u32>) -> Option<KeyCode> {
    iced_key_to_keycode(key).or_else(|| unnamed.map(KeyCode::Native))
}

/// Whether a held key's repeats run its action again. Exhaustive on purpose,
/// like `theater_key_policy`: a new action fails to compile until someone
/// decides whether holding its key should repeat it.
///
/// A held key repeats about 25 times a second. That is the point for moving
/// through something step by step: list movement, a seek, a rating, the
/// zoom, moving a track, the Settings arrows and categories. Everything else
/// acts once per press: a toggle held down flipped back and forth (Space
/// played and paused, Shift+L starred and unstarred with a server call each
/// time), and the rest would repeat a server call, a toast or a view change
/// for nothing. `handle_key` drops the repeats of the actions that answer
/// `false`, after the intercepts that read the literal keys (the EQ table,
/// the rules editor, the pickers), which keep theirs.
pub(crate) const fn repeats_while_held(action: HotkeyAction) -> bool {
    use HotkeyAction as A;
    match action {
        A::SlotListUp
        | A::SlotListDown
        | A::SeekBackward
        | A::SeekForward
        | A::IncreaseRating
        | A::DecreaseRating
        | A::ZoomIn
        | A::ZoomInShifted
        | A::ZoomOut
        | A::MoveTrackUp
        | A::MoveTrackDown
        | A::EditUp
        | A::EditDown
        | A::SettingsCategoryNext
        | A::SettingsCategoryPrev => true,
        A::SwitchToQueue
        | A::SwitchToAlbums
        | A::SwitchToArtists
        | A::SwitchToSongs
        | A::SwitchToGenres
        | A::SwitchToPlaylists
        | A::SwitchToRadios
        | A::SwitchToHistory
        | A::SwitchToStats
        | A::SwitchToHarbour
        | A::GoHome
        | A::SwitchToSettings
        | A::FocusSearch
        | A::ToggleBrowsingPanel
        | A::EditLayout
        | A::CenterOnPlaying
        | A::OpenTrawl
        | A::Roulette
        | A::NewSmartPlaylist
        | A::RefreshView
        | A::SaveQueueAsPlaylist
        | A::FindSimilar
        | A::FindTopSongs
        | A::FocusNavigation
        | A::TogglePlay
        | A::ToggleRandom
        | A::ToggleRepeat
        | A::ToggleConsume
        | A::ToggleAutoplay
        | A::TogglePrivateMode
        | A::ToggleSoundEffects
        | A::CycleVisualization
        | A::NextVisualizerPreset
        | A::PreviousVisualizerPreset
        | A::ToggleVisualizerPresetLock
        | A::ChooseVisualizerPreset
        | A::ToggleEqModal
        | A::ToggleCrossfade
        | A::ToggleLyrics
        | A::ToggleBitPerfect
        | A::ToggleTheater
        | A::SwitchAccount
        | A::Escape
        | A::MediaPlayPause
        | A::MediaPause
        | A::MediaStop
        | A::MediaNextTrack
        | A::MediaPreviousTrack
        // Each pane is a deliberate step: a held key would overshoot.
        | A::FocusPaneLeft
        | A::FocusPaneRight
        | A::FocusPaneUp
        | A::FocusPaneDown
        | A::NextPaneTab
        | A::PrevPaneTab
        | A::ZoomReset
        | A::Activate
        | A::ExpandCenter
        | A::ShufflePlay
        | A::AddToQueue
        | A::RemoveFromQueue
        | A::ClearQueue
        | A::ToggleStar
        | A::GetInfo
        | A::SimilarArtists
        | A::InstantMix
        | A::TrawlSaveAsPlaylist
        | A::EditCenteredPlaylist
        // A sort change reloads the list from the server.
        | A::PrevSortMode
        | A::NextSortMode
        | A::ToggleSortOrder
        | A::ResetToDefault => false,
    }
}

/// Convert a `HotkeyAction` to the corresponding `Message`.
pub(crate) fn action_to_message(action: HotkeyAction) -> Message {
    match action {
        // Navigation
        HotkeyAction::SwitchToQueue => {
            Message::Navigation(NavigationMessage::SwitchView(View::Queue))
        }
        HotkeyAction::SwitchToAlbums => {
            Message::Navigation(NavigationMessage::SwitchView(View::Albums))
        }
        HotkeyAction::SwitchToArtists => {
            Message::Navigation(NavigationMessage::SwitchView(View::Artists))
        }
        HotkeyAction::SwitchToSongs => {
            Message::Navigation(NavigationMessage::SwitchView(View::Songs))
        }
        HotkeyAction::SwitchToGenres => {
            Message::Navigation(NavigationMessage::SwitchView(View::Genres))
        }
        HotkeyAction::SwitchToPlaylists => {
            Message::Navigation(NavigationMessage::SwitchView(View::Playlists))
        }
        HotkeyAction::SwitchToRadios => {
            Message::Navigation(NavigationMessage::SwitchView(View::Radios))
        }
        HotkeyAction::SwitchToHistory => {
            Message::Navigation(NavigationMessage::SwitchView(View::History))
        }
        HotkeyAction::SwitchToStats => {
            Message::Navigation(NavigationMessage::SwitchView(View::Stats))
        }
        HotkeyAction::SwitchToHarbour
        // A remote's Home key: Harbour is nokkvi's home view.
        | HotkeyAction::GoHome => Message::Navigation(NavigationMessage::SwitchView(View::Harbour)),
        HotkeyAction::SwitchToSettings => Message::ToggleSettings,
        HotkeyAction::ToggleTheater => Message::Theater(crate::app_message::TheaterMessage::Toggle),
        HotkeyAction::SwitchAccount => Message::AccountPicker(
            crate::widgets::account_picker::AccountPickerMessage::Open,
        ),
        HotkeyAction::ZoomIn
        // "Ctrl and +" on a US keyboard, fixed beside the configurable key.
        | HotkeyAction::ZoomInShifted => Message::Hotkey(HotkeyMessage::Zoom(ZoomStep::In)),
        HotkeyAction::ZoomOut => Message::Hotkey(HotkeyMessage::Zoom(ZoomStep::Out)),
        HotkeyAction::ZoomReset => Message::Hotkey(HotkeyMessage::Zoom(ZoomStep::Reset)),
        // Playback
        HotkeyAction::TogglePlay
        // The media keys' play/pause, fixed beside the configurable key.
        | HotkeyAction::MediaPlayPause => Message::Playback(PlaybackMessage::TogglePlay),
        HotkeyAction::MediaPause => Message::Playback(PlaybackMessage::Pause),
        HotkeyAction::MediaStop => Message::Playback(PlaybackMessage::Stop),
        HotkeyAction::MediaNextTrack => Message::Playback(PlaybackMessage::NextTrack),
        HotkeyAction::MediaPreviousTrack => Message::Playback(PlaybackMessage::PrevTrack),
        HotkeyAction::ToggleRandom => Message::Playback(PlaybackMessage::ToggleRandom),
        HotkeyAction::ToggleRepeat => Message::Playback(PlaybackMessage::ToggleRepeat),
        HotkeyAction::ToggleConsume => Message::Playback(PlaybackMessage::ToggleConsume),
        HotkeyAction::TogglePrivateMode => {
            Message::Playback(PlaybackMessage::TogglePrivateMode)
        }
        HotkeyAction::ToggleAutoplay => Message::Playback(PlaybackMessage::ToggleAutoplay),
        HotkeyAction::ToggleSoundEffects => Message::Playback(PlaybackMessage::ToggleSoundEffects),
        HotkeyAction::CycleVisualization => Message::Playback(PlaybackMessage::CycleVisualization),
        HotkeyAction::NextVisualizerPreset => Message::Milkdrop(
            crate::app_message::MilkdropMessage::Control(crate::app_message::MilkdropControl::Next),
        ),
        HotkeyAction::PreviousVisualizerPreset => {
            Message::Milkdrop(crate::app_message::MilkdropMessage::Control(
                crate::app_message::MilkdropControl::Previous,
            ))
        }
        HotkeyAction::ToggleVisualizerPresetLock => {
            Message::Milkdrop(crate::app_message::MilkdropMessage::Control(
                crate::app_message::MilkdropControl::ToggleLock,
            ))
        }
        HotkeyAction::ChooseVisualizerPreset => {
            Message::Milkdrop(crate::app_message::MilkdropMessage::Control(
                crate::app_message::MilkdropControl::ChoosePreset,
            ))
        }
        HotkeyAction::ToggleEqModal => Message::EqModal(crate::widgets::EqModalMessage::Toggle),
        HotkeyAction::OpenTrawl => {
            Message::TrawlModal(crate::widgets::trawl_modal::TrawlModalMessage::Open)
        }
        // Caps-gated in the handler (hidden-in-effect while the server
        // capability is unknown/absent — a defensive toast, never a crash).
        HotkeyAction::NewSmartPlaylist => {
            Message::SplitView(crate::app_message::SplitViewMessage::EnterRulesMode {
                target: crate::app_message::RulesEntryTarget::Create,
            })
        }
        HotkeyAction::EditCenteredPlaylist => Message::Hotkey(HotkeyMessage::EditCenteredPlaylist),
        HotkeyAction::TrawlSaveAsPlaylist => Message::Hotkey(HotkeyMessage::TrawlSaveAsPlaylist),
        HotkeyAction::ToggleCrossfade => Message::Playback(PlaybackMessage::ToggleCrossfade),
        HotkeyAction::ToggleLyrics => {
            Message::PlayerBar(crate::widgets::PlayerBarMessage::ToggleLyrics)
        }
        HotkeyAction::ToggleBitPerfect => Message::Playback(PlaybackMessage::ToggleBitPerfect),
        // Slot List
        HotkeyAction::SlotListUp => Message::SlotList(SlotListMessage::NavigateUp),
        HotkeyAction::SlotListDown => Message::SlotList(SlotListMessage::NavigateDown),
        HotkeyAction::Activate => Message::SlotList(SlotListMessage::ActivateCenter),
        HotkeyAction::ShufflePlay => Message::SlotList(SlotListMessage::ActivateCenterShuffled),
        HotkeyAction::ExpandCenter => Message::Hotkey(HotkeyMessage::ExpandCenter),
        HotkeyAction::FocusNavigation => Message::Hotkey(HotkeyMessage::FocusNavigation),
        // Browse
        HotkeyAction::ToggleBrowsingPanel => {
            Message::SplitView(SplitViewMessage::ToggleBrowsingPanel)
        }
        HotkeyAction::EditLayout => Message::Layout(LayoutMessage::ToggleEdit),
        HotkeyAction::FocusPaneLeft => {
            Message::Layout(LayoutMessage::FocusNeighbour(Direction::Left))
        }
        HotkeyAction::FocusPaneRight => {
            Message::Layout(LayoutMessage::FocusNeighbour(Direction::Right))
        }
        HotkeyAction::FocusPaneUp => Message::Layout(LayoutMessage::FocusNeighbour(Direction::Up)),
        HotkeyAction::FocusPaneDown => {
            Message::Layout(LayoutMessage::FocusNeighbour(Direction::Down))
        }
        HotkeyAction::NextPaneTab => Message::Layout(LayoutMessage::CycleTab(true)),
        HotkeyAction::PrevPaneTab => Message::Layout(LayoutMessage::CycleTab(false)),
        HotkeyAction::CenterOnPlaying => Message::Hotkey(HotkeyMessage::CenterOnPlaying),
        HotkeyAction::ToggleStar => Message::Hotkey(HotkeyMessage::ToggleStar),
        HotkeyAction::AddToQueue => Message::Hotkey(HotkeyMessage::AddToQueue),
        HotkeyAction::RemoveFromQueue => Message::Hotkey(HotkeyMessage::RemoveFromQueue),
        HotkeyAction::ClearQueue => Message::Hotkey(HotkeyMessage::ClearQueue),
        HotkeyAction::FocusSearch => Message::Hotkey(HotkeyMessage::FocusSearch),
        HotkeyAction::IncreaseRating => Message::Hotkey(HotkeyMessage::IncreaseRating),
        HotkeyAction::DecreaseRating => Message::Hotkey(HotkeyMessage::DecreaseRating),
        HotkeyAction::GetInfo => Message::Hotkey(HotkeyMessage::GetInfo),
        HotkeyAction::FindSimilar => Message::Hotkey(HotkeyMessage::FindSimilar),
        HotkeyAction::FindTopSongs => Message::Hotkey(HotkeyMessage::FindTopSongs),
        HotkeyAction::SimilarArtists => Message::Hotkey(HotkeyMessage::SimilarArtists),
        HotkeyAction::InstantMix => Message::Hotkey(HotkeyMessage::InstantMix),
        // Queue reorder
        HotkeyAction::MoveTrackUp => Message::Hotkey(HotkeyMessage::MoveTrackUp),
        HotkeyAction::MoveTrackDown => Message::Hotkey(HotkeyMessage::MoveTrackDown),
        // Queue actions
        HotkeyAction::SaveQueueAsPlaylist => Message::Hotkey(HotkeyMessage::SaveQueueAsPlaylist),
        // Sort & view
        HotkeyAction::SeekBackward => Message::Hotkey(HotkeyMessage::SeekStep(false)),
        HotkeyAction::SeekForward => Message::Hotkey(HotkeyMessage::SeekStep(true)),
        HotkeyAction::PrevSortMode => Message::Hotkey(HotkeyMessage::CycleSortMode(false)),
        HotkeyAction::NextSortMode => Message::Hotkey(HotkeyMessage::CycleSortMode(true)),
        HotkeyAction::ToggleSortOrder => Message::SlotList(SlotListMessage::ToggleSortOrder),
        HotkeyAction::RefreshView => Message::Hotkey(HotkeyMessage::RefreshView),
        HotkeyAction::Roulette => Message::Hotkey(HotkeyMessage::StartRoulette),
        // Settings edit
        HotkeyAction::EditUp => Message::Hotkey(HotkeyMessage::EditValue(true)),
        HotkeyAction::EditDown => Message::Hotkey(HotkeyMessage::EditValue(false)),
        // Settings sidebar navigation
        HotkeyAction::SettingsCategoryNext => {
            Message::Hotkey(HotkeyMessage::SettingsCategoryMotion(true))
        }
        HotkeyAction::SettingsCategoryPrev => {
            Message::Hotkey(HotkeyMessage::SettingsCategoryMotion(false))
        }
        // Global
        HotkeyAction::Escape => Message::Hotkey(HotkeyMessage::ClearSearch),
        HotkeyAction::ResetToDefault => {
            Message::Settings(crate::views::SettingsMessage::ResetToDefault)
        }
    }
}

/// Handle keyboard shortcuts at the application level.
///
/// Converts iced key events to `KeyCode`, looks up the bound action
/// in the `HotkeyConfig`, and returns the corresponding `Message`.
/// Test-only: the raw-key handler resolves the action itself
/// ([`resolve_action`]) because Theater Mode's key policy classifies actions.
#[cfg(test)]
pub(crate) fn handle_hotkey(
    key: keyboard::Key,
    modifiers: keyboard::Modifiers,
    config: &HotkeyConfig,
) -> Option<Message> {
    resolve_action(&key, None, modifiers, config).map(action_to_message)
}

/// The `HotkeyAction` a key event resolves to under the user's bindings, or
/// `None` when the key is unbindable or unbound. [`action_to_message`] maps it to a
/// `Message`; the raw-key handler also reads the action itself (Theater Mode's
/// key policy classifies actions, not messages). `unnamed` is the Linux code of
/// a key iced has no name for ([`key_press_to_keycode`]).
pub(crate) fn resolve_action(
    key: &keyboard::Key,
    unnamed: Option<u32>,
    modifiers: keyboard::Modifiers,
    config: &HotkeyConfig,
) -> Option<HotkeyAction> {
    let combo = key_combo(key_press_to_keycode(key, unnamed)?, modifiers);
    config.lookup_combo(&combo)
}

/// The binding a key press is: its `KeyCode` plus the four modifiers. Super is
/// part of it, so Super+X never fires a bare `x` binding. Shared by
/// dispatch ([`resolve_action`]) and the Settings capture, so a captured
/// combo is exactly what the key later looks up.
pub(crate) fn key_combo(key: KeyCode, modifiers: keyboard::Modifiers) -> KeyCombo {
    KeyCombo {
        shift: modifiers.shift(),
        ctrl: modifiers.control(),
        alt: modifiers.alt(),
        logo: modifiers.logo(),
        key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_arrows_seek_and_shift_arrows_cycle_the_sort_mode() {
        let config = HotkeyConfig::default();

        let seek_right = config
            .lookup(&KeyCode::ArrowRight, false, false, false)
            .expect("bare Right must be bound");
        assert_eq!(seek_right, HotkeyAction::SeekForward);
        assert!(matches!(
            action_to_message(seek_right),
            Message::Hotkey(HotkeyMessage::SeekStep(true))
        ));

        let seek_left = config
            .lookup(&KeyCode::ArrowLeft, false, false, false)
            .expect("bare Left must be bound");
        assert_eq!(seek_left, HotkeyAction::SeekBackward);
        assert!(matches!(
            action_to_message(seek_left),
            Message::Hotkey(HotkeyMessage::SeekStep(false))
        ));

        let sort_right = config
            .lookup(&KeyCode::ArrowRight, true, false, false)
            .expect("Shift+Right must be bound");
        assert_eq!(sort_right, HotkeyAction::NextSortMode);
        assert!(matches!(
            action_to_message(sort_right),
            Message::Hotkey(HotkeyMessage::CycleSortMode(true))
        ));

        let sort_left = config
            .lookup(&KeyCode::ArrowLeft, true, false, false)
            .expect("Shift+Left must be bound");
        assert_eq!(sort_left, HotkeyAction::PrevSortMode);
        assert!(matches!(
            action_to_message(sort_left),
            Message::Hotkey(HotkeyMessage::CycleSortMode(false))
        ));
    }

    #[test]
    fn test_refresh_view_hotkey() {
        let config = HotkeyConfig::default();
        let action = config
            .lookup(&KeyCode::Char('r'), false, false, false)
            .unwrap();
        assert_eq!(action, HotkeyAction::RefreshView);

        let msg = action_to_message(action);
        // We verify that it dispatches the correct Message variant
        assert!(matches!(msg, Message::Hotkey(HotkeyMessage::RefreshView)));
    }

    #[test]
    fn test_shuffle_play_hotkey() {
        let config = HotkeyConfig::default();
        let action = config.lookup(&KeyCode::Enter, false, true, false).unwrap();
        assert_eq!(action, HotkeyAction::ShufflePlay);

        let msg = action_to_message(action);
        assert!(matches!(
            msg,
            Message::SlotList(SlotListMessage::ActivateCenterShuffled)
        ));
    }

    // ====================================================================
    // iced_key_to_keycode — shifted character normalization
    // ====================================================================

    #[test]
    fn shifted_symbols_normalized_to_base_key() {
        // US layout: Shift+4 produces '$', but we need to map it back to '4'
        // so that bindings stored as "Shift + 4" match the iced key event.
        let cases = vec![
            ('!', '1'),
            ('@', '2'),
            ('#', '3'),
            ('$', '4'),
            ('%', '5'),
            ('^', '6'),
            ('&', '7'),
            ('*', '8'),
            ('(', '9'),
            (')', '0'),
            ('_', '-'),
            ('+', '='),
            ('~', '`'),
            ('{', '['),
            ('}', ']'),
            ('|', '\\'),
            (':', ';'),
            ('"', '\''),
            ('<', ','),
            ('>', '.'),
            ('?', '/'),
        ];

        for (shifted, base) in cases {
            let key = keyboard::Key::Character(shifted.to_string().into());
            let result = iced_key_to_keycode(&key);
            assert_eq!(
                result,
                Some(KeyCode::Char(base)),
                "Shifted char '{shifted}' should normalize to base '{base}'"
            );
        }
    }

    #[test]
    fn uppercase_letters_normalized_to_lowercase() {
        // 'A' with shift held → should still produce KeyCode::Char('a')
        let key = keyboard::Key::Character("A".into());
        let result = iced_key_to_keycode(&key);
        assert_eq!(result, Some(KeyCode::Char('a')));

        let key = keyboard::Key::Character("Z".into());
        let result = iced_key_to_keycode(&key);
        assert_eq!(result, Some(KeyCode::Char('z')));
    }

    #[test]
    fn lowercase_letters_pass_through() {
        let key = keyboard::Key::Character("a".into());
        let result = iced_key_to_keycode(&key);
        assert_eq!(result, Some(KeyCode::Char('a')));
    }

    #[test]
    fn special_chars_pass_through() {
        // Characters that are NOT shifted symbols pass through as-is (lowercased)
        let key = keyboard::Key::Character("/".into());
        assert_eq!(iced_key_to_keycode(&key), Some(KeyCode::Char('/')));

        let key = keyboard::Key::Character("-".into());
        assert_eq!(iced_key_to_keycode(&key), Some(KeyCode::Char('-')));

        let key = keyboard::Key::Character("`".into());
        assert_eq!(iced_key_to_keycode(&key), Some(KeyCode::Char('`')));
    }

    // ====================================================================
    // iced_key_to_keycode — named key mapping
    // ====================================================================

    #[test]
    fn named_keys_mapped_correctly() {
        use keyboard::key;

        let cases = vec![
            (key::Named::Space, KeyCode::Space),
            (key::Named::Enter, KeyCode::Enter),
            (key::Named::Escape, KeyCode::Escape),
            (key::Named::Backspace, KeyCode::Backspace),
            (key::Named::Tab, KeyCode::Tab),
            (key::Named::ArrowUp, KeyCode::ArrowUp),
            (key::Named::ArrowDown, KeyCode::ArrowDown),
            (key::Named::ArrowLeft, KeyCode::ArrowLeft),
            (key::Named::ArrowRight, KeyCode::ArrowRight),
            (key::Named::PageUp, KeyCode::PageUp),
            (key::Named::PageDown, KeyCode::PageDown),
            (key::Named::Home, KeyCode::Home),
            (key::Named::End, KeyCode::End),
            (key::Named::Delete, KeyCode::Delete),
            (key::Named::Insert, KeyCode::Insert),
            (key::Named::F1, KeyCode::F1),
            (key::Named::F12, KeyCode::F12),
        ];

        for (named, expected) in cases {
            let key = keyboard::Key::Named(named);
            assert_eq!(
                iced_key_to_keycode(&key),
                Some(expected.clone()),
                "Named key {named:?} should map to {expected:?}"
            );
        }
    }

    #[test]
    fn remote_and_media_keys_mapped() {
        use keyboard::key;

        let cases = vec![
            (key::Named::ContextMenu, KeyCode::Menu),
            (key::Named::BrowserHome, KeyCode::HomePage),
            (key::Named::BrowserSearch, KeyCode::Search),
            (key::Named::BrowserFavorites, KeyCode::Favorites),
            (key::Named::BrowserForward, KeyCode::Forward),
            (key::Named::BrowserRefresh, KeyCode::Refresh),
            // winit's Linux XF86AudioPlay, the usual play/pause key.
            (key::Named::MediaPlay, KeyCode::MediaPlayPause),
            (key::Named::MediaPlayPause, KeyCode::MediaPlayPause),
            (key::Named::MediaPause, KeyCode::MediaPause),
            (key::Named::MediaStop, KeyCode::MediaStop),
            (key::Named::MediaTrackNext, KeyCode::MediaNext),
            (key::Named::MediaTrackPrevious, KeyCode::MediaPrevious),
            (key::Named::MediaRewind, KeyCode::MediaRewind),
            (key::Named::MediaFastForward, KeyCode::MediaFastForward),
            (key::Named::AudioVolumeUp, KeyCode::VolumeUp),
            (key::Named::AudioVolumeDown, KeyCode::VolumeDown),
            (key::Named::AudioVolumeMute, KeyCode::VolumeMute),
        ];
        for (named, expected) in cases {
            assert_eq!(
                iced_key_to_keycode(&keyboard::Key::Named(named)),
                Some(expected.clone()),
                "{named:?} should map to {expected:?}"
            );
        }
    }

    #[test]
    fn an_unnamed_key_maps_by_its_linux_code() {
        assert_eq!(
            key_press_to_keycode(&keyboard::Key::Unidentified, Some(582)),
            Some(KeyCode::Native(582))
        );
        assert_eq!(
            key_press_to_keycode(&keyboard::Key::Unidentified, None),
            None
        );
        // A named key keeps its name.
        assert_eq!(
            key_press_to_keycode(&keyboard::Key::Named(keyboard::key::Named::Enter), None),
            Some(KeyCode::Enter)
        );
    }

    #[test]
    fn media_and_remote_home_actions_dispatch() {
        use crate::app_message::PlaybackMessage as P;

        let playback = |action| match action_to_message(action) {
            Message::Playback(msg) => Some(msg),
            _ => None,
        };
        assert!(matches!(
            playback(HotkeyAction::MediaPlayPause),
            Some(P::TogglePlay)
        ));
        assert!(matches!(playback(HotkeyAction::MediaPause), Some(P::Pause)));
        assert!(matches!(playback(HotkeyAction::MediaStop), Some(P::Stop)));
        assert!(matches!(
            playback(HotkeyAction::MediaNextTrack),
            Some(P::NextTrack)
        ));
        assert!(matches!(
            playback(HotkeyAction::MediaPreviousTrack),
            Some(P::PrevTrack)
        ));
        assert!(matches!(
            action_to_message(HotkeyAction::GoHome),
            Message::Navigation(NavigationMessage::SwitchView(View::Harbour))
        ));
    }

    #[test]
    fn unrecognized_named_key_returns_none() {
        // Keys we don't bind to (e.g., CapsLock, PrintScreen) return None
        use keyboard::key;
        let key = keyboard::Key::Named(key::Named::CapsLock);
        assert_eq!(iced_key_to_keycode(&key), None);
    }

    #[test]
    fn empty_character_returns_none() {
        // Edge case: empty character string
        let key = keyboard::Key::Character("".into());
        assert_eq!(iced_key_to_keycode(&key), None);
    }

    // ====================================================================
    // handle_hotkey — end-to-end dispatch
    // ====================================================================

    #[test]
    fn handle_hotkey_dispatches_navigation() {
        let config = HotkeyConfig::default();
        let modifiers = keyboard::Modifiers::default();

        // Key '1' (no modifiers) → SwitchView(Queue)
        let key = keyboard::Key::Character("1".into());
        let msg = handle_hotkey(key, modifiers, &config);
        assert!(
            matches!(
                msg,
                Some(Message::Navigation(NavigationMessage::SwitchView(
                    View::Queue
                )))
            ),
            "Key '1' should switch to Queue view"
        );

        // Key '2' → Albums
        let key = keyboard::Key::Character("2".into());
        let msg = handle_hotkey(key, modifiers, &config);
        assert!(matches!(
            msg,
            Some(Message::Navigation(NavigationMessage::SwitchView(
                View::Albums
            )))
        ));
    }

    #[test]
    fn handle_hotkey_dispatches_playback() {
        let config = HotkeyConfig::default();
        let modifiers = keyboard::Modifiers::default();

        // Space → TogglePlay
        let key = keyboard::Key::Named(keyboard::key::Named::Space);
        let msg = handle_hotkey(key, modifiers, &config);
        assert!(matches!(
            msg,
            Some(Message::Playback(PlaybackMessage::TogglePlay))
        ));
    }

    #[test]
    fn handle_hotkey_with_shift_modifier() {
        let config = HotkeyConfig::default();
        let modifiers = keyboard::Modifiers::SHIFT;

        // Shift + 'l' → ToggleStar (via HotkeyMessage)
        let key = keyboard::Key::Character("l".into());
        let msg = handle_hotkey(key, modifiers, &config);
        assert!(
            matches!(msg, Some(Message::Hotkey(HotkeyMessage::ToggleStar))),
            "Shift+L should dispatch ToggleStar"
        );
    }

    #[test]
    fn handle_hotkey_shifted_symbol_resolved() {
        let config = HotkeyConfig::default();
        let modifiers = keyboard::Modifiers::SHIFT;

        // When user presses Shift+4 on US keyboard, iced may report char '$'
        // with shift modifier. Our normalization maps '$' → '4', so this should
        // successfully match the SwitchToSongs binding (key '4').
        // NOTE: However, shift is now TRUE, so the combo is "Shift + 4", which
        // may not match "4" (no shift). This is a known edge case — view switch
        // keys use bare key combos without modifiers.
        let key = keyboard::Key::Character("$".into());
        let msg = handle_hotkey(key, modifiers, &config);
        // '$' normalizes to '4', but combo is (Char('4'), shift=true, ctrl=false, alt=false)
        // Default binding for SwitchToSongs is (Char('4'), shift=false) — so no match.
        // This is expected behavior: shifted symbols don't accidentally trigger
        // number-key navigation.
        assert!(
            msg.is_none(),
            "Shift+$ should not match '4' (SwitchToSongs) because shift is held"
        );
    }

    #[test]
    fn handle_hotkey_unbound_key_returns_none() {
        let config = HotkeyConfig::default();
        let modifiers = keyboard::Modifiers::default();

        // F12 is not bound to anything by default
        let key = keyboard::Key::Named(keyboard::key::Named::F12);
        let msg = handle_hotkey(key, modifiers, &config);
        assert!(msg.is_none(), "F12 should not be bound by default");
    }

    #[test]
    fn handle_hotkey_custom_binding_works() {
        let mut config = HotkeyConfig::default();
        // Rebind ToggleStar from Shift+L to F5
        config.set_binding(HotkeyAction::ToggleStar, KeyCombo::key(KeyCode::F5));

        let modifiers = keyboard::Modifiers::default();
        let key = keyboard::Key::Named(keyboard::key::Named::F5);
        let msg = handle_hotkey(key, modifiers, &config);
        assert!(
            matches!(msg, Some(Message::Hotkey(HotkeyMessage::ToggleStar))),
            "Custom F5 binding should dispatch ToggleStar"
        );
    }

    #[test]
    fn a_super_chord_never_fires_the_bare_keys_hotkey() {
        let config = HotkeyConfig::default();
        assert!(
            config
                .lookup(&KeyCode::Char('x'), false, false, false)
                .is_some(),
            "bare x is bound by default"
        );
        let super_x = handle_hotkey(
            keyboard::Key::Character("x".into()),
            keyboard::Modifiers::LOGO,
            &config,
        );
        assert!(super_x.is_none(), "Super+X must not fire bare x's hotkey");
    }

    #[test]
    fn a_super_binding_fires_on_super_only() {
        let mut config = HotkeyConfig::default();
        config.set_binding(HotkeyAction::ToggleStar, KeyCombo::logo(KeyCode::Char('j')));
        assert!(matches!(
            handle_hotkey(
                keyboard::Key::Character("j".into()),
                keyboard::Modifiers::LOGO,
                &config,
            ),
            Some(Message::Hotkey(HotkeyMessage::ToggleStar))
        ));
        assert!(
            handle_hotkey(
                keyboard::Key::Character("j".into()),
                keyboard::Modifiers::empty(),
                &config,
            )
            .is_none()
        );
    }

    #[test]
    fn a_letter_typed_on_a_cyrillic_layout_fires_its_binding() {
        use keyboard::key::{Code, Physical};
        let _guard = crate::hotkeys::LATIN_LAYOUT_LOCK.lock();
        let config = HotkeyConfig::default();
        // Russian layout: the X key types "ч", Shift+L types "Д" (iced drops
        // Shift from the key), the "/" key types ".".
        let ru = |typed: &str, code: Code| {
            crate::hotkeys::layout_independent_key(
                keyboard::Key::Character(typed.into()),
                &Physical::Code(code),
            )
        };
        assert!(matches!(
            handle_hotkey(ru("ч", Code::KeyX), keyboard::Modifiers::default(), &config),
            Some(Message::Playback(PlaybackMessage::ToggleRandom))
        ));
        assert!(matches!(
            handle_hotkey(ru("д", Code::KeyL), keyboard::Modifiers::SHIFT, &config),
            Some(Message::Hotkey(HotkeyMessage::ToggleStar))
        ));
        assert!(matches!(
            handle_hotkey(
                ru(".", Code::Slash),
                keyboard::Modifiers::default(),
                &config
            ),
            Some(Message::Hotkey(HotkeyMessage::FocusSearch))
        ));
        // Switched to German: a letter says Latin again, so the "-" German
        // types on the US "/" key is "-" (Decrease Rating), not Focus Search.
        let _ = ru("s", Code::KeyS);
        assert!(matches!(
            handle_hotkey(
                ru("-", Code::Slash),
                keyboard::Modifiers::default(),
                &config
            ),
            Some(Message::Hotkey(HotkeyMessage::DecreaseRating))
        ));
    }

    /// What every action's key asks the app to do. A new action adds its line.
    #[test]
    fn every_key_does_what_its_action_says() {
        use HotkeyAction as A;
        let asks = [
            (A::SwitchToQueue, "Navigation(SwitchView(Queue))"),
            (A::SwitchToAlbums, "Navigation(SwitchView(Albums))"),
            (A::SwitchToArtists, "Navigation(SwitchView(Artists))"),
            (A::SwitchToSongs, "Navigation(SwitchView(Songs))"),
            (A::SwitchToGenres, "Navigation(SwitchView(Genres))"),
            (A::SwitchToPlaylists, "Navigation(SwitchView(Playlists))"),
            (A::SwitchToRadios, "Navigation(SwitchView(Radios))"),
            (A::SwitchToHistory, "Navigation(SwitchView(History))"),
            (A::SwitchToStats, "Navigation(SwitchView(Stats))"),
            (A::SwitchToHarbour, "Navigation(SwitchView(Harbour))"),
            (A::SwitchToSettings, "ToggleSettings"),
            (A::ToggleTheater, "Theater(Toggle)"),
            (A::SwitchAccount, "AccountPicker(Open)"),
            (A::ZoomIn, "Hotkey(Zoom(In))"),
            (A::ZoomOut, "Hotkey(Zoom(Out))"),
            (A::ZoomReset, "Hotkey(Zoom(Reset))"),
            (A::TogglePlay, "Playback(TogglePlay)"),
            (A::ToggleRandom, "Playback(ToggleRandom)"),
            (A::ToggleRepeat, "Playback(ToggleRepeat)"),
            (A::ToggleConsume, "Playback(ToggleConsume)"),
            (A::ToggleAutoplay, "Playback(ToggleAutoplay)"),
            (A::TogglePrivateMode, "Playback(TogglePrivateMode)"),
            (A::ToggleSoundEffects, "Playback(ToggleSoundEffects)"),
            (A::CycleVisualization, "Playback(CycleVisualization)"),
            (A::NextVisualizerPreset, "Milkdrop(Control(Next))"),
            (A::PreviousVisualizerPreset, "Milkdrop(Control(Previous))"),
            (
                A::ToggleVisualizerPresetLock,
                "Milkdrop(Control(ToggleLock))",
            ),
            (A::ChooseVisualizerPreset, "Milkdrop(Control(ChoosePreset))"),
            (A::ToggleEqModal, "EqModal(Toggle)"),
            (A::OpenTrawl, "TrawlModal(Open)"),
            (A::ToggleCrossfade, "Playback(ToggleCrossfade)"),
            (A::ToggleLyrics, "PlayerBar(ToggleLyrics)"),
            (A::ToggleBitPerfect, "Playback(ToggleBitPerfect)"),
            (A::SeekBackward, "Hotkey(SeekStep(false))"),
            (A::SeekForward, "Hotkey(SeekStep(true))"),
            (A::SlotListUp, "SlotList(NavigateUp)"),
            (A::SlotListDown, "SlotList(NavigateDown)"),
            (A::Activate, "SlotList(ActivateCenter)"),
            (A::ExpandCenter, "Hotkey(ExpandCenter)"),
            (A::ShufflePlay, "SlotList(ActivateCenterShuffled)"),
            (A::FocusNavigation, "Hotkey(FocusNavigation)"),
            (A::ToggleBrowsingPanel, "SplitView(ToggleBrowsingPanel)"),
            (A::EditLayout, "Layout(ToggleEdit)"),
            (A::FocusPaneLeft, "Layout(FocusNeighbour(Left))"),
            (A::FocusPaneRight, "Layout(FocusNeighbour(Right))"),
            (A::FocusPaneUp, "Layout(FocusNeighbour(Up))"),
            (A::FocusPaneDown, "Layout(FocusNeighbour(Down))"),
            (A::NextPaneTab, "Layout(CycleTab(true))"),
            (A::PrevPaneTab, "Layout(CycleTab(false))"),
            (A::CenterOnPlaying, "Hotkey(CenterOnPlaying)"),
            (A::FocusSearch, "Hotkey(FocusSearch)"),
            (A::ToggleStar, "Hotkey(ToggleStar)"),
            (A::AddToQueue, "Hotkey(AddToQueue)"),
            (A::RemoveFromQueue, "Hotkey(RemoveFromQueue)"),
            (A::ClearQueue, "Hotkey(ClearQueue)"),
            (A::IncreaseRating, "Hotkey(IncreaseRating)"),
            (A::DecreaseRating, "Hotkey(DecreaseRating)"),
            (A::GetInfo, "Hotkey(GetInfo)"),
            (A::FindSimilar, "Hotkey(FindSimilar)"),
            (A::FindTopSongs, "Hotkey(FindTopSongs)"),
            (A::SimilarArtists, "Hotkey(SimilarArtists)"),
            (A::InstantMix, "Hotkey(InstantMix)"),
            (A::MoveTrackUp, "Hotkey(MoveTrackUp)"),
            (A::MoveTrackDown, "Hotkey(MoveTrackDown)"),
            (A::SaveQueueAsPlaylist, "Hotkey(SaveQueueAsPlaylist)"),
            (A::TrawlSaveAsPlaylist, "Hotkey(TrawlSaveAsPlaylist)"),
            (
                A::NewSmartPlaylist,
                "SplitView(EnterRulesMode { target: Create })",
            ),
            (A::EditCenteredPlaylist, "Hotkey(EditCenteredPlaylist)"),
            (A::PrevSortMode, "Hotkey(CycleSortMode(false))"),
            (A::NextSortMode, "Hotkey(CycleSortMode(true))"),
            (A::ToggleSortOrder, "SlotList(ToggleSortOrder)"),
            (A::RefreshView, "Hotkey(RefreshView)"),
            (A::Roulette, "Hotkey(StartRoulette)"),
            (A::EditUp, "Hotkey(EditValue(true))"),
            (A::EditDown, "Hotkey(EditValue(false))"),
            (
                A::SettingsCategoryNext,
                "Hotkey(SettingsCategoryMotion(true))",
            ),
            (
                A::SettingsCategoryPrev,
                "Hotkey(SettingsCategoryMotion(false))",
            ),
            (A::Escape, "Hotkey(ClearSearch)"),
            (A::ResetToDefault, "Settings(ResetToDefault)"),
            (A::MediaPlayPause, "Playback(TogglePlay)"),
            (A::MediaPause, "Playback(Pause)"),
            (A::MediaStop, "Playback(Stop)"),
            (A::MediaNextTrack, "Playback(NextTrack)"),
            (A::MediaPreviousTrack, "Playback(PrevTrack)"),
            (A::ZoomInShifted, "Hotkey(Zoom(In))"),
            (A::GoHome, "Navigation(SwitchView(Harbour))"),
        ];
        for (action, message) in asks {
            assert_eq!(
                format!("{:?}", action_to_message(action)),
                message,
                "{action:?}"
            );
        }
        let listed = asks.map(|(action, _)| action);
        for action in HotkeyAction::ALL.iter().chain(HotkeyAction::RESERVED) {
            assert!(listed.contains(action), "{action:?} has no line here");
        }
    }
}
