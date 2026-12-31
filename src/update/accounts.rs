//! Saved accounts: switching between them, adding one, removing one.
//!
//! The store is `nokkvi_data::accounts`; `Nokkvi.accounts` mirrors its list.
//! A switch is the logout teardown (`reset_session_state`) with the old
//! session parked instead of cleared, followed by the same resume a launch
//! runs (`start_resume` → `finish_login`), so the saved session is checked
//! before the home screen's first requests go out and repeated switching
//! never trips the server's failed-login lockout.

use iced::Task;
use nokkvi_data::{
    credentials::SessionOwner,
    services::{
        history_store::HistoryStore, play_record_store::PlayRecordStore, queue::slots::QueueOwner,
        state_storage::StateStorage,
    },
};
use tracing::{debug, info, warn};

use super::{components::SessionEnd, navigation::ResumeSource};
use crate::{
    Nokkvi, Screen,
    app_message::{AccountsMessage, Message},
    views::LoginMessage,
};

impl Nokkvi {
    pub(crate) fn handle_accounts(&mut self, msg: AccountsMessage) -> Task<Message> {
        match msg {
            AccountsMessage::Loaded(list) => {
                self.accounts.list = list;
                self.accounts.refresh_clock();
                // The login screen's remove confirm and an open switcher
                // follow the list (a removal from either, or from the CLI).
                self.login_page
                    .forget_unsaved_remove_confirm(&self.accounts.list);
                self.rebuild_account_picker();
                Task::none()
            }
            AccountsMessage::Switch(owner) => self.handle_switch_account(&owner),
            AccountsMessage::ResumeSaved(owner) => self.handle_resume_saved(owner),
            AccountsMessage::AddAccount => self.handle_add_account(),
            AccountsMessage::Remove(owner) => self.handle_remove_account(owner),
            AccountsMessage::Failed(reason) => {
                self.toast_warn(format!("Couldn't update the saved accounts: {reason}"));
                Task::none()
            }
        }
    }

    /// The open app.redb handle for the saved accounts: the one cached from
    /// launch, which belongs to no session. A running session's own handle is
    /// the fallback (a launch that could not open the file), as a view of its
    /// own so that the session ending does not retire it.
    fn account_storage(&self) -> Option<StateStorage> {
        self.cached_storage.clone().or_else(|| {
            self.app_service
                .as_ref()
                .map(|shell| shell.storage().session_view())
        })
    }

    /// Read the saved accounts again after storage changed. Not a
    /// `shell_task`: the list belongs to no session.
    pub(crate) fn reload_accounts_task(&self) -> Task<Message> {
        let Some(storage) = self.account_storage() else {
            return Task::none();
        };
        Task::perform(
            async move { nokkvi_data::accounts::load(&storage) },
            |accounts| match accounts {
                Ok(list) => Message::Accounts(AccountsMessage::Loaded(list)),
                Err(e) => {
                    debug!(" [ACCOUNTS] Could not re-read the saved accounts: {e:#}");
                    Message::NoOp
                }
            },
        )
    }

    /// Use the saved account `owner` names.
    ///
    /// From a running session this ends it the way a logout does, except
    /// that its tokens are parked for the switch back and its API key stays
    /// on the server. Then: an account with a saved session resumes once the
    /// teardown has parked the old one; an account without one (logged out,
    /// expired, or its JWT past its lifetime) lands on the login form with
    /// its server and username filled in.
    fn handle_switch_account(&mut self, owner: &SessionOwner) -> Task<Message> {
        self.accounts.refresh_clock();
        let Some(account) = self.accounts.find(owner).cloned() else {
            self.toast_warn("That account is no longer saved");
            return Task::none();
        };
        if self.accounts.is_active(&account) {
            return Task::none();
        }
        // One login, resume or switch at a time: each builds a backend, and
        // two would both drive the audio output and the saved session.
        if self.login_page.login_in_progress {
            return Task::none();
        }
        let needs_password = self.accounts.needs_password(&account);
        let leaving_session = self.screen == Screen::Home;
        let teardown = if leaving_session {
            info!(" [ACCOUNTS] Switching to {}", account.label());
            self.reset_session_state(SessionEnd::Parked)
        } else {
            Task::none()
        };
        // After the teardown, which clears the form's password and error.
        self.login_page
            .prefill_for_account(&account.server_url, &account.username);

        if needs_password {
            if leaving_session {
                // The home screen just gave way to the login form: say why.
                self.toast_info(format!("Enter the password for {}", account.label()));
            }
            return Task::batch([
                teardown,
                focus_first_login_field(),
                self.show_hidden_login_form(),
            ]);
        }

        // Busy from now, not from when the resume starts: a login submitted
        // while the old session is still being parked would run beside it.
        self.login_page.login_in_progress = true;
        teardown.chain(Task::done(Message::Accounts(AccountsMessage::ResumeSaved(
            account.owner(),
        ))))
    }

    /// The login form waits for the user: bring back a window that is closed
    /// to the tray, where `nokkvi switch-account` can be run too. An open one
    /// is left as it is, without the urgency hint `show_window` gives it.
    pub(crate) fn show_hidden_login_form(&mut self) -> Task<Message> {
        if self.tray_window_hidden {
            self.show_window().0
        } else {
            Task::none()
        }
    }

    /// The switch's teardown is done (the old session is parked and its
    /// engine stopped): resume the saved account.
    fn handle_resume_saved(&mut self, owner: SessionOwner) -> Task<Message> {
        if self.screen != Screen::Login || self.app_service.is_some() {
            debug!(" [ACCOUNTS] Resume ignored: a session is running");
            return Task::none();
        }
        self.start_resume(ResumeSource::Saved(owner))
    }

    /// Park the session in use (if any) and show an empty login form.
    fn handle_add_account(&mut self) -> Task<Message> {
        if self.login_page.login_in_progress {
            return Task::none();
        }
        let teardown = if self.screen == Screen::Home {
            info!(" [ACCOUNTS] Adding an account");
            self.reset_session_state(SessionEnd::Parked)
        } else {
            Task::none()
        };
        self.login_page.clear_for_new_account();
        Task::batch([teardown, focus_first_login_field()])
    }

    /// Forget a saved account. The one in use is refused: logging out of it
    /// comes first, which also revokes its API key.
    fn handle_remove_account(&mut self, owner: SessionOwner) -> Task<Message> {
        let Some(account) = self.accounts.find(&owner) else {
            return Task::none();
        };
        if self.accounts.is_active(account) {
            self.toast_warn("Log out of this account before removing it");
            return Task::none();
        }
        // A resume of it may be in flight.
        if self.login_page.login_in_progress {
            return Task::none();
        }
        let Some(storage) = self.account_storage() else {
            self.toast_warn("Couldn't update the saved accounts: nokkvi's database is not open");
            return Task::none();
        };
        // After a teardown still running: it parks the session it ends, which
        // would put an account removed under it back on the list.
        let teardown = self.accounts.teardown_finished();
        Task::perform(
            async move {
                teardown.await;
                // nokkvi's own record first: with the account still listed, a
                // failure leaves something to remove again.
                let key = QueueOwner::new(&owner.server_url, &owner.username);
                PlayRecordStore::new(storage.session_view(), &key).clear()?;
                nokkvi_data::accounts::remove(&storage, &owner)?;
                // Its queue comes back with the account; its plays are the
                // server's to give again.
                if let Err(e) =
                    HistoryStore::for_owner(&key).and_then(|store| store.delete_and_close())
                {
                    warn!(" [HISTORY] The kept play log can't be deleted: {e:#}");
                }
                nokkvi_data::accounts::load(&storage)
            },
            |accounts| match accounts {
                Ok(list) => Message::Accounts(AccountsMessage::Loaded(list)),
                Err(e) => Message::Accounts(AccountsMessage::Failed(format!("{e:#}"))),
            },
        )
    }
}

/// Focus the login form's first empty field (the password, once the server
/// and username are filled in).
fn focus_first_login_field() -> Task<Message> {
    Task::done(Message::Login(LoginMessage::FocusFirstField))
}
