//! Account switcher handler: open from the hamburger's "Switch Account…",
//! search, choose a row, ask before removing one, close.
//!
//! State lives on `Nokkvi.accounts.picker`. Choosing hands the account to
//! `handle_accounts` (`update/accounts.rs`), which owns switching, adding and
//! removing; this file only closes the switcher first and asks the remove
//! confirm.

use iced::Task;

use crate::{
    Nokkvi, Screen,
    app_message::Message,
    widgets::account_picker::{
        ACCOUNT_PICKER_SEARCH_INPUT_ID, AccountPickerMessage, AccountPickerState, chosen_message,
    },
};

impl Nokkvi {
    /// Dispatch an account switcher message.
    pub(crate) fn handle_account_picker(&mut self, msg: AccountPickerMessage) -> Task<Message> {
        match msg {
            AccountPickerMessage::Open => self.open_account_picker(),
            AccountPickerMessage::Close => {
                self.accounts.picker = None;
                Task::none()
            }
            AccountPickerMessage::SearchChanged(query) => {
                if let Some(picker) = self.accounts.picker.as_mut() {
                    picker.list.search_query = query;
                    picker.refilter(&self.accounts.list);
                }
                Task::none()
            }
            AccountPickerMessage::SlotListUp => {
                if let Some(picker) = self.accounts.picker.as_mut() {
                    picker.list.move_up();
                }
                Task::none()
            }
            AccountPickerMessage::SlotListDown => {
                if let Some(picker) = self.accounts.picker.as_mut() {
                    picker.list.move_down();
                }
                Task::none()
            }
            AccountPickerMessage::SlotListSetOffset(offset) => {
                if let Some(picker) = self.accounts.picker.as_mut() {
                    picker.list.set_offset(offset);
                }
                Task::none()
            }
            AccountPickerMessage::ClickItem(index) => self.choose_account_row(index),
            AccountPickerMessage::ActivateCenter => {
                let center = self.accounts.picker.as_ref().and_then(|picker| {
                    picker
                        .list
                        .slot_list
                        .get_effective_center_index(picker.list.filtered.len())
                });
                match center {
                    Some(index) => self.choose_account_row(index),
                    None => Task::none(),
                }
            }
            AccountPickerMessage::AskRemove(owner) => {
                // The account in use has no X (removing it is refused: log
                // out of it first).
                if let Some(account) = self.accounts.find(&owner)
                    && !self.accounts.is_active(account)
                {
                    let label = account.label();
                    self.text_input_dialog
                        .open_remove_account_confirmation(owner, &label);
                }
                Task::none()
            }
        }
    }

    /// Open the switcher over the home screen, centered on the account in
    /// use. Like About from the same menu, it opens over Theater Mode too.
    fn open_account_picker(&mut self) -> Task<Message> {
        // No session to switch away from: the login screen lists the saved
        // accounts itself.
        if self.screen != Screen::Home {
            return Task::none();
        }
        self.open_menu = None;
        self.accounts.refresh_clock();
        self.accounts.picker = Some(AccountPickerState::new(&self.accounts));
        crate::widgets::focus_text_input(ACCOUNT_PICKER_SEARCH_INPUT_ID)
    }

    /// Close the switcher, then do what row `index` of the filtered list
    /// asks: switch to its account (the one in use only closes) or add one.
    fn choose_account_row(&mut self, index: usize) -> Task<Message> {
        let Some(entry) = self
            .accounts
            .picker
            .as_ref()
            .and_then(|picker| picker.list.filtered.get(index).cloned())
        else {
            return Task::none();
        };
        self.accounts.picker = None;
        match chosen_message(&entry, &self.accounts) {
            Some(msg) => self.handle_accounts(msg),
            None => Task::none(),
        }
    }

    /// Follow a reload of the saved accounts in an open switcher (a removal
    /// from it): its rows are rebuilt, keeping the search and the centered
    /// row. Called from `AccountsMessage::Loaded`.
    pub(crate) fn rebuild_account_picker(&mut self) {
        if let Some(picker) = self.accounts.picker.take() {
            self.accounts.picker = Some(picker.rebuilt(&self.accounts));
        }
    }
}
