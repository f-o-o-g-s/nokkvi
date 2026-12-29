//! The settings a pane's right-click menu lists.
//!
//! A pane of the pane layout lists, on its right-click menu, the settings
//! that shape what it shows: the cover's fit on the Now Playing and
//! Browsing Art panes, with Extend Cover Edges at Native Shape (and on
//! either which layers it draws over its cover
//! and the visualizer's mode while it draws it), the lyrics' look on the
//! Lyrics pane, the visualizer's mode on the Visualizer pane, the strip's
//! fields on the Metadata Strip pane. Each but the layers is the Settings
//! view's own setting, global like every other, so the menu is a second
//! door to one value:
//!
//! - **the words** (a row's label, a setting's choices) are read from the
//!   Settings view's rows ([`SETTINGS_ROWS`]), never typed again here;
//! - **the tick** is the live value the pane draws from
//!   ([`Nokkvi::pane_setting_now`]);
//! - **a write** goes through `handle_settings_general`, the Settings row's
//!   own path (saved, mirrored into the theme, side effects run);
//! - **Reset to Defaults** writes each listed setting's `default`, the value
//!   the Settings view's own reset writes, and the default of a row that
//!   reset brings on screen (Extend Cover Edges, back with the Native fit).
//!
//! Two listed settings have no Settings row. The visualizer mode is the
//! player bar button's: the menu names its modes with
//! `VisualizationMode::label` and writes through the button's path
//! (`Nokkvi::set_visualization_mode`), so Off there is off everywhere, and
//! the group says so in its name. The Over the Cover group's layer rows are
//! the pane's own, not a setting (its Player Bar row is the global Over the
//! Cover setting): which of the lyrics and the visualizer this cover
//! pane draws, kept in the layout (`PanelLayers`, written in the spec as
//! `now-playing:cover`) and written through `Nokkvi::set_panel_layer`. A
//! layer one pane leaves off goes to the next panel in its order or to no
//! pane, and stays on in Theater Mode and everywhere else. Their default is
//! on, so Reset to Defaults gives the pane both layers back.

use std::sync::LazyLock;

use iced::Task;
use nokkvi_data::types::{
    pane_layout::{PanelKind, PlayingLayer},
    player_settings::{CoverPaneFit, OverCoverStyle, PlayerStyle, VisualizationMode},
    settings::PersistedPlayerSettings,
    visualizer_config::{PictureVisualizerPlacement, VisualizerConfig, VisualizerPlacement, keys},
};
use tracing::warn;

use crate::{
    Nokkvi,
    app_message::{LayoutMessage, Message},
    update::layout::PlayingSurface,
    views::settings::items::{SettingItem, SettingValue},
    widgets::{
        context_menu::{PanelMenuEntry, PanelMenuLead},
        cover_card,
        player_bar::ModeId,
    },
};

/// A setting a pane's right-click menu lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneSetting {
    /// How the Now Playing and Browsing Art panes size the cover.
    CoverFit,
    /// How Theater Mode sizes the cover. On Theater Mode's own menu, which
    /// is no pane's: it lists the fit and, at Native Shape, Extend Cover
    /// Edges.
    TheaterCoverFit,
    /// Where Theater Mode puts a song's lyrics: beside the cover or on it. On
    /// Theater Mode's own menu.
    TheaterLyrics,
    /// Whether a cover at Native Shape has its edges stretched across the
    /// backdrop beside it: one setting for the cover panes and Theater
    /// Mode, listed after a fit while that fit is Native (Crop and Stretch
    /// leave nothing beside the cover).
    CoverExtendEdges,
    LyricsAlignment,
    LyricsWordHighlight,
    /// How far the lines around the current one fade. The Text Size row
    /// beside it is a slider, which a pane menu does not list.
    LyricsOtherLines,
    LyricsBackdropBlur,
    /// The visualizer's mode (Off, Bars, …): the player bar's button, not a
    /// Settings row.
    VisualizerMode,
    /// Where the visualizer is drawn (Over Cover / Bottom Band / Now Playing
    /// Card), while Bars or Lines is on: ticked at that mode's Placement in
    /// the Visualizer settings, and a pick moves every mode there
    /// (`place_every_visualizer`). On the card's own menu and a Now Playing
    /// Card pane's.
    VisualizerPlacement,
    /// The same while Scope or MilkDrop is on, which have no bottom band.
    PictureVisualizerPlacement,
    /// Whether a card with its cover above the controls has the visualizer
    /// over that cover (Visualizer settings). After the placement, while
    /// that is the card.
    CardVisualizerOverCover,
    /// Whether a cover pane (Now Playing, Browsing Art) draws a layer over
    /// its cover: the pane's own, kept in the layout, not a Settings row.
    /// On that pane's menu while it would draw the layer
    /// (`Nokkvi::panel_could_host`).
    PaneLayer(PanelKind, PlayingLayer),
    /// The four badges of the Metadata Strip's Visible Fields row.
    StripShowTitle,
    StripShowArtist,
    StripShowAlbum,
    StripShowFormatInfo,
    StripShowLabels,
    StripMergedMode,
    StripSeparator,
    /// The look of the seek bar: the player bar's, on a Seek Bar pane.
    SeekbarStyle,
    /// The mini player's own, which is the one in force (and so the Seek
    /// Bar pane's) in the Mini Player strip mode.
    MiniSeekbarStyle,
    /// The player bar's shape: Standard or the mini player.
    BarStyle,
    /// The mini player's Visible Controls badges.
    MiniShowArtwork,
    MiniShowVolume,
    MiniShowModes,
    /// Whether the player bar shows one mode's button (off: the button
    /// stays in the bar's overflow menu): a badge of the two Mode Buttons
    /// rows.
    BarMode(ModeId),
    /// Whether a mode button kept in the menu comes back while its mode is
    /// on.
    BarShowActiveModes,
    /// Over the Cover: the bar leaves its dock and shows over a cover. On
    /// the bar's own menu, so a lifted bar can put itself back.
    BarOverCover,
    /// What Over the Cover draws: the Now Playing card or the bar. Beside
    /// the Over the Cover row wherever it is listed, while the setting is
    /// on (the Settings row shows only then too).
    BarOverCoverStyle,
    /// Whether the card or bar Over the Cover slides away when idle. After
    /// the style wherever the style is listed, and on the card's own menu.
    BarOverCoverAutoHide,
    /// What the Now Playing card is drawn on (Tinted / Frosted / Theme). On
    /// the card's own menu and a Now Playing Card pane's.
    CardSurface,
    /// Whether the Now Playing card's own corners are round (Match App /
    /// Square / Round). Beside Card Surface wherever that is listed.
    CardCorners,
    /// Where the Now Playing card sits on its cover (Top / Middle / Bottom).
    /// On the card's own menu only.
    CardPosition,
    /// Whether the Now Playing card draws the playing song's stars. On the
    /// card's own menu and a Now Playing Card pane's, as Card Surface.
    CardRating,
    /// Which playback modes have a key on the Now Playing card (All / Only
    /// Active / None). Wherever Card Surface is listed.
    CardModeKeys,
    /// Where the navigation is: the top bar, the sidebar, or nowhere. On no
    /// pane's menu: the layout editor's banner lists it, so the navigation
    /// can be hidden (and brought back) while arranging the panes.
    NavLayout,
}

impl PaneSetting {
    /// The setting's key in the Settings tables: a row's, or a badge's of a
    /// row that holds several. `None` for the visualizer mode and a pane's
    /// layers, which have no row.
    pub(crate) const fn settings_key(self) -> Option<&'static str> {
        match self {
            Self::CoverFit => Some("general.cover_pane_fit"),
            Self::TheaterCoverFit => Some("general.theater_cover_fit"),
            Self::TheaterLyrics => Some("general.theater_lyrics"),
            Self::CoverExtendEdges => Some("general.cover_extend_edges"),
            Self::LyricsAlignment => Some("general.lyrics_alignment"),
            Self::LyricsWordHighlight => Some("general.lyrics_word_highlight"),
            Self::LyricsOtherLines => Some("general.lyrics_other_lines"),
            Self::LyricsBackdropBlur => Some("general.lyrics_backdrop_blur"),
            Self::VisualizerMode
            | Self::VisualizerPlacement
            | Self::PictureVisualizerPlacement
            | Self::CardVisualizerOverCover
            | Self::PaneLayer(..) => None,
            Self::StripShowTitle => Some("general.strip_show_title"),
            Self::StripShowArtist => Some("general.strip_show_artist"),
            Self::StripShowAlbum => Some("general.strip_show_album"),
            Self::StripShowFormatInfo => Some("general.strip_show_format_info"),
            Self::StripShowLabels => Some("general.strip_show_labels"),
            Self::StripMergedMode => Some("general.strip_merged_mode"),
            Self::StripSeparator => Some("general.strip_separator"),
            Self::SeekbarStyle => Some("general.seekbar_style"),
            Self::MiniSeekbarStyle => Some("general.mini_player_seekbar_style"),
            Self::BarStyle => Some("general.player_bar_style"),
            Self::MiniShowArtwork => Some("general.mini_player_show_artwork"),
            Self::MiniShowVolume => Some("general.mini_player_show_volume"),
            Self::MiniShowModes => Some("general.mini_player_show_modes"),
            Self::BarMode(mode) => Some(mode.setting_key()),
            Self::BarShowActiveModes => Some("general.player_bar_show_active_modes"),
            Self::BarOverCover => Some("general.player_bar_over_cover"),
            Self::BarOverCoverStyle => Some("general.player_bar_over_cover_style"),
            Self::BarOverCoverAutoHide => Some("general.player_bar_over_cover_auto_hide"),
            Self::CardSurface => Some("general.player_bar_card_surface"),
            Self::CardCorners => Some("general.player_bar_card_corners"),
            Self::CardPosition => Some("general.player_bar_card_position"),
            Self::CardRating => Some("general.player_bar_card_rating"),
            Self::CardModeKeys => Some("general.player_bar_card_keys"),
            Self::NavLayout => Some("general.nav_layout"),
        }
    }

    /// A row the menu lists only while this setting holds its default, so a
    /// reset of this setting brings it on screen: the reset writes it too.
    /// Cover Fit back at Native lists Extend Cover Edges, which a reset from
    /// Crop to Fill or Stretch to Fill would otherwise show off its default.
    fn row_shown_at_default(self) -> Option<Self> {
        match self {
            Self::CoverFit => Some(Self::CoverExtendEdges),
            // Nothing the menu hides depends on these.
            Self::TheaterCoverFit
            | Self::TheaterLyrics
            | Self::CoverExtendEdges
            | Self::LyricsAlignment
            | Self::LyricsWordHighlight
            | Self::LyricsOtherLines
            | Self::LyricsBackdropBlur
            | Self::VisualizerMode
            | Self::VisualizerPlacement
            | Self::PictureVisualizerPlacement
            | Self::CardVisualizerOverCover
            | Self::PaneLayer(..)
            | Self::StripShowTitle
            | Self::StripShowArtist
            | Self::StripShowAlbum
            | Self::StripShowFormatInfo
            | Self::StripShowLabels
            | Self::StripMergedMode
            | Self::StripSeparator
            | Self::SeekbarStyle
            | Self::MiniSeekbarStyle
            | Self::BarStyle
            | Self::MiniShowArtwork
            | Self::MiniShowVolume
            | Self::MiniShowModes
            | Self::BarMode(_)
            | Self::BarShowActiveModes
            | Self::BarOverCover
            | Self::BarOverCoverStyle
            | Self::BarOverCoverAutoHide
            | Self::CardSurface
            | Self::CardCorners
            | Self::CardPosition
            | Self::CardRating
            | Self::CardModeKeys
            | Self::NavLayout => None,
        }
    }

    /// Whether a write sets the app's copy at once and saves it on a task:
    /// the visualizer mode and a pane's layers (no Settings row), and a
    /// Mode Buttons badge (`handle_settings_general` hands those to
    /// `set_bar_mode_shown` before the tables). A Settings table row's write
    /// instead reloads the app's settings from the store on the spot, which
    /// puts back the value such a write is still saving.
    fn saves_on_a_task(self) -> bool {
        self.settings_key()
            .is_none_or(|key| crate::widgets::player_bar::ModeId::from_setting_key(key).is_some())
    }
}

/// What a pane-menu row sets its setting to, and what a setting holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneSettingValue {
    /// One of a setting's choices, by the label its Settings row shows.
    Choice(&'static str),
    /// An on/off setting's state.
    Toggle(bool),
}

/// One group of the settings a pane's menu lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaneSettingGroup {
    /// A setting's choices under its name, the one in force ticked.
    Choices(PaneSetting),
    /// On/off settings as check rows. Badges of one Settings row sit under
    /// that row's name.
    Checks(&'static [PaneSetting]),
    /// Over the Cover rows under that heading: the first `len` of `rows` (a
    /// cover pane's layers, then the player bar while the pane hosts it; the
    /// player bar's row alone on the bar's own menu).
    Layers { rows: [PaneSetting; 3], len: usize },
}

impl PaneSettingGroup {
    /// The settings the group lists, in its order.
    fn settings(&self) -> &[PaneSetting] {
        match self {
            Self::Choices(setting) => std::slice::from_ref(setting),
            Self::Checks(settings) => settings,
            Self::Layers { rows, len } => &rows[..*len],
        }
    }
}

/// The player bar's mode buttons as its menu lists them: the two groups of
/// the Mode Buttons rows (`player_bar::KEBAB_GROUPS`; a test pins the two
/// equal).
const QUEUE_MODE_BUTTONS: &[PaneSetting] = &[
    PaneSetting::BarMode(ModeId::Shuffle),
    PaneSetting::BarMode(ModeId::Repeat),
    PaneSetting::BarMode(ModeId::Consume),
    PaneSetting::BarMode(ModeId::Autoplay),
];
const AUDIO_MODE_BUTTONS: &[PaneSetting] = &[
    PaneSetting::BarMode(ModeId::Crossfade),
    PaneSetting::BarMode(ModeId::BitPerfect),
    PaneSetting::BarMode(ModeId::Eq),
    PaneSetting::BarMode(ModeId::Visualizer),
    PaneSetting::BarMode(ModeId::Sfx),
    PaneSetting::BarMode(ModeId::Lyrics),
];

/// The title of the Visualizer pane's group of modes. The mode has no
/// Settings row to take a name from.
const VISUALIZER_MODE_TITLE: &str = "Mode";

/// The name of the visualizer's modes on a cover pane's menu, where "Mode"
/// would not say whose. The mode is the player bar button's, one for every
/// surface, which the group sits apart from the pane's own Over the Cover
/// rows to say.
const VISUALIZER_TITLE: &str = "Visualizer Mode";

/// The heading of the visualizer's places on the card's menus.
const VISUALIZER_PLACEMENT_TITLE: &str = "Visualizer Placement";

/// The visualizer's places as the menus name them (its Settings row lists
/// config.toml's words).
const PLACEMENT_LABELS: [&str; 3] = [
    placement_label(VisualizerPlacement::OverCover),
    placement_label(VisualizerPlacement::BottomBand),
    placement_label(VisualizerPlacement::NowPlayingCard),
];

/// [`PLACEMENT_LABELS`] for the modes that fill a picture.
const PICTURE_PLACEMENT_LABELS: [&str; 2] = [
    placement_label(VisualizerPlacement::OverCover),
    placement_label(VisualizerPlacement::NowPlayingCard),
];

const fn placement_label(placement: VisualizerPlacement) -> &'static str {
    match placement {
        VisualizerPlacement::OverCover => "Over Cover",
        VisualizerPlacement::BottomBand => "Bottom Band",
        VisualizerPlacement::NowPlayingCard => "Now Playing Card",
    }
}

/// The placement a menu names `label`.
fn placement_labelled(label: &str) -> Option<VisualizerPlacement> {
    VisualizerPlacement::ALL
        .iter()
        .copied()
        .find(|placement| placement_label(*placement) == label)
}

/// Where the modes that fill a picture go for a pick of `placement`: they
/// have no bottom band, and go over the cover for it.
const fn picture_placement(placement: VisualizerPlacement) -> PictureVisualizerPlacement {
    match placement {
        VisualizerPlacement::OverCover | VisualizerPlacement::BottomBand => {
            PictureVisualizerPlacement::OverCover
        }
        VisualizerPlacement::NowPlayingCard => PictureVisualizerPlacement::NowPlayingCard,
    }
}

/// The heading of a cover pane's own layer rows.
pub(crate) const OVER_THE_COVER_TITLE: &str = "Over the Cover";

/// The player's row under a cover's Over the Cover heading (the Over
/// the Cover setting, `PaneSetting::BarOverCover`): there the player is one
/// more thing drawn over the cover, beside the lyrics and the visualizer.
pub(crate) const PLAYER_BAR_LAYER_LABEL: &str = "Player";

/// The player's own menu lists Over the Cover in the cover menus' words: an
/// "Over the Cover" group holding one "Player" row, right after the
/// style (where the bar lives, beside what it looks like).
const BAR_OVER_COVER: PaneSettingGroup = PaneSettingGroup::Layers {
    rows: [PaneSetting::BarOverCover; 3],
    len: 1,
};

/// What a row of a cover's Over the Cover group says: a layer's own words,
/// and the player bar's row under the group's heading.
fn layer_words(setting: PaneSetting) -> Option<SettingWords> {
    let words = setting_words(setting)?;
    Some(if setting == PaneSetting::BarOverCover {
        SettingWords {
            label: PLAYER_BAR_LAYER_LABEL,
            row: Some(OVER_THE_COVER_TITLE),
            ..words
        }
    } else {
        words
    })
}

/// The Settings view's Interface and Playback rows, built once: the pane
/// menus read each listed setting's label, choices and reset value here.
static SETTINGS_ROWS: LazyLock<Vec<SettingItem>> =
    LazyLock::new(crate::views::settings::interface_and_playback_rows);

/// The visualizer mode a fresh install starts in.
static SHIPPED_VISUALIZER_MODE: LazyLock<VisualizationMode> =
    LazyLock::new(|| PersistedPlayerSettings::default().visualization_mode);

/// What the Settings view says of a setting.
struct SettingWords {
    /// The row's label, or the badge's.
    label: &'static str,
    /// For a badge: the label of the row it sits in.
    row: Option<&'static str>,
    /// The setting's choices, in the row's order; empty for an on/off one.
    choices: &'static [&'static str],
    /// What the row's reset writes.
    default: Option<PaneSettingValue>,
}

/// The Settings row for `key`, or the row holding a badge with that key.
fn settings_row_words(key: &str) -> Option<SettingWords> {
    SETTINGS_ROWS.iter().find_map(|item| {
        if item.key.as_ref() == key {
            let (choices, default) = match &item.default {
                SettingValue::Enum { val, options } => (
                    options.as_slice(),
                    Some(PaneSettingValue::Choice(val.as_str())),
                ),
                SettingValue::Bool(on) => (&[][..], Some(PaneSettingValue::Toggle(*on))),
                // A pane menu lists choices and on/off settings only.
                SettingValue::Float { .. }
                | SettingValue::Int { .. }
                | SettingValue::HexColor(_)
                | SettingValue::ColorArray(_)
                | SettingValue::Text(_)
                | SettingValue::Hotkey(_)
                | SettingValue::ToggleSet(_) => (&[][..], None),
            };
            return Some(SettingWords {
                label: item.label.as_str(),
                row: None,
                choices,
                default,
            });
        }
        let SettingValue::ToggleSet(badges) = &item.default else {
            return None;
        };
        badges
            .iter()
            .find(|(_, badge_key, _)| badge_key == key)
            .map(|(label, _, on)| SettingWords {
                label: label.as_str(),
                row: Some(item.label.as_str()),
                choices: &[],
                default: Some(PaneSettingValue::Toggle(*on)),
            })
    })
}

fn setting_words(setting: PaneSetting) -> Option<SettingWords> {
    if let Some(key) = setting.settings_key() {
        return settings_row_words(key);
    }
    match setting {
        PaneSetting::VisualizerMode => Some(SettingWords {
            label: VISUALIZER_TITLE,
            row: None,
            choices: VisualizationMode::LABELS,
            default: Some(PaneSettingValue::Choice(SHIPPED_VISUALIZER_MODE.label())),
        }),
        PaneSetting::VisualizerPlacement => Some(SettingWords {
            label: VISUALIZER_PLACEMENT_TITLE,
            row: None,
            choices: &PLACEMENT_LABELS,
            default: Some(PaneSettingValue::Choice(placement_label(
                VisualizerPlacement::default(),
            ))),
        }),
        PaneSetting::PictureVisualizerPlacement => Some(SettingWords {
            label: VISUALIZER_PLACEMENT_TITLE,
            row: None,
            choices: &PICTURE_PLACEMENT_LABELS,
            default: Some(PaneSettingValue::Choice(placement_label(
                PictureVisualizerPlacement::default().into(),
            ))),
        }),
        PaneSetting::CardVisualizerOverCover => Some(SettingWords {
            label: "Draw Over the Card's Cover",
            row: None,
            choices: &[],
            default: Some(PaneSettingValue::Toggle(
                VisualizerConfig::shipped().card_over_cover,
            )),
        }),
        // On by default: Reset to Defaults gives the pane the layer back.
        PaneSetting::PaneLayer(_, layer) => Some(SettingWords {
            label: layer.label(),
            row: Some(OVER_THE_COVER_TITLE),
            choices: &[],
            default: Some(PaneSettingValue::Toggle(true)),
        }),
        // Every other setting has a Settings row (`settings_key`).
        PaneSetting::CoverFit
        | PaneSetting::TheaterCoverFit
        | PaneSetting::TheaterLyrics
        | PaneSetting::CoverExtendEdges
        | PaneSetting::LyricsAlignment
        | PaneSetting::LyricsWordHighlight
        | PaneSetting::LyricsOtherLines
        | PaneSetting::LyricsBackdropBlur
        | PaneSetting::StripShowTitle
        | PaneSetting::StripShowArtist
        | PaneSetting::StripShowAlbum
        | PaneSetting::StripShowFormatInfo
        | PaneSetting::StripShowLabels
        | PaneSetting::StripMergedMode
        | PaneSetting::StripSeparator
        | PaneSetting::SeekbarStyle
        | PaneSetting::MiniSeekbarStyle
        | PaneSetting::BarStyle
        | PaneSetting::MiniShowArtwork
        | PaneSetting::MiniShowVolume
        | PaneSetting::MiniShowModes
        | PaneSetting::BarMode(_)
        | PaneSetting::BarShowActiveModes
        | PaneSetting::BarOverCover
        | PaneSetting::BarOverCoverStyle
        | PaneSetting::BarOverCoverAutoHide
        | PaneSetting::CardSurface
        | PaneSetting::CardCorners
        | PaneSetting::CardPosition
        | PaneSetting::CardRating
        | PaneSetting::CardModeKeys
        | PaneSetting::NavLayout => None,
    }
}

/// `entries` under `title`, when there is one.
fn titled<M>(
    mut entries: Vec<PanelMenuEntry<M>>,
    title: Option<&'static str>,
) -> Vec<PanelMenuEntry<M>> {
    if let (Some(title), Some(first)) = (title, entries.first_mut()) {
        first.lead = PanelMenuLead::Title(title);
    }
    entries
}

/// A setting's `choices` as check rows, `now` ticked, each row's message
/// from `pick`.
fn choice_entries<M>(
    choices: &'static [&'static str],
    now: PaneSettingValue,
    pick: impl Fn(&'static str) -> M,
) -> Vec<PanelMenuEntry<M>> {
    choices
        .iter()
        .map(|&choice| {
            PanelMenuEntry::check(
                choice,
                now == PaneSettingValue::Choice(choice),
                pick(choice),
            )
        })
        .collect()
}

/// The Over the Cover Style group for a cover menu outside the pane grid
/// (the classic Queue column's), under its Player Bar row: the cover panes'
/// words and rows, `now` (the style's label) ticked, each row's message from
/// `pick`, which goes to [`PaneSetting::BarOverCoverStyle`]'s write path.
pub(crate) fn bar_over_cover_style_rows<M>(
    now: &'static str,
    pick: impl Fn(&'static str) -> M,
) -> Vec<PanelMenuEntry<M>> {
    setting_words(PaneSetting::BarOverCoverStyle).map_or_else(Vec::new, |words| {
        titled(
            choice_entries(words.choices, PaneSettingValue::Choice(now), pick),
            Some(words.label),
        )
    })
}

/// The Auto-Hide row for a cover menu outside the pane grid (the classic
/// Queue column's), after its style group: the cover panes' words, `on`
/// ticked, the row's message from `pick` (the state it sets).
pub(crate) fn bar_over_cover_auto_hide_rows<M>(
    on: bool,
    pick: impl Fn(bool) -> M,
) -> Vec<PanelMenuEntry<M>> {
    setting_words(PaneSetting::BarOverCoverAutoHide).map_or_else(Vec::new, |words| {
        vec![PanelMenuEntry::check(words.label, on, pick(!on))]
    })
}

impl Nokkvi {
    /// Theater Mode's Theater Lyrics rows; none with lyrics off or under a
    /// station, which have no words to place.
    pub(crate) fn theater_lyrics_rows(&self) -> Vec<PanelMenuEntry<Message>> {
        if !self.settings.lyrics_mode.is_active() || !self.active_playback.is_queue() {
            return Vec::new();
        }
        self.pane_choice_rows(None, PaneSetting::TheaterLyrics)
    }

    /// Theater Mode's Extend Cover Edges row, after its own fit while that
    /// is Native: Theater Mode is no pane, so its menu builds its settings
    /// by hand (`playing_panel_menu`). Empty at Crop or Stretch.
    pub(crate) fn theater_extend_edges_rows(&self) -> Vec<PanelMenuEntry<Message>> {
        if crate::theme::theater_cover_fit() != CoverPaneFit::Native {
            return Vec::new();
        }
        self.pane_check_rows(&[PaneSetting::CoverExtendEdges], setting_words)
    }

    /// The groups of settings `panel`'s right-click menu lists right now;
    /// none for a panel that lists no setting. The one table the menu's rows
    /// and its Reset to Defaults both read.
    fn pane_setting_groups(&self, panel: PanelKind) -> Vec<PaneSettingGroup> {
        match panel {
            PanelKind::NowPlaying | PanelKind::Artwork => self.playing_setting_groups(panel),
            // They show the playing song and host the lifted bar after the
            // covers: Over the Cover on the one it sits on.
            PanelKind::Visualizer | PanelKind::Lyrics => {
                let mut groups = Self::fixed_setting_groups(panel).to_vec();
                if self.panel_could_host_bar(panel) {
                    groups.push(BAR_OVER_COVER);
                    groups.extend(self.bar_over_cover_groups());
                }
                groups
            }
            PanelKind::PlayerBar => {
                let mut groups = Self::fixed_setting_groups(panel).to_vec();
                if let Some(at) = groups.iter().position(|group| *group == BAR_OVER_COVER) {
                    if self.over_cover_moves_the_player() {
                        groups.splice(at + 1..at + 1, self.bar_over_cover_groups());
                    } else {
                        groups.remove(at);
                    }
                }
                groups
            }
            // The card standing, docked or in a pane of its own: the player's
            // style, what it is drawn on, its corners, its mode keys, its
            // stars and its seek bar's style. Where it sits on a cover is the
            // lifted card's.
            //
            // In Theater Mode only what the card there shows: another style
            // would take the card from under the menu, and nothing is over a
            // cover there.
            PanelKind::NowPlayingCard => {
                let mut groups = Vec::new();
                if self.theater_card().is_none() {
                    groups.push(PaneSettingGroup::Choices(PaneSetting::BarStyle));
                    if self.over_cover_moves_the_player() {
                        groups.push(BAR_OVER_COVER);
                        groups.extend(self.bar_over_cover_groups());
                    }
                }
                groups.extend([
                    PaneSettingGroup::Choices(PaneSetting::CardSurface),
                    PaneSettingGroup::Choices(PaneSetting::CardCorners),
                    PaneSettingGroup::Choices(PaneSetting::CardModeKeys),
                    PaneSettingGroup::Checks(&[PaneSetting::CardRating]),
                ]);
                groups.extend(self.card_visualizer_groups());
                groups.push(*Self::seek_style_in_force());
                groups
            }
            PanelKind::Main
            | PanelKind::View(_)
            | PanelKind::TrackInfo
            | PanelKind::MetadataStrip
            | PanelKind::SeekBar
            | PanelKind::Navigation
            | PanelKind::Empty => Self::fixed_setting_groups(panel).to_vec(),
        }
    }

    /// Whether the menu of the player, the bar's and the card's alike, lists
    /// Over the Cover: not where the player has a pane of its own among the
    /// panes drawn and no cover of theirs would take it from there, which
    /// leaves the setting nothing to change. One view over the panes has the
    /// player docked, and the Queue's cover to lift it onto.
    fn over_cover_moves_the_player(&self) -> bool {
        self.layout.bar_panel().is_none() || !self.layout_active() || self.layout_could_lift_bar()
    }

    /// The Over the Cover style's choices (Card / Bar) while the player is a
    /// bar, then Auto-Hide,
    /// right after the Over the Cover row wherever a menu lists it, while the
    /// setting is on: off, neither changes anything on screen, and the
    /// Settings view hides their rows too.
    fn bar_over_cover_groups(&self) -> Vec<PaneSettingGroup> {
        if !self.settings.player_bar_over_cover {
            return Vec::new();
        }
        let auto_hide = PaneSettingGroup::Checks(&[PaneSetting::BarOverCoverAutoHide]);
        // A player that is the card comes up as one.
        if self.player_style() == PlayerStyle::Card {
            return vec![auto_hide];
        }
        vec![
            PaneSettingGroup::Choices(PaneSetting::BarOverCoverStyle),
            auto_hide,
        ]
    }

    /// The groups of the Now Playing card's own menu: the settings that
    /// shape the card and nothing of the docked bar's (its style, its mode
    /// buttons and Show Active Mode Buttons: the card has its mode keys
    /// instead). What makes it the card first: the Player Style, whose Card is
    /// lit on every card ([`Self::style_on_screen`]). It says what Over the
    /// Cover Style would, for a player that is a bar and only comes up as the
    /// card, so that one is not listed: two groups with a Card and a Bar each
    /// read as one question asked twice. Over the Cover off docks the player,
    /// the way out. Then the card's surface, its corners, its position and its
    /// mode keys, its stars and Auto-Hide (two checks, one group), then the seek
    /// style the card draws. The one list the menu's rows and its Reset to Defaults read.
    fn cover_card_setting_groups(&self) -> Vec<PaneSettingGroup> {
        use PaneSetting as S;
        use PaneSettingGroup::{Checks, Choices};
        let mut groups = vec![Choices(S::BarStyle), BAR_OVER_COVER];
        groups.extend([
            Choices(S::CardSurface),
            Choices(S::CardCorners),
            Choices(S::CardPosition),
            Choices(S::CardModeKeys),
            Checks(&[S::CardRating, S::BarOverCoverAutoHide]),
        ]);
        groups.extend(self.card_visualizer_groups());
        groups.push(*Self::seek_style_in_force());
        groups
    }

    /// The live Placement of the mode on right now (Scope and MilkDrop in the words of the other two); `None`
    /// while it is Off.
    fn visualizer_placement_now(&self) -> Option<VisualizerPlacement> {
        let cfg = &self.settings.visualizer;
        match self.settings.visualization_mode {
            VisualizationMode::Bars => Some(cfg.bars.placement),
            VisualizationMode::Lines => Some(cfg.lines.placement),
            VisualizationMode::Scope => Some(cfg.scope.placement.into()),
            VisualizationMode::Milkdrop => Some(cfg.milkdrop.placement.into()),
            VisualizationMode::Off => None,
        }
    }

    /// Put every mode at `placement`, so stepping through the modes keeps the
    /// visualizer where the menu put it: Scope and MilkDrop, which have no
    /// bottom band, go over the cover for it. The Visualizer settings still
    /// place each mode on its own.
    fn place_every_visualizer(&mut self, placement: VisualizerPlacement) -> Task<Message> {
        if self.every_visualizer_is_at(placement) {
            return Task::none();
        }
        let picture = picture_placement(placement);
        self.change_visualizer_settings(|cfg| {
            cfg.bars.placement = placement;
            cfg.lines.placement = placement;
            cfg.scope.placement = picture;
            cfg.milkdrop.placement = picture;
        })
    }

    /// Whether a pick of `placement` ([`Self::place_every_visualizer`]) would
    /// move nothing.
    fn every_visualizer_is_at(&self, placement: VisualizerPlacement) -> bool {
        let cfg = &self.settings.visualizer;
        [cfg.bars.placement, cfg.lines.placement] == [placement; 2]
            && [cfg.scope.placement, cfg.milkdrop.placement] == [picture_placement(placement); 2]
    }

    /// Where the visualizer goes, on either menu of the card: the placement
    /// of the mode on right now, none while a Visualizer pane has every mode
    /// whatever its placement, nor in Theater Mode, where it plays over the
    /// cover, then Draw Over the Card's Cover while the card
    /// draws bars or a line and has its cover above the controls to put them
    /// on.
    fn card_visualizer_groups(&self) -> Vec<PaneSettingGroup> {
        if self.visualizer_placement_now().is_none()
            || self.visualizer_panel_hosts()
            || self.theater_card().is_some()
        {
            return Vec::new();
        }
        if matches!(
            self.settings.visualization_mode,
            VisualizationMode::Scope | VisualizationMode::Milkdrop
        ) {
            return vec![PaneSettingGroup::Choices(
                PaneSetting::PictureVisualizerPlacement,
            )];
        }
        let mut groups = vec![PaneSettingGroup::Choices(PaneSetting::VisualizerPlacement)];
        let on_the_card = self
            .visualizer_slots(&self.visualizer_config.read())
            .card
            .is_some();
        if on_the_card
            && self
                .card_site()
                .is_some_and(|site| cover_card::stacks_small_cover(site.room()))
        {
            groups.push(PaneSettingGroup::Checks(&[
                PaneSetting::CardVisualizerOverCover,
            ]));
        }
        groups
    }

    /// The choices of the seek bar style in force, the one the player bar,
    /// the Seek Bar pane and the card draw (`theme::active_seekbar_style`):
    /// the mini player has its own.
    fn seek_style_in_force() -> &'static PaneSettingGroup {
        const STANDARD: PaneSettingGroup = PaneSettingGroup::Choices(PaneSetting::SeekbarStyle);
        const MINI: PaneSettingGroup = PaneSettingGroup::Choices(PaneSetting::MiniSeekbarStyle);
        if crate::theme::is_mini_player() {
            &MINI
        } else {
            &STANDARD
        }
    }

    /// The groups of the two panes that show a cover, Now Playing and
    /// Browsing Art: the cover's fit while the pane shows one as a picture
    /// (the playing song's with Cover Art hidden is none, except on a Now
    /// Playing pane that draws neither layer, `playing_cover_hidden`; the
    /// views' panels show theirs whatever that setting hides), with Extend
    /// Cover Edges after it at Native Shape, then Over the
    /// Cover: a check row for each layer the pane would draw if it let
    /// itself (`panel_could_host`: not with a Lyrics or Visualizer pane in
    /// the layout, or a pane before it in the layer's order, taking it;
    /// Browsing Art comes after Now Playing, on the playing song, and takes
    /// the visualizer alone over a station's panel while it follows
    /// Radios) and the player bar while the pane hosts it or would with the
    /// setting on (`panel_could_host_bar`), then the visualizer's modes
    /// while it draws the visualizer.
    /// So the pane can be stripped to the cover from its own menu, and
    /// nothing else loses a layer.
    fn playing_setting_groups(&self, panel: PanelKind) -> Vec<PaneSettingGroup> {
        use PaneSetting as S;
        use PaneSettingGroup::Choices;
        // The playing song's surface the pane is right now; none for
        // Browsing Art following a view.
        let surface = if panel == PanelKind::Artwork {
            self.artwork_pane_shows_playing()
                .then_some(PlayingSurface::Artwork)
        } else {
            Some(PlayingSurface::NowPlaying)
        };
        let mut groups = Vec::new();
        if surface.is_none_or(|surface| !self.playing_cover_hidden(surface)) {
            groups.push(Choices(S::CoverFit));
            if crate::theme::cover_pane_fit() == CoverPaneFit::Native {
                groups.push(PaneSettingGroup::Checks(&[S::CoverExtendEdges]));
            }
        }
        let mut rows = [S::PaneLayer(panel, PlayingLayer::Lyrics); 3];
        let mut len = 0;
        for layer in PlayingLayer::ALL {
            if self.panel_could_host(panel, layer) {
                rows[len] = S::PaneLayer(panel, layer);
                len += 1;
            }
        }
        if self.panel_could_host_bar(panel) {
            rows[len] = S::BarOverCover;
            len += 1;
        }
        if len > 0 {
            groups.push(PaneSettingGroup::Layers { rows, len });
        }
        if self.panel_could_host_bar(panel) {
            groups.extend(self.bar_over_cover_groups());
        }
        if self.panel_steps_visualizer(panel) {
            groups.push(Choices(S::VisualizerMode));
        }
        groups
    }

    /// The groups of a panel whose list does not depend on what the layout
    /// holds.
    fn fixed_setting_groups(panel: PanelKind) -> &'static [PaneSettingGroup] {
        use PaneSetting as S;
        use PaneSettingGroup::{Checks, Choices};
        match panel {
            PanelKind::Lyrics => &[
                Choices(S::LyricsAlignment),
                Choices(S::LyricsWordHighlight),
                Choices(S::LyricsOtherLines),
                Choices(S::LyricsBackdropBlur),
            ],
            PanelKind::Visualizer => &[Choices(S::VisualizerMode)],
            PanelKind::MetadataStrip => &[
                Checks(&[
                    S::StripShowTitle,
                    S::StripShowArtist,
                    S::StripShowAlbum,
                    S::StripShowFormatInfo,
                ]),
                Checks(&[S::StripShowLabels, S::StripMergedMode]),
                Choices(S::StripSeparator),
            ],
            // The style in force: the mini player has its own.
            PanelKind::SeekBar => std::slice::from_ref(Self::seek_style_in_force()),
            // The player bar's own menu, docked or in a pane: its seek
            // bar's style and the mode buttons it shows.
            PanelKind::PlayerBar => {
                if crate::theme::is_mini_player() {
                    &[
                        Choices(S::BarStyle),
                        BAR_OVER_COVER,
                        Checks(&[S::MiniShowArtwork, S::MiniShowVolume, S::MiniShowModes]),
                        Choices(S::MiniSeekbarStyle),
                        Checks(QUEUE_MODE_BUTTONS),
                        Checks(AUDIO_MODE_BUTTONS),
                        Checks(&[S::BarShowActiveModes]),
                    ]
                } else {
                    &[
                        Choices(S::BarStyle),
                        BAR_OVER_COVER,
                        Choices(S::SeekbarStyle),
                        Checks(QUEUE_MODE_BUTTONS),
                        Checks(AUDIO_MODE_BUTTONS),
                        Checks(&[S::BarShowActiveModes]),
                    ]
                }
            }
            // Track Info shares the strip's menu and lists none of the
            // strip's settings: they shape the strip, not its three lines.
            // Now Playing's and Browsing Art's lists are
            // `playing_setting_groups`, and the card's in
            // `pane_setting_groups`.
            PanelKind::Main
            | PanelKind::View(_)
            | PanelKind::NowPlaying
            | PanelKind::Artwork
            | PanelKind::TrackInfo
            | PanelKind::NowPlayingCard
            | PanelKind::Navigation
            | PanelKind::Empty => &[],
        }
    }

    /// Every setting `panel`'s right-click menu lists, in menu order: what
    /// its Reset to Defaults puts back, with the rows that reset brings on
    /// screen ([`Self::pane_reset_settings`]).
    pub(crate) fn pane_menu_settings(&self, panel: PanelKind) -> Vec<PaneSetting> {
        self.pane_setting_groups(panel)
            .iter()
            .flat_map(|group| group.settings().iter().copied())
            .collect()
    }

    /// Every setting `panel`'s Reset to Defaults puts back: what its menu
    /// lists, and each row a listed setting brings on screen at its default
    /// ([`PaneSetting::row_shown_at_default`]), so no row is left showing
    /// off its default after the reset.
    pub(crate) fn pane_reset_settings(&self, panel: PanelKind) -> Vec<PaneSetting> {
        let mut settings = self.pane_menu_settings(panel);
        let revealed: Vec<_> = settings
            .iter()
            .filter_map(|setting| setting.row_shown_at_default())
            .filter(|row| !settings.contains(row))
            .collect();
        settings.extend(revealed);
        settings
    }

    /// The choices of a setting, as its Settings row lists them; empty for
    /// an on/off setting.
    pub(crate) fn pane_setting_choices(setting: PaneSetting) -> &'static [&'static str] {
        setting_words(setting).map_or(&[], |words| words.choices)
    }

    /// What a setting's reset writes: the `default` of its Settings row (the
    /// value the Settings view's own reset writes), or, for the visualizer
    /// mode, the mode a fresh install starts in, and on for a pane's layer.
    pub(crate) fn pane_setting_default(setting: PaneSetting) -> Option<PaneSettingValue> {
        setting_words(setting).and_then(|words| words.default)
    }

    /// What a setting holds right now, read where the pane that shows it
    /// reads it: `settings`, or the theme's mirror of it for what the
    /// widgets draw from without view data.
    pub(crate) fn pane_setting_now(&self, setting: PaneSetting) -> PaneSettingValue {
        use PaneSettingValue::{Choice, Toggle};
        match setting {
            PaneSetting::CoverFit => Choice(crate::theme::cover_pane_fit().as_label()),
            PaneSetting::TheaterCoverFit => Choice(crate::theme::theater_cover_fit().as_label()),
            PaneSetting::TheaterLyrics => Choice(self.settings.theater_lyrics.as_label()),
            PaneSetting::CoverExtendEdges => Toggle(crate::theme::cover_extend_edges()),
            PaneSetting::LyricsAlignment => Choice(self.settings.lyrics_alignment.as_label()),
            PaneSetting::LyricsWordHighlight => {
                Choice(self.settings.lyrics_word_highlight.as_label())
            }
            PaneSetting::LyricsOtherLines => Choice(self.settings.lyrics_other_lines.as_label()),
            PaneSetting::LyricsBackdropBlur => {
                Choice(self.settings.lyrics_backdrop_blur.as_label())
            }
            PaneSetting::VisualizerMode => Choice(self.settings.visualization_mode.label()),
            PaneSetting::VisualizerPlacement | PaneSetting::PictureVisualizerPlacement => Choice(
                placement_label(self.visualizer_placement_now().unwrap_or_default()),
            ),
            PaneSetting::CardVisualizerOverCover => {
                Toggle(self.settings.visualizer.card_over_cover)
            }
            PaneSetting::PaneLayer(panel, layer) => Toggle(self.layout.layers.shows(panel, layer)),
            PaneSetting::StripShowTitle => Toggle(crate::theme::strip_show_title()),
            PaneSetting::StripShowArtist => Toggle(crate::theme::strip_show_artist()),
            PaneSetting::StripShowAlbum => Toggle(crate::theme::strip_show_album()),
            PaneSetting::StripShowFormatInfo => Toggle(crate::theme::strip_show_format_info()),
            PaneSetting::StripShowLabels => Toggle(crate::theme::strip_show_labels()),
            PaneSetting::StripMergedMode => Toggle(crate::theme::strip_merged_mode()),
            PaneSetting::StripSeparator => Choice(crate::theme::strip_separator().as_label()),
            PaneSetting::SeekbarStyle => Choice(crate::theme::seekbar_style().as_label()),
            PaneSetting::MiniSeekbarStyle => {
                Choice(crate::theme::mini_player_seekbar_style().as_label())
            }
            PaneSetting::BarStyle => Choice(self.style_on_screen().as_label()),
            PaneSetting::MiniShowArtwork => Toggle(crate::theme::mini_player_show_artwork()),
            PaneSetting::MiniShowVolume => Toggle(crate::theme::mini_player_show_volume()),
            PaneSetting::MiniShowModes => Toggle(crate::theme::mini_player_show_modes()),
            PaneSetting::BarMode(mode) => Toggle(!self.bar_menu_modes().contains(mode)),
            PaneSetting::BarShowActiveModes => Toggle(self.settings.player_bar_show_active_modes),
            PaneSetting::BarOverCover => Toggle(self.settings.player_bar_over_cover),
            PaneSetting::BarOverCoverStyle => {
                Choice(self.settings.player_bar_over_cover_style.as_label())
            }
            PaneSetting::BarOverCoverAutoHide => {
                Toggle(self.settings.player_bar_over_cover_auto_hide)
            }
            PaneSetting::CardSurface => Choice(self.settings.player_bar_card_surface.as_label()),
            PaneSetting::CardCorners => Choice(self.settings.player_bar_card_corners.as_label()),
            PaneSetting::CardPosition => Choice(self.settings.player_bar_card_position.as_label()),
            PaneSetting::CardRating => Toggle(self.settings.player_bar_card_rating),
            PaneSetting::CardModeKeys => Choice(self.settings.player_bar_card_keys.as_label()),
            PaneSetting::NavLayout => Choice(crate::theme::nav_layout().as_label()),
        }
    }

    /// The settings part of `panel`'s right-click menu, as the groups
    /// `join_panel_groups` takes: one group per setting (the badges of one
    /// Settings row share a group), then Reset to Defaults alone, where a
    /// listed setting has a default for it to write. Empty for a panel that
    /// lists no setting. The Now Playing card's starts with the preset
    /// controls while MilkDrop plays on it (`with_card_presets`).
    pub(crate) fn pane_setting_menu(&self, panel: PanelKind) -> Vec<Vec<PanelMenuEntry<Message>>> {
        let settings = self.settings_menu(
            Some(panel),
            self.pane_setting_groups(panel),
            Message::Layout(LayoutMessage::ResetPaneSettings(panel)),
        );
        if panel == PanelKind::NowPlayingCard {
            self.with_card_presets(settings)
        } else {
            settings
        }
    }

    /// The Now Playing card's own right-click menu
    /// ([`Self::cover_card_setting_groups`]), then Reset to Defaults, under
    /// the preset controls while MilkDrop plays on it (`with_card_presets`).
    pub(crate) fn cover_card_menu(&self) -> Vec<Vec<PanelMenuEntry<Message>>> {
        self.with_card_presets(self.settings_menu(
            None,
            self.cover_card_setting_groups(),
            Message::Layout(LayoutMessage::ResetCoverCardSettings),
        ))
    }

    /// Every setting the card's menu lists, in menu order: what its Reset
    /// to Defaults puts back.
    pub(crate) fn cover_card_menu_settings(&self) -> Vec<PaneSetting> {
        self.cover_card_setting_groups()
            .iter()
            .flat_map(|group| group.settings().iter().copied())
            .collect()
    }

    /// The writes the card menu's Reset to Defaults makes.
    pub(crate) fn cover_card_reset_writes(&self) -> Vec<(PaneSetting, PaneSettingValue)> {
        self.reset_writes(self.cover_card_menu_settings())
    }

    /// The card menu's Reset to Defaults: every setting it lists back to its
    /// default, each through its own write path. Over the Cover goes off
    /// with it, as on the bar's menu and the cover's.
    pub(crate) fn handle_reset_cover_card_settings(&mut self) -> Task<Message> {
        self.open_menu = None;
        let tasks: Vec<_> = self
            .cover_card_reset_writes()
            .into_iter()
            .map(|(setting, value)| self.write_pane_setting(setting, value))
            .collect();
        Task::batch(tasks)
    }

    /// A menu of settings: `listed`'s groups (titled for `panel`'s menu, or
    /// the card's with `None`), then `reset` alone, where a listed setting
    /// has a default for it to write.
    fn settings_menu(
        &self,
        panel: Option<PanelKind>,
        listed: Vec<PaneSettingGroup>,
        reset: Message,
    ) -> Vec<Vec<PanelMenuEntry<Message>>> {
        let resettable = listed
            .iter()
            .flat_map(PaneSettingGroup::settings)
            .any(|setting| Self::pane_setting_default(*setting).is_some());
        let mut groups: Vec<Vec<PanelMenuEntry<Message>>> = listed
            .into_iter()
            .map(|group| match group {
                PaneSettingGroup::Choices(setting) => self.pane_choice_rows(panel, setting),
                PaneSettingGroup::Checks(settings) => self.pane_check_rows(settings, setting_words),
                PaneSettingGroup::Layers { rows, len } => {
                    self.pane_check_rows(&rows[..len], layer_words)
                }
            })
            .filter(|group| !group.is_empty())
            .collect();
        if resettable && !groups.is_empty() {
            groups.push(vec![PanelMenuEntry::reset_to_defaults(reset)]);
        }
        groups
    }

    /// A setting's choices as check rows under its name, the one in force
    /// ticked.
    fn pane_choice_rows(
        &self,
        panel: Option<PanelKind>,
        setting: PaneSetting,
    ) -> Vec<PanelMenuEntry<Message>> {
        // The cover's fit keeps the rows its panes have always listed.
        if setting == PaneSetting::CoverFit {
            return Self::cover_fit_rows(setting, crate::theme::cover_pane_fit());
        }
        let Some(words) = setting_words(setting) else {
            return Vec::new();
        };
        let entries = choice_entries(words.choices, self.pane_setting_now(setting), |choice| {
            Message::Layout(LayoutMessage::SetPaneSetting(
                setting,
                PaneSettingValue::Choice(choice),
            ))
        });
        // "Lyrics: Alignment" is "Alignment" on the Lyrics pane's own menu,
        // and the visualizer's modes are "Mode" on the Visualizer pane's.
        let title =
            if setting == PaneSetting::VisualizerMode && panel == Some(PanelKind::Visualizer) {
                VISUALIZER_MODE_TITLE
            } else {
                panel
                    .and_then(|panel| words.label.strip_prefix(panel.label()))
                    .and_then(|rest| rest.strip_prefix(": "))
                    .unwrap_or(words.label)
            };
        titled(entries, Some(title))
    }

    /// On/off settings as check rows, each sending the other state. The
    /// badges of one Settings row go under that row's name.
    fn pane_check_rows(
        &self,
        settings: &[PaneSetting],
        words_of: fn(PaneSetting) -> Option<SettingWords>,
    ) -> Vec<PanelMenuEntry<Message>> {
        let mut title = None;
        let entries = settings
            .iter()
            .filter_map(|&setting| {
                let words = words_of(setting)?;
                title = title.or(words.row);
                let on = self.pane_setting_now(setting) == PaneSettingValue::Toggle(true);
                Some(PanelMenuEntry::check(
                    words.label,
                    on,
                    Message::Layout(LayoutMessage::SetPaneSetting(
                        setting,
                        PaneSettingValue::Toggle(!on),
                    )),
                ))
            })
            .collect();
        titled(entries, title)
    }

    /// A row of a pane's menu set `setting`: close the menu and write it.
    pub(crate) fn handle_set_pane_setting(
        &mut self,
        setting: PaneSetting,
        value: PaneSettingValue,
    ) -> Task<Message> {
        self.open_menu = None;
        let (shown, was) = (self.style_on_screen(), self.player_style());
        let picked = self.write_pane_setting(setting, value);
        // A bar picked on a card is a bar over a cover as well; a pick that
        // had no room is none.
        let now = self.player_style();
        let bar_for_card = setting == PaneSetting::BarStyle
            && shown == PlayerStyle::Card
            && now != PlayerStyle::Card
            && value == PaneSettingValue::Choice(now.as_label());
        if !bar_for_card || !self.settings.player_bar_over_cover {
            return picked;
        }
        Task::batch([picked, self.bar_over_cover_picked(was)])
    }

    /// Write the Over the Cover Style, as its row does.
    pub(super) fn write_over_cover_style(&mut self, style: OverCoverStyle) -> Task<Message> {
        self.write_pane_setting(
            PaneSetting::BarOverCoverStyle,
            PaneSettingValue::Choice(style.as_label()),
        )
    }

    /// A pane menu's Reset to Defaults: every setting `panel`'s menu lists
    /// goes back to its default, each through its own write path, and a
    /// cover pane draws both layers again. A setting already there is left
    /// alone, as the Settings view's reset leaves it.
    pub(crate) fn handle_reset_pane_settings(&mut self, panel: PanelKind) -> Task<Message> {
        self.open_menu = None;
        let mut tasks: Vec<_> = self
            .reset_writes(self.pane_reset_settings(panel))
            .into_iter()
            .map(|(setting, value)| self.write_pane_setting(setting, value))
            .collect();
        // A cover pane gets both layers back, the ones it lists no row for
        // right now too (a Lyrics pane holding the lyrics, Browsing Art
        // following a view): they are the pane's, and would stay off when
        // that changes.
        for layer in PlayingLayer::ALL {
            tasks.push(self.set_panel_layer(panel, layer, true));
        }
        Task::batch(tasks)
    }

    /// What a Reset to Defaults over `settings` writes: each one that has a
    /// default and is not at it, to that default, every value read before the
    /// first write. A setting already there is left alone, as the Settings
    /// view's reset leaves it. The Settings rows come first, in the menu's
    /// order, then what saves on a task (`PaneSetting::saves_on_a_task`): a
    /// row's write reloads the app's settings from the store, which would put
    /// back a value written before it and still being saved (a Visualizer
    /// pane's reset kept the mode it reset).
    fn reset_writes(&self, settings: Vec<PaneSetting>) -> Vec<(PaneSetting, PaneSettingValue)> {
        let mut writes: Vec<_> = settings
            .into_iter()
            // Which player it is is no detail of the player: a reset of its
            // details keeps it, and the pane it is in.
            .filter(|setting| *setting != PaneSetting::BarStyle)
            .filter_map(|setting| {
                let default = Self::pane_setting_default(setting)?;
                (!self.pane_setting_is_at(setting, default)).then_some((setting, default))
            })
            .collect();
        writes.sort_by_key(|(setting, _)| setting.saves_on_a_task());
        writes
    }

    /// Whether writing `value` to `setting` would change nothing. A placement
    /// row is ticked at the mode that is on, and its write moves every mode.
    fn pane_setting_is_at(&self, setting: PaneSetting, value: PaneSettingValue) -> bool {
        let placement = match (setting, value) {
            (
                PaneSetting::VisualizerPlacement | PaneSetting::PictureVisualizerPlacement,
                PaneSettingValue::Choice(label),
            ) => placement_labelled(label),
            _ => None,
        };
        match placement {
            Some(placement) => self.every_visualizer_is_at(placement),
            None => self.pane_setting_now(setting) == value,
        }
    }

    /// Write one listed setting: through `handle_settings_general` for a
    /// Settings row (saved, mirrored into the theme the panes draw from and
    /// its side effects run, on this frame), through the player bar
    /// button's path for the visualizer mode, and into the layout for a
    /// pane's layers.
    fn write_pane_setting(
        &mut self,
        setting: PaneSetting,
        value: PaneSettingValue,
    ) -> Task<Message> {
        let Some(key) = setting.settings_key() else {
            return self.write_button_setting(setting, value);
        };
        let value = match value {
            PaneSettingValue::Choice(label) => SettingValue::Enum {
                val: label.to_string(),
                options: Self::pane_setting_choices(setting).to_vec(),
            },
            PaneSettingValue::Toggle(on) => SettingValue::Bool(on),
        };
        // The Settings rows show the same value: rebuild them on the next
        // visit.
        self.settings_page.config_dirty = true;
        self.handle_settings_general(key.to_string(), value)
    }

    /// Write a setting with no Settings row: the visualizer mode through its
    /// player bar button's path, a pane's layer into the layout.
    fn write_button_setting(
        &mut self,
        setting: PaneSetting,
        value: PaneSettingValue,
    ) -> Task<Message> {
        match (setting, value) {
            (PaneSetting::VisualizerMode, PaneSettingValue::Choice(label)) => {
                match VisualizationMode::from_label(label) {
                    Some(mode) => self.set_visualization_mode(mode),
                    None => {
                        warn!(" [LAYOUT] {label:?} is no visualizer mode");
                        Task::none()
                    }
                }
            }
            (
                PaneSetting::VisualizerPlacement | PaneSetting::PictureVisualizerPlacement,
                PaneSettingValue::Choice(label),
            ) => match placement_labelled(label) {
                Some(placement) => self.place_every_visualizer(placement),
                None => Task::none(),
            },
            (PaneSetting::CardVisualizerOverCover, PaneSettingValue::Toggle(on)) => self
                .handle_visualizer_config_write(
                    keys::CARD_OVER_COVER.to_string(),
                    SettingValue::Bool(on),
                    None,
                ),
            (PaneSetting::PaneLayer(panel, layer), PaneSettingValue::Toggle(shown)) => {
                self.set_panel_layer(panel, layer, shown)
            }
            _ => {
                warn!(" [LAYOUT] {setting:?} takes no {value:?}");
                Task::none()
            }
        }
    }
}
