//! Open-menu state handler.
//!
//! Single source of truth for which overlay menu is open across the app
//! (hamburger, player-bar kebab, view-header checkbox dropdown, right-click
//! context menu). Replacing the value implicitly closes any previously open
//! menu, which is what enforces mutual exclusion.

use iced::Task;

use crate::{
    Nokkvi,
    app_message::{Message, OpenMenu},
};

impl Nokkvi {
    /// Set (or clear) the currently open overlay menu.
    ///
    /// Pass `Some(open_menu)` to open a menu — any previously open menu is
    /// closed automatically. Pass `None` to close whatever is open.
    pub fn handle_set_open_menu(&mut self, next: Option<OpenMenu>) -> Task<Message> {
        self.open_menu = next;
        Task::none()
    }

    /// Close a menu whose button has left the place it hung from. Runs after
    /// every message, because a button goes by routes all over the app: the
    /// playing playlist by any play that replaces the queue (the CLI's and an
    /// MPRIS client's included), the library picker by whatever changes the
    /// panes or the main pane's view. Left open in state, the menu would come
    /// back up by itself with the next button.
    pub(crate) fn settle_open_menu(&mut self) {
        let left = match &self.open_menu {
            Some(OpenMenu::QueuePlaylist { .. }) => self.active_playlist_info.is_none(),
            Some(OpenMenu::LibrarySelector { host, .. }) => !self.draws_library_picker(*host),
            _ => false,
        };
        if left {
            self.open_menu = None;
        }
    }
}
