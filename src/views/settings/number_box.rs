//! The number box: a number's row takes a typed value as well as a stepped one.
//!
//! The box is page state, not an iced text field: a field loses its focus to
//! any click beside it, and from then on the digits run as hotkeys (1 to 9 open
//! views, and Enter there plays what is focused). While the box is open and
//! drawn as open, `Nokkvi::number_box_key` hands it the keys that type.

use super::{SettingsAction, SettingsFocus, SettingsMessage, SettingsPage, items::SettingsEntry};

/// A key the open box takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberKey {
    Char(char),
    Backspace,
}

/// The open box: the row it is on, and what was typed over its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NumberBox {
    key: String,
    /// `None` until a key is typed: the value stands there selected, so the
    /// first digit replaces it.
    pub(crate) typed: Option<String>,
}

impl SettingsPage {
    /// The box while it is open. One left over from a row that is no longer
    /// edited is none.
    pub(crate) fn open_number_box(&self) -> Option<&NumberBox> {
        if self.focus != SettingsFocus::Detail || self.sub_list_open() {
            return None;
        }
        let SettingsEntry::Item(item) = self.cached_entries.get(self.editing_index?)? else {
            return None;
        };
        self.number_box.as_ref().filter(|open| open.key == item.key)
    }

    /// Whether the open box holds something typed and not saved.
    pub(crate) fn number_box_unsaved(&self) -> bool {
        self.open_number_box()
            .is_some_and(|open| open.typed.is_some())
    }

    /// Start editing the row at `index`, its number box closed.
    pub(super) fn start_editing(&mut self, index: usize) {
        self.editing_index = Some(index);
        self.number_box = None;
    }

    /// Open the box of the focused row. `false` on a row that holds no number.
    pub(super) fn enter_number_box(&mut self) -> bool {
        let total = self.cached_entries.len();
        let Some(index) = self.slot_list.get_effective_center_index(total) else {
            return false;
        };
        let Some(SettingsEntry::Item(item)) = self.cached_entries.get(index) else {
            return false;
        };
        if !item.value.is_incrementable() {
            return false;
        }
        let key = item.key.to_string();
        self.start_editing(index);
        self.number_box = Some(NumberBox { key, typed: None });
        true
    }

    /// Drop what was typed and select the row's value again. `false` with no box
    /// open.
    pub(super) fn reselect_number_box(&mut self) -> bool {
        let open = self.open_number_box().is_some();
        if open && let Some(number_box) = self.number_box.as_mut() {
            number_box.typed = None;
        }
        open
    }

    /// Close the box and keep the row edited, as the arrows would have it.
    pub(crate) fn close_number_box(&mut self) {
        self.number_box = None;
    }

    /// A left press anywhere in the window: one that is on no box leaves the
    /// open one. A box's own message ran just before (a batch's widget messages
    /// come ahead of its subscriptions').
    pub(crate) fn note_press(&mut self) {
        let on_a_box = std::mem::take(&mut self.number_box_pressed);
        self.number_box_leaving = !on_a_box && self.open_number_box().is_some();
    }

    /// The left button came up: whether the click left the box that is open.
    pub(crate) fn number_box_left_by_click(&mut self) -> bool {
        // A slider dragged said so with every move.
        self.number_box_pressed = false;
        std::mem::take(&mut self.number_box_leaving) && self.open_number_box().is_some()
    }

    /// Whether `msg` takes the keyboard off an unsaved number or steps on from
    /// it, so that the number is saved first. Escape and the Esc pill drop it,
    /// Delete gives the default instead, a press on the row's slider the
    /// slider's value, and Enter saves it by itself.
    pub(crate) fn saves_number_first(&self, msg: &SettingsMessage) -> bool {
        self.number_box_unsaved()
            && match msg {
                SettingsMessage::NumberBoxClicked(row) => self.editing_index != Some(*row),
                SettingsMessage::SlotListUp
                | SettingsMessage::SlotListDown
                | SettingsMessage::SlotListSetOffset(..)
                | SettingsMessage::SlotListClickItem(_)
                | SettingsMessage::EditLeft
                | SettingsMessage::EditRight
                | SettingsMessage::EditSetValue(..)
                | SettingsMessage::ToggleSetToggle(..)
                | SettingsMessage::SearchChanged(_)
                | SettingsMessage::ToggleSearch
                | SettingsMessage::SidebarDown
                | SettingsMessage::SidebarUp
                | SettingsMessage::SidebarSetOffset(..)
                | SettingsMessage::SidebarClickItem(_)
                | SettingsMessage::JumpToSection(_) => true,
                SettingsMessage::NumberBoxKey(_)
                | SettingsMessage::NumberBoxSave
                | SettingsMessage::EditActivate
                | SettingsMessage::Escape
                | SettingsMessage::Leave
                | SettingsMessage::ResetToDefault
                | SettingsMessage::SliderDrag(_)
                | SettingsMessage::HexInputChanged(_)
                | SettingsMessage::HexInputSubmit
                | SettingsMessage::HotkeyCaptured(..)
                | SettingsMessage::SubListSearchChanged(_) => false,
            }
    }

    /// Type `key` into the open box.
    pub(super) fn type_in_number_box(&mut self, key: NumberKey) {
        if self.open_number_box().is_none() {
            return;
        }
        let Some(SettingsEntry::Item(item)) = self
            .editing_index
            .and_then(|row| self.cached_entries.get(row))
        else {
            return;
        };
        let Some(open) = self.number_box.as_mut() else {
            return;
        };
        match key {
            NumberKey::Char(c) => {
                let typed = open.typed.as_deref().unwrap_or_default();
                if let Some(longer) = item.value.typed_with(typed, c) {
                    open.typed = Some(longer);
                }
            }
            // The value stands selected until the first key, so this clears it.
            NumberKey::Backspace => {
                let mut typed = open.typed.take().unwrap_or_default();
                typed.pop();
                open.typed = Some(typed);
            }
        }
    }

    /// Save what was typed. The box stays open on the new value, selected as at
    /// first, so a second number typed after Enter is no hotkey either. A text
    /// that is no number gives the old value back.
    pub(super) fn save_number_box(&mut self) -> SettingsAction {
        if self.open_number_box().is_none() {
            return SettingsAction::None;
        }
        let Some(typed) = self
            .number_box
            .as_mut()
            .and_then(|open: &mut NumberBox| open.typed.take())
        else {
            return SettingsAction::None;
        };
        self.apply_edit(|value| {
            value
                .from_typed(&typed)
                .filter(|new| new.display() != value.display())
        })
    }
}
