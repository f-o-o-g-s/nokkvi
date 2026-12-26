//! A number's slider while the pointer holds it.
//!
//! Most rows take their value with every move. One that moves the rows
//! themselves (`SettingItem::applies_on_release`, today Interface Scale) only
//! shows it until the button comes up, then takes it once: applied live, each
//! value slid the slider from under the pointer, the next move read as another
//! one, and the drag ran off to an end of the range.
//!
//! A drag begins with its press and ends in one of two places, both here: with
//! the slider's own word (`drag_slider`), or in `settle_held_slider`, which runs
//! after every message and drops the drag once its row is no longer the one
//! being edited, whatever took it away.
//!
//! A value applied on the release moves the whole window under the pointer, so
//! the second click of a double click comes down on something else than the
//! first. Presses are held back for that long (`presses_held_until`, which the
//! window's `PressShield` reads).

use std::{
    borrow::Cow,
    time::{Duration, Instant},
};

use super::{
    SettingsAction, SettingsFocus, SettingsPage,
    items::{SettingItem, SettingValue, SettingsEntry},
};
use crate::widgets::settings_slider::SliderDrag;

/// How long a press after a value was applied is still the second one of a
/// double click: iced's own time for one.
const DOUBLE_CLICK: Duration = Duration::from_millis(300);

/// The slider the pointer holds: the row it is on, and what it shows there.
#[derive(Debug, Clone)]
pub(crate) struct HeldSlider {
    key: Cow<'static, str>,
    /// `None` on a row that takes its value with every move.
    preview: Option<Preview>,
}

#[derive(Debug, Clone)]
struct Preview {
    /// The row's value at the press, as the row reads. Once something else has
    /// changed it (a zoom key, an edit of config.toml), that is the value and
    /// the drag is over.
    in_force: String,
    shown: SettingValue,
}

impl HeldSlider {
    /// The value the row shows in place of its own.
    pub(crate) fn shown(&self) -> Option<&SettingValue> {
        self.preview.as_ref().map(|preview| &preview.shown)
    }
}

impl SettingsPage {
    pub(crate) fn held_slider(&self) -> Option<&HeldSlider> {
        self.held_slider.as_ref()
    }

    /// The row being edited.
    fn edited_item(&self) -> Option<&SettingItem> {
        match self.cached_entries.get(self.editing_index?)? {
            SettingsEntry::Item(item) => Some(item),
            SettingsEntry::Header { .. } => None,
        }
    }

    /// What the pointer does on the focused row's slider.
    pub(super) fn drag_slider(&mut self, drag: SliderDrag) -> SettingsAction {
        match drag {
            // The second click of a double click, come in one go with the
            // release: the window it met was not drawn anew yet, and its shield
            // knew of nothing to hold back. Not held here either, so its moves
            // and its release say nothing.
            SliderDrag::Pressed(_)
                if self
                    .presses_held_until
                    .is_some_and(|until| Instant::now() <= until) =>
            {
                SettingsAction::None
            }
            SliderDrag::Pressed(fraction) => {
                self.auto_enter_edit_if_needed();
                // The slider's value takes the place of one typed and not yet
                // saved. Saved first, a typed Interface Scale would move the
                // slider away at the press.
                self.reselect_number_box();
                self.held_slider = self.edited_item().map(|item| HeldSlider {
                    key: item.key.clone(),
                    preview: item.applies_on_release.then(|| Preview {
                        in_force: item.value.display(),
                        shown: item.value.clone(),
                    }),
                });
                self.slide_to(fraction)
            }
            SliderDrag::Moved(fraction) => self.slide_to(fraction),
            SliderDrag::Released => {
                let goes_on = self.slider_drag_goes_on();
                match self.held_slider.take().and_then(|held| held.preview) {
                    Some(Preview { in_force, shown }) if goes_on && shown.display() != in_force => {
                        self.presses_held_until = Some(Instant::now() + DOUBLE_CLICK);
                        self.apply_edit(|_| Some(shown))
                    }
                    Some(_) | None => SettingsAction::None,
                }
            }
            SliderDrag::Lost => {
                self.held_slider = None;
                SettingsAction::None
            }
        }
    }

    fn slide_to(&mut self, fraction: f32) -> SettingsAction {
        if !self.slider_drag_goes_on() {
            return SettingsAction::None;
        }
        self.number_box_pressed = true;
        let Some(preview) = self
            .held_slider
            .as_mut()
            .and_then(|held| held.preview.as_mut())
        else {
            return self.apply_edit(|value| value.set_fraction(fraction));
        };
        if let Some(value) = preview.shown.set_fraction(fraction) {
            preview.shown = value;
        }
        SettingsAction::None
    }

    /// Count a double click's time from now, when it began with the message just
    /// handled (`before`: when it ended ahead of that message). Saving the value
    /// can take longer than the whole of it, and the second click comes after.
    pub(crate) fn count_hold_from_now(&mut self, before: Option<Instant>) {
        if self.presses_held_until != before {
            self.presses_held_until = Some(Instant::now() + DOUBLE_CLICK);
        }
    }

    /// The value was asked for by name (a reset, a zoom key), and it can be the
    /// one in force already: the one the slider only shows is over either way.
    pub(crate) fn drop_shown_value(&mut self) {
        self.held_slider = self
            .held_slider
            .take()
            .filter(|held| held.preview.is_none());
    }

    /// Whether the drag is still about the row it began on, with nothing else
    /// said about that row's value since.
    fn slider_drag_goes_on(&self) -> bool {
        let (Some(held), Some(item)) = (&self.held_slider, self.edited_item()) else {
            return false;
        };
        self.focus == SettingsFocus::Detail
            && !self.sub_list_open()
            && !self.number_box_unsaved()
            && held.key == item.key
            && held
                .preview
                .as_ref()
                .is_none_or(|preview| preview.in_force == item.value.display())
    }

    /// Drop a drag that is over without its release. `elsewhere`: the page is
    /// off the screen or something lies over it.
    pub(crate) fn settle_held_slider(&mut self, elsewhere: bool) {
        if elsewhere || !self.slider_drag_goes_on() {
            self.held_slider = None;
        }
    }
}
