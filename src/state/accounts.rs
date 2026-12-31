//! Saved accounts as the UI holds them: the list storage last reported and
//! which account the running session belongs to.

use nokkvi_data::{
    accounts::{SavedAccount, unix_now},
    credentials::SessionOwner,
};

/// The tag a saved account carries, on every surface that lists accounts,
/// when switching to it asks for its password.
pub(crate) const PASSWORD_NEEDED_TAG: &str = "password needed";

/// The tag of the account in use.
pub(crate) const CURRENT_ACCOUNT_TAG: &str = "current";

/// Shown beside every "remove this account" action: what removing does, and
/// how to take nokkvi's API key off the server too. Worded as advice, since
/// storage cannot tell an account that was logged out (its key is already
/// revoked) from one whose session ran out (its key is still there).
pub(crate) const REMOVE_ACCOUNT_NOTE: &str = "Removing forgets this account's saved login on this \
     computer and deletes nokkvi's own record of what you heard with it. To take nokkvi's API key off the server as well, log out of the account first, \
     or revoke the key on Navidrome's Players page.";

/// One saved account as a surface draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountRow<'a> {
    pub account: &'a SavedAccount,
    /// The account the running session belongs to.
    pub current: bool,
    /// Switching to it lands on the login form for its password.
    pub needs_password: bool,
}

impl AccountRow<'_> {
    /// The tag to draw beside the account, if any.
    pub fn tag(&self) -> Option<&'static str> {
        if self.current {
            Some(CURRENT_ACCOUNT_TAG)
        } else if self.needs_password {
            Some(PASSWORD_NEEDED_TAG)
        } else {
            None
        }
    }
}

/// Ends when a session's teardown has finished: its engine stopped, its
/// tasks drained, its saved tokens settled and its storage view retired
/// (`Nokkvi::reset_session_state`). Resolves when the teardown's future ends
/// or is dropped, whichever comes first.
pub(crate) type TeardownDone = futures::future::Shared<futures::channel::oneshot::Receiver<()>>;

/// The saved accounts and the one in use (`nokkvi_data::accounts` is the
/// store). Server-independent: it stays through logout and session expiry,
/// which only clear [`Self::active`].
#[derive(Debug, Default)]
pub struct AccountsState {
    /// Every saved account, in the order they were added. Replaced whole by
    /// `AccountsMessage::Loaded` whenever storage changes.
    pub list: Vec<SavedAccount>,
    /// The account the running session belongs to; `None` on the login
    /// screen.
    pub active: Option<SessionOwner>,
    /// The unix time the "password needed" tags were last worked out
    /// against. A view is pure, so the clock is read in `update`
    /// ([`Self::refresh_clock`]) whenever a surface that shows the tags
    /// opens, the list reloads, or an account is picked.
    pub as_of: i64,
    /// The teardown of the session before, while it may still be running.
    /// Whatever starts the next session, or changes the saved accounts,
    /// waits for it first ([`Self::teardown_finished`]): only a switch
    /// straight to a resumable account marks the form busy, so after a
    /// logout, Add account… or a switch to an account that needs its
    /// password the user (or the CLI) can ask for the next session while the
    /// old one is still stopping its engine and has not parked or retired
    /// yet. A login that ran beside that had the old session's late saves
    /// land under the new account's keys, and two engines playing.
    pub teardown: Option<TeardownDone>,
    /// The account switcher (the hamburger's "Switch Account…"); `Some`
    /// while it is open. A root modal (`ActiveModal::AccountPicker`), so
    /// logout discards it with the others.
    pub picker: Option<crate::widgets::account_picker::AccountPickerState>,
}

impl AccountsState {
    /// A future that ends once the session before has finished tearing down
    /// (at once when none is). Awaited at the start of every login, resume
    /// and account removal.
    pub fn teardown_finished(&self) -> impl Future<Output = ()> + Send + 'static + use<> {
        let pending = self.teardown.clone();
        async move {
            if let Some(done) = pending {
                // Sent or dropped, the teardown is over either way.
                match done.await {
                    Ok(()) | Err(futures::channel::oneshot::Canceled) => {}
                }
            }
        }
    }

    /// Re-read the clock the "password needed" tags are judged against.
    pub fn refresh_clock(&mut self) {
        self.as_of = unix_now();
    }

    /// The saved account `owner` names.
    pub fn find(&self, owner: &SessionOwner) -> Option<&SavedAccount> {
        self.list.iter().find(|account| account.is(owner))
    }

    /// Whether `account` is the one in use.
    pub fn is_active(&self, account: &SavedAccount) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| account.is(active))
    }

    /// Every saved account in list order, with what a surface shows for it.
    /// The login screen, the account switcher and the `accounts` CLI verb all
    /// read this, so they always agree.
    pub fn rows(&self) -> impl Iterator<Item = AccountRow<'_>> {
        self.list.iter().map(|account| AccountRow {
            account,
            current: self.is_active(account),
            needs_password: self.needs_password(account),
        })
    }

    /// Whether switching to `account` asks for its password (as of the last
    /// [`Self::refresh_clock`]). The account in use never does.
    pub fn needs_password(&self, account: &SavedAccount) -> bool {
        !self.is_active(account) && account.needs_password(self.as_of)
    }
}
