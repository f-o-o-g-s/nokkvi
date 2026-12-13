//! What a command needs before it can act, named once per command.
//!
//! A command reaches the app from several surfaces: a key, a `nokkvi <verb>`,
//! MPRIS, the tray, a menu. Each used to check its conditions by hand, and
//! the IPC verbs, MPRIS and the tray each skipped some: with nobody logged in
//! `shell_task` drops the work, so a verb answered success for work never
//! sent (five fixes through 2026-11 were "the verb skipped its key's gate").
//! So every surface's table names a [`Needs`] per command, and one check,
//! [`Nokkvi::unmet`], decides:
//!
//! - the `define_commands!` rows (`update/ipc.rs`) carry a required `needs`
//!   token, checked before the verb's body runs;
//! - [`crate::services::mpris::MprisEvent::needs`] and
//!   [`crate::services::tray::TrayEvent::needs`] (exhaustive), checked at the
//!   top of `handle_mpris` / `handle_tray`;
//! - every key needs a session: `handle_raw_key_event` drops every key on the
//!   login screen, and the menus only exist on the home screen.

use crate::{Nokkvi, Screen};

/// What a command needs before it can act.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Needs {
    /// Acts anywhere, the login screen included: a read of what the app
    /// holds, the window, Private Mode, the saved accounts.
    Nothing,
    /// A signed-in session (the home screen): the work goes through the
    /// backend, or acts on the library, the queue or a view.
    Session,
    /// A session and an open window (not closed to the tray): the work is
    /// about what the window draws.
    Window,
}

/// Why a command's [`Needs`] are not met now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unmet {
    /// Nobody is logged in.
    NoSession,
    /// Logged in, but the window is closed to the tray.
    NoWindow,
}

impl Unmet {
    /// The reason, for an IPC error (`"<verb> <reason>"`) or a log line.
    pub(crate) const fn reason(self) -> &'static str {
        match self {
            Self::NoSession => "needs a signed-in session",
            Self::NoWindow => "needs an open window",
        }
    }
}

impl Nokkvi {
    /// Why a command that needs `needs` cannot act now, or `None` when it
    /// can. The one check every surface makes.
    pub(crate) fn unmet(&self, needs: Needs) -> Option<Unmet> {
        let signed_in = self.screen == Screen::Home;
        match needs {
            Needs::Nothing => None,
            Needs::Session => (!signed_in).then_some(Unmet::NoSession),
            Needs::Window if !signed_in => Some(Unmet::NoSession),
            Needs::Window => self.main_window_id.is_none().then_some(Unmet::NoWindow),
        }
    }
}
