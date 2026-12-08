//! Interface Scale: the factor the whole window is drawn at, like a web
//! browser's zoom. 1.0 draws the UI at its designed size; the compositor's
//! own scale (a HiDPI monitor) multiplies on top of it.
//!
//! Single source of truth for the default, the range and the two step sizes.
//! The setter (`SettingsManager::set_ui_scale`), the load-time clamp
//! (`PersistedPlayerSettings::validate`), the Settings slider (`ui_meta` in
//! `services/settings_tables/interface.rs`) and the zoom keys all read them.

/// The designed size.
pub const UI_SCALE_DEFAULT: f32 = 1.0;
/// The smallest factor: half size.
pub const UI_SCALE_MIN: f32 = 0.5;
/// The largest factor: double size.
pub const UI_SCALE_MAX: f32 = 2.0;
/// One step of the Settings slider and its arrows (5 %).
pub const UI_SCALE_SLIDER_STEP: f32 = 0.05;
/// One press of Zoom In / Zoom Out (10 %).
pub const UI_SCALE_KEY_STEP: f32 = 0.10;

/// A factor as it is stored and drawn: inside the range and rounded to a
/// whole percent, so steps added one after another never drift (1.1 + 0.1 in
/// floats is 1.2000000000000002). A value that is no number, or no size at
/// all (zero or below: the derived `LivePlayerSettings::default()` holds 0.0
/// until the settings load), reads as the default.
pub fn settle_ui_scale(factor: f32) -> f32 {
    if !factor.is_finite() || factor <= 0.0 {
        return UI_SCALE_DEFAULT;
    }
    ((factor * 100.0).round() / 100.0).clamp(UI_SCALE_MIN, UI_SCALE_MAX)
}

/// What a zoom key (or the `zoom` CLI verb) asks of the Interface Scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomStep {
    /// One key step larger.
    In,
    /// One key step smaller.
    Out,
    /// Back to the designed size.
    Reset,
}

impl ZoomStep {
    /// The factor this step leads to from `current`, settled.
    pub fn apply(self, current: f32) -> f32 {
        match self {
            Self::In => settle_ui_scale(current + UI_SCALE_KEY_STEP),
            Self::Out => settle_ui_scale(current - UI_SCALE_KEY_STEP),
            Self::Reset => UI_SCALE_DEFAULT,
        }
    }
}

/// A factor as the whole percent the user reads ("125").
pub fn ui_scale_percent(factor: f32) -> u32 {
    (settle_ui_scale(factor) * 100.0).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settle_rounds_to_a_whole_percent_and_clamps() {
        assert!((settle_ui_scale(1.234) - 1.23).abs() < 1e-6);
        assert!((settle_ui_scale(0.1) - UI_SCALE_MIN).abs() < 1e-6);
        assert!((settle_ui_scale(9.0) - UI_SCALE_MAX).abs() < 1e-6);
        assert!((settle_ui_scale(f32::NAN) - UI_SCALE_DEFAULT).abs() < 1e-6);
        assert!((settle_ui_scale(f32::INFINITY) - UI_SCALE_DEFAULT).abs() < 1e-6);
        assert!((settle_ui_scale(0.0) - UI_SCALE_DEFAULT).abs() < 1e-6);
        assert!((settle_ui_scale(-3.0) - UI_SCALE_DEFAULT).abs() < 1e-6);
    }

    #[test]
    fn key_steps_land_on_whole_tenths_without_drift() {
        let mut factor = UI_SCALE_DEFAULT;
        for _ in 0..5 {
            factor = ZoomStep::In.apply(factor);
        }
        assert_eq!(ui_scale_percent(factor), 150);
        assert!((factor - 1.5).abs() < 1e-6, "five steps drifted: {factor}");
        for _ in 0..5 {
            factor = ZoomStep::Out.apply(factor);
        }
        assert!((factor - 1.0).abs() < 1e-6, "back down drifted: {factor}");
    }

    #[test]
    fn key_steps_stop_at_the_ends() {
        assert!((ZoomStep::In.apply(UI_SCALE_MAX) - UI_SCALE_MAX).abs() < 1e-6);
        assert!((ZoomStep::In.apply(1.95) - UI_SCALE_MAX).abs() < 1e-6);
        assert!((ZoomStep::Out.apply(UI_SCALE_MIN) - UI_SCALE_MIN).abs() < 1e-6);
        assert!((ZoomStep::Out.apply(0.55) - UI_SCALE_MIN).abs() < 1e-6);
    }

    #[test]
    fn reset_returns_to_the_designed_size() {
        assert!((ZoomStep::Reset.apply(1.75) - UI_SCALE_DEFAULT).abs() < 1e-6);
        assert!((ZoomStep::Reset.apply(0.5) - UI_SCALE_DEFAULT).abs() < 1e-6);
    }

    #[test]
    fn percent_reads_whole_numbers() {
        assert_eq!(ui_scale_percent(1.0), 100);
        assert_eq!(ui_scale_percent(1.25), 125);
        assert_eq!(ui_scale_percent(0.5), 50);
        assert_eq!(ui_scale_percent(1.1 + 0.1), 120);
    }
}
