//! Interface Scale: the whole window drawn bigger or smaller, like a web
//! browser's zoom (Settings → Interface → Font & Icons, the Zoom In / Zoom
//! Out / Reset Zoom keys, the `zoom` CLI verb).
//!
//! iced does the drawing: its daemon's `scale_factor` callback
//! ([`Nokkvi::scale_factor`], set on the builder in `main.rs`) is read after
//! every update and multiplied into the compositor's own scale, and the
//! window is then laid out at its physical size over that product. So every
//! size nokkvi writes stays a logical pixel and scales with it, the visualizer
//! shaders and MilkDrop included (they size their targets from the viewport's
//! combined factor).
//!
//! The one thing nokkvi keeps itself is the window's logical size
//! (`Nokkvi.window`, read by the slot counts, the bars' fold widths and the
//! pane fitting). iced does send a `Resized` with the new logical size after
//! a factor change, but from its next event-loop turn, so the frame drawn
//! right after the change would size the rows from the old one.
//! [`Nokkvi::ui_scale_changed`] moves the stored size in the same update;
//! iced's `Resized` then repeats it.
//!
//! `Nokkvi.window.scale_factor` is not this factor: it is the compositor's,
//! from iced's `Rescaled` (winit's own factor, without the app's).

use std::sync::atomic::{AtomicU32, Ordering};

use iced::Task;
use nokkvi_data::types::player_settings::{
    UI_SCALE_DEFAULT, ZoomStep, settle_ui_scale, ui_scale_percent,
};
use tracing::warn;

use crate::{Nokkvi, app_message::Message};

/// The factor config.toml held at launch, read before the daemon opens the
/// window (`main`), so the first frame is drawn at it rather than at 100%
/// until the settings load lands.
static STARTUP_UI_SCALE: AtomicU32 = AtomicU32::new(UI_SCALE_DEFAULT.to_bits());

/// Remember config.toml's factor for the window the launch opens.
pub(crate) fn seed_startup_ui_scale(factor: f32) {
    STARTUP_UI_SCALE.store(settle_ui_scale(factor).to_bits(), Ordering::Relaxed);
}

/// The factor `Nokkvi::default()` starts with: config.toml's, read at launch
/// (100% in tests and on a first run).
pub(crate) fn startup_ui_scale() -> f32 {
    f32::from_bits(STARTUP_UI_SCALE.load(Ordering::Relaxed))
}

/// The logical size of a window whose factor moves from `from` to `to`. Its
/// physical size and the compositor's scale stay, so the logical size goes
/// with the ratio of the two factors.
pub(crate) fn rescaled_logical_size(width: f32, height: f32, from: f32, to: f32) -> (f32, f32) {
    let ratio = from / to;
    (width * ratio, height * ratio)
}

impl Nokkvi {
    /// The factor the window is drawn at, settled (`settle_ui_scale`: the
    /// derived `LivePlayerSettings::default()` holds 0.0, which reads 100%).
    pub(crate) fn ui_scale(&self) -> f32 {
        settle_ui_scale(self.settings.ui_scale)
    }

    /// iced's daemon `scale_factor` callback: the same factor for every
    /// window (nokkvi opens one; the tray's reopen is the same window again).
    pub(crate) fn scale_factor(&self, _window: iced::window::Id) -> f32 {
        self.ui_scale()
    }

    /// Follow a change of the factor from `previous`: move the stored logical
    /// window size to what iced lays out at the new factor, and run the
    /// resize's resync (slot counts, bar layout, pane fit). Nothing when the
    /// factor is unchanged.
    pub(crate) fn ui_scale_changed(&mut self, previous: f32) -> Task<Message> {
        let current = self.ui_scale();
        if (current - previous).abs() < f32::EPSILON {
            return Task::none();
        }
        let (width, height) =
            rescaled_logical_size(self.window.width, self.window.height, previous, current);
        self.handle_window_resized(width, height)
    }

    /// Zoom In / Zoom Out / Reset Zoom: step the Interface Scale.
    pub(crate) fn handle_zoom(&mut self, step: ZoomStep) -> Task<Message> {
        self.zoom_to(step.apply(self.ui_scale()))
    }

    /// Draw the window at `factor` (settled): toast the percentage and save it
    /// like the Settings row does. The zoom keys and the `zoom` verb.
    pub(crate) fn zoom_to(&mut self, factor: f32) -> Task<Message> {
        let previous = self.ui_scale();
        let next = settle_ui_scale(factor);
        self.settings_page.drop_shown_value();
        self.settings.ui_scale = next;
        let resized = self.ui_scale_changed(previous);
        self.toast_info(format!("Interface Scale: {}%", ui_scale_percent(next)));
        if (next - previous).abs() >= f32::EPSILON {
            self.persist_ui_scale(next);
            // The Interface Scale row shows the factor.
            self.settings_page.config_dirty = true;
            self.refresh_settings_entries_if_dirty();
        }
        resized
    }

    /// Save the factor (redb and config.toml) on this update, under the
    /// settings lock the Settings rows take (`handle_settings_general`), so
    /// held zoom keys save their steps in order.
    fn persist_ui_scale(&self, factor: f32) {
        let Some(shell) = self.app_service.as_ref() else {
            return;
        };
        let manager = shell.settings().settings_manager();
        if let Err(e) = manager.blocking_lock().set_ui_scale(factor) {
            warn!(" [ZOOM] Saving the Interface Scale failed: {e:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::rescaled_logical_size;

    #[test]
    fn the_logical_size_follows_the_factor_ratio() {
        let (w, h) = rescaled_logical_size(1000.0, 800.0, 1.0, 2.0);
        assert!((w - 500.0).abs() < 1e-4 && (h - 400.0).abs() < 1e-4);
        let (w, h) = rescaled_logical_size(w, h, 2.0, 1.0);
        assert!((w - 1000.0).abs() < 1e-4 && (h - 800.0).abs() < 1e-4);
        let (w, _) = rescaled_logical_size(1100.0, 0.0, 1.0, 1.1);
        assert!((w - 1000.0).abs() < 1e-3);
    }
}
