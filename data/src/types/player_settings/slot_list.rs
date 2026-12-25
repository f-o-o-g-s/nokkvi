//! Slot-list interaction settings — Enter-key behavior and row density.

use serde::{Deserialize, Serialize};

use crate::define_labeled_enum;

/// Auto-hide toolbar collapsed-strip height bounds, in pixels. Shared by the
/// setter clamp, the load-time `validate()`, the slider's declared
/// `min`/`max`, and the UI's guard before its `u8` cast.
pub const AUTOHIDE_TOOLBAR_HEIGHT_MIN: u32 = 4;
pub const AUTOHIDE_TOOLBAR_HEIGHT_MAX: u32 = 24;

define_labeled_enum! {
    /// What Enter or a click on a library row does (General → Enter / Click
    /// Behavior). Every row kind reads it through the UI's one row route
    /// (`Nokkvi::activate_row_task`).
    ///
    /// Serializes to snake_case strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum EnterBehavior {
        /// Replace the queue: the Songs view queues its whole list and starts at
        /// the pressed song; any other row plays its entity (an album from the
        /// pressed track).
        #[default]
        PlayAll { label: "Play All", wire: "play_all" },
        /// Replace the queue: the Songs view queues the pressed song alone; any
        /// other row plays as Play All does.
        PlaySingle { label: "Play Single", wire: "play_single" },
        /// Keep the queue, append the pressed row (a track, an album, the
        /// selection) and play the first song it added.
        AppendAndPlay { label: "Append & Play", wire: "append_and_play" },
    }
}

define_labeled_enum! {
    /// Slot list row density — controls the target row height for all slot lists.
    ///
    /// Each variant is spaced far enough apart (~20px) to guarantee a different
    /// slot count at any reasonable window height, eliminating the dead-zone
    /// problem of the old continuous slider.
    ///
    /// Serializes to lowercase strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum SlotRowHeight {
        /// Maximum density — smallest comfortable rows (50px target)
        Compact { label: "Compact", wire: "compact" },
        /// Balanced (70px target). The variant keeps the name the files store.
        #[default]
        Default { label: "Medium", wire: "default" },
        /// Fewer, taller rows (90px target)
        Comfortable { label: "Comfortable", wire: "comfortable" },
        /// Maximum row height (110px target)
        Spacious { label: "Spacious", wire: "spacious" },
    }
}

define_labeled_enum! {
    /// How tall every view-header toolbar (sort, buttons, search, count) is.
    ///
    /// Serializes to snake_case strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ToolbarStyle {
        /// The 50 px bar with full-size controls. Auto-hide can collapse it.
        Full { label: "Full", wire: "full" },
        /// A one-line strip that carries the same controls at a smaller size
        /// and never changes height, so the rows under it never move.
        /// Auto-hide does not apply. The shipped default.
        #[default]
        Compact { label: "Compact", wire: "compact" },
    }
}

define_labeled_enum! {
    /// What the auto-hide toolbar shows while collapsed (the bar is hidden).
    ///
    /// Serializes to snake_case strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum CollapsedAppearance {
        /// A thin `bg0_hard` sliver (height configurable) with an optional
        /// centered accent grip bar. Hover the sliver to reveal the toolbar.
        #[default]
        Hairline { label: "Hairline", wire: "hairline" },
        /// Nothing visible — the list reclaims the space. A thin invisible
        /// catch-zone at the very top still lets a mouse flick reveal it; the
        /// sort/search/center hotkeys reveal it too.
        Hidden { label: "Hidden", wire: "hidden" },
        /// A slim strip echoing the current sort + item count, but without the
        /// interactive controls. Hover to reveal the full toolbar.
        CountStrip { label: "Count strip", wire: "count_strip" },
    }
}

define_labeled_enum! {
    /// How the slot-list scrollbar is shown.
    ///
    /// Serializes to snake_case strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ScrollbarVisibility {
        /// Transient: a handle that appears on hover/scroll and fades out,
        /// floating over the list (the original behavior). Reserves no width.
        OnHover { label: "On hover", wire: "on_hover" },
        /// Permanent (default): a visible track + handle that never fades and
        /// reserves a gutter column on the right, so list rows never sit under
        /// the bar.
        #[default]
        Always { label: "Always", wire: "always" },
        /// No scrollbar at all — no track, no handle, no reserved gutter.
        /// Mouse-wheel scrolling still works.
        Hidden { label: "Hidden", wire: "hidden" },
    }
}

define_labeled_enum! {
    /// How the Queue lays its rows out.
    ///
    /// Serializes to snake_case strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum QueueLayout {
        /// A plain list: rows of the chosen List Row Height, scrolled freely.
        List { label: "List", wire: "list" },
        /// The list, with neighbouring songs of one album under a header.
        Albums { label: "Albums", wire: "albums" },
        /// The slot list: equal rows that fill the height, scrolled a row at a
        /// time with the focused one in the middle.
        #[default]
        Slots { label: "Slots", wire: "slots" },
    }
}

impl QueueLayout {
    pub const ALL: [Self; 3] = [Self::List, Self::Albums, Self::Slots];

    /// The one after it, around to the first: the toolbar button's step.
    pub fn next(self) -> Self {
        match self {
            Self::Slots => Self::List,
            Self::List => Self::Albums,
            Self::Albums => Self::Slots,
        }
    }
}

define_labeled_enum! {
    /// How many lines a row takes in every list, the Queue's List and Albums and
    /// the library views' (one under a header, either way).
    ///
    /// Serializes to snake_case strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ListRowHeight {
        /// A short row, the artist beside the title.
        OneLine { label: "One Line", wire: "one_line" },
        /// A tall row, the artist under the title.
        #[default]
        TwoLines { label: "Two Lines", wire: "two_lines" },
    }
}

impl ListRowHeight {
    pub const ALL: [Self; 2] = [Self::OneLine, Self::TwoLines];
}

define_labeled_enum! {
    /// The room a row of a list has on top of what its letters need: air and a
    /// larger cover. The letters stay (Row Density is theirs).
    ///
    /// Serializes to snake_case strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ListSpacing {
        /// What the letters need: the most rows.
        #[default]
        Tight { label: "Tight", wire: "tight" },
        Medium { label: "Medium", wire: "medium" },
        /// The largest covers.
        Roomy { label: "Roomy", wire: "roomy" },
    }
}

impl ListSpacing {
    pub const ALL: [Self; 3] = [Self::Tight, Self::Medium, Self::Roomy];

    /// Pixels a row of one line gains, whatever the density.
    pub fn one_line_pixels(self) -> u8 {
        match self {
            Self::Tight => 0,
            Self::Medium => 6,
            Self::Roomy => 12,
        }
    }

    /// Pixels a row of two lines gains.
    pub fn two_line_pixels(self) -> u8 {
        match self {
            Self::Tight => 0,
            Self::Medium => 10,
            Self::Roomy => 20,
        }
    }
}

impl SlotRowHeight {
    /// Target pixel height for this density level.
    pub fn to_pixels(self) -> u8 {
        match self {
            Self::Compact => 50,
            Self::Default => 70,
            Self::Comfortable => 90,
            Self::Spacious => 110,
        }
    }

    /// Pixel height of a one-line row at this density
    /// ([`ListRowHeight::OneLine`]).
    pub fn one_line_pixels(self) -> u8 {
        match self {
            Self::Compact => 28,
            Self::Default => 40,
            Self::Comfortable => 50,
            Self::Spacious => 56,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_behavior_default_is_play_all() {
        assert_eq!(EnterBehavior::default(), EnterBehavior::PlayAll);
    }

    #[test]
    fn enter_behavior_serde_roundtrip() {
        let behaviors = [
            EnterBehavior::PlayAll,
            EnterBehavior::PlaySingle,
            EnterBehavior::AppendAndPlay,
        ];
        for behavior in behaviors {
            let json = serde_json::to_string(&behavior).unwrap();
            let deserialized: EnterBehavior = serde_json::from_str(&json).unwrap();
            assert_eq!(behavior, deserialized);
        }
    }

    #[test]
    fn enter_behavior_label_roundtrip() {
        for behavior in [
            EnterBehavior::PlayAll,
            EnterBehavior::PlaySingle,
            EnterBehavior::AppendAndPlay,
        ] {
            assert_eq!(EnterBehavior::from_label(behavior.as_label()), behavior);
        }
    }

    // Pins the new Display impl that the macro added to EnterBehavior — the
    // hand-written version was previously missing this trait, leaving the
    // enum asymmetric with the other settings enums. The wire strings mirror
    // the outer `#[serde(rename_all = "snake_case")]`.
    #[test]
    fn enter_behavior_display_play_all() {
        assert_eq!(EnterBehavior::PlayAll.to_string(), "play_all");
    }

    #[test]
    fn enter_behavior_display_play_single() {
        assert_eq!(EnterBehavior::PlaySingle.to_string(), "play_single");
    }

    #[test]
    fn enter_behavior_display_append_and_play() {
        assert_eq!(EnterBehavior::AppendAndPlay.to_string(), "append_and_play");
    }

    #[test]
    fn collapsed_appearance_label_roundtrip_and_default() {
        for m in [
            CollapsedAppearance::Hairline,
            CollapsedAppearance::Hidden,
            CollapsedAppearance::CountStrip,
        ] {
            assert_eq!(CollapsedAppearance::from_label(m.as_label()), m);
        }
        assert_eq!(
            CollapsedAppearance::default(),
            CollapsedAppearance::Hairline
        );
        // The picker options + items_interface gating depend on this exact label.
        assert_eq!(CollapsedAppearance::CountStrip.as_label(), "Count strip");
    }

    #[test]
    fn scrollbar_visibility_label_roundtrip_and_default() {
        for m in [
            ScrollbarVisibility::OnHover,
            ScrollbarVisibility::Always,
            ScrollbarVisibility::Hidden,
        ] {
            assert_eq!(ScrollbarVisibility::from_label(m.as_label()), m);
        }
        // Default is the always-visible gutter track: the picker and the
        // Settings row's reset both read this label.
        assert_eq!(ScrollbarVisibility::default(), ScrollbarVisibility::Always);
        assert_eq!(ScrollbarVisibility::Always.as_label(), "Always");
    }

    /// Its second step was called Default until new installs started on
    /// Compact. The stored word stays, in files old and new.
    #[test]
    fn row_density_reads_the_stored_default_as_medium() {
        let density: SlotRowHeight = serde_json::from_str("\"default\"").unwrap();
        assert_eq!(density.as_label(), "Medium");
        assert_eq!(density.to_pixels(), 70);
        assert_eq!(SlotRowHeight::from_label("Medium"), density);
        assert_eq!(serde_json::to_string(&density).unwrap(), "\"default\"");
    }

    #[test]
    fn queue_layout_label_roundtrip_and_default() {
        for layout in QueueLayout::ALL {
            assert_eq!(QueueLayout::from_label(layout.as_label()), layout);
        }
        assert_eq!(QueueLayout::default(), QueueLayout::Slots);
    }

    #[test]
    fn the_lists_row_height_and_spacing_roundtrip_by_label() {
        for height in ListRowHeight::ALL {
            assert_eq!(ListRowHeight::from_label(height.as_label()), height);
        }
        assert_eq!(ListRowHeight::default(), ListRowHeight::TwoLines);
        for spacing in ListSpacing::ALL {
            assert_eq!(ListSpacing::from_label(spacing.as_label()), spacing);
        }
        assert_eq!(ListSpacing::default(), ListSpacing::Tight);
    }
}
