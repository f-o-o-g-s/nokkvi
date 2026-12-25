//! Track-info strip settings — display location, click action, separator.

use serde::{Deserialize, Serialize};

use crate::define_labeled_enum;

define_labeled_enum! {
    /// Track info display mode — controls where now-playing track metadata is shown.
    ///
    /// Serializes to snake_case strings for redb storage.
    /// Legacy `true`/`false` values are handled via serde alias on the settings field.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum TrackInfoDisplay {
        /// No track info strip (default)
        #[default]
        Off { label: "Off", wire: "off" },
        /// Track info strip in the player bar (bottom), below the controls
        PlayerBar { label: "Player Bar", wire: "player_bar" },
        /// Track info strip in the player bar, above the controls: the
        /// same strip row `TopBarUnder` hangs under the nav bar, docked on
        /// top of the player bar instead.
        PlayerBarAbove { label: "Player Bar Above", wire: "player_bar_above" },
        /// Track info strip at the top of the window (side nav only)
        TopBar { label: "Top Bar", wire: "top_bar" },
        /// Track info strip rendered in its own row directly beneath the
        /// nav bar (top-nav layout) — uses the same separator-above
        /// styling as the player-bar strip instead of being merged into
        /// the nav row. In side-nav and none-nav layouts (where there
        /// is no horizontal nav row), behaves the same as `TopBar`:
        /// the strip sits above the main content.
        TopBarUnder { label: "Top Bar Under", wire: "top_bar_under" },
        /// Artwork + title/artist/album stacked to the left of the
        /// transport controls in the player bar (an inline track-info
        /// column instead of a separate strip).
        ///
        /// `#[serde(alias = "progress_track")]` keeps backwards
        /// compatibility with older TOML files written before the
        /// rename (the variant used to be called `ProgressTrack` when
        /// it rendered as a scrolling overlay on the progress-bar
        /// track).
        ///
        /// **Read only**: the mini player is the player bar's own style now
        /// ([`PlayerBarStyle::MiniPlayer`]), set apart from where the strip
        /// goes. The variant stays so a config or saved state from before
        /// the split still parses; `PersistedPlayerSettings::
        /// settle_player_bar_style` turns it into the style plus `Off` on
        /// every load, so nothing past the loader sees it and no Settings
        /// row offers it ([`TrackInfoDisplay::PLACEMENT_LABELS`]).
        #[serde(alias = "progress_track")]
        MiniPlayer { label: "Mini Player", wire: "mini_player" },
    }
}

impl TrackInfoDisplay {
    /// The choices of the Metadata Strip row: every place the strip can go,
    /// without the read-only [`Self::MiniPlayer`] (the last variant).
    pub const PLACEMENT_LABELS: &'static [&'static str] =
        Self::LABELS.split_at(Self::LABELS.len() - 1).0;
}

define_labeled_enum! {
    /// Which player bar is drawn where the player is a bar (the stored
    /// `player_bar_style`). Whether it is one is [`PlayerStyle`]'s to say.
    ///
    /// Serializes to snake_case strings in `config.toml` and the redb-backed
    /// `PersistedPlayerSettings`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PlayerBarStyle {
        /// One row: the transport, the seek bar, the mode buttons, the
        /// volume.
        #[default]
        Standard { label: "Standard", wire: "standard" },
        /// A cover and the title, artist and album beside the transport,
        /// with the seek bar across the top. It names the song itself, so
        /// it carries no metadata strip.
        MiniPlayer { label: "Mini Player", wire: "mini_player" },
    }
}

define_labeled_enum! {
    /// What the player looks like: the Player Style row's choices.
    ///
    /// Stored as two keys, never as one of its own: `player_bar_card` (the
    /// card or not) beside [`PlayerBarStyle`] (which bar). A build from before
    /// the card was a style deletes a `player_bar_style` value it can't read
    /// at its next save, and keeps a key it does not know. The wire strings are
    /// what `nokkvi status` calls it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub enum PlayerStyle {
        /// The Now Playing card.
        #[default]
        Card { label: "Card", wire: "card" },
        /// The player bar, one row of controls.
        Bar { label: "Bar", wire: "bar" },
        /// The player bar with a small cover and the song beside the controls.
        MiniPlayer { label: "Mini Player", wire: "mini-player" },
    }
}

/// The two stored keys of a [`PlayerStyle`]: `player_bar_card` and
/// `player_bar_style`.
pub type PlayerKeys = (bool, PlayerBarStyle);

impl PlayerStyle {
    /// What the two stored keys say.
    pub const fn stored(card: bool, bar: PlayerBarStyle) -> Self {
        if card { Self::Card } else { Self::of_bar(bar) }
    }

    /// The two stored keys of this style, over the bar stored so far.
    pub fn keys(self, bar: PlayerBarStyle) -> PlayerKeys {
        (self == Self::Card, self.bar().unwrap_or(bar))
    }

    /// The style a bar of this shape is.
    pub const fn of_bar(bar: PlayerBarStyle) -> Self {
        match bar {
            PlayerBarStyle::Standard => Self::Bar,
            PlayerBarStyle::MiniPlayer => Self::MiniPlayer,
        }
    }

    /// Which bar it is; `None` for the card.
    pub const fn bar(self) -> Option<PlayerBarStyle> {
        match self {
            Self::Card => None,
            Self::Bar => Some(PlayerBarStyle::Standard),
            Self::MiniPlayer => Some(PlayerBarStyle::MiniPlayer),
        }
    }
}

define_labeled_enum! {
    /// What Over the Cover draws over the cover (`player_bar_over_cover_style`).
    ///
    /// Serializes to snake_case strings in `config.toml` and the redb-backed
    /// `PersistedPlayerSettings`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum OverCoverStyle {
        /// A panel inset over the cover with the song, the seek bar, the
        /// transport and the volume.
        #[default]
        Card { label: "Card", wire: "card" },
        /// The player bar itself, across the bottom of the cover.
        Bar { label: "Bar", wire: "bar" },
    }
}

define_labeled_enum! {
    /// What the Card style of Over the Cover is drawn on
    /// (`player_bar_card_surface`). It picks the ground and the text's
    /// colours; the card's size and the small sharp cover beside its controls
    /// are the same on each.
    ///
    /// Serializes to snake_case strings in `config.toml` and the redb-backed
    /// `PersistedPlayerSettings`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum CoverCardSurface {
        /// A shade of the cover's main colour: dark in dark mode, light in
        /// light mode.
        #[default]
        Tinted { label: "Tinted", wire: "tinted" },
        /// The whole cover squeezed to the card's shape, blurred and dimmed
        /// as far as the card's text needs.
        Frosted { label: "Frosted", wire: "frosted" },
        /// The theme's own raised surface.
        Theme { label: "Theme", wire: "theme" },
    }
}

define_labeled_enum! {
    /// Whether the Now Playing card and its small cover have round corners
    /// (`player_bar_card_corners`), wherever the card is drawn. The controls
    /// on it follow Rounded Corners whatever this says.
    ///
    /// Serializes to snake_case strings in `config.toml` and the redb-backed
    /// `PersistedPlayerSettings`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum CoverCardCorners {
        /// As the app's own containers: round only with Rounded Corners On.
        #[default]
        MatchApp { label: "Match App", wire: "match_app" },
        /// Square in a rounded app too.
        Square { label: "Square", wire: "square" },
        /// Round in a square app too.
        Round { label: "Round", wire: "round" },
    }
}

define_labeled_enum! {
    /// Where the Card style of Over the Cover sits on its cover
    /// (`player_bar_card_position`). Listed top to bottom, as the card sits.
    ///
    /// Serializes to snake_case strings in `config.toml` and the redb-backed
    /// `PersistedPlayerSettings`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum CoverCardPosition {
        /// Along the cover's top edge, sliding out through it.
        Top { label: "Top", wire: "top" },
        /// Across the cover's middle, rising into its own slot.
        Middle { label: "Middle", wire: "middle" },
        /// Along the cover's bottom edge, sliding out through it.
        #[default]
        Bottom { label: "Bottom", wire: "bottom" },
    }
}

define_labeled_enum! {
    /// Which playback modes have a small key of their own on the Now Playing
    /// card (`player_bar_card_keys`), wherever the card is drawn. The card's
    /// own choice: the player bar's mode buttons are the bar's. Shuffle and
    /// Repeat have their toggles on the card whatever this says.
    ///
    /// Serializes to snake_case strings in `config.toml` and the redb-backed
    /// `PersistedPlayerSettings`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum CoverCardKeys {
        /// Every mode, lit while it is on.
        #[default]
        All { label: "All", wire: "all" },
        /// A mode while it is on; the card's menu lists them all.
        OnlyActive { label: "Only Active", wire: "only_active" },
        /// None; they are in the card's menu.
        None { label: "None", wire: "none" },
    }
}

impl CoverCardKeys {
    /// Whether a key can stand on the card at all, whatever is on right now.
    pub const fn can_stand(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Whether the card's menu lists the modes. By the setting alone, never
    /// by what is on: a row stays under the pointer that ticks it, and the
    /// menu's button never comes or goes with a mode.
    pub const fn in_the_menu(self) -> bool {
        !matches!(self, Self::All)
    }
}

define_labeled_enum! {
    /// Strip click action — controls what happens when clicking the track info strip.
    ///
    /// Serializes to snake_case strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum StripClickAction {
        /// Navigate to the Queue view (default)
        #[default]
        GoToQueue { label: "Go to Queue", wire: "go_to_queue" },
        /// Navigate to the album expansion for the currently playing track
        GoToAlbum { label: "Go to Album", wire: "go_to_album" },
        /// Navigate to the artist expansion for the currently playing track
        GoToArtist { label: "Go to Artist", wire: "go_to_artist" },
        /// Copy "Artist — Title" to the system clipboard
        CopyTrackInfo { label: "Copy Track Info", wire: "copy_track_info" },
        /// No action — passive display
        DoNothing { label: "Do Nothing", wire: "do_nothing" },
    }
}

define_labeled_enum! {
    /// Visual character used to separate fields in the metadata strip's merged
    /// scrolling unit (`title:` / `artist:` / `album:` joined into one marquee).
    ///
    /// Serializes to snake_case strings for TOML storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum StripSeparator {
        /// Middle dot · (matches the historical hardcoded join)
        Dot { label: "Dot ·", wire: "dot" },
        /// Bullet •
        Bullet { label: "Bullet •", wire: "bullet" },
        /// Pipe |
        Pipe { label: "Pipe |", wire: "pipe" },
        /// Em dash —
        EmDash { label: "Em dash —", wire: "em_dash" },
        /// Slash / (default — aligns the enum default with the shipped
        /// struct/persisted default chosen in the first-launch-UX retune;
        /// keeps an absent `strip_separator` key reading back as Slash)
        #[default]
        Slash { label: "Slash /", wire: "slash" },
        /// Box-drawing vertical bar │ (matches the strip's bookend dividers)
        Bar { label: "Bar │", wire: "bar" },
    }
}

impl StripSeparator {
    /// Returns the rendered string used to join visible fields. Includes the
    /// surrounding spaces so the join is visually balanced.
    pub fn as_join_str(self) -> &'static str {
        match self {
            Self::Dot => "  ·  ",
            Self::Bullet => "  •  ",
            Self::Pipe => "  |  ",
            Self::EmDash => "  —  ",
            Self::Slash => "  /  ",
            Self::Bar => "  │  ",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shipped default separator is Slash — every struct/persisted default
    /// (`TomlSettings::default()`, `PersistedPlayerSettings::default()`) uses it.
    /// Aligning the enum `#[default]` to Slash makes `StripSeparator::default()`
    /// agree with the on-disk default, so an absent `strip_separator` key (e.g.
    /// after a sparse-config strip) reads back as Slash instead of silently
    /// flipping to Dot.
    #[test]
    fn strip_separator_default_is_slash() {
        assert_eq!(StripSeparator::default(), StripSeparator::Slash);
    }

    /// Pin the `#[serde(alias = "progress_track")]` migration path.
    ///
    /// The variant was renamed from `ProgressTrack` to `MiniPlayer` during
    /// the redesign (the strip used to render as a scrolling overlay on
    /// the progress-bar track; the new design pulls the artwork/metadata
    /// into a dedicated section of the player bar). Pre-redesign TOML
    /// configs persist the wire string `"progress_track"`. Without the
    /// alias the deserializer would fail; the test fires loud if a
    /// future serde update drops alias support or a refactor removes
    /// the attribute.
    #[test]
    fn track_info_display_deserializes_progress_track_as_mini_player() {
        let mode: TrackInfoDisplay = serde_json::from_str("\"progress_track\"").unwrap();
        assert_eq!(mode, TrackInfoDisplay::MiniPlayer);
    }

    /// And the canonical `"mini_player"` wire string still works too — the
    /// alias must not displace the primary deserialization name.
    #[test]
    fn track_info_display_deserializes_mini_player_as_mini_player() {
        let mode: TrackInfoDisplay = serde_json::from_str("\"mini_player\"").unwrap();
        assert_eq!(mode, TrackInfoDisplay::MiniPlayer);
    }

    /// `PlayerBarAbove` round-trips through its wire string (config.toml /
    /// redb) and its Settings label.
    #[test]
    fn track_info_display_player_bar_above_round_trips() {
        let wire = serde_json::to_string(&TrackInfoDisplay::PlayerBarAbove).unwrap();
        assert_eq!(wire, "\"player_bar_above\"");
        let mode: TrackInfoDisplay = serde_json::from_str(&wire).unwrap();
        assert_eq!(mode, TrackInfoDisplay::PlayerBarAbove);
        assert_eq!(
            TrackInfoDisplay::PlayerBarAbove.to_string(),
            "player_bar_above"
        );
        assert_eq!(
            TrackInfoDisplay::from_label(TrackInfoDisplay::PlayerBarAbove.as_label()),
            TrackInfoDisplay::PlayerBarAbove,
        );
    }

    /// The Metadata Strip row offers every place and not the mini player,
    /// which is a Player Style.
    #[test]
    fn the_strip_rows_choices_leave_the_mini_player_out() {
        assert_eq!(
            TrackInfoDisplay::PLACEMENT_LABELS,
            [
                "Off",
                "Player Bar",
                "Player Bar Above",
                "Top Bar",
                "Top Bar Under"
            ]
        );
        assert_eq!(PlayerBarStyle::LABELS, ["Standard", "Mini Player"]);
        assert_eq!(
            serde_json::to_string(&PlayerBarStyle::MiniPlayer).unwrap(),
            "\"mini_player\""
        );
    }

    /// The Over the Cover enums: their rows' choices in cycle order, the
    /// defaults a fresh install has, and the wire strings config.toml holds.
    #[test]
    fn the_over_the_cover_enums_list_their_choices_and_wire_strings() {
        assert_eq!(OverCoverStyle::LABELS, ["Card", "Bar"]);
        assert_eq!(OverCoverStyle::default(), OverCoverStyle::Card);
        assert_eq!(CoverCardSurface::LABELS, ["Tinted", "Frosted", "Theme"]);
        assert_eq!(CoverCardSurface::default(), CoverCardSurface::Tinted);
        assert_eq!(CoverCardPosition::LABELS, ["Top", "Middle", "Bottom"]);
        assert_eq!(CoverCardPosition::default(), CoverCardPosition::Bottom);
        for style in [OverCoverStyle::Card, OverCoverStyle::Bar] {
            let wire = serde_json::to_string(&style).unwrap();
            assert_eq!(wire, format!("\"{style}\""));
            assert_eq!(
                serde_json::from_str::<OverCoverStyle>(&wire).unwrap(),
                style
            );
            assert_eq!(OverCoverStyle::from_label(style.as_label()), style);
        }
        for surface in [
            CoverCardSurface::Tinted,
            CoverCardSurface::Frosted,
            CoverCardSurface::Theme,
        ] {
            let wire = serde_json::to_string(&surface).unwrap();
            assert_eq!(wire, format!("\"{surface}\""));
            assert_eq!(
                serde_json::from_str::<CoverCardSurface>(&wire).unwrap(),
                surface
            );
            assert_eq!(CoverCardSurface::from_label(surface.as_label()), surface);
        }
        assert_eq!(CoverCardCorners::LABELS, ["Match App", "Square", "Round"]);
        assert_eq!(CoverCardCorners::default(), CoverCardCorners::MatchApp);
        for (corners, wire) in [
            (CoverCardCorners::MatchApp, "\"match_app\""),
            (CoverCardCorners::Square, "\"square\""),
            (CoverCardCorners::Round, "\"round\""),
        ] {
            assert_eq!(serde_json::to_string(&corners).unwrap(), wire);
            assert_eq!(
                serde_json::from_str::<CoverCardCorners>(wire).unwrap(),
                corners
            );
            assert_eq!(CoverCardCorners::from_label(corners.as_label()), corners);
        }
        assert_eq!(CoverCardKeys::LABELS, ["All", "Only Active", "None"]);
        assert_eq!(CoverCardKeys::default(), CoverCardKeys::All);
        for (keys, wire) in [
            (CoverCardKeys::All, "\"all\""),
            (CoverCardKeys::OnlyActive, "\"only_active\""),
            (CoverCardKeys::None, "\"none\""),
        ] {
            assert_eq!(serde_json::to_string(&keys).unwrap(), wire);
            assert_eq!(serde_json::from_str::<CoverCardKeys>(wire).unwrap(), keys);
            assert_eq!(CoverCardKeys::from_label(keys.as_label()), keys);
        }
        for (position, wire) in [
            (CoverCardPosition::Top, "\"top\""),
            (CoverCardPosition::Middle, "\"middle\""),
            (CoverCardPosition::Bottom, "\"bottom\""),
        ] {
            assert_eq!(serde_json::to_string(&position).unwrap(), wire);
            assert_eq!(
                serde_json::from_str::<CoverCardPosition>(wire).unwrap(),
                position
            );
            assert_eq!(CoverCardPosition::from_label(position.as_label()), position);
        }
    }

    /// `MiniPlayer` serializes back as `"mini_player"` (not the alias) so
    /// configs written by the current build round-trip cleanly.
    #[test]
    fn track_info_display_serializes_mini_player_as_canonical_wire() {
        let wire = serde_json::to_string(&TrackInfoDisplay::MiniPlayer).unwrap();
        assert_eq!(wire, "\"mini_player\"");
    }
}
