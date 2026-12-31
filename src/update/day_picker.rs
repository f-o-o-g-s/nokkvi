//! The open calendar (`OpenMenu::Days`): its presses, its keys, and what it
//! asks of the view it hangs from.
//!
//! The picker is the menu's own state, so it ends with the menu; the view says
//! at opening which message counts a month and which takes a day
//! ([`DayMenu`](crate::widgets::month_menu::DayMenu)).

use iced::{
    Task,
    keyboard::{Key, Modifiers, key::Named},
};
use nokkvi_data::types::{
    day_picker::{DayPickerAction, DayPickerMessage},
    history::Day,
};

use crate::{
    Nokkvi,
    app_message::{Message, OpenMenu},
    update::components::unfocus_all,
};

impl Nokkvi {
    /// Works `message` on the open calendar. A late answer for one that has
    /// closed is dropped.
    pub(crate) fn handle_day_picker(&mut self, message: DayPickerMessage) -> Task<Message> {
        let Some(OpenMenu::Days { days, .. }) = &mut self.open_menu else {
            return Task::none();
        };
        match days.picker.update(message) {
            DayPickerAction::None => Task::none(),
            DayPickerAction::Ask(month) => Task::done((days.on_ask)(month)),
            DayPickerAction::Picked(day) => self.close_day_picker(day, day),
            DayPickerAction::PickedSpan(from, to) => self.close_day_picker(from, to),
        }
    }

    fn close_day_picker(&mut self, from: Day, to: Day) -> Task<Message> {
        let Some(OpenMenu::Days { days, .. }) = self.open_menu.take() else {
            return Task::none();
        };
        Task::done((days.on_pick)(from, to))
    }

    /// What opening a calendar takes: its month's plays, and the keyboard,
    /// which a search field would keep the arrows and Enter of. Nothing for any
    /// other menu.
    pub(super) fn open_day_picker(&mut self) -> Task<Message> {
        let Some(OpenMenu::Days { view, days, .. }) = &mut self.open_menu else {
            return Task::none();
        };
        let view = *view;
        let ask = match days.picker.ask() {
            DayPickerAction::Ask(month) => Task::done((days.on_ask)(month)),
            DayPickerAction::None
            | DayPickerAction::Picked(_)
            | DayPickerAction::PickedSpan(..) => Task::none(),
        };
        if let Some(page) = self.view_page_mut(view) {
            page.common_mut().search_input_focused = false;
        }
        Task::batch([unfocus_all(), ask])
    }

    /// What a key does to the open calendar; `None` leaves the key to the app.
    /// Escape is the menu's own (`menu_dismiss`). The keys are the literal
    /// ones, as in the rules editor's date picker.
    pub(super) fn day_picker_key(
        &self,
        key: &Key,
        modifiers: Modifiers,
    ) -> Option<DayPickerMessage> {
        if !matches!(self.open_menu, Some(OpenMenu::Days { .. })) {
            return None;
        }
        if modifiers == Modifiers::SHIFT {
            return match key {
                Key::Named(Named::PageUp) => Some(DayPickerMessage::TurnYear { forward: false }),
                Key::Named(Named::PageDown) => Some(DayPickerMessage::TurnYear { forward: true }),
                _ => None,
            };
        }
        if !modifiers.is_empty() {
            return None;
        }
        match key {
            Key::Named(Named::ArrowLeft) => Some(DayPickerMessage::Move(-1)),
            Key::Named(Named::ArrowRight) => Some(DayPickerMessage::Move(1)),
            Key::Named(Named::ArrowUp) => Some(DayPickerMessage::Move(-7)),
            Key::Named(Named::ArrowDown) => Some(DayPickerMessage::Move(7)),
            Key::Named(Named::PageUp) => Some(DayPickerMessage::Turn { forward: false }),
            Key::Named(Named::PageDown) => Some(DayPickerMessage::Turn { forward: true }),
            Key::Named(Named::Enter) => Some(DayPickerMessage::PickCursor),
            _ => None,
        }
    }
}
