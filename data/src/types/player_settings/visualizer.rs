//! Visualization mode (Off / Bars / Lines / Scope / MilkDrop).

use serde::{Deserialize, Serialize};

/// Visualization mode for the audio visualizer.
///
/// Cycles: Off → Bars → Lines → Scope → MilkDrop → Off via `next()`.
/// Serializes to lowercase strings for redb storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VisualizationMode {
    Off,
    #[default]
    Bars,
    Lines,
    /// Circular oscilloscope (time-domain waveform) drawn over the now-playing
    /// cover art. Cycled after Lines.
    Scope,
    /// Plays MilkDrop presets in the over-cover slot (it replaces the cover).
    /// Cycled after Scope. A pre-MilkDrop binary cannot parse `"milkdrop"`.
    Milkdrop,
}

impl VisualizationMode {
    /// Every mode, in the order `next()` cycles through them.
    pub const ALL: [Self; 5] = [
        Self::Off,
        Self::Bars,
        Self::Lines,
        Self::Scope,
        Self::Milkdrop,
    ];

    /// Every mode's name, in the order of [`Self::ALL`]: the choices a menu
    /// lists for the mode.
    pub const LABELS: &'static [&'static str] = &[
        Self::Off.label(),
        Self::Bars.label(),
        Self::Lines.label(),
        Self::Scope.label(),
        Self::Milkdrop.label(),
    ];

    /// The mode's name as the UI shows it (the player bar's visualizer
    /// button reads "Visualizer: <name>"). `Lines` is shown as Waveform.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Bars => "Bars",
            Self::Lines => "Waveform",
            Self::Scope => "Scope",
            Self::Milkdrop => "MilkDrop",
        }
    }

    /// The mode a [`Self::label`] names; `None` for any other text.
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.label() == label)
    }

    /// Cycle to the next visualization mode.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Bars,
            Self::Bars => Self::Lines,
            Self::Lines => Self::Scope,
            Self::Scope => Self::Milkdrop,
            Self::Milkdrop => Self::Off,
        }
    }
}

impl std::fmt::Display for VisualizationMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Off => write!(f, "off"),
            Self::Bars => write!(f, "bars"),
            Self::Lines => write!(f, "lines"),
            Self::Scope => write!(f, "scope"),
            Self::Milkdrop => write!(f, "milkdrop"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visualization_mode_cycles() {
        assert_eq!(VisualizationMode::Off.next(), VisualizationMode::Bars);
        assert_eq!(VisualizationMode::Bars.next(), VisualizationMode::Lines);
        assert_eq!(VisualizationMode::Lines.next(), VisualizationMode::Scope);
        assert_eq!(VisualizationMode::Scope.next(), VisualizationMode::Milkdrop);
        assert_eq!(VisualizationMode::Milkdrop.next(), VisualizationMode::Off);
    }

    /// A menu lists the modes in the order the button cycles them, each
    /// under its own name, and a name leads back to its mode.
    #[test]
    fn the_modes_are_listed_in_cycle_order_under_their_names() {
        let mut mode = VisualizationMode::Off;
        for listed in VisualizationMode::ALL {
            assert_eq!(listed, mode);
            mode = mode.next();
        }
        assert_eq!(mode, VisualizationMode::Off, "the list is the whole cycle");
        let labels: Vec<&str> = VisualizationMode::ALL
            .into_iter()
            .map(VisualizationMode::label)
            .collect();
        assert_eq!(labels, VisualizationMode::LABELS);
        for listed in VisualizationMode::ALL {
            assert_eq!(VisualizationMode::from_label(listed.label()), Some(listed));
        }
        assert_eq!(VisualizationMode::from_label("bars"), None);
    }

    #[test]
    fn milkdrop_round_trips_through_toml() {
        #[derive(Serialize, Deserialize, PartialEq, Debug)]
        struct Row {
            visualization_mode: VisualizationMode,
        }
        let row = Row {
            visualization_mode: VisualizationMode::Milkdrop,
        };
        let text = toml::to_string(&row).unwrap();
        assert_eq!(text.trim(), "visualization_mode = \"milkdrop\"");
        assert_eq!(toml::from_str::<Row>(&text).unwrap(), row);
    }

    #[test]
    fn cycle_includes_milkdrop_after_scope() {
        let mut mode = VisualizationMode::Off;
        let mut seen = Vec::new();
        for _ in 0..5 {
            mode = mode.next();
            seen.push(mode);
        }
        assert_eq!(
            seen,
            [
                VisualizationMode::Bars,
                VisualizationMode::Lines,
                VisualizationMode::Scope,
                VisualizationMode::Milkdrop,
                VisualizationMode::Off,
            ]
        );
    }

    #[test]
    fn visualization_mode_default_is_bars() {
        assert_eq!(VisualizationMode::default(), VisualizationMode::Bars);
    }

    #[test]
    fn visualization_mode_serde_roundtrip() {
        let modes = [
            VisualizationMode::Off,
            VisualizationMode::Bars,
            VisualizationMode::Lines,
            VisualizationMode::Scope,
            VisualizationMode::Milkdrop,
        ];
        for mode in modes {
            let json = serde_json::to_string(&mode).unwrap();
            let deserialized: VisualizationMode = serde_json::from_str(&json).unwrap();
            assert_eq!(mode, deserialized);
        }
    }

    #[test]
    fn visualization_mode_deserializes_from_lowercase_strings() {
        assert_eq!(
            serde_json::from_str::<VisualizationMode>("\"off\"").unwrap(),
            VisualizationMode::Off
        );
        assert_eq!(
            serde_json::from_str::<VisualizationMode>("\"bars\"").unwrap(),
            VisualizationMode::Bars
        );
        assert_eq!(
            serde_json::from_str::<VisualizationMode>("\"lines\"").unwrap(),
            VisualizationMode::Lines
        );
        assert_eq!(
            serde_json::from_str::<VisualizationMode>("\"scope\"").unwrap(),
            VisualizationMode::Scope
        );
        assert_eq!(
            serde_json::from_str::<VisualizationMode>("\"milkdrop\"").unwrap(),
            VisualizationMode::Milkdrop
        );
        assert_eq!(VisualizationMode::Milkdrop.to_string(), "milkdrop");
    }
}
